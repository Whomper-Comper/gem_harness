use crate::browser::backend::BrowserBackend;
use crate::config::{FirefoxContainerMode, strip_verbatim_prefix};
use anyhow::{Context, Result, anyhow};
use futures_util::future::BoxFuture;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

pub const HARNESS_CONTAINER_ID: u64 = 6;
pub const HARNESS_CONTAINER_NAME: &str = "Gemini Harness";

#[derive(Debug, Clone)]
pub struct BidiEvent {
    pub method: String,
    pub params: Value,
}

pub struct FirefoxBidiClient {
    next_id: AtomicU64,
    tx: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>,
    events_tx: broadcast::Sender<BidiEvent>,
    closed: Arc<AtomicBool>,
    io_handle: tokio::task::JoinHandle<()>,
    context_id: String,
}

impl Drop for FirefoxBidiClient {
    fn drop(&mut self) {
        self.io_handle.abort();
    }
}

impl FirefoxBidiClient {
    /// Connects to Firefox's native WebDriver BiDi WebSocket endpoint (`ws://127.0.0.1:<port>/session`),
    /// creates a BiDi session, subscribes to navigation/file-dialog events, and resolves/creates the active tab.
    pub async fn connect(
        ws_url: &str,
        container_mode: FirefoxContainerMode,
        initial_url: Option<&str>,
    ) -> Result<Self> {
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(64 * 1024 * 1024);
        config.max_frame_size = Some(16 * 1024 * 1024);

        let (ws_stream, _) =
            tokio_tungstenite::connect_async_with_config(ws_url, Some(config), false)
                .await
                .with_context(|| format!("Failed to connect Firefox BiDi WebSocket at {ws_url}"))?;

        let (mut ws_sink, mut ws_source) = ws_stream.split();
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (events_tx, _) = broadcast::channel::<BidiEvent>(256);
        let closed = Arc::new(AtomicBool::new(false));

        let pending_reader = pending.clone();
        let events_reader = events_tx.clone();
        let closed_reader = closed.clone();

        let io_handle = tokio::spawn(async move {
            let writer = tokio::spawn(async move {
                while let Some(payload) = rx.recv().await {
                    if ws_sink.send(Message::Text(payload.into())).await.is_err() {
                        break;
                    }
                }
            });

            while let Some(msg_res) = ws_source.next().await {
                let Ok(msg) = msg_res else {
                    break;
                };
                if let Message::Text(txt) = msg {
                    if let Ok(val) = serde_json::from_str::<Value>(txt.as_str()) {
                        if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                            let sender = pending_reader.lock().await.remove(&id);
                            if let Some(s) = sender {
                                let msg_type =
                                    val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                                if msg_type == "error" || val.get("error").is_some() {
                                    let err_kind = val
                                        .get("error")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("unknown error");
                                    let err_msg =
                                        val.get("message").and_then(|v| v.as_str()).unwrap_or("");
                                    let _ =
                                        s.send(Err(anyhow!("BiDi error ({err_kind}): {err_msg}")));
                                } else {
                                    let _ = s.send(Ok(val
                                        .get("result")
                                        .cloned()
                                        .unwrap_or(Value::Null)));
                                }
                            }
                        } else if val.get("type").and_then(|v| v.as_str()) == Some("event")
                            && let Some(method) = val.get("method").and_then(|v| v.as_str())
                        {
                            let params = val.get("params").cloned().unwrap_or(Value::Null);
                            let _ = events_reader.send(BidiEvent {
                                method: method.to_string(),
                                params,
                            });
                        }
                    }
                } else if matches!(msg, Message::Close(_)) {
                    break;
                }
            }

            writer.abort();
            closed_reader.store(true, Ordering::Release);
            let mut map = pending_reader.lock().await;
            for (_, waiter) in map.drain() {
                let _ = waiter.send(Err(anyhow!("Firefox BiDi WebSocket connection closed")));
            }
        });

        let mut client = Self {
            next_id: AtomicU64::new(1),
            tx,
            pending,
            events_tx,
            closed,
            io_handle,
            context_id: String::new(),
        };

        // 1. Start BiDi session
        let _ = client
            .send_command(
                "session.new",
                json!({ "capabilities": { "alwaysMatch": { "webSocketUrl": true } } }),
            )
            .await?;

