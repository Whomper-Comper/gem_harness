use crate::agent::{AgentOrchestrator, ApprovalDecision, ServerEvent};
use crate::browser::BrowserManager;
use crate::config::{HarnessConfig, SafetyMode, normalize_display_path};
use crate::store::Store;
use crate::tools::{revert_snapshot, sanitize_filename};
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use futures_util::{SinkExt, StreamExt};
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Embed)]
#[folder = "web/"]
struct WebAssets;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<HarnessConfig>,
    pub store: Store,
    pub browser: BrowserManager,
    pub orchestrator: AgentOrchestrator,
    pub auth_token: Arc<String>,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/ws", get(ws_handler))
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/login", post(auth_login))
        .route("/api/state", get(get_state))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/{id}", delete(delete_session))
        .route("/api/sessions/{id}/switch", post(switch_session))
        .route("/api/sessions/{id}/workspace", post(update_workspace))
        .route("/api/browser/toggle-headless", post(toggle_headless))
        .route("/api/browser/open-url", post(open_browser_url))
        .route("/api/browser/refresh-health", post(refresh_browser_health))
        .route("/api/agent/prompt", post(submit_prompt))
        .route("/api/agent/stop", post(stop_agent))
        .route("/api/agent/approve/{call_id}", post(approve_tool_call))
        .route("/api/agent/safety-mode", post(set_safety_mode))
        .route("/api/files/revert/{snapshot_id}", post(revert_file_snapshot))
        .route("/api/artifacts/{id}", get(serve_artifact))
        .route(
            "/api/upload",
            post(upload_attachment).layer(DefaultBodyLimit::max(55 * 1024 * 1024)),
        )
        .fallback(get(serve_static))
        .with_state(state)
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn validate_host(headers: &HeaderMap, port: u16) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    h == format!("127.0.0.1:{port}")
        || h == format!("localhost:{port}")
        || h == format!("[::1]:{port}")
}

fn validate_origin(headers: &HeaderMap, port: u16, require_present: bool) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return !require_present;
    };
    let o = origin.to_ascii_lowercase();
    o == format!("http://127.0.0.1:{port}")
        || o == format!("http://localhost:{port}")
        || o == format!("http://[::1]:{port}")
}

fn extract_cookie_token(headers: &HeaderMap) -> Option<String> {
    for val in headers.get_all(header::COOKIE) {
        if let Ok(s) = val.to_str() {
            for part in s.split(';') {
                let kv = part.trim();
                if let Some(tok) = kv.strip_prefix("gh_session=") {
                    return Some(tok.trim().to_string());
                }
            }
        }
    }
    None
}

fn is_authenticated(headers: &HeaderMap, expected: &str) -> bool {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(tok) = auth.strip_prefix("Bearer ") {
            if constant_time_eq(tok.trim(), expected) {
                return true;
            }
        }
    }
    if let Some(cookie_tok) = extract_cookie_token(headers) {
        if constant_time_eq(&cookie_tok, expected) {
            return true;
        }
    }
    false
}

fn guard_api(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    if !validate_host(headers, state.config.port) {
        return Err((StatusCode::FORBIDDEN, "Invalid Host header").into_response());
    }
    if !validate_origin(headers, state.config.port, false) {
        return Err((StatusCode::FORBIDDEN, "Invalid Origin header").into_response());
    }
    if !is_authenticated(headers, &state.auth_token) {
        return Err((
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({ "error": "Authentication required" })),
        )
            .into_response());
    }
    Ok(())
}

fn session_cookie_header(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "gh_session={token}; HttpOnly; SameSite=Strict; Path=/"
    ))
    .expect("valid cookie header")
}

async fn serve_index(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !validate_host(&headers, state.config.port) {
        return (StatusCode::FORBIDDEN, "Invalid Host header").into_response();
    }
    if let Some(tok) = params.get("token") {
        if constant_time_eq(tok.trim(), &state.auth_token) {
            let mut resp = Redirect::to("/").into_response();
            resp.headers_mut()
                .insert(header::SET_COOKIE, session_cookie_header(&state.auth_token));
            return resp;
        }
    }
    serve_embedded_path("index.html")
}

