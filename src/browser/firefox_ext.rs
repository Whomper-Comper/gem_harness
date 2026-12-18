use crate::browser::backend::BrowserBackend;
use crate::config::{FirefoxContainerMode, strip_verbatim_prefix};
use anyhow::{Context, Result, anyhow};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Notify, mpsc, oneshot};

pub const HARNESS_CONTAINER_ID: u64 = 6;
pub const HARNESS_CONTAINER_NAME: &str = "Gemini Harness";
pub const EXTENSION_ID: &str = "gemini-harness-bridge@local";

const EXT_MANIFEST_JSON: &str = include_str!("../../firefox-ext/manifest.json");
const EXT_BRIDGE_JS: &str = include_str!("bridge.js");
const EXT_BACKGROUND_JS: &str = include_str!("../../firefox-ext/background.js");
const EXT_CONTENT_JS: &str = include_str!("../../firefox-ext/content.js");

pub type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;

struct ActiveExtConn {
    tx: mpsc::UnboundedSender<String>,
    pending: PendingMap,
    closed: Arc<AtomicBool>,
}

/// Shared hub that accepts the localhost WebSocket connection from the Firefox WebExtension
/// (`ws://127.0.0.1:<port>/ws/firefox-bridge`) and routes `BrowserBackend` commands to it.
#[derive(Clone, Default)]
pub struct FirefoxExtHub {
    next_id: Arc<AtomicU64>,
    conn: Arc<Mutex<Option<ActiveExtConn>>>,
    connected_notify: Arc<Notify>,
}

impl FirefoxExtHub {
    pub fn new() -> Self {
        Self {
            next_id: Arc::new(AtomicU64::new(1)),
            conn: Arc::new(Mutex::new(None)),
            connected_notify: Arc::new(Notify::new()),
        }
    }

    pub async fn is_connected(&self) -> bool {
        let g = self.conn.lock().await;
        g.as_ref()
            .is_some_and(|c| !c.closed.load(Ordering::Acquire))
    }

    /// Registers a newly accepted WebSocket connection from `firefox-ext/background.js`.
    /// Returns the outgoing message receiver and a handle to feed incoming text frames.
    pub async fn register_connection(
        &self,
    ) -> (mpsc::UnboundedReceiver<String>, PendingMap, Arc<AtomicBool>) {
        let (tx, rx) = mpsc::unbounded_channel::<String>();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let closed = Arc::new(AtomicBool::new(false));

        {
            let mut g = self.conn.lock().await;
            if let Some(prev) = g.take() {
                prev.closed.store(true, Ordering::Release);
            }
            *g = Some(ActiveExtConn {
                tx,
                pending: pending.clone(),
                closed: closed.clone(),
            });
        }
        self.connected_notify.notify_waiters();
        (rx, pending, closed)
    }

    pub async fn handle_incoming_message(pending: &PendingMap, text: &str) {
        let Ok(val) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
            let waiter = pending.lock().await.remove(&id);
            if let Some(tx) = waiter {
                let ok = val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                if ok {
                    let _ = tx.send(Ok(val.get("result").cloned().unwrap_or(Value::Null)));
                } else {
                    let err = val
                        .get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Firefox extension bridge error");
                    let _ = tx.send(Err(anyhow!("{err}")));
                }
            }
        }
    }

    pub async fn mark_disconnected(&self, pending: &PendingMap, closed: &Arc<AtomicBool>) {
        closed.store(true, Ordering::Release);
        let mut map = pending.lock().await;
        for (_, waiter) in map.drain() {
            let _ = waiter.send(Err(anyhow!("Firefox extension WebSocket disconnected")));
        }
    }

    pub async fn wait_for_connection(&self, timeout: Duration) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if self.is_connected().await {
                return Ok(());
            }
            let remaining = timeout.saturating_sub(start.elapsed());
            let step = remaining.min(Duration::from_millis(300));
            let _ = tokio::time::timeout(step, self.connected_notify.notified()).await;
        }
        Err(anyhow!(
            "Firefox extension bridge did not connect within {}s. Ensure Firefox Nightly/Developer Edition is running with profile extension {}.xpi enabled.",
            timeout.as_secs(),
            EXTENSION_ID
        ))
    }

    pub async fn send_command(&self, method: &str, params: Value) -> Result<Value> {
        let (tx, pending) = {
            let g = self.conn.lock().await;
            let Some(conn) = g.as_ref() else {
                return Err(anyhow!("Firefox extension bridge not connected"));
            };
            if conn.closed.load(Ordering::Acquire) {
                return Err(anyhow!("Firefox extension WebSocket disconnected"));
            }
            (conn.tx.clone(), conn.pending.clone())
        };

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (resp_tx, resp_rx) = oneshot::channel();
        pending.lock().await.insert(id, resp_tx);

        let payload = json!({
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();

        if tx.send(payload).is_err() {
            pending.lock().await.remove(&id);
            return Err(anyhow!("Firefox extension writer channel closed"));
        }

        match tokio::time::timeout(Duration::from_secs(30), resp_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!(
                "Firefox extension response channel dropped for {method}"
            )),
            Err(_) => {
                pending.lock().await.remove(&id);
                Err(anyhow!("Firefox extension command timed out: {method}"))
            }
        }
    }

    pub async fn create_tab(&self, url: &str) -> Result<i64> {
        let res = self
            .send_command("create_tab", json!({ "url": url }))
            .await?;
        res.get("tabId")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("Firefox extension create_tab missing tabId"))
    }

    pub async fn close_tab(&self, tab_id: i64) -> Result<()> {
        let _ = self
            .send_command("close_tab", json!({ "tabId": tab_id }))
            .await?;
        Ok(())
    }
}