        // 2. Subscribe to load, SPA navigation, and file chooser events
        let _ = client
            .send_command(
                "session.subscribe",
                json!({
                    "events": [
                        "browsingContext.domContentLoaded",
                        "browsingContext.fragmentNavigated",
                        "input.fileDialogOpened"
                    ]
                }),
            )
            .await;

        // 3. Resolve or create isolated browsing context
        let context_id = match container_mode {
            FirefoxContainerMode::EphemeralBidi => {
                let uc = client
                    .send_command("browser.createUserContext", json!({}))
                    .await?;
                let user_context = uc
                    .get("userContext")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("BiDi browser.createUserContext missing userContext"))?;
                let created = client
                    .send_command(
                        "browsingContext.create",
                        json!({ "type": "tab", "userContext": user_context }),
                    )
                    .await?;
                created
                    .get("context")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("BiDi browsingContext.create missing context"))?
                    .to_string()
            }
            FirefoxContainerMode::PersistentContainer | FirefoxContainerMode::MultiAccount => {
                let tree = client
                    .send_command("browsingContext.getTree", json!({}))
                    .await?;
                let existing = tree
                    .get("contexts")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|c| c.get("context"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                match existing {
                    Some(id) => id,
                    None => {
                        let created = client
                            .send_command("browsingContext.create", json!({ "type": "tab" }))
                            .await?;
                        created
                            .get("context")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| anyhow!("BiDi browsingContext.create missing context"))?
                            .to_string()
                    }
                }
            }
        };
        client.context_id = context_id;

        if let Some(url) = initial_url
            && !url.trim().is_empty()
        {
            let _ = client.navigate(url).await;
        }

        Ok(client)
    }

    pub fn context_id(&self) -> &str {
        &self.context_id
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<BidiEvent> {
        self.events_tx.subscribe()
    }

    pub async fn send_command(&self, method: &str, params: Value) -> Result<Value> {
        self.send_command_timeout(method, params, Duration::from_secs(30))
            .await
    }

    pub async fn send_command_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending.lock().await.insert(id, resp_tx);

        let payload = json!({
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();

        if self.tx.send(payload).is_err() {
            self.pending.lock().await.remove(&id);
            return Err(anyhow!("Firefox BiDi writer channel closed"));
        }

        match tokio::time::timeout(timeout, resp_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!(
                "Firefox BiDi response channel dropped for {method}"
            )),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(anyhow!("Firefox BiDi command timed out: {method}"))
            }
        }
    }
}

