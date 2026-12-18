pub mod backend;
pub mod firefox_ext;
pub mod selectors;

use crate::config::{BrowserEngine, FirefoxContainerMode, strip_verbatim_prefix};
use crate::process_tree::{
    ProcessJob, kill_process_tree, wait_pid_exit_async, wait_until_file_unlocked,
};
use anyhow::{Context, Result, anyhow};
use backend::{BrowserBackend, call_bridge_typed};
use firefox_ext::{
    FirefoxExtBackend, FirefoxExtHub, bootstrap_firefox_profile, build_firefox_launch_args,
};
use selectors::SelectorsConfig;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, watch};

#[derive(Debug, Clone)]
pub struct TabSyncInfo {
    pub url: String,
    pub response_count: usize,
    pub ready: bool,
    pub needs_login: bool,
    pub rate_limited: bool,
}

/// Returns `true` for blank, browser-internal, or Google sign-in URLs that must
/// never be persisted as a Gemini conversation URL.
pub fn is_auth_or_internal_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("about:")
        || lower.starts_with("chrome:")
        || lower.starts_with("chrome-extension:")
        || lower.starts_with("devtools:")
        || lower.contains("accounts.google.com")
        || lower.contains("/servicelogin")
}

/// Extracts the permanent Gemini conversation ID from `/app/<id>` or `/u/<n>/app/<id>`.
pub fn extract_gemini_chat_id(url: &str) -> Option<String> {
    if is_auth_or_internal_url(url) {
        return None;
    }
    let base = url.trim().split(['?', '#']).next().unwrap_or("");
    let after_scheme = base.split_once("://").map(|(_, rest)| rest).unwrap_or(base);
    let (_, path) = after_scheme.split_once('/')?;
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let app_pos = segs.iter().rposition(|s| *s == "app")?;
    if app_pos + 2 != segs.len() {
        return None;
    }
    let id = segs[app_pos + 1].trim();
    if id.is_empty() || id.eq_ignore_ascii_case("new") {
        None
    } else {
        Some(id.to_string())
    }
}