/// `BrowserBackend` implementation backed by a normal Firefox profile + local WebExtension.
pub struct FirefoxExtBackend {
    hub: FirefoxExtHub,
    tab_id: Option<i64>,
    closed: AtomicBool,
}

impl FirefoxExtBackend {
    pub fn new(hub: FirefoxExtHub, tab_id: Option<i64>) -> Self {
        Self {
            hub,
            tab_id,
            closed: AtomicBool::new(false),
        }
    }

    fn with_tab_param(&self, mut obj: serde_json::Map<String, Value>) -> Value {
        if let Some(tid) = self.tab_id {
            obj.insert("tabId".to_string(), json!(tid));
        }
        Value::Object(obj)
    }
}

impl BrowserBackend for FirefoxExtBackend {
    fn engine_name(&self) -> &'static str {
        "firefox"
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn navigate<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut m = serde_json::Map::new();
            m.insert("url".to_string(), json!(url));
            self.hub
                .send_command("navigate", self.with_tab_param(m))
                .await?;
            Ok(())
        })
    }

    fn call_bridge<'a>(
        &'a self,
        method: &'a str,
        args: Vec<Value>,
    ) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let mut m = serde_json::Map::new();
            m.insert("method".to_string(), json!(method));
            m.insert("args".to_string(), json!(args));
            self.hub
                .send_command("bridge_call", self.with_tab_param(m))
                .await
        })
    }

    fn insert_text<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut m = serde_json::Map::new();
            m.insert("text".to_string(), json!(text));
            self.hub
                .send_command("insert_text", self.with_tab_param(m))
                .await?;
            Ok(())
        })
    }

    fn dispatch_enter<'a>(&'a self) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let m = serde_json::Map::new();
            self.hub
                .send_command("dispatch_enter", self.with_tab_param(m))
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
            let mut encoded_files = Vec::with_capacity(files.len());
            for file_path in files {
                let path = Path::new(file_path);
                let bytes = std::fs::read(path)
                    .with_context(|| format!("Failed to read upload file {}", path.display()))?;
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("attachment.bin")
                    .to_string();
                let mime = mime_guess::from_path(path)
                    .first_or_octet_stream()
                    .essence_str()
                    .to_string();
                encoded_files.push(json!({
                    "name": name,
                    "mime": mime,
                    "base64": base64_encode(&bytes),
                }));
            }
            let mut m = serde_json::Map::new();
            m.insert("selectors".to_string(), json!(selectors));
            m.insert("files".to_string(), json!(encoded_files));
            let val = self
                .hub
                .send_command("upload_files", self.with_tab_param(m))
                .await?;
            Ok(val.as_bool().unwrap_or(false))
        })
    }

    fn close_browser<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.closed.store(true, Ordering::Release);
            if let Some(tid) = self.tab_id {
                let _ = self.hub.close_tab(tid).await;
            }
        })
    }
}

