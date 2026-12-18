use crate::agent::{AgentOrchestrator, ApprovalDecision, ServerEvent};
use crate::browser::{BrowserManager, BrowserSnapshot, GoogleAccountIdentity};
use crate::config::{HarnessConfig, SafetyMode, normalize_display_path, sanitize_account_name};
use crate::instructions::{
    load_instructions, primary_global_agents_path, primary_workspace_agents_path,
    save_instruction_file, starter_global_agents_md,
};
use crate::quota::normalize_model_tier;
use crate::store::Store;
use crate::tools::{revert_session_snapshots, revert_snapshot, sanitize_filename};
use crate::workspace::{
    GitSummary, default_projects_parent, git_summary, is_inside_harness_repo,
    workspace_display_name,
};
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
        .route("/ws/firefox-bridge", get(firefox_bridge_ws_handler))
        .route("/api/auth/status", get(auth_status))
        .route("/api/auth/login", post(auth_login))
        .route("/api/state", get(get_state))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/{id}", delete(delete_session))
        .route("/api/sessions/{id}/switch", post(switch_session))
        .route("/api/sessions/{id}/workspace", post(update_workspace))
        .route("/api/sessions/{id}/export", get(export_session_api))
        .route("/api/search", get(search_messages_api))
        .route("/api/files/list", get(list_workspace_files_api))
        .route(
            "/exa.language_server_pb.LanguageServerService/ListConversations",
            post(connect_list_conversations),
        )
        .route(
            "/exa.language_server_pb.LanguageServerService/CreateConversation",
            post(connect_create_conversation),
        )
        .route("/api/workspaces", get(list_workspaces_api))
        .route("/api/workspaces/create", post(create_workspace_api))
        .route("/api/workspaces/self-edit", post(set_self_edit_api))
        .route("/api/models", get(list_models_api))
        .route("/api/models/select", post(select_model_api))
        .route("/api/quota", get(get_quota_api))
        .route("/api/quota/refresh", post(refresh_quota_api))
        .route("/api/quota/reset", post(reset_quota_api))
        .route("/api/instructions", get(get_instructions_api))
        .route("/api/instructions/save", post(save_instructions_api))
        .route(
            "/api/knowledge",
            get(list_knowledge_api).post(upsert_knowledge_api),
        )
        .route("/api/knowledge/{id}", delete(delete_knowledge_api))
        .route("/api/browser/toggle-headless", post(toggle_headless))
        .route("/api/browser/open-url", post(open_browser_url))
        .route("/api/browser/refresh-health", post(refresh_browser_health))
        .route("/api/browser/accounts", get(list_browser_accounts))
        .route("/api/browser/accounts/switch", post(switch_browser_account))
        .route("/api/agent/prompt", post(submit_prompt))
        .route("/api/agent/queue", get(list_queue).delete(clear_queue))
        .route("/api/agent/queue/{id}", delete(remove_queued_message))
        .route("/api/agent/stop", post(stop_agent))
        .route("/api/agent/force-collect", post(force_collect_agent))
        .route("/api/agent/retry", post(retry_agent_turn))
        .route("/api/agent/approve/{call_id}", post(approve_tool_call))
        .route("/api/agent/answer/{call_id}", post(answer_user_question))
        .route("/api/agent/safety-mode", post(set_safety_mode))
        .route(
            "/api/files/revert/{snapshot_id}",
            post(revert_file_snapshot),
        )
        .route("/api/files/revert-all", post(revert_all_snapshots))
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
        && let Some(tok) = auth.strip_prefix("Bearer ")
        && constant_time_eq(tok.trim(), expected)
    {
        return true;
    }
    if let Some(cookie_tok) = extract_cookie_token(headers)
        && constant_time_eq(&cookie_tok, expected)
    {
        return true;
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
    if let Some(tok) = params.get("token")
        && constant_time_eq(tok.trim(), &state.auth_token)
    {
        let mut resp = Redirect::to(&format!("/#token={}", state.auth_token)).into_response();
        resp.headers_mut()
            .insert(header::SET_COOKIE, session_cookie_header(&state.auth_token));
        return resp;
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
    if path == "favicon.ico" {
        return serve_embedded_path("assets/icon-32.png");
    }
    serve_embedded_path(path)
}

fn serve_embedded_path(path: &str) -> Response {
    match WebAssets::get(path) {
        Some(content) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            (
                [
                    (header::CONTENT_TYPE, mime.as_ref()),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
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

async fn firefox_bridge_ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !validate_host(&headers, state.config.port) {
        return (StatusCode::FORBIDDEN, "Forbidden Firefox bridge host").into_response();
    }
    let token_ok = params
        .get("token")
        .is_some_and(|tok| constant_time_eq(tok.trim(), &state.auth_token));
    if !token_ok {
        return (StatusCode::UNAUTHORIZED, "Unauthorized Firefox bridge").into_response();
    }
    ws.on_upgrade(move |socket| handle_firefox_bridge_ws(socket, state))
}

async fn handle_firefox_bridge_ws(socket: WebSocket, state: AppState) {
    let hub = state.browser.ext_hub();
    let (mut sink, mut stream) = socket.split();
    let (mut rx, pending, closed) = hub.register_connection().await;
    tracing::info!("Firefox WebExtension bridge connected");

    {
        let state_conn = state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let snap = state_conn.browser.on_extension_connected().await;
            state_conn
                .orchestrator
                .emit(ServerEvent::BrowserStateChanged { snapshot: snap });
        });
    }

    let writer = tokio::spawn(async move {
        while let Some(payload) = rx.recv().await {
            if sink.send(Message::Text(payload.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(txt) => {
                crate::browser::firefox_ext::FirefoxExtHub::handle_incoming_message(&pending, &txt)
                    .await;
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    writer.abort();
    hub.mark_disconnected(&pending, &closed).await;
    let snap = state.browser.on_extension_disconnected().await;
    state
        .orchestrator
        .emit(ServerEvent::BrowserStateChanged { snapshot: snap });
    tracing::info!("Firefox WebExtension bridge disconnected");
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !validate_host(&headers, state.config.port)
        || !validate_origin(&headers, state.config.port, true)
    {
        return (StatusCode::FORBIDDEN, "Forbidden WebSocket origin").into_response();
    }
    let query_authed = params
        .get("token")
        .is_some_and(|tok| constant_time_eq(tok.trim(), &state.auth_token));
    if !is_authenticated(&headers, &state.auth_token) && !query_authed {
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
        if let Ok(txt) = serde_json::to_string(&ev)
            && sink.send(Message::Text(txt.into())).await.is_err()
        {
            return;
        }
    }

    let send_task = tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Ok(txt) = serde_json::to_string(&ev)
                        && sink.send(Message::Text(txt.into())).await.is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    let ev = ServerEvent::ResyncRequired {
                        reason: format!("Missed {skipped} live event(s); resyncing state."),
                    };
                    if let Ok(txt) = serde_json::to_string(&ev)
                        && sink.send(Message::Text(txt.into())).await.is_err()
                    {
                        break;
                    }
                }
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

    let messages = state
        .store
        .list_messages(&active_id, false)
        .unwrap_or_default();
    let all_messages = state
        .store
        .list_messages(&active_id, true)
        .unwrap_or_default();
    let tool_executions = state
        .store
        .list_tool_executions(&active_id)
        .unwrap_or_default();
    let snapshots = state.store.list_snapshots(&active_id).unwrap_or_default();
    let artifacts = state.store.list_artifacts(&active_id).unwrap_or_default();
    let browser = state.browser.snapshot().await;

    let active_session = sessions.iter().find(|s| s.id == active_id);
    let active_ws_path = active_session
        .map(|s| PathBuf::from(&s.workspace_root))
        .unwrap_or_else(|| state.config.workspace_root.clone());

    let workspaces = state.store.list_workspaces().unwrap_or_default();
    let workspace_meta = build_workspace_meta(&state, &active_ws_path).await;
    let models = state.browser.cached_models().await;
    let reasoning_level = active_session
        .and_then(|s| s.reasoning_level.clone())
        .unwrap_or_else(|| state.config.default_reasoning.clone());
    let model_label = if !browser.active_model.trim().is_empty() {
        browser.active_model.clone()
    } else {
        active_session
            .and_then(|s| s.model_name.clone())
            .unwrap_or_else(|| "Gemini Web".to_string())
    };
    let active_tier = compute_active_tier(&reasoning_level, &model_label);
    persist_browser_identity(&state.store, &browser);
    let quota = state
        .store
        .get_quota_summary_for_account(Some(&active_id), active_tier, &browser.account_name)
        .ok();
    let instructions = load_instructions(
        &active_ws_path,
        &state.config.data_dir,
        state.config.max_instruction_chars,
    );
    let accounts = build_accounts_payload(&state.config, &state.store, &browser);

    axum::Json(serde_json::json!({
        "sessions": sessions,
        "active_session_id": active_id,
        "messages": messages,
        "raw_messages": all_messages,
        "tool_executions": tool_executions,
        "snapshots": snapshots,
        "artifacts": artifacts,
        "browser": browser,
        "accounts": accounts,
        "agent": agent,
        "workspaces": workspaces,
        "workspace_meta": workspace_meta,
        "models": {
            "activeModel": model_label,
            "reasoningLevel": reasoning_level,
            "options": models.options,
        },
        "quota": quota,
        "instructions": instructions,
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
    if state.orchestrator.is_running().await {
        return err_json(
            StatusCode::CONFLICT,
            "Cannot create and switch to a new session while the agent is actively running. Stop the agent first.",
        );
    }
    let title = body
        .title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "New Agent Chat".to_string());
    let ws = match body.workspace_root.filter(|w| !w.trim().is_empty()) {
        Some(w) => w,
        None => {
            let (_, current_ws) = active_session_workspace_path(&state).await;
            normalize_display_path(&current_ws)
        }
    };

    let session = match state.store.create_session(&title, &ws) {
        Ok(s) => s,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    if let Err(e) = state.orchestrator.set_active_session(&session.id).await {
        let _ = state.store.delete_session(&session.id);
        return err_json(StatusCode::CONFLICT, e.to_string());
    }

    if body.open_new_chat.unwrap_or(true)
        && let Ok(snap) = state.browser.new_chat().await
    {
        state
            .orchestrator
            .emit(ServerEvent::BrowserStateChanged { snapshot: snap });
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
    if active == id && state.orchestrator.is_running().await {
        return err_json(
            StatusCode::CONFLICT,
            "Stop the running agent before deleting the active conversation.",
        );
    }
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
    } else {
        let cur = state.browser.snapshot().await;
        if cur.status != crate::browser::BrowserStatus::Stopped
            && let Ok(snap) = state.browser.new_chat().await
        {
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
            format!(
                "Workspace directory does not exist: {}",
                candidate.display()
            ),
        );
    }
    let display =
        normalize_display_path(&std::fs::canonicalize(&candidate).unwrap_or(candidate.clone()));
    let _ = state
        .store
        .upsert_workspace(&display, &workspace_display_name(&PathBuf::from(&display)));
    if let Err(e) = state.store.update_session_workspace(&id, &display) {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    if let Ok(Some(session)) = state.store.get_session(&id) {
        state.orchestrator.emit(ServerEvent::SessionUpdated {
            session: session.clone(),
        });
        let instructions = load_instructions(
            &PathBuf::from(&display),
            &state.config.data_dir,
            state.config.max_instruction_chars,
        );
        state
            .orchestrator
            .emit(ServerEvent::InstructionsUpdated { instructions });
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
            state.orchestrator.emit(ServerEvent::BrowserStateChanged {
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
            return err_json(
                StatusCode::BAD_REQUEST,
                "URL must start with http:// or https://",
            );
        }
        state.browser.navigate(&url).await
    } else {
        let headless = state.browser.snapshot().await.headless;
        state.browser.start(headless, None).await
    };

    match res {
        Ok(snap) => {
            state.orchestrator.emit(ServerEvent::BrowserStateChanged {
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
    let inspected = state.browser.inspect_health().await;
    let needs_restart = match &inspected {
        Ok(snap) => matches!(
            snap.status,
            crate::browser::BrowserStatus::Stopped | crate::browser::BrowserStatus::Error(_)
        ),
        Err(_) => true,
    };
    let res = if needs_restart {
        let cur = state.browser.snapshot().await;
        let sid = state.orchestrator.active_session_id().await;
        let url = state
            .store
            .get_session(&sid)
            .ok()
            .flatten()
            .and_then(|s| s.gemini_chat_url)
            .or_else(|| {
                if cur.current_url.starts_with("http://") || cur.current_url.starts_with("https://")
                {
                    Some(cur.current_url)
                } else {
                    None
                }
            });
        state.browser.start(cur.headless, url).await
    } else {
        inspected
    };
    match res {
        Ok(snap) => {
            state.orchestrator.emit(ServerEvent::BrowserStateChanged {
                snapshot: snap.clone(),
            });
            axum::Json(snap).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Serialize)]
struct AccountItem {
    name: String,
    profile_dir: String,
    initialized: bool,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    avatar_url: Option<String>,
}

fn persist_browser_identity(store: &Store, snap: &BrowserSnapshot) {
    let id = GoogleAccountIdentity {
        email: snap.account_email.clone(),
        display_name: snap.account_display_name.clone(),
        avatar_url: snap.account_avatar_url.clone(),
    };
    let _ = store.save_account_identity(&snap.account_name, &id);
}

fn build_accounts_payload(
    config: &HarnessConfig,
    store: &Store,
    browser: &BrowserSnapshot,
) -> Vec<AccountItem> {
    let active_name = browser.account_name.as_str();
    let mut items: Vec<AccountItem> = config
        .list_saved_accounts()
        .into_iter()
        .map(|(name, path, initialized)| {
            let active = name == active_name;
            let cached = store.get_account_identity(&name).unwrap_or_default();
            let email = if active {
                browser.account_email.clone().or(cached.email)
            } else {
                cached.email
            };
            let display_name = if active {
                browser.account_display_name.clone().or(cached.display_name)
            } else {
                cached.display_name
            };
            let avatar_url = if active {
                browser.account_avatar_url.clone().or(cached.avatar_url)
            } else {
                cached.avatar_url
            };
            AccountItem {
                active,
                name,
                profile_dir: normalize_display_path(&path),
                initialized,
                email,
                display_name,
                avatar_url,
            }
        })
        .collect();
    if !items.iter().any(|a| a.name == active_name) {
        let p = config.profile_dir_for_account(Some(active_name));
        let cached = store.get_account_identity(active_name).unwrap_or_default();
        items.push(AccountItem {
            name: active_name.to_string(),
            profile_dir: normalize_display_path(&p),
            initialized: p.join("Default").exists() || p.join("user.js").exists(),
            active: true,
            email: browser.account_email.clone().or(cached.email),
            display_name: browser.account_display_name.clone().or(cached.display_name),
            avatar_url: browser.account_avatar_url.clone().or(cached.avatar_url),
        });
    }
    items
}

async fn list_browser_accounts(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let snap = state.browser.snapshot().await;
    persist_browser_identity(&state.store, &snap);
    let accounts = build_accounts_payload(&state.config, &state.store, &snap);
    axum::Json(serde_json::json!({
        "active_account": snap.account_name,
        "accounts": accounts,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SwitchAccountReq {
    account: String,
    headless: Option<bool>,
    open_signin: Option<bool>,
}

async fn switch_browser_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<SwitchAccountReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let clean = sanitize_account_name(&body.account);
    if clean.is_empty() {
        return err_json(
            StatusCode::BAD_REQUEST,
            "Account name must contain letters or numbers",
        );
    }

    let profile_dir = state.config.profile_dir_for_account(Some(&clean));
    let has_saved_profile = profile_dir.join("Default").exists();
    let cur = state.browser.snapshot().await;
    let target_headless = body.headless.unwrap_or_else(|| {
        if body.open_signin.unwrap_or(false) || !has_saved_profile {
            false
        } else {
            cur.headless
        }
    });

    let target_url = if body.open_signin.unwrap_or(false) {
        Some(format!(
            "https://accounts.google.com/AccountChooser?continue={}",
            state.config.gemini_url
        ))
    } else {
        Some(state.config.gemini_url.clone())
    };

    let _ = std::fs::write(state.config.active_account_file(), &clean);

    match state
        .browser
        .switch_account(clean.clone(), profile_dir, target_headless, target_url)
        .await
    {
        Ok(snap) => {
            persist_browser_identity(&state.store, &snap);
            state.orchestrator.emit(ServerEvent::BrowserStateChanged {
                snapshot: snap.clone(),
            });
            let accounts = build_accounts_payload(&state.config, &state.store, &snap);
            axum::Json(serde_json::json!({
                "snapshot": snap,
                "active_account": clean,
                "accounts": accounts,
            }))
            .into_response()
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
        Ok(Some(queued)) => axum::Json(serde_json::json!({
            "accepted": true,
            "queued": true,
            "item": queued,
        }))
        .into_response(),
        Ok(None) => axum::Json(serde_json::json!({
            "accepted": true,
            "queued": false,
        }))
        .into_response(),
        Err(e) => err_json(StatusCode::CONFLICT, e.to_string()),
    }
}

#[derive(Deserialize)]
struct QueueQuery {
    session_id: Option<String>,
}

async fn list_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<QueueQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let queue = state
        .orchestrator
        .list_queue(query.session_id.as_deref())
        .await;
    axum::Json(serde_json::json!({ "queue": queue })).into_response()
}

async fn remove_queued_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<QueueQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state
        .orchestrator
        .remove_queued_message(&id, query.session_id.as_deref())
        .await
    {
        Ok(queue) => {
            axum::Json(serde_json::json!({ "removed": true, "queue": queue })).into_response()
        }
        Err(e) => err_json(StatusCode::NOT_FOUND, e.to_string()),
    }
}

async fn clear_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<QueueQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let queue = state
        .orchestrator
        .clear_queue(query.session_id.as_deref())
        .await;
    axum::Json(serde_json::json!({ "cleared": true, "queue": queue })).into_response()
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

async fn force_collect_agent(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.orchestrator.force_collect_latest().await {
        Ok(msg) => axum::Json(serde_json::json!({ "collected": msg.is_some(), "message": msg }))
            .into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn retry_agent_turn(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.orchestrator.retry_last_prompt().await {
        Ok(queued) => {
            axum::Json(serde_json::json!({ "retrying": true, "queued": queued })).into_response()
        }
        Err(e) => err_json(StatusCode::BAD_REQUEST, e.to_string()),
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

async fn answer_user_question(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(call_id): Path<String>,
    axum::Json(body): axum::Json<crate::agent::QuestionAnswerSubmission>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.orchestrator.resolve_question(&call_id, body).await {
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
        Ok(msg) => {
            axum::Json(serde_json::json!({ "reverted": true, "message": msg })).into_response()
        }
        Err(e) => err_json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct RevertAllReq {
    session_id: Option<String>,
    limit: Option<usize>,
}

async fn revert_all_snapshots(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Option<axum::Json<RevertAllReq>>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let req = body.map(|b| b.0).unwrap_or_default();
    let sid = match req.session_id {
        Some(s) if !s.trim().is_empty() => s,
        _ => state.orchestrator.active_session_id().await,
    };
    match revert_session_snapshots(&state.store, &sid, req.limit) {
        Ok(messages) => axum::Json(serde_json::json!({
            "reverted": true,
            "count": messages.len(),
            "messages": messages,
        }))
        .into_response(),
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
        if field.name() != Some("file") && field.file_name().is_none() {
            continue;
        }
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

    err_json(
        StatusCode::BAD_REQUEST,
        "No file field found in multipart body",
    )
}

fn err_json(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        axum::Json(serde_json::json!({ "error": msg.into() })),
    )
        .into_response()
}

#[derive(Serialize)]
struct WorkspaceMeta {
    active_path: String,
    active_name: String,
    git: Option<GitSummary>,
    is_self_repo: bool,
    allow_self_edit: bool,
    projects_parent: String,
}

async fn build_workspace_meta(state: &AppState, active_ws: &std::path::Path) -> WorkspaceMeta {
    WorkspaceMeta {
        active_path: normalize_display_path(active_ws),
        active_name: workspace_display_name(active_ws),
        git: git_summary(active_ws),
        is_self_repo: is_inside_harness_repo(active_ws),
        allow_self_edit: state.orchestrator.allow_self_edit().await,
        projects_parent: normalize_display_path(&default_projects_parent(&state.config.data_dir)),
    }
}

fn compute_active_tier(reasoning_level: &str, model_label: &str) -> &'static str {
    let r = reasoning_level.trim().to_ascii_lowercase();
    if r == "deep" || r == "thinking" {
        "thinking"
    } else if r == "fast" && model_label == "Gemini Web" {
        "fast"
    } else {
        normalize_model_tier(model_label)
    }
}

async fn active_session_workspace_path(state: &AppState) -> (String, PathBuf) {
    let sid = state.orchestrator.active_session_id().await;
    let ws = state
        .store
        .get_session(&sid)
        .ok()
        .flatten()
        .map(|s| PathBuf::from(s.workspace_root))
        .unwrap_or_else(|| state.config.workspace_root.clone());
    (sid, ws)
}

async fn list_workspaces_api(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let (_, active_ws) = active_session_workspace_path(&state).await;
    let workspaces = state.store.list_workspaces().unwrap_or_default();
    let meta = build_workspace_meta(&state, &active_ws).await;
    axum::Json(serde_json::json!({
        "workspaces": workspaces,
        "workspace_meta": meta,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct CreateWorkspaceReq {
    name: String,
    parent_dir: Option<String>,
    #[serde(default)]
    git_init: bool,
    #[serde(default)]
    create_agents_md: bool,
    #[serde(default)]
    switch_active_session: Option<bool>,
}

async fn create_workspace_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<CreateWorkspaceReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let clean_name = sanitize_filename(body.name.trim());
    if clean_name.is_empty() || clean_name == "." || clean_name == ".." {
        return err_json(StatusCode::BAD_REQUEST, "Invalid project name");
    }

    let parent = body
        .parent_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_projects_parent(&state.config.data_dir));

    let target = parent.join(&clean_name);
    if is_inside_harness_repo(&target) && !state.orchestrator.allow_self_edit().await {
        return err_json(
            StatusCode::FORBIDDEN,
            "Cannot create a project inside the protected gemini-harness repository",
        );
    }

    if let Err(e) = std::fs::create_dir_all(&target) {
        return err_json(
            StatusCode::BAD_REQUEST,
            format!("Failed to create directory {}: {e}", target.display()),
        );
    }

    if body.git_init && !target.join(".git").exists() {
        let _ = std::process::Command::new("git")
            .arg("init")
            .current_dir(&target)
            .output();
    }

    if body.create_agents_md {
        let agents_file = target.join("AGENTS.md");
        if !agents_file.exists() {
            let content = format!(
                "# {clean_name} — Workspace Agent Instructions\n\n- Inspect existing files before making edits.\n- Run build and test checks before finishing.\n"
            );
            let _ = std::fs::write(&agents_file, content);
        }
    }

    let canon = std::fs::canonicalize(&target).unwrap_or(target);
    let display = normalize_display_path(&canon);
    let rec = match state.store.upsert_workspace(&display, &clean_name) {
        Ok(r) => r,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    let (sid, _) = active_session_workspace_path(&state).await;
    if body.switch_active_session.unwrap_or(true) {
        let _ = state.store.update_session_workspace(&sid, &display);
        if let Ok(Some(session)) = state.store.get_session(&sid) {
            state
                .orchestrator
                .emit(ServerEvent::SessionUpdated { session });
        }
        let instructions = load_instructions(
            &canon,
            &state.config.data_dir,
            state.config.max_instruction_chars,
        );
        state
            .orchestrator
            .emit(ServerEvent::InstructionsUpdated { instructions });
    }

    let meta = build_workspace_meta(&state, &canon).await;
    axum::Json(serde_json::json!({
        "workspace": rec,
        "workspace_meta": meta,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SelfEditReq {
    allow_self_edit: bool,
}

async fn set_self_edit_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<SelfEditReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    state
        .orchestrator
        .set_allow_self_edit(body.allow_self_edit)
        .await;
    let (_, active_ws) = active_session_workspace_path(&state).await;
    let meta = build_workspace_meta(&state, &active_ws).await;
    axum::Json(serde_json::json!({
        "allow_self_edit": body.allow_self_edit,
        "workspace_meta": meta,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
struct ModelsQuery {
    refresh: Option<String>,
}

async fn list_models_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ModelsQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let want_refresh = q.refresh.as_deref() == Some("1") || q.refresh.as_deref() == Some("true");
    let snap = if want_refresh {
        match state.browser.list_models().await {
            Ok(s) => s,
            Err(_) => state.browser.cached_models().await,
        }
    } else {
        let cached = state.browser.cached_models().await;
        if cached.options.is_empty() {
            state.browser.list_models().await.unwrap_or(cached)
        } else {
            cached
        }
    };

    let (sid, _) = active_session_workspace_path(&state).await;
    let sess = state.store.get_session(&sid).ok().flatten();
    let reasoning_level = sess
        .and_then(|s| s.reasoning_level)
        .unwrap_or_else(|| state.config.default_reasoning.clone());

    axum::Json(serde_json::json!({
        "activeModel": snap.active_model,
        "reasoningLevel": reasoning_level,
        "options": snap.options,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SelectModelReq {
    #[serde(default)]
    model: String,
    reasoning_level: Option<String>,
}

async fn select_model_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<SelectModelReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let (sid, _) = active_session_workspace_path(&state).await;
    let normalized_reasoning = body
        .reasoning_level
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let outcome = match state
        .browser
        .select_model(body.model.trim(), normalized_reasoning.as_deref())
        .await
    {
        Ok(o) => o,
        Err(e) => return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    let model_to_save = if !outcome.active_model.trim().is_empty() {
        Some(outcome.active_model.as_str())
    } else if !body.model.trim().is_empty() {
        Some(body.model.trim())
    } else {
        None
    };

    let _ = state
        .store
        .update_session_model(&sid, model_to_save, normalized_reasoning.as_deref());

    let sess = state.store.get_session(&sid).ok().flatten();
    let effective_reasoning = sess
        .as_ref()
        .and_then(|s| s.reasoning_level.clone())
        .unwrap_or_else(|| state.config.default_reasoning.clone());

    let cached = state.browser.cached_models().await;
    state.orchestrator.emit(ServerEvent::ModelStateChanged {
        active_model: outcome.active_model.clone(),
        reasoning_level: effective_reasoning.clone(),
        options: cached.options.clone(),
    });
    if let Some(session) = sess {
        state
            .orchestrator
            .emit(ServerEvent::SessionUpdated { session });
    }

    let browser_snap = state.browser.snapshot().await;
    let tier = compute_active_tier(&effective_reasoning, &outcome.active_model);
    if let Ok(quota) =
        state
            .store
            .get_quota_summary_for_account(Some(&sid), tier, &browser_snap.account_name)
    {
        state.orchestrator.emit(ServerEvent::QuotaUpdated { quota });
    }

    axum::Json(serde_json::json!({
        "matched": outcome.matched,
        "activeModel": outcome.active_model,
        "reasoningLevel": effective_reasoning,
        "options": cached.options,
    }))
    .into_response()
}

async fn get_quota_api(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let (sid, _) = active_session_workspace_path(&state).await;
    let sess = state.store.get_session(&sid).ok().flatten();
    let reasoning = sess
        .as_ref()
        .and_then(|s| s.reasoning_level.clone())
        .unwrap_or_else(|| state.config.default_reasoning.clone());
    let browser = state.browser.snapshot().await;
    let model_label = if !browser.active_model.trim().is_empty() {
        browser.active_model.clone()
    } else {
        sess.and_then(|s| s.model_name)
            .unwrap_or_else(|| "Gemini Web".to_string())
    };
    let tier = compute_active_tier(&reasoning, &model_label);
    match state
        .store
        .get_quota_summary_for_account(Some(&sid), tier, &browser.account_name)
    {
        Ok(q) => axum::Json(q).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Reads live quota / usage limits directly from Gemini Web's Settings -> Usage Limits page.
async fn refresh_quota_api(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let browser = state.browser.snapshot().await;
    match state.browser.read_live_quota().await {
        Ok(live_snap) => {
            let _ = state
                .store
                .save_live_quota(&browser.account_name, &live_snap);
        }
        Err(e) => {
            let fallback = crate::quota::LiveQuotaSnapshot {
                source: "unavailable".to_string(),
                fetched_at: Some(chrono::Utc::now().to_rfc3339()),
                error: Some(e.to_string()),
                ..Default::default()
            };
            let _ = state
                .store
                .save_live_quota(&browser.account_name, &fallback);
        }
    }

    let (sid, _) = active_session_workspace_path(&state).await;
    let sess = state.store.get_session(&sid).ok().flatten();
    let reasoning = sess
        .as_ref()
        .and_then(|s| s.reasoning_level.clone())
        .unwrap_or_else(|| state.config.default_reasoning.clone());
    let tier = compute_active_tier(&reasoning, &browser.active_model);
    match state
        .store
        .get_quota_summary_for_account(Some(&sid), tier, &browser.account_name)
    {
        Ok(quota) => {
            state.orchestrator.emit(ServerEvent::QuotaUpdated {
                quota: quota.clone(),
            });
            axum::Json(quota).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn reset_quota_api(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    if let Err(e) = state.store.reset_quota_counters() {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let (sid, _) = active_session_workspace_path(&state).await;
    let browser = state.browser.snapshot().await;
    let sess = state.store.get_session(&sid).ok().flatten();
    let reasoning = sess
        .as_ref()
        .and_then(|s| s.reasoning_level.clone())
        .unwrap_or_else(|| state.config.default_reasoning.clone());
    let tier = compute_active_tier(&reasoning, &browser.active_model);
    match state
        .store
        .get_quota_summary_for_account(Some(&sid), tier, &browser.account_name)
    {
        Ok(quota) => {
            state.orchestrator.emit(ServerEvent::QuotaUpdated {
                quota: quota.clone(),
            });
            axum::Json(quota).into_response()
        }
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn get_instructions_api(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let (_, active_ws) = active_session_workspace_path(&state).await;
    let bundle = load_instructions(
        &active_ws,
        &state.config.data_dir,
        state.config.max_instruction_chars,
    );
    let global_path = primary_global_agents_path(&state.config.data_dir);
    let ws_path = primary_workspace_agents_path(&active_ws);
    let global_raw = std::fs::read_to_string(&global_path).unwrap_or_default();
    let workspace_raw = std::fs::read_to_string(&ws_path).unwrap_or_default();

    axum::Json(serde_json::json!({
        "bundle": bundle,
        "global_raw": global_raw,
        "workspace_raw": workspace_raw,
        "starter_template": starter_global_agents_md(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SaveInstructionsReq {
    scope: String,
    content: String,
}

async fn save_instructions_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<SaveInstructionsReq>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let (_, active_ws) = active_session_workspace_path(&state).await;
    let scope = body.scope.trim().to_ascii_lowercase();
    let target_path = match scope.as_str() {
        "global" => primary_global_agents_path(&state.config.data_dir),
        "workspace" => {
            if is_inside_harness_repo(&active_ws) && !state.orchestrator.allow_self_edit().await {
                return err_json(
                    StatusCode::FORBIDDEN,
                    "Active workspace is the protected gemini-harness repository. Unlock self-editing first.",
                );
            }
            primary_workspace_agents_path(&active_ws)
        }
        _ => {
            return err_json(
                StatusCode::BAD_REQUEST,
                "scope must be 'global' or 'workspace'",
            );
        }
    };

    if let Err(e) = save_instruction_file(&target_path, &body.content) {
        return err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let bundle = load_instructions(
        &active_ws,
        &state.config.data_dir,
        state.config.max_instruction_chars,
    );
    state.orchestrator.emit(ServerEvent::InstructionsUpdated {
        instructions: bundle.clone(),
    });

    axum::Json(serde_json::json!({
        "saved": normalize_display_path(&target_path),
        "bundle": bundle,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    session_id: Option<String>,
    limit: Option<usize>,
}

async fn search_messages_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.store.search_messages(
        &query.q,
        query.session_id.as_deref(),
        query.limit.unwrap_or(25),
    ) {
        Ok(hits) => {
            let items: Vec<serde_json::Value> = hits
                .into_iter()
                .map(|(session_id, message_id, role, snippet)| {
                    serde_json::json!({
                        "session_id": session_id,
                        "message_id": message_id,
                        "role": role,
                        "snippet": snippet,
                    })
                })
                .collect();
            axum::Json(serde_json::json!({ "results": items })).into_response()
        }
        Err(e) => err_json(StatusCode::BAD_REQUEST, format!("Search error: {e}")),
    }
}

#[derive(Deserialize)]
struct ExportQuery {
    format: Option<String>,
}

async fn export_session_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let Ok(Some(session)) = state.store.get_session(&id) else {
        return err_json(StatusCode::NOT_FOUND, "Session not found");
    };
    let messages = state.store.list_messages(&id, true).unwrap_or_default();
    let fmt = query
        .format
        .unwrap_or_else(|| "md".to_string())
        .to_ascii_lowercase();
    if fmt == "json" {
        return axum::Json(serde_json::json!({
            "session": session,
            "messages": messages,
        }))
        .into_response();
    }
    let mut md = format!(
        "# {}\n\n- Session ID: `{}`\n- Workspace: `{}`\n\n---\n\n",
        session.title, session.id, session.workspace_root
    );
    for m in messages {
        if m.internal {
            continue;
        }
        md.push_str(&format!(
            "## {} ({})\n\n{}\n\n",
            m.role, m.created_at, m.content
        ));
    }
    ([(header::CONTENT_TYPE, "text/markdown; charset=utf-8")], md).into_response()
}

#[derive(Deserialize)]
struct FileListQuery {
    q: Option<String>,
    limit: Option<usize>,
}

async fn list_workspace_files_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FileListQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let (_, ws) = active_session_workspace_path(&state).await;
    let needle = query.q.unwrap_or_default().trim().to_ascii_lowercase();
    let limit = query.limit.unwrap_or(40).clamp(1, 200);
    let ws_clone = ws.clone();
    let files = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let walker = ignore::WalkBuilder::new(&ws_clone)
            .hidden(false)
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                !matches!(name.as_ref(), ".git" | "target" | "node_modules")
            })
            .build();
        for entry in walker.flatten() {
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            if let Ok(rel) = entry.path().strip_prefix(&ws_clone) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if needle.is_empty() || rel_str.to_ascii_lowercase().contains(&needle) {
                    out.push(rel_str);
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    axum::Json(serde_json::json!({ "files": files })).into_response()
}

async fn connect_list_conversations(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let sessions = state.store.list_sessions().unwrap_or_default();
    let conversations = sessions
        .into_iter()
        .map(
            |s| crate::integrations::discord_bridge::ConnectConversationSummary {
                cascade_id: s.id,
                title: s.title,
                workspace_root: s.workspace_root,
                updated_at: s.updated_at,
            },
        )
        .collect();
    axum::Json(crate::integrations::discord_bridge::ListConversationsResponse { conversations })
        .into_response()
}

async fn connect_create_conversation(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<crate::integrations::discord_bridge::CreateConversationRequest>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let title = body
        .title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "Discord Conversation".to_string());
    let (_, active_ws) = active_session_workspace_path(&state).await;
    let ws = body
        .workspace_root
        .filter(|w| !w.trim().is_empty())
        .unwrap_or_else(|| normalize_display_path(&active_ws));
    match state.store.create_session(&title, &ws) {
        Ok(sess) => axum::Json(
            crate::integrations::discord_bridge::CreateConversationResponse {
                cascade_id: sess.id,
                title: sess.title,
                workspace_root: sess.workspace_root,
            },
        )
        .into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct KnowledgeQuery {
    q: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct UpsertKnowledgeBody {
    id: Option<String>,
    title: String,
    #[serde(default)]
    kind: Option<String>,
    content: String,
    #[serde(default)]
    tags: Option<String>,
    #[serde(default)]
    pinned: bool,
}

async fn list_knowledge_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<KnowledgeQuery>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    let limit = q.limit.unwrap_or(50);
    let res = match q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(query) => state.store.search_knowledge_items(query, limit),
        None => state.store.list_knowledge_items(limit),
    };
    match res {
        Ok(items) => axum::Json(serde_json::json!({ "items": items })).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn upsert_knowledge_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<UpsertKnowledgeBody>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    if body.title.trim().is_empty() || body.content.trim().is_empty() {
        return err_json(StatusCode::BAD_REQUEST, "title and content are required");
    }
    match state.store.upsert_knowledge_item(
        body.id.as_deref(),
        &body.title,
        body.kind.as_deref().unwrap_or("explicit"),
        &body.content,
        body.tags.as_deref().unwrap_or(""),
        body.pinned,
    ) {
        Ok(item) => axum::Json(serde_json::json!({ "item": item })).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_knowledge_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard_api(&state, &headers) {
        return r;
    }
    match state.store.delete_knowledge_item(&id) {
        Ok(deleted) => axum::Json(serde_json::json!({ "deleted": deleted })).into_response(),
        Err(e) => err_json(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