impl BrowserBackend for FirefoxBidiClient {
    fn engine_name(&self) -> &'static str {
        "firefox"
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.io_handle.is_finished()
    }

    fn navigate<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.send_command(
                "browsingContext.navigate",
                json!({
                    "context": self.context_id,
                    "url": url,
                    "wait": "interactive"
                }),
            )
            .await?;
            Ok(())
        })
    }

    fn eval_js_value<'a>(&'a self, expression: &'a str) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let res = self
                .send_command(
                    "script.evaluate",
                    json!({
                        "expression": expression,
                        "target": { "context": self.context_id },
                        "awaitPromise": true,
                        "resultOwnership": "none"
                    }),
                )
                .await?;
            if res.get("type").and_then(|v| v.as_str()) == Some("exception") {
                let text = res
                    .pointer("/exceptionDetails/text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("JavaScript evaluation exception");
                return Err(anyhow!("JS exception: {text}"));
            }
            let remote = res.get("result").unwrap_or(&Value::Null);
            Ok(bidi_remote_value_to_json(remote))
        })
    }

    fn install_preload_script<'a>(&'a self, script: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let wrapped = format!("() => {{ {script} }}");
            let _ = self
                .send_command(
                    "script.addPreloadScript",
                    json!({ "functionDeclaration": wrapped }),
                )
                .await?;
            Ok(())
        })
    }

    fn insert_text<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            for chunk in text.chars().collect::<Vec<_>>().chunks(256) {
                let mut actions = Vec::with_capacity(chunk.len() * 2);
                for ch in chunk {
                    let s = ch.to_string();
                    actions.push(json!({ "type": "keyDown", "value": s }));
                    actions.push(json!({ "type": "keyUp", "value": s }));
                }
                self.send_command(
                    "input.performActions",
                    json!({
                        "context": self.context_id,
                        "actions": [{
                            "type": "key",
                            "id": "keyboard",
                            "actions": actions
                        }]
                    }),
                )
                .await?;
            }
            Ok(())
        })
    }

    fn dispatch_enter<'a>(&'a self) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            // WebDriver BiDi key code for Enter is U+E007
            let enter = "\u{E007}";
            self.send_command(
                "input.performActions",
                json!({
                    "context": self.context_id,
                    "actions": [{
                        "type": "key",
                        "id": "keyboard",
                        "actions": [
                            { "type": "keyDown", "value": enter },
                            { "type": "keyUp", "value": enter }
                        ]
                    }]
                }),
            )
            .await?;
            Ok(())
        })
    }

    fn upload_files<'a>(
        &'a self,
        selectors: &'a [String],
        files: &'a [String],
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            // 1. Direct DOM lookup via script.evaluate with resultOwnership=root -> sharedId
            for sel in selectors {
                let sel_json = serde_json::to_string(sel)?;
                let res = self
                    .send_command(
                        "script.evaluate",
                        json!({
                            "expression": format!("document.querySelector({sel_json})"),
                            "target": { "context": self.context_id },
                            "awaitPromise": false,
                            "resultOwnership": "root"
                        }),
                    )
                    .await?;
                if let Some(shared_id) = res.pointer("/result/sharedId").and_then(|v| v.as_str()) {
                    self.send_command(
                        "input.setFiles",
                        json!({
                            "context": self.context_id,
                            "element": { "sharedId": shared_id },
                            "files": files
                        }),
                    )
                    .await?;
                    return Ok(true);
                }
            }

            // 2. Fallback: listen for input.fileDialogOpened while clicking the upload trigger
            let mut events = self.subscribe_events();
            let trigger_val = self
                .eval_js_value("window.__geminiHarnessBridge.triggerUploadDialog()")
                .await
                .unwrap_or(Value::Null);
            let trigger_res = trigger_val.as_str().unwrap_or("not_found");
            if trigger_res == "trigger_clicked" || trigger_res == "menu_clicked" {
                let deadline = Instant::now() + Duration::from_millis(2500);
                while Instant::now() < deadline {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    match tokio::time::timeout(remaining, events.recv()).await {
                        Ok(Ok(ev)) if ev.method == "input.fileDialogOpened" => {
                            if let Some(shared_id) = ev
                                .params
                                .pointer("/element/sharedId")
                                .and_then(|v| v.as_str())
                            {
                                self.send_command(
                                    "input.setFiles",
                                    json!({
                                        "context": self.context_id,
                                        "element": { "sharedId": shared_id },
                                        "files": files
                                    }),
                                )
                                .await?;
                                return Ok(true);
                            }
                            break;
                        }
                        Ok(Ok(_)) => continue,
                        _ => break,
                    }
                }
            }
            Ok(false)
        })
    }

    fn close_browser<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let _ = self
                .send_command_timeout("browser.close", json!({}), Duration::from_secs(3))
                .await;
        })
    }
}

/// Converts a W3C WebDriver BiDi `RemoteValue` into a plain `serde_json::Value`.
pub fn bidi_remote_value_to_json(val: &Value) -> Value {
    let Some(obj) = val.as_object() else {
        return val.clone();
    };
    let Some(kind) = obj.get("type").and_then(|v| v.as_str()) else {
        return val.clone();
    };
    match kind {
        "undefined" | "null" => Value::Null,
        "boolean" | "string" | "number" => obj.get("value").cloned().unwrap_or(Value::Null),
        "bigint" => obj
            .get("value")
            .and_then(|v| v.as_str())
            .map(|s| Value::String(s.to_string()))
            .unwrap_or(Value::Null),
        "array" | "set" | "nodelist" | "htmlcollection" => {
            let items = obj
                .get("value")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().map(bidi_remote_value_to_json).collect())
                .unwrap_or_default();
            Value::Array(items)
        }
        "object" | "map" => {
            let mut out = Map::new();
            if let Some(entries) = obj.get("value").and_then(|v| v.as_array()) {
                for entry in entries {
                    if let Some(pair) = entry.as_array()
                        && pair.len() == 2
                    {
                        let key = match &pair[0] {
                            Value::String(s) => s.clone(),
                            other => match bidi_remote_value_to_json(other) {
                                Value::String(s) => s,
                                v => v.to_string(),
                            },
                        };
                        out.insert(key, bidi_remote_value_to_json(&pair[1]));
                    }
                }
            }
            Value::Object(out)
        }
        _ => obj.get("value").cloned().unwrap_or(Value::Null),
    }
}