/// Writes a valid stored (uncompressed, method `0`) `.xpi` ZIP archive so Firefox
/// Nightly/Developer Edition automatically discovers and enables the extension on startup.
pub fn write_stored_xpi(dest: &Path, files: &[(&str, &[u8])]) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }

    struct CdEntry {
        name: Vec<u8>,
        crc: u32,
        size: u32,
        offset: u32,
    }

    let mut out = Vec::new();
    let mut cd_entries = Vec::with_capacity(files.len());

    for &(name, data) in files {
        let offset = u32::try_from(out.len()).context("XPI archive exceeded 4GiB")?;
        let size = u32::try_from(data.len()).context("XPI entry exceeded 4GiB")?;
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).context("XPI entry name too long")?;
        let crc = crc32_ieee(data);

        // Local file header (30 bytes + filename)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x5421u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        cd_entries.push(CdEntry {
            name: name_bytes.to_vec(),
            crc,
            size,
            offset,
        });
    }

    let cd_offset = u32::try_from(out.len()).context("XPI central directory exceeded 4GiB")?;
    for entry in &cd_entries {
        let name_len = entry.name.len() as u16;
        // Central directory file header (46 bytes + filename)
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x5421u16.to_le_bytes());
        out.extend_from_slice(&entry.crc.to_le_bytes());
        out.extend_from_slice(&entry.size.to_le_bytes());
        out.extend_from_slice(&entry.size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&entry.offset.to_le_bytes());
        out.extend_from_slice(&entry.name);
    }

    let cd_size =
        u32::try_from(out.len() - cd_offset as usize).context("XPI central directory overflow")?;
    let total_entries = u16::try_from(cd_entries.len()).context("Too many XPI entries")?;

    // End of central directory record (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&total_entries.to_le_bytes());
    out.extend_from_slice(&total_entries.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    std::fs::write(dest, &out)?;
    Ok(())
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc ^ 0xFFFF_FFFF
}

/// Writes a clean, non-bot `user.js`, seeds `containers.json` with the persistent
/// `"Gemini Harness"` container, and packages the local WebExtension as `<profile>/extensions/<id>.xpi`.
pub fn bootstrap_firefox_profile(
    profile_dir: &Path,
    account_name: &str,
    container_mode: FirefoxContainerMode,
    bridge_port: u16,
    auth_token: &str,
) -> Result<()> {
    std::fs::create_dir_all(profile_dir)?;

    let user_js = r#"// Auto-generated by gemini-harness (normal Firefox profile — no WebDriver/bot flags)
user_pref("privacy.userContext.enabled", true);
user_pref("privacy.userContext.ui.enabled", true);
user_pref("extensions.autoDisableScopes", 0);
user_pref("extensions.enabledScopes", 15);
user_pref("xpinstall.signatures.required", false);
user_pref("extensions.langpacks.signatures.required", false);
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

    // Package the local WebExtension as <profile>/extensions/gemini-harness-bridge@local.xpi
    // and remove any stale unpacked directory from earlier runs.
    let extensions_dir = profile_dir.join("extensions");
    std::fs::create_dir_all(&extensions_dir)?;
    let stale_unpacked = extensions_dir.join(EXTENSION_ID);
    if stale_unpacked.exists() {
        let _ = std::fs::remove_dir_all(&stale_unpacked);
    }

    let port_literal = if bridge_port > 0 {
        bridge_port.to_string()
    } else {
        "null".to_string()
    };
    let token_literal = serde_json::to_string(auth_token)?;
    let background_js = EXT_BACKGROUND_JS
        .replace("/*__HARNESS_PORT__*/ null", &port_literal)
        .replace("/*__HARNESS_TOKEN__*/ \"\"", &token_literal);

    let xpi_path = extensions_dir.join(format!("{EXTENSION_ID}.xpi"));
    write_stored_xpi(
        &xpi_path,
        &[
            ("manifest.json", EXT_MANIFEST_JSON.as_bytes()),
            ("bridge.js", EXT_BRIDGE_JS.as_bytes()),
            ("content.js", EXT_CONTENT_JS.as_bytes()),
            ("background.js", background_js.as_bytes()),
        ],
    )?;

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

/// Builds standard Firefox CLI arguments (`-profile <dir> -no-remote`) with NO
/// `--remote-debugging-port` or `--marionette` flags so Google Sign-In works normally.
pub fn build_firefox_launch_args(
    profile_dir: &Path,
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
    ];
    if headless {
        args.push("--headless".to_string());
    }
    if !initial_url.trim().is_empty() {
        args.push(initial_url.to_string());
    }
    args
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