async fn serve_static(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    if !validate_host(&headers, state.config.port) {
        return (StatusCode::FORBIDDEN, "Invalid Host header").into_response();
    }
    let path = uri.path().trim_start_matches('/');
    if path.is_empty() {
        return serve_embedded_path("index.html");
    }
    serve_embedded_path(path)
}

fn serve_embedded_path(path: &str) -> Response {
    match WebAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                [(header::CONTENT_TYPE, mime.as_ref()), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")],
                content.data,
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

async fn auth_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !validate_host(&headers, state.config.port) {
        return (StatusCode::FORBIDDEN, "Invalid Host header").into_response();
    }
    let ok = is_authenticated(&headers, &state.auth_token);
    axum::Json(serde_json::json!({ "authenticated": ok })).into_response()
}

#[derive(Deserialize)]
struct LoginReq {
    token: String,
}

async fn auth_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<LoginReq>,
) -> Response {
    if !validate_host(&headers, state.config.port)
        || !validate_origin(&headers, state.config.port, false)
    {
        return (StatusCode::FORBIDDEN, "Invalid Host or Origin").into_response();
    }
    if !constant_time_eq(body.token.trim(), &state.auth_token) {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({ "error": "Invalid launch token" })),
        )
            .into_response();
    }
    let mut resp = axum::Json(serde_json::json!({ "authenticated": true })).into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, session_cookie_header(&state.auth_token));
    resp
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if !validate_host(&headers, state.config.port)
        || !validate_origin(&headers, state.config.port, true)
    {
        return (StatusCode::FORBIDDEN, "Forbidden WebSocket origin").into_response();
    }
    if !is_authenticated(&headers, &state.auth_token) {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    ws.on_upgrade(move |socket| handle_ws_connection(socket, state))
}

async fn handle_ws_connection(socket: WebSocket, state: AppState) {
    let (mut sink, mut stream) = socket.split();
    let mut rx = state.orchestrator.subscribe();

    // Send initial snapshots immediately on connect
    let browser_snap = state.browser.snapshot().await;
    let agent_snap = state.orchestrator.status_snapshot().await;
    let init_events = [
        ServerEvent::BrowserStateChanged {
            snapshot: browser_snap,
        },
        ServerEvent::SafetyModeChanged {
            mode: agent_snap.safety_mode,
        },
        ServerEvent::AgentStateChanged {
            session_id: agent_snap.active_session_id,
            state: agent_snap.state,
            auto_turn: agent_snap.auto_turn,
            max_auto_turns: agent_snap.max_auto_turns,
            detail: agent_snap.detail,
        },
    ];
    for ev in init_events {
        if let Ok(txt) = serde_json::to_string(&ev) {
            if sink.send(Message::Text(txt.into())).await.is_err() {
                return;
            }
        }
    }

    let send_task = tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Ok(txt) = serde_json::to_string(&ev) {
                        if sink.send(Message::Text(txt.into())).await.is_err() {
                            break;
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        if matches!(msg, Message::Close(_)) {
            break;
        }
    }
    send_task.abort();
}

async fn get_state(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }

    let sessions = match state.store.list_sessions() {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let agent = state.orchestrator.status_snapshot().await;
    let active_id = agent.active_session_id.clone();

    let messages = state.store.list_messages(&active_id, false).unwrap_or_default();
    let all_messages = state.store.list_messages(&active_id, true).unwrap_or_default();
    let tool_executions = state.store.list_tool_executions(&active_id).unwrap_or_default();
    let snapshots = state.store.list_snapshots(&active_id).unwrap_or_default();
    let artifacts = state.store.list_artifacts(&active_id).unwrap_or_default();
    let browser = state.browser.snapshot().await;

    axum::Json(serde_json::json!({
        "sessions": sessions,
        "active_session_id": active_id,
        "messages": messages,
        "raw_messages": all_messages,
        "tool_executions": tool_executions,
        "snapshots": snapshots,
        "artifacts": artifacts,
        "browser": browser,
        "agent": agent,
    }))
    .into_response()
}

async fn list_sessions(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.store.list_sessions() {
        Ok(list) => axum::Json(list).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct CreateSessionReq {
    title: Option<String>,
    workspace_root: Option<String>,
    open_new_chat: Option<bool>,
}

async fn create_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<CreateSessionReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let title = body
        .title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "New Agent Chat".to_string());
    let ws = body
        .workspace_root
        .filter(|w| !w.trim().is_empty())
        .unwrap_or_else(|| normalize_display_path(&state.config.workspace_root));

    let session = match state.store.create_session(&title, &ws) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    if let Err(e) = state.orchestrator.set_active_session(&session.id).await {
        return err_json(StatusCode::CONFLICT, e.to_string());
    }

    if body.open_new_chat.unwrap_or(true) {
        if let Ok(snap) = state.browser.new_chat().await {
            state
                .orchestrator
                .emit(ServerEvent::BrowserStateChanged { snapshot: snap });
        }
    }

    axum::Json(session).into_response()
}

async fn delete_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let active = state.orchestrator.active_session_id().await;
    if let Err(e) = state.store.delete_session(&id) {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    if active == id {
        let sessions = state.store.list_sessions().unwrap_or_default();
        let next = if let Some(first) = sessions.first() {
            first.clone()
        } else {
            let ws = normalize_display_path(&state.config.workspace_root);
            match state.store.create_session("New Agent Chat", &ws) {
                Ok(s) => s,
                Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
            }
        };
        let _ = state.orchestrator.set_active_session(&next.id).await;
    }
    axum::Json(serde_json::json!({ "deleted": id })).into_response()
}

async fn switch_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let session = match state.orchestrator.set_active_session(&id).await {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::BAD_REQUEST, e.to_string()),
    };
    if let Some(ref url) = session.gemini_chat_url {
        if let Ok(snap) = state.browser.navigate(url).await {
            state
                .orchestrator
                .emit(ServerEvent::BrowserStateChanged { snapshot: snap });
        }
    }
    axum::Json(session).into_response()
}