/// Writes an optimized low-RAM `user.js` and seeds `containers.json` with the persistent
/// `"Gemini Harness"` container identity (`userContextId: 6`, purple circle).
pub fn bootstrap_firefox_profile(
    profile_dir: &Path,
    account_name: &str,
    container_mode: FirefoxContainerMode,
) -> Result<()> {
    std::fs::create_dir_all(profile_dir)?;

    let user_js = r#"// Auto-generated by gemini-harness (low-RAM isolated Firefox BiDi profile)
user_pref("privacy.userContext.enabled", true);
user_pref("privacy.userContext.ui.enabled", true);
user_pref("dom.ipc.processCount", 2);
user_pref("browser.cache.disk.enable", false);
user_pref("browser.cache.memory.capacity", 65536);
user_pref("toolkit.telemetry.enabled", false);
user_pref("toolkit.telemetry.unified", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("extensions.pocket.enabled", false);
user_pref("browser.newtabpage.activity-stream.showSponsoredTopSites", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("media.autoplay.default", 5);
user_pref("ui.prefersReducedMotion", 1);
"#;
    std::fs::write(profile_dir.join("user.js"), user_js)?;

    let containers_path = profile_dir.join("containers.json");
    if !containers_path.exists() {
        let mut identities = vec![
            json!({ "userContextId": 1, "public": true, "icon": "fingerprint", "color": "blue", "l10nId": "user-context-personal" }),
            json!({ "userContextId": 2, "public": true, "icon": "briefcase", "color": "orange", "l10nId": "user-context-work" }),
            json!({ "userContextId": 3, "public": true, "icon": "dollar", "color": "green", "l10nId": "user-context-banking" }),
            json!({ "userContextId": 4, "public": true, "icon": "cart", "color": "pink", "l10nId": "user-context-shopping" }),
            json!({
                "userContextId": HARNESS_CONTAINER_ID,
                "public": true,
                "icon": "circle",
                "color": "purple",
                "name": HARNESS_CONTAINER_NAME
            }),
        ];
        let mut last_id = HARNESS_CONTAINER_ID;
        if container_mode == FirefoxContainerMode::MultiAccount
            && !account_name.trim().is_empty()
            && account_name != "default"
        {
            last_id += 1;
            identities.push(json!({
                "userContextId": last_id,
                "public": true,
                "icon": "circle",
                "color": "turquoise",
                "name": format!("{HARNESS_CONTAINER_NAME} ({account_name})")
            }));
        }
        let containers_json = json!({
            "version": 5,
            "lastUserContextId": last_id,
            "identities": identities
        });
        std::fs::write(
            &containers_path,
            serde_json::to_string_pretty(&containers_json)?,
        )?;
    }

    Ok(())
}

/// Builds Firefox CLI arguments for an isolated `-profile <dir> -no-remote` WebDriver BiDi launch.
pub fn build_firefox_launch_args(
    profile_dir: &Path,
    debug_port: u16,
    headless: bool,
    initial_url: &str,
) -> Vec<String> {
    let profile_str = strip_verbatim_prefix(profile_dir.to_path_buf())
        .to_string_lossy()
        .into_owned();
    let mut args = vec![
        "-profile".to_string(),
        profile_str,
        "-no-remote".to_string(),
        "--remote-debugging-port".to_string(),
        debug_port.to_string(),
    ];
    if headless {
        args.push("--headless".to_string());
    }
    if !initial_url.trim().is_empty() {
        args.push(initial_url.to_string());
    }
    args
}

/// Polls `ws://127.0.0.1:<port>/session` until Firefox's native WebDriver BiDi endpoint accepts a session.
pub async fn connect_firefox_bidi_with_retry(
    port: u16,
    container_mode: FirefoxContainerMode,
    initial_url: Option<&str>,
    timeout: Duration,
) -> Result<FirefoxBidiClient> {
    let ws_url = format!("ws://127.0.0.1:{port}/session");
    let start = Instant::now();
    let mut last_err = anyhow!("Firefox WebDriver BiDi endpoint did not respond");
    while start.elapsed() < timeout {
        match FirefoxBidiClient::connect(&ws_url, container_mode, initial_url).await {
            Ok(client) => return Ok(client),
            Err(e) => {
                last_err = e;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
    Err(anyhow!(
        "Firefox WebDriver BiDi did not start on port {port} within {}s: {last_err}",
        timeout.as_secs()
    ))
}
