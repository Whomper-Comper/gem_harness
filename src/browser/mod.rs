pub mod cdp;
pub mod selectors;

use crate::config::strip_verbatim_prefix;
use crate::process_tree::{
    ProcessJob, kill_process_tree, wait_pid_exit_async, wait_until_file_unlocked,
};
use anyhow::{Context, Result, anyhow};
use cdp::{CdpClient, list_cdp_targets};
use selectors::SelectorsConfig;
use serde::{Deserialize, Serialize};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, watch};

const BRIDGE_JS: &str = include_str!("bridge.js");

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserSnapshot {
    pub headless: bool,
    pub status: BrowserStatus,
    pub current_url: String,
    pub debug_port: Option<u16>,
    #[serde(default)]
    pub active_model: String,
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
    active_model: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtractedResponse {
    text: String,
    #[serde(default)]
    thoughts: String,
    has_action_bar: bool,
    is_streaming: bool,
    response_count: usize,
}

#[derive(Debug, Deserialize)]
struct UploadStatus {
    pending: bool,
    error: Option<String>,
}

struct BrowserInner {
    chrome_path: PathBuf,
    profile_dir: PathBuf,
    default_url: String,
    selectors: SelectorsConfig,
    headless: bool,
    status: BrowserStatus,
    current_url: String,
    debug_port: Option<u16>,
    active_model: String,
    cached_models: Vec<ModelOption>,
    child: Option<Child>,
    job: Option<ProcessJob>,
    cdp: Option<CdpClient>,
}

#[derive(Clone)]
pub struct BrowserManager {
    inner: Arc<Mutex<BrowserInner>>,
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
                chrome_path,
                profile_dir,
                default_url: default_url.clone(),
                selectors,
                headless,
                status: BrowserStatus::Stopped,
                current_url: default_url,
                debug_port: None,
                active_model: "Gemini Web".to_string(),
                cached_models: Vec::new(),
                child: None,
                job: None,
                cdp: None,
            })),
        }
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

        // Wait briefly for Windows profile lock release after any prior close
        wait_until_file_unlocked(&g.profile_dir.join("SingletonLock"), Duration::from_secs(4))
            .await;
        wait_until_file_unlocked(&g.profile_dir.join("lockfile"), Duration::from_secs(4)).await;

        let port = pick_free_port()?;
        let profile_str = strip_verbatim_prefix(g.profile_dir.clone())
            .to_string_lossy()
            .into_owned();

        // Spawn Chrome directly WITHOUT `--enable-automation` so Google Sign-In works cleanly.
        let mut cmd = Command::new(&g.chrome_path);
        cmd.arg(format!("--remote-debugging-port={port}"))
            .arg(format!("--user-data-dir={profile_str}"))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-background-timer-throttling")
            .arg("--disable-renderer-backgrounding")
            .arg("--disable-backgrounding-occluded-windows")
            .arg("--window-size=1280,900")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if headless {
            cmd.arg("--headless=new");
        }
        cmd.arg(&url);

        let child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn Chrome at {}", g.chrome_path.display()))?;

        let pid = child.id();
        let job = ProcessJob::new().ok();
        if let Some(j) = &job {
            let _ = j.assign_pid(pid);
        }

        g.child = Some(child);
        g.job = job;
        g.debug_port = Some(port);

        // Poll /json/list until page target WebSocket URL appears
        let ws_url = wait_for_page_ws_url(port, Duration::from_secs(15)).await;
        let ws_url = match ws_url {
            Ok(u) => u,
            Err(e) => {
                g.status = BrowserStatus::Error(format!("CDP attach failed: {e}"));
                Self::stop_inner(&mut g).await;
                return Err(e);
            }
        };

        let cdp = match CdpClient::connect(&ws_url).await {
            Ok(c) => c,
            Err(e) => {
                g.status = BrowserStatus::Error(format!("CDP WebSocket failed: {e}"));
                Self::stop_inner(&mut g).await;
                return Err(e);
            }
        };

        cdp.enable_domains().await?;
        g.cdp = Some(cdp);

        // Give initial document a brief moment to boot before inspecting
        tokio::time::sleep(Duration::from_millis(600)).await;
        let _ = Self::ensure_bridge_inner(&g).await;
        let _ = Self::refresh_health_inner(&mut g).await;

        Ok(Self::make_snapshot(&g))
    }

    pub async fn stop(&self) -> BrowserSnapshot {
        let mut g = self.inner.lock().await;
        Self::stop_inner(&mut g).await;
        Self::make_snapshot(&g)
    }

    async fn stop_inner(g: &mut BrowserInner) {
        if let Some(cdp) = g.cdp.take() {
            cdp.close_browser().await;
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
        g.status = BrowserStatus::Stopped;
        // Brief grace period on Windows for Chromium SQLite cookie/lock handles to close
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    pub async fn set_headless(&self, headless: bool) -> Result<BrowserSnapshot> {
        let saved_url = {
            let mut g = self.inner.lock().await;
            if g.cdp.is_some() {
                let _ = Self::refresh_health_inner(&mut g).await;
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
        if g.cdp.is_none() {
            let headless = g.headless;
            drop(g);
            return self.start(headless, Some(url.to_string())).await;
        }
        if let Some(cdp) = &g.cdp {
            cdp.navigate(url).await?;
        }
        g.current_url = url.to_string();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let _ = Self::ensure_bridge_inner(&g).await;
        let _ = Self::refresh_health_inner(&mut g).await;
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
        if g.cdp.is_none() {
            return Ok(Self::make_snapshot(&g));
        }
        Self::refresh_health_inner(&mut g).await?;
        Ok(Self::make_snapshot(&g))
    }

    pub async fn get_current_url(&self) -> Option<String> {
        let mut g = self.inner.lock().await;
        if g.cdp.is_some() {
            let _ = Self::refresh_health_inner(&mut g).await;
        }
        if g.current_url.is_empty() {
            None
        } else {
            Some(g.current_url.clone())
        }
    }

    /// Sends a prompt (and optional local file attachments) into `gemini.google.com`.
    /// Returns the number of `model-response` nodes present immediately before submission.
    pub async fn send_message(&self, text: &str, attachments: &[PathBuf]) -> Result<usize> {
        let mut g = self.inner.lock().await;
        if g.cdp.is_none() {
            return Err(anyhow!(
                "Browser is not running. Start or toggle the browser first."
            ));
        }

        Self::ensure_bridge_inner(&g).await?;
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

        // 1. Upload attachments if any
        if !attachments.is_empty() {
            Self::upload_files_inner(&g, attachments).await?;
        }

        let cdp = g.cdp.as_ref().ok_or_else(|| anyhow!("CDP not connected"))?;

        // 2. Focus & clear composer
        let focused: bool = cdp
            .eval_js("window.__geminiHarnessBridge.focusAndClearComposer()")
            .await?;
        if !focused {
            return Err(anyhow!(
                "Could not find Gemini prompt composer. Check selectors.json or verify login."
            ));
        }

        // 3. Insert text via trusted CDP Input.insertText, verifying length and falling back if needed
        cdp.insert_text(text).await?;
        tokio::time::sleep(Duration::from_millis(120)).await;
        let len: usize = cdp
            .eval_js("window.__geminiHarnessBridge.composerTextLength()")
            .await
            .unwrap_or(0);
        if len == 0 && !text.is_empty() {
            let json_text = serde_json::to_string(text)?;
            let _: bool = cdp
                .eval_js(&format!(
                    "window.__geminiHarnessBridge.insertTextFallback({json_text})"
                ))
                .await?;
            tokio::time::sleep(Duration::from_millis(120)).await;
        }

        // Notify reactive Angular/Quill listeners before clicking Send (critical in headless mode)
        let _: bool = cdp
            .eval_js("window.__geminiHarnessBridge.notifyComposerInput()")
            .await
            .unwrap_or(false);
        tokio::time::sleep(Duration::from_millis(60)).await;

        // 4. Click Send and verify within 1200ms that dispatch succeeded
        let sent: bool = cdp
            .eval_js("window.__geminiHarnessBridge.clickSend()")
            .await?;
        if !sent {
            return Err(anyhow!("Could not click Send button in Gemini composer"));
        }

        let expect_clear = !text.trim().is_empty();
        let mut dispatched =
            Self::verify_dispatch_inner(&g, prev_count, expect_clear, Duration::from_millis(1800))
                .await;
        if !dispatched {
            // Retry: re-notify Angular/Quill, try clicking an enabled Send button again, then trusted CDP Enter
            let _: Result<bool> = cdp
                .eval_js("window.__geminiHarnessBridge.notifyComposerInput()")
                .await;
            tokio::time::sleep(Duration::from_millis(120)).await;
            let _: Result<bool> = cdp
                .eval_js("window.__geminiHarnessBridge.clickSend()")
                .await;
            dispatched = Self::verify_dispatch_inner(
                &g,
                prev_count,
                expect_clear,
                Duration::from_millis(1500),
            )
            .await;
        }
        if !dispatched {
            // Final retry with trusted CDP Input.dispatchKeyEvent Enter
            let _: Result<bool> = cdp
                .eval_js("window.__geminiHarnessBridge.notifyComposerInput()")
                .await;
            let _ = cdp.dispatch_enter().await;
            dispatched = Self::verify_dispatch_inner(
                &g,
                prev_count,
                expect_clear,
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
        expect_composer_clear: bool,
        timeout: Duration,
    ) -> bool {
        let Some(cdp) = g.cdp.as_ref() else {
            return false;
        };
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(90)).await;
            if expect_composer_clear {
                let rem_len: usize = cdp
                    .eval_js("window.__geminiHarnessBridge.composerTextLength()")
                    .await
                    .unwrap_or(1);
                if rem_len == 0 {
                    return true;
                }
            }
            if let Ok(st) = Self::inspect_bridge_state_inner(g).await
                && (st.is_streaming || st.response_count > prev_count)
            {
                return true;
            }
        }
        false
    }

    async fn upload_files_inner(g: &BrowserInner, files: &[PathBuf]) -> Result<()> {
        let cdp = g.cdp.as_ref().ok_or_else(|| anyhow!("CDP not connected"))?;
        let file_strings: Vec<String> = files
            .iter()
            .map(|p| {
                strip_verbatim_prefix(p.clone())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();

        // Try file chooser dialog interception first (matches Gemini's lazy '+' menu)
        let mut events = cdp.subscribe_events();
        let _ = cdp.set_intercept_file_chooser(true).await;

        let trigger_res: String = cdp
            .eval_js("window.__geminiHarnessBridge.triggerUploadDialog()")
            .await
            .unwrap_or_else(|_| "not_found".to_string());

        let mut uploaded = false;

        if trigger_res == "trigger_clicked" || trigger_res == "menu_clicked" {
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match tokio::time::timeout(remaining, events.recv()).await {
                    Ok(Ok(ev)) if ev.method == "Page.fileChooserOpened" => {
                        let backend_node_id =
                            ev.params.get("backendNodeId").and_then(|v| v.as_i64());
                        if let Some(bid) = backend_node_id {
                            cdp.set_file_input_files(&file_strings, Some(bid), None)
                                .await?;
                            uploaded = true;
                        }
                        break;
                    }
                    Ok(Ok(_)) => continue,
                    _ => break,
                }
            }
        }

        let _ = cdp.set_intercept_file_chooser(false).await;

        // Fallback: direct DOM <input type="file">
        if !uploaded {
            for sel in &g.selectors.file_input {
                if let Some(node_id) = cdp.find_file_input_node_id(sel).await? {
                    cdp.set_file_input_files(&file_strings, None, Some(node_id))
                        .await?;
                    uploaded = true;
                    break;
                }
            }
        }

        if !uploaded {
            return Err(anyhow!(
                "Could not upload attachment(s): neither file chooser nor input[type='file'] responded"
            ));
        }

        // Wait for upload indicators to finish (up to 25 seconds)
        let deadline = Instant::now() + Duration::from_secs(25);
        tokio::time::sleep(Duration::from_millis(350)).await;
        while Instant::now() < deadline {
            let status: UploadStatus = cdp
                .eval_js("window.__geminiHarnessBridge.getUploadStatus()")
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
            tokio::time::sleep(Duration::from_millis(250)).await;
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
        let mut last_text = String::new();
        let mut last_thoughts = String::new();
        let mut last_change = Instant::now();
        let mut saw_response = false;

        loop {
            if *cancel_rx.borrow() {
                let _ = self.stop_generation().await;
                return Err(anyhow!("Aborted by user"));
            }
            if start.elapsed() > max_wait {
                return Err(anyhow!(
                    "Timed out waiting for Gemini response after {}s",
                    max_wait.as_secs()
                ));
            }

            let poll_res = {
                let mut g = self.inner.lock().await;
                if g.cdp.is_none() {
                    return Err(anyhow!("Browser disconnected while waiting for Gemini"));
                }
                let _ = Self::ensure_bridge_inner(&g).await;
                let state = Self::inspect_bridge_state_inner(&g).await?;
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

                let cdp = g.cdp.as_ref().unwrap();
                let extracted: ExtractedResponse = cdp
                    .eval_js("window.__geminiHarnessBridge.extractResponse(-1)")
                    .await?;
                extracted
            };

            if poll_res.response_count > prev_count {
                saw_response = true;
                if poll_res.thoughts != last_thoughts {
                    last_thoughts = poll_res.thoughts.clone();
                    last_change = Instant::now();
                    on_thought(last_thoughts.clone());
                }
                if poll_res.text != last_text {
                    last_text = poll_res.text.clone();
                    last_change = Instant::now();
                    on_stream(last_text.clone());
                }

                if !last_text.trim().is_empty() {
                    if !poll_res.is_streaming {
                        let stable_needed = if poll_res.has_action_bar {
                            Duration::from_millis(1200)
                        } else {
                            Duration::from_millis(2800)
                        };
                        if last_change.elapsed() >= stable_needed {
                            return Ok(GeminiTurnOutput {
                                text: last_text,
                                thoughts: last_thoughts,
                            });
                        }
                    } else if poll_res.has_action_bar
                        && last_change.elapsed() >= Duration::from_secs(6)
                    {
                        return Ok(GeminiTurnOutput {
                            text: last_text,
                            thoughts: last_thoughts,
                        });
                    }
                }
            } else if saw_response && !poll_res.is_streaming && !last_text.trim().is_empty() {
                return Ok(GeminiTurnOutput {
                    text: last_text,
                    thoughts: last_thoughts,
                });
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
        if g.cdp.is_none() {
            return Ok(ModelListSnapshot {
                active_model: g.active_model.clone(),
                options: g.cached_models.clone(),
            });
        }
        Self::ensure_bridge_inner(&g).await?;
        let cdp = g.cdp.as_ref().unwrap();
        let snap: ModelListSnapshot = cdp
            .eval_js("window.__geminiHarnessBridge.listModels()")
            .await?;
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
        if g.cdp.is_none() {
            if !query.trim().is_empty() {
                g.active_model = query.trim().to_string();
            }
            return Ok(ModelSelectOutcome {
                matched: true,
                active_model: g.active_model.clone(),
                reasoning_level: reasoning_level.map(str::to_string),
            });
        }
        Self::ensure_bridge_inner(&g).await?;
        let cdp = g.cdp.as_ref().unwrap();
        let q_json = serde_json::to_string(query)?;
        let r_json = serde_json::to_string(reasoning_level.unwrap_or(""))?;
        let out: ModelSelectOutcome = cdp
            .eval_js(&format!(
                "window.__geminiHarnessBridge.selectModel({q_json}, {r_json})"
            ))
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

    pub async fn stop_generation(&self) -> Result<()> {
        let g = self.inner.lock().await;
        if let Some(cdp) = &g.cdp {
            let _ = Self::ensure_bridge_inner(&g).await;
            let _: Result<bool> = cdp
                .eval_js("window.__geminiHarnessBridge.clickStop()")
                .await;
        }
        Ok(())
    }

    async fn ensure_bridge_inner(g: &BrowserInner) -> Result<()> {
        let cdp = g.cdp.as_ref().ok_or_else(|| anyhow!("CDP not connected"))?;
        let _: bool = cdp.eval_js(BRIDGE_JS).await?;
        let sel_json = serde_json::to_string(&g.selectors)?;
        let _: bool = cdp
            .eval_js(&format!(
                "window.__geminiHarnessBridge.setSelectors({sel_json})"
            ))
            .await?;
        Ok(())
    }

    async fn inspect_bridge_state_inner(g: &BrowserInner) -> Result<BridgeState> {
        let cdp = g.cdp.as_ref().ok_or_else(|| anyhow!("CDP not connected"))?;
        cdp.eval_js("window.__geminiHarnessBridge.inspectState()")
            .await
    }

    async fn refresh_health_inner(g: &mut BrowserInner) -> Result<()> {
        if let Some(child) = g.child.as_mut()
            && let Ok(Some(_exit)) = child.try_wait()
        {
            g.child = None;
            g.cdp = None;
            g.job = None;
            g.debug_port = None;
            let msg = "Chrome browser process exited. Toggle Show Browser or Re-check to restart."
                .to_string();
            g.status = BrowserStatus::Error(msg.clone());
            return Err(anyhow!(msg));
        }
        if let Err(e) = Self::ensure_bridge_inner(g).await {
            g.status = BrowserStatus::Error(format!("Bridge unavailable: {e}"));
            return Err(e);
        }
        let state = Self::inspect_bridge_state_inner(g).await?;
        if !state.url.is_empty() {
            g.current_url = state.url;
        }
        if !state.active_model.trim().is_empty() {
            g.active_model = state.active_model;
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

fn pick_free_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

async fn wait_for_page_ws_url(port: u16, timeout: Duration) -> Result<String> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(targets) = list_cdp_targets(port).await {
            let pages: Vec<_> = targets
                .into_iter()
                .filter(|t| t.target_type == "page" && t.ws_url.is_some())
                .collect();
            let chosen = pages
                .iter()
                .find(|t| {
                    !t.url.starts_with("chrome://") && !t.url.starts_with("chrome-extension://")
                })
                .or_else(|| pages.first());
            if let Some(ws) = chosen.and_then(|t| t.ws_url.clone()) {
                return Ok(ws);
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(anyhow!(
        "Chrome DevTools page target did not appear on port {port} within {}s",
        timeout.as_secs()
    ))
}

/// Launches the local Antigravity Web UI in a standalone borderless Chrome `--app=...` window.
pub fn launch_app_window(chrome_path: &Path, ui_url: &str, data_dir: &Path) -> Result<()> {
    if !chrome_path.is_file() {
        return Err(anyhow!(
            "Chrome binary not found at {}",
            chrome_path.display()
        ));
    }
    let app_profile = data_dir.join("ui-app-profile");
    let _ = std::fs::create_dir_all(&app_profile);
    Command::new(chrome_path)
        .arg(format!("--app={ui_url}"))
        .arg(format!(
            "--user-data-dir={}",
            strip_verbatim_prefix(app_profile).display()
        ))
        .arg("--window-size=1440,920")
        .arg("--no-first-run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Failed to launch Chrome app window")?;
    Ok(())
}