#[derive(Deserialize)]
struct UpdateWorkspaceReq {
    workspace_root: String,
}

async fn update_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<UpdateWorkspaceReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let candidate = PathBuf::from(body.workspace_root.trim());
    if !candidate.is_dir() {
        return err_json(
            StatusCode::BAD_REQUEST,
            format!("Workspace directory does not exist: {}", candidate.display()),
        );
    }
    let display = normalize_display_path(&std::fs::canonicalize(&candidate).unwrap_or(candidate));
    if let Err(e) = state.store.update_session_workspace(&id, &display) {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    if let Ok(Some(session)) = state.store.get_session(&id) {
        state
            .orchestrator
            .emit(ServerEvent::SessionUpdated {
                session: session.clone(),
            });
        return axum::Json(session).into_response();
    }
    err_json(StatusCode::NOT_FOUND, "Session not found")
}

#[derive(Deserialize)]
struct ToggleHeadlessReq {
    headless: bool,
}

async fn toggle_headless(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<ToggleHeadlessReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.browser.set_headless(body.headless).await {
        Ok(snap) => {
            state
                .orchestrator
                .emit(ServerEvent::BrowserStateChanged {
                    snapshot: snap.clone(),
                });
            axum::Json(snap).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct OpenUrlReq {
    url: Option<String>,
    new_chat: Option<bool>,
}

async fn open_browser_url(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<OpenUrlReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let res = if body.new_chat.unwrap_or(false) {
        state.browser.new_chat().await
    } else if let Some(url) = body.url {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return err_json(StatusCode::BAD_REQUEST, "URL must start with http:// or https://");
        }
        state.browser.navigate(&url).await
    } else {
        let headless = state.browser.snapshot().await.headless;
        state.browser.start(headless, None).await
    };

    match res {
        Ok(snap) => {
            state
                .orchestrator
                .emit(ServerEvent::BrowserStateChanged {
                    snapshot: snap.clone(),
                });
            axum::Json(snap).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn refresh_browser_health(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.browser.inspect_health().await {
        Ok(snap) => {
            state
                .orchestrator
                .emit(ServerEvent::BrowserStateChanged {
                    snapshot: snap.clone(),
                });
            axum::Json(snap).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct PromptReq {
    session_id: Option<String>,
    prompt: String,
    #[serde(default)]
    attachment_ids: Vec<String>,
}

async fn submit_prompt(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<PromptReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let sid = match body.session_id {
        Some(s) if !s.trim().is_empty() => s,
        _ => state.orchestrator.active_session_id().await,
    };
    match state
        .orchestrator
        .submit_prompt(sid, body.prompt, body.attachment_ids)
        .await
    {
        Ok(()) => axum::Json(serde_json::json!({ "accepted": true })).into_response(),
        Err(e) => err_json(StatusCode::CONFLICT, e.to_string()),
    }
}

async fn stop_agent(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.orchestrator.stop().await {
        Ok(()) => axum::Json(serde_json::json!({ "stopped": true })).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn approve_tool_call(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(call_id): Path<String>,
    axum::Json(body): axum::Json<ApprovalDecision>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.orchestrator.resolve_approval(&call_id, body).await {
        Ok(()) => axum::Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => err_json(StatusCode::NOT_FOUND, e.to_string()),
    }
}

#[derive(Deserialize)]
struct SafetyModeReq {
    mode: SafetyMode,
}

async fn set_safety_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<SafetyModeReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    state.orchestrator.set_safety_mode(body.mode).await;
    axum::Json(serde_json::json!({ "mode": body.mode })).into_response()
}

async fn revert_file_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(snapshot_id): Path<String>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match revert_snapshot(&state.store, &snapshot_id) {
        Ok(msg) => axum::Json(serde_json::json!({ "reverted": true, "message": msg })).into_response(),
        Err(e) => err_json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn serve_artifact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let art = match state.store.get_artifact(&id) {
        Ok(Some(a)) => a,
        Ok(None) => return err_json(StatusCode::NOT_FOUND, "Artifact not found"),
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let bytes = match std::fs::read(&art.stored_path) {
        Ok(b) => b,
        Err(e) => return err_json(StatusCode::NOT_FOUND, format!("Stored file missing: {e}")),
    };
    let force_download = params.get("download").map(|v| v == "1").unwrap_or(false);
    // Prevent active HTML/SVG script execution when served inline
    let is_safe_inline = !force_download
        && (art.mime_type.starts_with("image/") && art.mime_type != "image/svg+xml"
            || art.mime_type.starts_with("text/plain")
            || art.mime_type == "application/json"
            || art.mime_type == "text/markdown");

    let safe_name = sanitize_filename(&art.name);
    let disp = if is_safe_inline {
        format!("inline; filename=\"{safe_name}\"")
    } else {
        format!("attachment; filename=\"{safe_name}\"")
    };
    let content_type = if is_safe_inline {
        art.mime_type.as_str()
    } else {
        "application/octet-stream"
    };

    (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CONTENT_DISPOSITION, disp),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response()
}

#[derive(Serialize)]
struct UploadResp {
    artifact: crate::store::ArtifactRecord,
}

async fn upload_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let session_id = state.orchestrator.active_session_id().await;
    let uploads_dir = state.config.uploads_dir();
    let _ = std::fs::create_dir_all(&uploads_dir);

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field
            .file_name()
            .map(str::to_string)
            .unwrap_or_else(|| "upload.bin".to_string());
        let data = match field.bytes().await {
            Ok(b) => b,
            Err(e) => return err_json(StatusCode::BAD_REQUEST, format!("Upload read failed: {e}")),
        };
        let stored_name = format!("{}_{}", Uuid::new_v4().simple(), sanitize_filename(&name));
        let stored_path = uploads_dir.join(stored_name);
        if let Err(e) = std::fs::write(&stored_path, &data) {
            return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
        }
        let mime = mime_guess::from_path(&name)
            .first_or_octet_stream()
            .to_string();
        let stored_display = normalize_display_path(&stored_path);
        match state.store.create_artifact(
            &session_id,
            "upload",
            &name,
            None,
            &mime,
            &stored_display,
            None,
            data.len() as i64,
        ) {
            Ok(artifact) => return axum::Json(UploadResp { artifact }).into_response(),
            Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    }

    err_json(StatusCode::BAD_REQUEST, "No file field found in multipart body")
}

fn err_json(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, axum::Json(serde_json::json!({ "error": msg.into() }))).into_response()
}