/// Returns `true` when the URL points to the bare `/app` (or `/u/<n>/app`) landing page
/// without a specific conversation ID.
pub fn is_bare_gemini_app_url(url: &str) -> bool {
    if is_auth_or_internal_url(url) {
        return false;
    }
    let base = url.trim().split(['?', '#']).next().unwrap_or("");
    let after_scheme = base.split_once("://").map(|(_, rest)| rest).unwrap_or(base);
    let Some((_, path)) = after_scheme.split_once('/') else {
        return false;
    };
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    segs.last().copied() == Some("app")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", content = "detail", rename_all = "snake_case")]
pub enum BrowserStatus {
    Stopped,
    Starting,
    Ready,
    NeedsLogin,
    RateLimited(String),
    Error(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoogleAccountIdentity {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserSnapshot {
    pub headless: bool,
    pub status: BrowserStatus,
    pub current_url: String,
    pub debug_port: Option<u16>,
    #[serde(default)]
    pub active_model: String,
    #[serde(default = "default_account_name")]
    pub account_name: String,
    #[serde(default = "default_engine_name")]
    pub engine: String,
    #[serde(default)]
    pub account_email: Option<String>,
    #[serde(default)]
    pub account_display_name: Option<String>,
    #[serde(default)]
    pub account_avatar_url: Option<String>,
}

fn default_account_name() -> String {
    "default".to_string()
}

fn default_engine_name() -> String {
    "firefox".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelListSnapshot {
    pub active_model: String,
    pub options: Vec<ModelOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelectOutcome {
    pub matched: bool,
    pub active_model: String,
    pub reasoning_level: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeminiTurnOutput {
    pub text: String,
    pub thoughts: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BridgeState {
    url: String,
    ready: bool,
    needs_login: bool,
    rate_limited: bool,
    rate_limit_message: Option<String>,
    is_streaming: bool,
    response_count: usize,
    #[serde(default)]
    user_query_count: usize,
    #[serde(default)]
    active_model: String,
    #[serde(default)]
    account_email: Option<String>,
    #[serde(default)]
    account_display_name: Option<String>,
    #[serde(default)]
    account_avatar_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUsageProgressBar {
    label: String,
    pct: u8,
    #[serde(default)]
    context_text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUsageLimitsResult {
    available: bool,
    #[serde(default)]
    raw_text: String,
    #[serde(default)]
    progress_bars: Vec<RawUsageProgressBar>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClickSendResult {
    clicked_button: bool,
    #[serde(default)]
    used_fallback: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtractedResponse {
    text: String,
    #[serde(default)]
    thoughts: String,
    has_action_bar: bool,
    is_streaming: bool,
    #[serde(default)]
    is_generating: bool,
    #[serde(default)]
    send_ready: bool,
    #[serde(default)]
    is_transient_status: bool,
    #[serde(default)]
    last_dom_mutation_at: u64,
    #[serde(default)]
    dom_html_length: usize,
    response_count: usize,
}

#[derive(Debug, Deserialize)]
struct UploadStatus {
    pending: bool,
    error: Option<String>,
}

struct BrowserInner {
    engine: BrowserEngine,
    firefox_container_mode: FirefoxContainerMode,
    chrome_path: PathBuf,
    profile_dir: PathBuf,
    account_name: String,
    account_identity: GoogleAccountIdentity,
    default_url: String,
    selectors: SelectorsConfig,
    headless: bool,
    status: BrowserStatus,
    current_url: String,
    debug_port: Option<u16>,
    attached_target_id: Option<String>,
    active_model: String,
    cached_models: Vec<ModelOption>,
    child: Option<Child>,
    job: Option<ProcessJob>,
    backend: Option<Box<dyn BrowserBackend>>,
    bridge_port: u16,
    bridge_token: String,
}

#[derive(Clone)]
pub struct BrowserManager {
    inner: Arc<Mutex<BrowserInner>>,
    ext_hub: FirefoxExtHub,
}

impl BrowserManager {
    pub fn new(
        chrome_path: PathBuf,
        profile_dir: PathBuf,
        default_url: String,
        selectors: SelectorsConfig,
        headless: bool,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BrowserInner {
                engine: BrowserEngine::Firefox,
                firefox_container_mode: FirefoxContainerMode::PersistentContainer,
                chrome_path,
                profile_dir,
                account_name: default_account_name(),
                account_identity: GoogleAccountIdentity::default(),
                default_url: default_url.clone(),
                selectors,
                headless,
                status: BrowserStatus::Stopped,
                current_url: default_url,
                debug_port: None,
                attached_target_id: None,
                active_model: "Gemini Web".to_string(),
                cached_models: Vec::new(),
                child: None,
                job: None,
                backend: None,
                bridge_port: 3141,
                bridge_token: String::new(),
            })),
            ext_hub: FirefoxExtHub::new(),
        }
    }

    pub fn ext_hub(&self) -> FirefoxExtHub {
        self.ext_hub.clone()
    }

    pub async fn set_bridge_endpoint(&self, port: u16, token: String) {
        let mut g = self.inner.lock().await;
        g.bridge_port = port;
        g.bridge_token = token;
    }

    pub fn with_engine(
        self,
        engine: BrowserEngine,
        firefox_container_mode: FirefoxContainerMode,
    ) -> Self {
        if let Ok(mut g) = self.inner.try_lock() {
            g.engine = engine;
            g.firefox_container_mode = firefox_container_mode;
        }
        self
    }

    pub async fn set_account_name(&self, account_name: String) {
        let mut g = self.inner.lock().await;
        if !account_name.trim().is_empty() {
            g.account_name = account_name;
        }
    }

    pub async fn switch_account(
        &self,
        account_name: String,
        profile_dir: PathBuf,
        headless: bool,
        target_url: Option<String>,
    ) -> Result<BrowserSnapshot> {
        {
            let mut g = self.inner.lock().await;
            Self::stop_inner(&mut g).await;
            g.account_name = if account_name.trim().is_empty() {
                default_account_name()
            } else {
                account_name
            };
            g.profile_dir = profile_dir;
            g.account_identity = GoogleAccountIdentity::default();
            g.cached_models.clear();
            g.active_model = "Gemini Web".to_string();
        }
        self.start(headless, target_url).await
    }

    pub async fn snapshot(&self) -> BrowserSnapshot {
        let g = self.inner.lock().await;
        Self::make_snapshot(&g)
    }

    fn make_snapshot(g: &BrowserInner) -> BrowserSnapshot {
        BrowserSnapshot {
            headless: g.headless,
            status: g.status.clone(),
            current_url: g.current_url.clone(),
            debug_port: g.debug_port,
            active_model: g.active_model.clone(),
            account_name: g.account_name.clone(),
            engine: g.engine.as_str().to_string(),
            account_email: g.account_identity.email.clone(),
            account_display_name: g.account_identity.display_name.clone(),
            account_avatar_url: g.account_identity.avatar_url.clone(),
        }
    }

    pub async fn start(
        &self,
        headless: bool,
        target_url: Option<String>,
    ) -> Result<BrowserSnapshot> {
        let mut g = self.inner.lock().await;
        Self::stop_inner(&mut g).await;

        let url = target_url
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| g.default_url.clone());

        g.headless = headless;
        g.status = BrowserStatus::Starting;
        g.current_url = url.clone();

        if !g.chrome_path.is_file() {
            let msg = format!("Browser binary not found at {}", g.chrome_path.display());
            g.status = BrowserStatus::Error(msg.clone());
            return Err(anyhow!(msg));
        }

        std::fs::create_dir_all(&g.profile_dir)?;

        // Wait briefly for Windows Firefox profile lock release after any prior close
        wait_until_file_unlocked(&g.profile_dir.join("parent.lock"), Duration::from_secs(4)).await;

        bootstrap_firefox_profile(
            &g.profile_dir,
            &g.account_name,
            g.firefox_container_mode,
            g.bridge_port,
            &g.bridge_token,
        )?;
        let args = build_firefox_launch_args(&g.profile_dir, headless, &url);
        let mut cmd = Command::new(&g.chrome_path);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn Firefox at {}", g.chrome_path.display()))?;
        let pid = child.id();
        let job = ProcessJob::new().ok();
        if let Some(j) = &job {
            let _ = j.assign_pid(pid);
        }
        g.child = Some(child);
        g.job = job;
        g.debug_port = None;

        let hub = self.ext_hub.clone();
        drop(g);
        let _ = hub.wait_for_connection(Duration::from_secs(12)).await;
        if hub.is_connected().await {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }

        let mut g = self.inner.lock().await;
        if hub.is_connected().await {
            g.attached_target_id = Some("firefox-ext-primary".to_string());
            g.backend = Some(Box::new(FirefoxExtBackend::new(hub, None)));
            let _ = Self::ensure_bridge_inner(&g).await;
            let _ = Self::refresh_health_inner(&mut g, &self.ext_hub).await;
        } else if let Some(child) = g.child.as_mut()
            && let Ok(Some(_)) = child.try_wait()
        {
            g.child = None;
            g.job = None;
            g.status =
                BrowserStatus::Error("Firefox exited before extension connected.".to_string());
        } else {
            g.status = BrowserStatus::Starting;
        }

        Ok(Self::make_snapshot(&g))
    }

    pub async fn on_extension_connected(&self) -> BrowserSnapshot {
        let mut g = self.inner.lock().await;
        if Self::force_reattach_backend_inner(&mut g, &self.ext_hub)
            .await
            .is_ok()
        {
            let _ = Self::ensure_bridge_inner(&g).await;
            let _ = Self::refresh_health_inner(&mut g, &self.ext_hub).await;
        }
        Self::make_snapshot(&g)
    }

    pub async fn on_extension_disconnected(&self) -> BrowserSnapshot {
        let mut g = self.inner.lock().await;
        if !self.ext_hub.is_connected().await {
            g.backend = None;
            g.attached_target_id = None;
            g.status = if g.child.is_some() {
                BrowserStatus::Starting
            } else {
                BrowserStatus::Stopped
            };
        }
        Self::make_snapshot(&g)
    }

    pub async fn stop(&self) -> BrowserSnapshot {
        let mut g = self.inner.lock().await;
        Self::stop_inner(&mut g).await;
        Self::make_snapshot(&g)
    }

    async fn stop_inner(g: &mut BrowserInner) {
        if let Some(backend) = g.backend.take() {
            backend.close_browser().await;
        }
        if let Some(mut child) = g.child.take() {
            let pid = child.id();
            let exited = wait_pid_exit_async(pid, Duration::from_millis(2500)).await;
            if !exited {
                if let Some(job) = &g.job {
                    job.terminate();
                }
                kill_process_tree(pid);
                let _ = child.kill();
                let _ = wait_pid_exit_async(pid, Duration::from_secs(3)).await;
            }
            let _ = child.try_wait();
        }
        g.job = None;
        g.debug_port = None;
        g.attached_target_id = None;
        g.status = BrowserStatus::Stopped;
        // Brief grace period on Windows for Chromium SQLite cookie/lock handles to close
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    pub async fn set_headless(&self, headless: bool) -> Result<BrowserSnapshot> {
        let saved_url = {
            let mut g = self.inner.lock().await;
            let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
            if g.backend.is_some() {
                let _ = Self::refresh_health_inner(&mut g, &self.ext_hub).await;
            }
            if g.current_url.starts_with("http://") || g.current_url.starts_with("https://") {
                Some(g.current_url.clone())
            } else {
                Some(g.default_url.clone())
            }
        };
        self.start(headless, saved_url).await
    }

    pub async fn navigate(&self, url: &str) -> Result<BrowserSnapshot> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_none() {
            let headless = g.headless;
            drop(g);
            return self.start(headless, Some(url.to_string())).await;
        }
        if let Some(backend) = g.backend.as_deref()
            && let Err(e) = backend.navigate(url).await
        {
            if is_cdp_closed_err(&e)
                && Self::force_reattach_backend_inner(&mut g, &self.ext_hub)
                    .await
                    .is_ok()
                && let Some(new_backend) = g.backend.as_deref()
            {
                new_backend.navigate(url).await?;
            } else {
                return Err(e);
            }
        }
        g.current_url = url.to_string();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let _ = Self::ensure_bridge_inner(&g).await;
        let _ = Self::refresh_health_inner(&mut g, &self.ext_hub).await;
        Ok(Self::make_snapshot(&g))
    }

    pub async fn new_chat(&self) -> Result<BrowserSnapshot> {
        let url = {
            let g = self.inner.lock().await;
            g.default_url.clone()
        };
        self.navigate(&url).await
    }

    pub async fn inspect_health(&self) -> Result<BrowserSnapshot> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_none() && g.debug_port.is_none() {
            if let Some(child) = g.child.as_mut()
                && let Ok(Some(_exit)) = child.try_wait()
            {
                g.child = None;
                g.job = None;
                g.attached_target_id = None;
                g.status = BrowserStatus::Error(
                    "Browser process exited. Toggle Show Browser or Re-check to restart."
                        .to_string(),
                );
            }
            return Ok(Self::make_snapshot(&g));
        }
        Self::refresh_health_inner(&mut g, &self.ext_hub).await?;
        Ok(Self::make_snapshot(&g))
    }

    pub async fn get_current_url(&self) -> Option<String> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_some() {
            let _ = Self::refresh_health_inner(&mut g, &self.ext_hub).await;
        }
        if g.current_url.is_empty() {
            None
        } else {
            Some(g.current_url.clone())
        }
    }

    /// Polls the attached tab until its composer is ready (or login/rate-limit is detected).
    /// Returns `Ok(None)` if the browser is stopped and not running.
    pub async fn wait_for_ready_tab(&self, timeout: Duration) -> Result<Option<TabSyncInfo>> {
        let deadline = Instant::now() + timeout;
        let mut last_info: Option<TabSyncInfo> = None;

        loop {
            let step = {
                let mut g = self.inner.lock().await;
                let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
                if g.backend.is_none() && g.debug_port.is_none() {
                    return Ok(None);
                }
                let prep = match Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await
                {
                    Ok(()) => match Self::ensure_bridge_inner(&g).await {
                        Ok(()) => Ok(()),
                        Err(e)
                            if is_cdp_closed_err(&e)
                                && Self::force_reattach_backend_inner(&mut g, &self.ext_hub)
                                    .await
                                    .is_ok() =>
                        {
                            Self::ensure_bridge_inner(&g).await
                        }
                        Err(e) => Err(e),
                    },
                    Err(e) => Err(e),
                };
                match prep {
                    Ok(()) => match Self::inspect_bridge_state_inner(&g).await {
                        Ok(st) => {
                            if !st.url.is_empty() {
                                g.current_url = st.url.clone();
                            }
                            if !st.active_model.trim().is_empty() {
                                g.active_model = st.active_model.clone();
                            }
                            g.status = if st.needs_login {
                                BrowserStatus::NeedsLogin
                            } else if st.rate_limited {
                                BrowserStatus::RateLimited(
                                    st.rate_limit_message
                                        .clone()
                                        .unwrap_or_else(|| "Rate limit reached".to_string()),
                                )
                            } else if st.ready {
                                BrowserStatus::Ready
                            } else {
                                BrowserStatus::Starting
                            };
                            Ok(TabSyncInfo {
                                url: st.url,
                                response_count: st.response_count,
                                ready: st.ready,
                                needs_login: st.needs_login,
                                rate_limited: st.rate_limited,
                            })
                        }
                        Err(e) => Err(e),
                    },
                    Err(e) => Err(e),
                }
            };

            match step {
                Ok(info) => {
                    let done = info.ready || info.needs_login || info.rate_limited;
                    last_info = Some(info);
                    if done || Instant::now() >= deadline {
                        return Ok(last_info);
                    }
                }
                Err(e) if is_transient_nav_err(&e) || is_cdp_closed_err(&e) => {
                    if Instant::now() >= deadline {
                        return Ok(last_info);
                    }
                }
                Err(e) => return Err(e),
            }

            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Sends a prompt (and optional local file attachments) into `gemini.google.com`.
    /// Returns the number of `model-response` nodes present immediately before submission.
    pub async fn send_message(&self, text: &str, attachments: &[PathBuf]) -> Result<usize> {
        let mut g = self.inner.lock().await;
        Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await?;
        if g.backend.is_none() {
            return Err(anyhow!(
                "Browser is not running. Start or toggle the browser first."
            ));
        }

        if let Err(e) = Self::ensure_bridge_inner(&g).await {
            if is_cdp_closed_err(&e) {
                Self::force_reattach_backend_inner(&mut g, &self.ext_hub).await?;
                Self::ensure_bridge_inner(&g).await?;
            } else {
                return Err(e);
            }
        }
        let state = Self::inspect_bridge_state_inner(&g).await?;
        g.current_url = state.url.clone();

        if state.needs_login {
            g.status = BrowserStatus::NeedsLogin;
            return Err(anyhow!(
                "Google Sign-In required. Toggle 'Show Browser' ON to sign in manually."
            ));
        }
        if state.rate_limited {
            let msg = state
                .rate_limit_message
                .unwrap_or_else(|| "Gemini usage limit reached".to_string());
            g.status = BrowserStatus::RateLimited(msg.clone());
            return Err(anyhow!("Gemini rate limit: {msg}"));
        }

        let prev_count = state.response_count;
        let prev_user_count = state.user_query_count;

        // 1. Upload attachments if any
        if !attachments.is_empty() {
            Self::upload_files_inner(&g, attachments).await?;
        }

        let backend = g
            .backend
            .as_deref()
            .ok_or_else(|| anyhow!("Browser backend not connected"))?;

        // 2. Focus & clear composer
        let focused: bool = call_bridge_typed(backend, "focusAndClearComposer", vec![]).await?;
        if !focused {
            return Err(anyhow!(
                "Could not find Gemini prompt composer. Check selectors.json or verify login."
            ));
        }

        // 3. Insert text atomically via pasteTextAtomic, falling back to driver insert_text
        if !text.is_empty() {
            let pasted: bool = call_bridge_typed(backend, "pasteTextAtomic", vec![json!(text)])
                .await
                .unwrap_or(false);
            let len: usize = call_bridge_typed(backend, "composerTextLength", vec![])
                .await
                .unwrap_or(0);
            if !pasted || len == 0 {
                if let Err(e) = backend.insert_text(text).await {
                    tracing::warn!(
                        "driver insert_text failed ({e}); falling back to JS insertTextFallback"
                    );
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
                let len_after: usize = call_bridge_typed(backend, "composerTextLength", vec![])
                    .await
                    .unwrap_or(0);
                if len_after == 0 {
                    let _: bool =
                        call_bridge_typed(backend, "insertTextFallback", vec![json!(text)]).await?;
                    tokio::time::sleep(Duration::from_millis(80)).await;
                }
            }
        }

        // Notify reactive Angular/Quill listeners before clicking Send (critical in headless mode)
        let _: bool = call_bridge_typed(backend, "notifyComposerInput", vec![])
            .await
            .unwrap_or(false);
        tokio::time::sleep(Duration::from_millis(40)).await;

        // 4. Click Send (and dispatch trusted Enter if button was not clicked)
        let click_res: ClickSendResult = call_bridge_typed(backend, "clickSend", vec![]).await?;
        if !click_res.clicked_button && !click_res.used_fallback {
            return Err(anyhow!("Could not click Send button in Gemini composer"));
        }
        if !click_res.clicked_button {
            let _ = backend.dispatch_enter().await;
        }

        let mut dispatched = Self::verify_dispatch_inner(
            &g,
            prev_count,
            prev_user_count,
            Duration::from_millis(1800),
        )
        .await;
        if !dispatched {
            // Retry 1: re-notify Angular/Quill, try clicking an enabled Send button again, then trusted Enter if needed
            let _: Result<bool> = call_bridge_typed(backend, "notifyComposerInput", vec![]).await;
            tokio::time::sleep(Duration::from_millis(120)).await;
            if let Ok(retry_click) =
                call_bridge_typed::<ClickSendResult>(backend, "clickSend", vec![]).await
                && !retry_click.clicked_button
            {
                let _ = backend.dispatch_enter().await;
            }
            dispatched = Self::verify_dispatch_inner(
                &g,
                prev_count,
                prev_user_count,
                Duration::from_millis(1500),
            )
            .await;
        }
        if !dispatched {
            // Retry 2: final retry with trusted Enter key event
            let _: Result<bool> = call_bridge_typed(backend, "notifyComposerInput", vec![]).await;
            let _ = backend.dispatch_enter().await;
            dispatched = Self::verify_dispatch_inner(
                &g,
                prev_count,
                prev_user_count,
                Duration::from_millis(2000),
            )
            .await;
        }
        if !dispatched {
            return Err(anyhow!(
                "Message remained stuck in Gemini composer after Send click and Enter retry. Check login or selectors.json."
            ));
        }

        g.status = BrowserStatus::Ready;
        Ok(prev_count)
    }

    async fn verify_dispatch_inner(
        g: &BrowserInner,
        prev_count: usize,
        prev_user_count: usize,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(60)).await;
            if let Ok(st) = Self::inspect_bridge_state_inner(g).await
                && (st.user_query_count > prev_user_count
                    || st.response_count > prev_count
                    || st.is_streaming)
            {
                return true;
            }
        }
        false
    }

    async fn upload_files_inner(g: &BrowserInner, files: &[PathBuf]) -> Result<()> {
        let backend = g
            .backend
            .as_deref()
            .ok_or_else(|| anyhow!("Browser backend not connected"))?;
        let file_strings: Vec<String> = files
            .iter()
            .map(|p| {
                strip_verbatim_prefix(p.clone())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();

        let uploaded = backend
            .upload_files(&g.selectors.file_input, &file_strings)
            .await?;

        if !uploaded {
            return Err(anyhow!(
                "Could not upload attachment(s): neither file chooser nor input[type='file'] responded"
            ));
        }

        // Wait for upload indicators to finish (up to 25 seconds), polling at 50ms
        let deadline = Instant::now() + Duration::from_secs(25);
        tokio::time::sleep(Duration::from_millis(50)).await;
        while Instant::now() < deadline {
            let status: UploadStatus = call_bridge_typed(backend, "getUploadStatus", vec![])
                .await
                .unwrap_or(UploadStatus {
                    pending: false,
                    error: None,
                });
            if let Some(err) = status.error {
                return Err(anyhow!("Gemini rejected uploaded file: {err}"));
            }
            if !status.pending {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    pub async fn wait_for_response<F>(
        &self,
        prev_count: usize,
        on_stream: F,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<String>
    where
        F: Fn(String) + Send + Sync,
    {
        let out = self
            .wait_for_response_full(prev_count, on_stream, |_| {}, cancel_rx)
            .await?;
        Ok(out.text)
    }

    pub async fn wait_for_response_full<F, FT>(
        &self,
        prev_count: usize,
        on_stream: F,
        on_thought: FT,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<GeminiTurnOutput>
    where
        F: Fn(String) + Send + Sync,
        FT: Fn(String) + Send + Sync,
    {
        let start = Instant::now();
        let max_wait = Duration::from_secs(300);
        let stall_timeout = Duration::from_secs(55);
        let transient_pause_max = Duration::from_secs(90);
        let no_response_stall = Duration::from_secs(60);
        let mut last_text = String::new();
        let mut last_thoughts = String::new();
        let mut last_text_change = Instant::now();
        let mut last_dom_change = Instant::now();
        let mut last_dom_html_len: usize = 0;
        let mut last_dom_mutation_ms: u64 = 0;
        let mut saw_response = false;
        let mut transient_nav_retries: u32 = 0;

        loop {
            if *cancel_rx.borrow() {
                let _ = self.stop_generation().await;
                return Err(anyhow!("Aborted by user"));
            }
            if start.elapsed() > max_wait {
                return Err(anyhow!(
                    "Turn stalled: timed out waiting for Gemini response after {}s",
                    max_wait.as_secs()
                ));
            }

            let poll_step: Result<ExtractedResponse> = {
                let mut g = self.inner.lock().await;
                let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
                if g.backend.is_none() {
                    return Err(anyhow!("Browser disconnected while waiting for Gemini"));
                }
                let _ = Self::ensure_bridge_inner(&g).await;
                match Self::inspect_bridge_state_inner(&g).await {
                    Ok(state) => {
                        g.current_url = state.url.clone();
                        if !state.active_model.trim().is_empty() {
                            g.active_model = state.active_model.clone();
                        }
                        if state.needs_login {
                            g.status = BrowserStatus::NeedsLogin;
                            return Err(anyhow!(
                                "Google Sign-In required while waiting for response"
                            ));
                        }
                        if state.rate_limited {
                            let msg = state
                                .rate_limit_message
                                .unwrap_or_else(|| "Rate limit reached".to_string());
                            g.status = BrowserStatus::RateLimited(msg.clone());
                            return Err(anyhow!("Gemini rate limit: {msg}"));
                        }
                        let backend = g.backend.as_deref().unwrap();
                        call_bridge_typed(backend, "extractResponse", vec![json!(-1)]).await
                    }
                    Err(e) => Err(e),
                }
            };

            let poll_res = match poll_step {
                Ok(r) => {
                    transient_nav_retries = 0;
                    r
                }
                Err(e) if is_transient_nav_err(&e) && transient_nav_retries < 6 => {
                    transient_nav_retries += 1;
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    continue;
                }
                Err(e) => return Err(e),
            };

            if poll_res.dom_html_length != last_dom_html_len
                || poll_res.last_dom_mutation_at > last_dom_mutation_ms
            {
                last_dom_html_len = poll_res.dom_html_length;
                last_dom_mutation_ms = poll_res.last_dom_mutation_at;
                last_dom_change = Instant::now();
            }

            if poll_res.response_count > prev_count {
                saw_response = true;
                if poll_res.thoughts != last_thoughts {
                    last_thoughts = poll_res.thoughts.clone();
                    last_text_change = Instant::now();
                    last_dom_change = Instant::now();
                    on_thought(last_thoughts.clone());
                }
                if poll_res.text != last_text {
                    last_text = poll_res.text.clone();
                    last_text_change = Instant::now();
                    last_dom_change = Instant::now();
                    on_stream(last_text.clone());
                }

                let still_generating = poll_res.is_streaming || poll_res.is_generating;

                if poll_res.is_transient_status {
                    // Gemini is showing a transient status banner (e.g. "Searching the web")
                    // or spinner mid-turn; don't prematurely complete, but guard against eternal stall.
                    last_text_change = Instant::now();
                    if last_dom_change.elapsed() >= transient_pause_max {
                        if let Ok(fresh) = self.extract_latest_response_raw().await
                            && !fresh.text.trim().is_empty()
                            && (fresh.has_action_bar || fresh.send_ready || !fresh.is_streaming)
                        {
                            return Ok(GeminiTurnOutput {
                                text: fresh.text,
                                thoughts: fresh.thoughts,
                            });
                        }
                        return Err(anyhow!(
                            "Turn stalled during transient status after {}s without DOM updates. Use Force Collect or Retry Turn.",
                            last_dom_change.elapsed().as_secs()
                        ));
                    }
                } else if !last_text.trim().is_empty() {
                    if !still_generating {
                        let stable_needed = if poll_res.has_action_bar || poll_res.send_ready {
                            Duration::from_millis(1000)
                        } else {
                            Duration::from_millis(2500)
                        };
                        if last_text_change.elapsed() >= stable_needed {
                            return Ok(GeminiTurnOutput {
                                text: last_text,
                                thoughts: last_thoughts,
                            });
                        }
                    } else if (poll_res.has_action_bar
                        && last_text_change.elapsed() >= Duration::from_secs(6))
                        || (poll_res.send_ready
                            && last_text_change.elapsed() >= Duration::from_secs(4))
                    {
                        return Ok(GeminiTurnOutput {
                            text: last_text,
                            thoughts: last_thoughts,
                        });
                    } else if last_dom_change.elapsed() >= stall_timeout {
                        // True stall watchdog: re-query latest node directly before failing
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        if let Ok(fresh) = self.extract_latest_response_raw().await {
                            if fresh.text != last_text || fresh.dom_html_length != last_dom_html_len
                            {
                                last_text = fresh.text.clone();
                                last_dom_html_len = fresh.dom_html_length;
                                last_text_change = Instant::now();
                                last_dom_change = Instant::now();
                                on_stream(last_text.clone());
                                continue;
                            }
                            if !fresh.text.trim().is_empty()
                                && (fresh.has_action_bar || fresh.send_ready || !fresh.is_streaming)
                            {
                                return Ok(GeminiTurnOutput {
                                    text: fresh.text,
                                    thoughts: fresh.thoughts,
                                });
                            }
                        }
                        return Err(anyhow!(
                            "Turn stalled after {}s without text or DOM updates ({} chars captured). Use Force Collect or Retry Turn.",
                            stall_timeout.as_secs(),
                            last_text.len()
                        ));
                    }
                } else if last_dom_change.elapsed() >= stall_timeout {
                    return Err(anyhow!(
                        "Turn stalled after {}s with empty response text. Use Force Collect or Retry Turn.",
                        stall_timeout.as_secs()
                    ));
                }
            } else if saw_response
                && !poll_res.is_streaming
                && !poll_res.is_transient_status
                && !last_text.trim().is_empty()
            {
                return Ok(GeminiTurnOutput {
                    text: last_text,
                    thoughts: last_thoughts,
                });
            } else if !saw_response
                && start.elapsed() >= no_response_stall
                && last_dom_change.elapsed() >= Duration::from_secs(45)
            {
                return Err(anyhow!(
                    "Turn stalled: no Gemini response appeared within {}s. Use Retry Turn or check browser health.",
                    no_response_stall.as_secs()
                ));
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        let _ = self.stop_generation().await;
                        return Err(anyhow!("Aborted by user"));
                    }
                }
            }
        }
    }

    pub async fn cached_models(&self) -> ModelListSnapshot {
        let g = self.inner.lock().await;
        ModelListSnapshot {
            active_model: g.active_model.clone(),
            options: g.cached_models.clone(),
        }
    }

    pub async fn list_models(&self) -> Result<ModelListSnapshot> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_none() {
            return Ok(ModelListSnapshot {
                active_model: g.active_model.clone(),
                options: g.cached_models.clone(),
            });
        }
        if let Err(e) = Self::ensure_bridge_inner(&g).await {
            if is_cdp_closed_err(&e) {
                Self::force_reattach_backend_inner(&mut g, &self.ext_hub).await?;
                Self::ensure_bridge_inner(&g).await?;
            } else {
                return Err(e);
            }
        }
        let backend = g.backend.as_deref().unwrap();
        let snap: ModelListSnapshot = match call_bridge_typed(backend, "listModels", vec![]).await {
            Ok(s) => s,
            Err(e) if is_transient_nav_err(&e) => {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Self::ensure_bridge_inner(&g).await?;
                let backend = g.backend.as_deref().unwrap();
                call_bridge_typed(backend, "listModels", vec![]).await?
            }
            Err(e) => return Err(e),
        };
        if !snap.active_model.trim().is_empty() {
            g.active_model = snap.active_model.clone();
        }
        if !snap.options.is_empty() {
            g.cached_models = snap.options.clone();
        }
        Ok(ModelListSnapshot {
            active_model: g.active_model.clone(),
            options: g.cached_models.clone(),
        })
    }

    pub async fn select_model(
        &self,
        query: &str,
        reasoning_level: Option<&str>,
    ) -> Result<ModelSelectOutcome> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_none() {
            if !query.trim().is_empty() {
                g.active_model = query.trim().to_string();
            }
            return Ok(ModelSelectOutcome {
                matched: true,
                active_model: g.active_model.clone(),
                reasoning_level: reasoning_level.map(str::to_string),
            });
        }
        if let Err(e) = Self::ensure_bridge_inner(&g).await {
            if is_cdp_closed_err(&e) {
                Self::force_reattach_backend_inner(&mut g, &self.ext_hub).await?;
                Self::ensure_bridge_inner(&g).await?;
            } else {
                return Err(e);
            }
        }
        let backend = g.backend.as_deref().unwrap();
        let out: ModelSelectOutcome = call_bridge_typed(
            backend,
            "selectModel",
            vec![json!(query), json!(reasoning_level.unwrap_or(""))],
        )
        .await?;
        if !out.active_model.trim().is_empty() {
            g.active_model = out.active_model.clone();
        }
        let active_now = g.active_model.clone();
        for opt in &mut g.cached_models {
            opt.selected = opt.label.eq_ignore_ascii_case(&active_now)
                || (!query.trim().is_empty() && opt.id.eq_ignore_ascii_case(query.trim()));
        }
        Ok(out)
    }

    async fn extract_latest_response_raw(&self) -> Result<ExtractedResponse> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_none() {
            return Err(anyhow!("Browser is not connected"));
        }
        Self::ensure_bridge_inner(&g).await?;
        let backend = g.backend.as_deref().unwrap();
        call_bridge_typed(backend, "extractResponse", vec![json!(-1)]).await
    }

    pub async fn extract_latest_response(&self) -> Result<GeminiTurnOutput> {
        let raw = self.extract_latest_response_raw().await?;
        Ok(GeminiTurnOutput {
            text: raw.text,
            thoughts: raw.thoughts,
        })
    }

    pub async fn stop_generation(&self) -> Result<()> {
        let g = self.inner.lock().await;
        if let Some(backend) = g.backend.as_deref() {
            let _ = Self::ensure_bridge_inner(&g).await;
            let _: Result<bool> = call_bridge_typed(backend, "clickStop", vec![]).await;
        }
        Ok(())
    }

    /// Spawns a secondary browser tab in the active Firefox profile via the local WebExtension,
    /// prompts a clean Gemini subagent conversation, waits for completion, and closes the tab.
    pub async fn run_subagent_tab(
        &self,
        role: &str,
        prompt: &str,
        model: Option<&str>,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<GeminiTurnOutput> {
        let (default_url, selectors) = {
            let g = self.inner.lock().await;
            (g.default_url.clone(), g.selectors.clone())
        };
        let hub = self.ext_hub.clone();
        if !hub.is_connected().await {
            return Err(anyhow!("Firefox extension bridge is not connected"));
        }

        let tab_id = hub.create_tab(&default_url).await?;
        let result: Result<GeminiTurnOutput> = async {
            let backend = FirefoxExtBackend::new(hub.clone(), Some(tab_id));
            let selectors_val = serde_json::to_value(&selectors)?;

            // Wait for secondary tab to hydrate and expose composer
            let ready_deadline = Instant::now() + Duration::from_secs(20);
            let prev_count = loop {
                if *cancel_rx.borrow() {
                    return Err(anyhow!("Subagent aborted by user"));
                }
                if Instant::now() > ready_deadline {
                    return Err(anyhow!("Timed out waiting for secondary subagent tab to load"));
                }
                let _ =
                    call_bridge_typed::<bool>(&backend, "setSelectors", vec![selectors_val.clone()])
                        .await;
                if let Ok(st) = call_bridge_typed::<BridgeState>(&backend, "inspectState", vec![]).await
                {
                    if st.needs_login {
                        return Err(anyhow!("Google Sign-In required in secondary subagent tab"));
                    }
                    if st.ready {
                        break st.response_count;
                    }
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            };

            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                let _: Result<ModelSelectOutcome> =
                    call_bridge_typed(&backend, "selectModel", vec![json!(m), json!("")]).await;
            }

            let full_prompt = format!(
                "[SUBAGENT ROLE: {role}]\nProvide a concise, accurate, structured response for the parent agent.\n\n{prompt}"
            );
            let _: Result<bool> =
                call_bridge_typed(&backend, "focusAndClearComposer", vec![]).await;
            let pasted: bool =
                call_bridge_typed(&backend, "pasteTextAtomic", vec![json!(full_prompt)])
                    .await
                    .unwrap_or(false);
            if !pasted {
                backend.insert_text(&full_prompt).await?;
            }
            let _: Result<bool> = call_bridge_typed(&backend, "notifyComposerInput", vec![]).await;
            tokio::time::sleep(Duration::from_millis(120)).await;
            let click_res: ClickSendResult =
                call_bridge_typed(&backend, "clickSend", vec![]).await?;
            if !click_res.clicked_button {
                backend.dispatch_enter().await?;
            }

            // Poll secondary tab until completion
            let start = Instant::now();
            let max_wait = Duration::from_secs(180);
            let mut last_text = String::new();
            let mut last_thoughts = String::new();
            let mut last_change = Instant::now();
            let mut saw_response = false;

            loop {
                if *cancel_rx.borrow() {
                    let _: Result<bool> = call_bridge_typed(&backend, "clickStop", vec![]).await;
                    return Err(anyhow!("Subagent aborted by user"));
                }
                if start.elapsed() > max_wait {
                    return Err(anyhow!("Subagent timed out after {}s", max_wait.as_secs()));
                }
                let poll_res: ExtractedResponse =
                    call_bridge_typed(&backend, "extractResponse", vec![json!(-1)]).await?;
                if poll_res.response_count > prev_count {
                    saw_response = true;
                    if poll_res.thoughts != last_thoughts {
                        last_thoughts = poll_res.thoughts.clone();
                        last_change = Instant::now();
                    }
                    if poll_res.text != last_text {
                        last_text = poll_res.text.clone();
                        last_change = Instant::now();
                    }
                    if poll_res.is_transient_status {
                        last_change = Instant::now();
                    } else if !last_text.trim().is_empty() && !poll_res.is_streaming {
                        let stable_needed = if poll_res.has_action_bar {
                            Duration::from_millis(1000)
                        } else {
                            Duration::from_millis(2400)
                        };
                        if last_change.elapsed() >= stable_needed {
                            return Ok(GeminiTurnOutput {
                                text: last_text,
                                thoughts: last_thoughts,
                            });
                        }
                    }
                } else if saw_response
                    && !poll_res.is_streaming
                    && !poll_res.is_transient_status
                    && !last_text.trim().is_empty()
                {
                    return Ok(GeminiTurnOutput {
                        text: last_text,
                        thoughts: last_thoughts,
                    });
                }

                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                    _ = cancel_rx.changed() => {
                        if *cancel_rx.borrow() {
                            let _: Result<bool> = call_bridge_typed(&backend, "clickStop", vec![]).await;
                            return Err(anyhow!("Subagent aborted by user"));
                        }
                    }
                }
            }
        }
        .await;

        let _ = hub.close_tab(tab_id).await;
        result
    }

    /// Reads live quota / usage limits directly from Gemini Web's Settings -> Usage Limits view.
    pub async fn read_live_quota(&self) -> Result<crate::quota::LiveQuotaSnapshot> {
        let mut g = self.inner.lock().await;
        let _ = Self::reattach_backend_if_needed_inner(&mut g, &self.ext_hub).await;
        if g.backend.is_none() {
            return Ok(crate::quota::LiveQuotaSnapshot {
                source: "unavailable".to_string(),
                error: Some("Browser is not connected to gemini.google.com".to_string()),
                ..Default::default()
            });
        }
        if let Err(e) = Self::ensure_bridge_inner(&g).await {
            if is_cdp_closed_err(&e) {
                Self::force_reattach_backend_inner(&mut g, &self.ext_hub).await?;
                Self::ensure_bridge_inner(&g).await?;
            } else {
                return Err(e);
            }
        }
        let backend = g.backend.as_deref().unwrap();
        let raw: RawUsageLimitsResult =
            call_bridge_typed(backend, "readUsageLimitsPage", vec![]).await?;
        let now = chrono::Utc::now().to_rfc3339();
        if !raw.available {
            return Ok(crate::quota::LiveQuotaSnapshot {
                source: "unavailable".to_string(),
                fetched_at: Some(now),
                error: raw.error,
                ..Default::default()
            });
        }
        let mut snap = crate::quota::parse_quota_page_text(&raw.raw_text, &now);
        // Incorporate any structured ARIA progress bars if text parsing missed percentages
        if snap.entries.is_empty() && !raw.progress_bars.is_empty() {
            for bar in raw.progress_bars {
                let tier = crate::quota::normalize_model_tier(&bar.label).to_string();
                snap.entries.push(crate::quota::LiveQuotaEntry {
                    label: bar.label,
                    tier,
                    status_text: format!("{}% used", bar.pct),
                    remaining_pct: Some(100u8.saturating_sub(bar.pct)),
                    used_pct: Some(bar.pct),
                    reset_text: None,
                    detail: if bar.context_text.is_empty() {
                        None
                    } else {
                        Some(bar.context_text)
                    },
                });
            }
            snap.source = "live_quota_page".to_string();
        }
        Ok(snap)
    }

    async fn ensure_bridge_inner(g: &BrowserInner) -> Result<()> {
        let backend = g
            .backend
            .as_deref()
            .ok_or_else(|| anyhow!("Browser backend not connected"))?;
        let sel_val = serde_json::to_value(&g.selectors)?;
        let _: bool = call_bridge_typed(backend, "setSelectors", vec![sel_val]).await?;
        Ok(())
    }

    async fn inspect_bridge_state_inner(g: &BrowserInner) -> Result<BridgeState> {
        let backend = g
            .backend
            .as_deref()
            .ok_or_else(|| anyhow!("Browser backend not connected"))?;
        call_bridge_typed(backend, "inspectState", vec![]).await
    }

    async fn reattach_backend_if_needed_inner(
        g: &mut BrowserInner,
        ext_hub: &FirefoxExtHub,
    ) -> Result<()> {
        let needs_reattach =
            g.backend.is_none() || g.backend.as_ref().is_some_and(|c| c.is_closed());
        if needs_reattach && ext_hub.is_connected().await {
            Self::force_reattach_backend_inner(g, ext_hub).await?;
        }
        Ok(())
    }

    async fn force_reattach_backend_inner(
        g: &mut BrowserInner,
        ext_hub: &FirefoxExtHub,
    ) -> Result<()> {
        if let Some(child) = g.child.as_mut()
            && let Ok(Some(_exit)) = child.try_wait()
        {
            g.child = None;
            g.backend = None;
            g.job = None;
            g.debug_port = None;
            g.attached_target_id = None;
            if !ext_hub.is_connected().await {
                return Err(anyhow!("Firefox process exited"));
            }
        }
        if g.backend.as_ref().is_some_and(|b| !b.is_closed()) {
            return Ok(());
        }
        if ext_hub.is_connected().await {
            g.attached_target_id = Some("firefox-ext-primary".to_string());
            g.backend = Some(Box::new(FirefoxExtBackend::new(ext_hub.clone(), None)));
            return Ok(());
        }
        Err(anyhow!("Firefox extension bridge not connected"))
    }

    async fn follow_auth_tab_if_opened_inner(_g: &mut BrowserInner) {}

    async fn refresh_health_inner(g: &mut BrowserInner, ext_hub: &FirefoxExtHub) -> Result<()> {
        if let Some(child) = g.child.as_mut()
            && let Ok(Some(_exit)) = child.try_wait()
        {
            g.child = None;
            g.backend = None;
            g.job = None;
            g.debug_port = None;
            g.attached_target_id = None;
            if !ext_hub.is_connected().await {
                let msg = "Browser process exited. Toggle Show Browser or Re-check to restart."
                    .to_string();
                g.status = BrowserStatus::Error(msg.clone());
                return Err(anyhow!(msg));
            }
        }

        if let Err(e) = Self::reattach_backend_if_needed_inner(g, ext_hub).await {
            g.status = BrowserStatus::Error(format!("Bridge unavailable: {e}"));
            return Err(e);
        }
        Self::follow_auth_tab_if_opened_inner(g).await;

        if let Err(e) = Self::ensure_bridge_inner(g).await {
            if is_cdp_closed_err(&e) {
                if Self::force_reattach_backend_inner(g, ext_hub).await.is_ok()
                    && Self::ensure_bridge_inner(g).await.is_ok()
                {
                    // Reattached cleanly after tab replacement or account switch
                } else {
                    g.status = BrowserStatus::Error(format!("Bridge unavailable: {e}"));
                    return Err(e);
                }
            } else if is_transient_nav_err(&e) {
                g.status = BrowserStatus::Starting;
                return Ok(());
            } else {
                g.status = BrowserStatus::Error(format!("Bridge unavailable: {e}"));
                return Err(e);
            }
        }

        let state = match Self::inspect_bridge_state_inner(g).await {
            Ok(s) => s,
            Err(e) if is_cdp_closed_err(&e) => {
                if Self::force_reattach_backend_inner(g, ext_hub).await.is_ok()
                    && Self::ensure_bridge_inner(g).await.is_ok()
                {
                    Self::inspect_bridge_state_inner(g).await?
                } else {
                    g.status = BrowserStatus::Error(format!("Bridge unavailable: {e}"));
                    return Err(e);
                }
            }
            Err(e) if is_transient_nav_err(&e) => {
                g.status = BrowserStatus::Starting;
                return Ok(());
            }
            Err(e) => return Err(e),
        };

        if !state.url.is_empty() {
            g.current_url = state.url;
        }
        if !state.active_model.trim().is_empty() {
            g.active_model = state.active_model;
        }
        if let Some(email) = state.account_email.filter(|s| !s.trim().is_empty()) {
            g.account_identity.email = Some(email);
        }
        if let Some(name) = state.account_display_name.filter(|s| !s.trim().is_empty()) {
            g.account_identity.display_name = Some(name);
        }
        if let Some(avatar) = state.account_avatar_url.filter(|s| !s.trim().is_empty()) {
            g.account_identity.avatar_url = Some(avatar);
        }
        g.status = if state.needs_login {
            BrowserStatus::NeedsLogin
        } else if state.rate_limited {
            BrowserStatus::RateLimited(
                state
                    .rate_limit_message
                    .unwrap_or_else(|| "Rate limit reached".to_string()),
            )
        } else if state.ready {
            BrowserStatus::Ready
        } else {
            BrowserStatus::Starting
        };
        Ok(())
    }
}

fn is_cdp_closed_err(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("Firefox extension WebSocket disconnected")
        || msg.contains("Firefox extension writer channel closed")
        || msg.contains("Firefox extension response channel dropped")
        || msg.contains("Firefox extension bridge not connected")
        || msg.contains("Browser backend not connected")
}

fn is_transient_nav_err(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("Execution context was destroyed")
        || msg.contains("Cannot find context with specified id")
        || msg.contains("Cannot find default execution context")
        || msg.contains("Inspected target navigated")
        || msg.contains("Receiving end does not exist")
        || msg.contains("Could not establish connection")
        || msg.contains("Message manager disconnected")
        || msg.contains("The frame was removed")
        || msg.contains("Gemini Harness bridge not initialized on page")
        || msg.contains("Missing host permission")
}

/// Opens the local Antigravity Web UI URL in the user's main default browser.
pub fn launch_app_window(ui_url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "start", "", ui_url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Failed to open Web UI in default browser")?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(ui_url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Failed to open Web UI in default browser")?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(ui_url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Failed to open Web UI in default browser")?;
        Ok(())
    }
}
