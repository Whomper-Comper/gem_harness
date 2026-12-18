use crate::agent::events::{
    AgentState, AgentStatusSnapshot, ApprovalDecision, PendingApproval, PendingQuestion,
    QuestionAnswerSubmission, QueuedMessage, ServerEvent,
};
use crate::browser::{BrowserManager, BrowserStatus};
use crate::config::{SafetyMode, default_data_dir, normalize_display_path};
use crate::protocol::ToolKind;
use crate::protocol::{
    PromptContext, ToolResultEnvelope, build_bootstrap_prompt_rich, format_tool_results,
    parse_response,
};
use crate::quota::{normalize_model_tier, parse_cooldown_until};
use crate::store::{SessionRecord, Store, ToolExecutionRecord};
use crate::tools::{SafetyDecision, ToolExecutor, evaluate_safety_with_policy};
use anyhow::{Result, anyhow};
use chrono::Utc;
use futures_util::future::join_all;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, RwLock, broadcast, oneshot, watch};
use uuid::Uuid;

struct PendingEntry {
    info: PendingApproval,
    tx: oneshot::Sender<ApprovalDecision>,
}

struct PendingQuestionEntry {
    info: PendingQuestion,
    tx: oneshot::Sender<QuestionAnswerSubmission>,
}

struct RuntimeState {
    active_session_id: String,
    state: AgentState,
    auto_turn: usize,
    detail: Option<String>,
    running: bool,
    cancel_tx: Option<watch::Sender<bool>>,
    pending_approvals: HashMap<String, PendingEntry>,
    pending_questions: HashMap<String, PendingQuestionEntry>,
    queued_messages: VecDeque<QueuedMessage>,
    last_prompt: Option<(String, String, Vec<String>)>,
}

/// Drop guard ensuring `RuntimeState::running` and `AgentState` reset cleanly
/// on early return, cancellation, transport drop, or task panic.
struct LoopExitGuard {
    runtime: Arc<Mutex<RuntimeState>>,
    events_tx: broadcast::Sender<ServerEvent>,
    session_id: String,
    max_auto_turns: usize,
    disarmed: bool,
}

impl LoopExitGuard {
    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

fn reset_stuck_runtime_state(
    guard: &mut RuntimeState,
    tx: &broadcast::Sender<ServerEvent>,
    sid: String,
    max_turns: usize,
) {
    guard.running = false;
    guard.cancel_tx = None;
    let stuck = matches!(
        guard.state,
        AgentState::WaitingForGemini
            | AgentState::ExecutingTools
            | AgentState::AwaitingApproval
            | AgentState::AutoReplying
    );
    if stuck {
        let detail = Some("Turn ended unexpectedly; composer unlocked.".to_string());
        guard.state = AgentState::Error;
        guard.detail = detail.clone();
        let _ = tx.send(ServerEvent::AgentStateChanged {
            session_id: sid,
            state: AgentState::Error,
            auto_turn: guard.auto_turn,
            max_auto_turns: max_turns,
            detail,
        });
    }
}

impl Drop for LoopExitGuard {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        let rt = self.runtime.clone();
        let tx = self.events_tx.clone();
        let sid = self.session_id.clone();
        let max_turns = self.max_auto_turns;
        if let Ok(mut guard) = rt.try_lock() {
            reset_stuck_runtime_state(&mut guard, &tx, sid, max_turns);
        } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let mut guard = rt.lock().await;
                reset_stuck_runtime_state(&mut guard, &tx, sid, max_turns);
            });
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunSummary {
    pub turns_executed: usize,
    pub final_state: AgentState,
    pub final_prose: String,
}

struct TempPayloadGuard {
    path: Option<PathBuf>,
}

impl TempPayloadGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn cleanup(&mut self) {
        if let Some(p) = self.path.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

impl Drop for TempPayloadGuard {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// Removes stale `tmp/turn_*.md` payload files older than `max_age`.
pub fn sweep_stale_tmp_payloads(data_dir: &Path, max_age: Duration) -> usize {
    let tmp_dir = data_dir.join("tmp");
    let Ok(entries) = std::fs::read_dir(&tmp_dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !(name_str.starts_with("turn_") && name_str.ends_with(".md")) {
            continue;
        }
        let is_stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|mtime| mtime.elapsed().ok())
            .is_some_and(|age| age > max_age);
        if is_stale && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[derive(Clone)]
pub struct AgentOrchestrator {
    store: Store,
    browser: BrowserManager,
    executor: ToolExecutor,
    events_tx: broadcast::Sender<ServerEvent>,
    max_auto_turns: usize,
    max_tool_result_bytes: usize,
    prompt_upload_threshold_bytes: usize,
    max_uploaded_tool_result_bytes: usize,
    max_instruction_chars: usize,
    data_dir: PathBuf,
    default_reasoning: String,
    allow_self_edit: Arc<RwLock<bool>>,
    safety_mode: Arc<RwLock<SafetyMode>>,
    discord_bridge: crate::integrations::discord_bridge::DiscordBridgeConfig,
    runtime: Arc<Mutex<RuntimeState>>,
}

#[derive(Serialize)]
struct AttachmentMeta {
    id: String,
    name: String,
    size_bytes: i64,
    mime_type: String,
}

impl AgentOrchestrator {
    pub fn new(
        store: Store,
        browser: BrowserManager,
        executor: ToolExecutor,
        initial_session_id: String,
        max_auto_turns: usize,
        max_tool_result_bytes: usize,
        safety_mode: SafetyMode,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(512);
        Self {
            store,
            browser,
            executor,
            events_tx,
            max_auto_turns,
            max_tool_result_bytes,
            prompt_upload_threshold_bytes: 1_024,
            max_uploaded_tool_result_bytes: 48_000,
            max_instruction_chars: 24_000,
            data_dir: default_data_dir(),
            default_reasoning: "medium".to_string(),
            allow_self_edit: Arc::new(RwLock::new(false)),
            safety_mode: Arc::new(RwLock::new(safety_mode)),
            discord_bridge: crate::integrations::discord_bridge::DiscordBridgeConfig::default(),
            runtime: Arc::new(Mutex::new(RuntimeState {
                active_session_id: initial_session_id,
                state: AgentState::Idle,
                auto_turn: 0,
                detail: None,
                running: false,
                cancel_tx: None,
                pending_approvals: HashMap::new(),
                pending_questions: HashMap::new(),
                queued_messages: VecDeque::new(),
                last_prompt: None,
            })),
        }
    }

    pub fn with_policy(
        mut self,
        data_dir: PathBuf,
        allow_self_edit: bool,
        max_instruction_chars: usize,
        default_reasoning: String,
    ) -> Self {
        self.data_dir = data_dir;
        self.allow_self_edit = Arc::new(RwLock::new(allow_self_edit));
        self.max_instruction_chars = max_instruction_chars;
        self.default_reasoning = default_reasoning;
        self
    }

    pub fn with_upload_thresholds(
        mut self,
        prompt_upload_threshold_bytes: usize,
        max_uploaded_tool_result_bytes: usize,
    ) -> Self {
        self.prompt_upload_threshold_bytes = prompt_upload_threshold_bytes;
        self.max_uploaded_tool_result_bytes = max_uploaded_tool_result_bytes;
        self
    }

    pub fn with_discord_bridge(
        mut self,
        discord_bridge: crate::integrations::discord_bridge::DiscordBridgeConfig,
    ) -> Self {
        self.discord_bridge = discord_bridge;
        self
    }

    pub async fn allow_self_edit(&self) -> bool {
        *self.allow_self_edit.read().await
    }

    pub async fn set_allow_self_edit(&self, allow: bool) {
        *self.allow_self_edit.write().await = allow;
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerEvent> {
        self.events_tx.subscribe()
    }

    pub fn emit(&self, event: ServerEvent) {
        let _ = self.events_tx.send(event);
    }

    pub async fn status_snapshot(&self) -> AgentStatusSnapshot {
        let rt = self.runtime.lock().await;
        let mode = *self.safety_mode.read().await;
        AgentStatusSnapshot {
            active_session_id: rt.active_session_id.clone(),
            state: rt.state,
            auto_turn: rt.auto_turn,
            max_auto_turns: self.max_auto_turns,
            safety_mode: mode,
            pending_approvals: rt
                .pending_approvals
                .values()
                .map(|e| e.info.clone())
                .collect(),
            pending_questions: rt
                .pending_questions
                .values()
                .map(|e| e.info.clone())
                .collect(),
            queued_messages: rt.queued_messages.iter().cloned().collect(),
            detail: rt.detail.clone(),
        }
    }

    pub async fn safety_mode(&self) -> SafetyMode {
        *self.safety_mode.read().await
    }

    pub async fn set_safety_mode(&self, mode: SafetyMode) {
        *self.safety_mode.write().await = mode;
        self.emit(ServerEvent::SafetyModeChanged { mode });
    }

    pub async fn active_session_id(&self) -> String {
        self.runtime.lock().await.active_session_id.clone()
    }

    pub async fn is_running(&self) -> bool {
        self.runtime.lock().await.running
    }

    pub async fn set_active_session(&self, session_id: &str) -> Result<SessionRecord> {
        let session = self
            .store
            .get_session(session_id)?
            .ok_or_else(|| anyhow!("Session {session_id} not found"))?;
        {
            let mut rt = self.runtime.lock().await;
            if rt.running {
                return Err(anyhow!(
                    "Cannot switch sessions while the agent is actively running. Stop the agent first."
                ));
            }
            rt.active_session_id = session.id.clone();
            rt.state = AgentState::Idle;
            rt.auto_turn = 0;
            rt.detail = None;
        }
        self.emit(ServerEvent::SessionUpdated {
            session: session.clone(),
        });
        Ok(session)
    }

    pub async fn resolve_approval(&self, call_id: &str, decision: ApprovalDecision) -> Result<()> {
        let entry = {
            let mut rt = self.runtime.lock().await;
            rt.pending_approvals.remove(call_id)
        };
        let Some(entry) = entry else {
            return Err(anyhow!("No pending approval found for call_id '{call_id}'"));
        };
        let approved = decision.approved;
        let _ = entry.tx.send(decision);
        self.emit(ServerEvent::ConfirmationResolved {
            call_id: call_id.to_string(),
            approved,
        });
        Ok(())
    }

    pub async fn resolve_question(
        &self,
        call_id: &str,
        submission: QuestionAnswerSubmission,
    ) -> Result<()> {
        let entry = {
            let mut rt = self.runtime.lock().await;
            rt.pending_questions.remove(call_id)
        };
        let Some(entry) = entry else {
            return Err(anyhow!("No pending question found for call_id '{call_id}'"));
        };
        let _ = entry.tx.send(submission);
        self.emit(ServerEvent::UserQuestionResolved {
            call_id: call_id.to_string(),
        });
        Ok(())
    }

    pub async fn stop(&self) -> Result<()> {
        {
            let mut rt = self.runtime.lock().await;
            if let Some(tx) = &rt.cancel_tx {
                let _ = tx.send(true);
            }
            for (call_id, entry) in rt.pending_approvals.drain() {
                let _ = entry.tx.send(ApprovalDecision {
                    approved: false,
                    note: Some("Aborted by user".to_string()),
                });
                self.emit(ServerEvent::ConfirmationResolved {
                    call_id,
                    approved: false,
                });
            }
            for (call_id, entry) in rt.pending_questions.drain() {
                let _ = entry.tx.send(QuestionAnswerSubmission {
                    answers: HashMap::new(),
                    skipped: true,
                });
                self.emit(ServerEvent::UserQuestionResolved { call_id });
            }
        }
        let _ = self.browser.stop_generation().await;
        Ok(())
    }

    /// Force-collects whatever reply is currently present on the active Gemini tab
    /// and unlocks the agent state back to `Idle`.
    pub async fn force_collect_latest(&self) -> Result<Option<crate::store::MessageRecord>> {
        let extracted = self.browser.extract_latest_response().await?;
        let sid = self.active_session_id().await;
        let _ = self.stop().await;
        let trimmed = extracted.text.trim().to_string();
        let thoughts = extracted.thoughts.trim().to_string();
        if trimmed.is_empty() && thoughts.is_empty() {
            self.set_state(&sid, AgentState::Idle, 0, None).await;
            return Ok(None);
        }
        let parsed = parse_response(&trimmed);
        let content = if !parsed.prose.is_empty() {
            parsed.prose
        } else {
            trimmed
        };
        let msg = self.store.add_message_with_thoughts(
            &sid,
            "assistant",
            &content,
            false,
            None,
            if thoughts.is_empty() {
                None
            } else {
                Some(thoughts)
            },
        )?;
        self.emit(ServerEvent::MessageAdded {
            message: msg.clone(),
        });
        self.set_state(&sid, AgentState::Idle, 0, None).await;
        Ok(Some(msg))
    }

    /// Re-runs the most recently submitted prompt on the active session.
    pub async fn retry_last_prompt(&self) -> Result<Option<QueuedMessage>> {
        let last = {
            let rt = self.runtime.lock().await;
            rt.last_prompt.clone()
        };
        let (sid, prompt, attachments) = match last {
            Some(v) => v,
            None => {
                let sid = self.active_session_id().await;
                let msgs = self.store.list_messages(&sid, false).unwrap_or_default();
                let last_user = msgs
                    .into_iter()
                    .rev()
                    .find(|m| m.role == "user")
                    .ok_or_else(|| anyhow!("No previous user prompt available to retry"))?;
                (sid, last_user.content, Vec::new())
            }
        };
        let _ = self.stop().await;
        {
            let mut rt = self.runtime.lock().await;
            rt.running = false;
            rt.cancel_tx = None;
        }
        self.submit_prompt(sid, prompt, attachments).await
    }

    pub async fn list_queue(&self, session_id: Option<&str>) -> Vec<QueuedMessage> {
        let rt = self.runtime.lock().await;
        let filter_sid = session_id.filter(|s| !s.trim().is_empty()).or_else(|| {
            if rt.active_session_id.is_empty() {
                None
            } else {
                Some(rt.active_session_id.as_str())
            }
        });
        rt.queued_messages
            .iter()
            .filter(|q| filter_sid.is_none_or(|sid| q.session_id == sid))
            .cloned()
            .collect()
    }

    pub async fn remove_queued_message(
        &self,
        id: &str,
        session_id: Option<&str>,
    ) -> Result<Vec<QueuedMessage>> {
        let (sid, queue, removed) = {
            let mut rt = self.runtime.lock().await;
            let target_pos = rt.queued_messages.iter().position(|q| {
                q.id == id
                    && session_id
                        .filter(|s| !s.trim().is_empty())
                        .is_none_or(|sid| q.session_id == sid)
            });
            if let Some(pos) = target_pos {
                let removed_item = rt.queued_messages.remove(pos).expect("valid queue index");
                let item_sid = removed_item.session_id;
                let remaining = rt
                    .queued_messages
                    .iter()
                    .filter(|q| q.session_id == item_sid)
                    .cloned()
                    .collect::<Vec<_>>();
                (item_sid, remaining, true)
            } else {
                (rt.active_session_id.clone(), Vec::new(), false)
            }
        };
        if !removed {
            return Err(anyhow!("Queued message '{id}' not found"));
        }
        self.emit(ServerEvent::QueueUpdated {
            session_id: sid,
            queue: queue.clone(),
        });
        Ok(queue)
    }

    pub async fn clear_queue(&self, session_id: Option<&str>) -> Vec<QueuedMessage> {
        let target_sid = {
            let mut rt = self.runtime.lock().await;
            let sid = session_id
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| rt.active_session_id.clone());
            if sid.is_empty() {
                rt.queued_messages.clear();
            } else {
                rt.queued_messages.retain(|q| q.session_id != sid);
            }
            sid
        };
        self.emit(ServerEvent::QueueUpdated {
            session_id: target_sid,
            queue: Vec::new(),
        });
        Vec::new()
    }

    pub async fn submit_prompt(
        &self,
        session_id: String,
        prompt: String,
        attachment_ids: Vec<String>,
    ) -> Result<Option<QueuedMessage>> {
        if prompt.trim().is_empty() && attachment_ids.is_empty() {
            return Err(anyhow!("Prompt cannot be empty"));
        }

        let initial_cancel_rx = {
            let mut rt = self.runtime.lock().await;
            if rt.running {
                let item = QueuedMessage {
                    id: format!("q_{}", &Uuid::new_v4().simple().to_string()[..10]),
                    session_id: session_id.clone(),
                    prompt,
                    attachment_ids,
                    created_at: Utc::now().to_rfc3339(),
                };
                rt.queued_messages.push_back(item.clone());
                let queue: Vec<QueuedMessage> = rt
                    .queued_messages
                    .iter()
                    .filter(|q| q.session_id == session_id)
                    .cloned()
                    .collect();
                drop(rt);
                self.emit(ServerEvent::QueueUpdated { session_id, queue });
                return Ok(Some(item));
            }
            let (tx, rx) = watch::channel(false);
            rt.active_session_id = session_id.clone();
            rt.running = true;
            rt.auto_turn = 0;
            rt.cancel_tx = Some(tx);
            rt.last_prompt = Some((session_id.clone(), prompt.clone(), attachment_ids.clone()));
            rx
        };
        let this = self.clone();
        tokio::spawn(async move {
            let mut current_sid = session_id;
            let mut current_prompt = prompt;
            let mut current_attachments = attachment_ids;
            let mut current_cancel_rx = initial_cancel_rx;

            let mut exit_guard = LoopExitGuard {
                runtime: this.runtime.clone(),
                events_tx: this.events_tx.clone(),
                session_id: current_sid.clone(),
                max_auto_turns: this.max_auto_turns,
                disarmed: false,
            };

            loop {
                exit_guard.session_id = current_sid.clone();
                let run_result = this
                    .execute_loop(
                        current_sid.clone(),
                        current_prompt,
                        current_attachments,
                        current_cancel_rx.clone(),
                    )
                    .await;

                let was_cancelled = *current_cancel_rx.borrow();
                if let Err(e) = run_result {
                    tracing::error!("Agent loop error: {e}");
                    this.emit(ServerEvent::StreamingDelta {
                        session_id: current_sid.clone(),
                        text: String::new(),
                    });
                    this.emit(ServerEvent::ThinkingDelta {
                        session_id: current_sid.clone(),
                        thoughts: String::new(),
                    });
                    this.set_state(&current_sid, AgentState::Error, 0, Some(e.to_string()))
                        .await;
                    this.emit(ServerEvent::Error {
                        session_id: Some(current_sid.clone()),
                        message: e.to_string(),
                    });
                }

                // Drain next queued message for the current session automatically unless user explicitly stopped the run
                let next_job = {
                    let mut rt = this.runtime.lock().await;
                    if !was_cancelled
                        && let Some(pos) = rt
                            .queued_messages
                            .iter()
                            .position(|q| q.session_id == current_sid)
                    {
                        let next_item = rt.queued_messages.remove(pos).expect("valid queue index");
                        let (tx, rx) = watch::channel(false);
                        rt.active_session_id = next_item.session_id.clone();
                        rt.auto_turn = 0;
                        rt.cancel_tx = Some(tx);
                        let remaining: Vec<QueuedMessage> = rt
                            .queued_messages
                            .iter()
                            .filter(|q| q.session_id == next_item.session_id)
                            .cloned()
                            .collect();
                        Some((next_item, rx, remaining))
                    } else {
                        rt.running = false;
                        rt.cancel_tx = None;
                        None
                    }
                };

                if let Some((next_item, next_rx, remaining)) = next_job {
                    this.emit(ServerEvent::QueueUpdated {
                        session_id: next_item.session_id.clone(),
                        queue: remaining,
                    });
                    current_sid = next_item.session_id;
                    current_prompt = next_item.prompt;
                    current_attachments = next_item.attachment_ids;
                    current_cancel_rx = next_rx;
                } else {
                    exit_guard.disarm();
                    break;
                }
            }
        });

        Ok(None)
    }

    /// Runs a prompt synchronously to completion (primarily used by E2E tests and CLI mode).
    pub async fn run_prompt_to_completion(
        &self,
        session_id: String,
        prompt: String,
        attachment_ids: Vec<String>,
    ) -> Result<RunSummary> {
        let cancel_rx = {
            let mut rt = self.runtime.lock().await;
            if rt.running {
                return Err(anyhow!("Agent is already running"));
            }
            let (tx, rx) = watch::channel(false);
            rt.active_session_id = session_id.clone();
            rt.running = true;
            rt.auto_turn = 0;
            rt.cancel_tx = Some(tx);
            rt.last_prompt = Some((session_id.clone(), prompt.clone(), attachment_ids.clone()));
            rx
        };

        let mut exit_guard = LoopExitGuard {
            runtime: self.runtime.clone(),
            events_tx: self.events_tx.clone(),
            session_id: session_id.clone(),
            max_auto_turns: self.max_auto_turns,
            disarmed: false,
        };

        let result = self
            .execute_loop(session_id, prompt, attachment_ids, cancel_rx)
            .await;

        exit_guard.disarm();
        {
            let mut rt = self.runtime.lock().await;
            rt.running = false;
            rt.cancel_tx = None;
        }
        result
    }

    async fn execute_loop(
        &self,
        session_id: String,
        prompt: String,
        attachment_ids: Vec<String>,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<RunSummary> {
        let is_discord_task = self.discord_bridge.enabled
            && crate::integrations::discord_bridge::is_discord_session_prompt(&prompt);
        let ping_handle = if is_discord_task {
            let cfg = self.discord_bridge.clone();
            let sid = session_id.clone();
            let summary: String = prompt.chars().take(120).collect();
            let _ =
                crate::integrations::discord_bridge::send_claim_task(&cfg, &sid, &summary).await;
            let ping_secs = cfg.long_work_ping_secs.max(5);
            Some(tokio::spawn(async move {
                let started = std::time::Instant::now();
                loop {
                    tokio::time::sleep(Duration::from_secs(ping_secs)).await;
                    let payload = crate::integrations::discord_bridge::LongWorkNotifyPayload {
                        session_id: sid.clone(),
                        message: "Still working on Discord task...".to_string(),
                        elapsed_secs: started.elapsed().as_secs(),
                    };
                    let _ =
                        crate::integrations::discord_bridge::send_long_work_ping(&cfg, &payload)
                            .await;
                }
            }))
        } else {
            None
        };

        let res = self
            .execute_loop_inner(session_id.clone(), prompt, attachment_ids, cancel_rx)
            .await;

        if let Some(handle) = ping_handle {
            handle.abort();
        }
        if is_discord_task {
            let summary = match &res {
                Ok(run) => {
                    if run.final_prose.trim().is_empty() {
                        format!(
                            "Completed ({:?}, {} turn(s))",
                            run.final_state, run.turns_executed
                        )
                    } else {
                        run.final_prose.chars().take(240).collect()
                    }
                }
                Err(e) => format!("Error: {e}"),
            };
            let _ = crate::integrations::discord_bridge::send_complete_task(
                &self.discord_bridge,
                &session_id,
                &summary,
            )
            .await;
        }
        res
    }

    async fn execute_loop_inner(
        &self,
        session_id: String,
        prompt: String,
        attachment_ids: Vec<String>,
        cancel_rx: watch::Receiver<bool>,
    ) -> Result<RunSummary> {
        let mut session = self
            .store
            .get_session(&session_id)?
            .ok_or_else(|| anyhow!("Session {session_id} not found"))?;
        let workspace_root = PathBuf::from(&session.workspace_root);

        let is_first_turn = session.turn_count == 0;

        // Auto-title fresh sessions from first user prompt
        if is_first_turn && session.title == "New Agent Chat" {
            let title: String = prompt
                .lines()
                .next()
                .unwrap_or("Agent Chat")
                .trim()
                .chars()
                .take(52)
                .collect();
            if !title.is_empty() {
                let _ = self.store.update_session_title(&session.id, &title);
                session.title = title;
                self.emit(ServerEvent::SessionUpdated {
                    session: session.clone(),
                });
            }
        }

        // Resolve user uploaded attachments + @file auto-attachments (SHA-256 deduped)
        let mut outbound_attachments: Vec<PathBuf> = Vec::new();
        let mut attachment_metas: Vec<AttachmentMeta> = Vec::new();
        let mut seen_hashes: std::collections::HashSet<String> = std::collections::HashSet::new();
        for aid in &attachment_ids {
            if let Ok(Some(art)) = self.store.get_artifact(aid) {
                let p = PathBuf::from(&art.stored_path);
                if p.is_file() {
                    outbound_attachments.push(p);
                    attachment_metas.push(AttachmentMeta {
                        id: art.id,
                        name: art.name,
                        size_bytes: art.size_bytes,
                        mime_type: art.mime_type,
                    });
                }
            }
        }
        for auto in crate::tools::auto_attach::resolve_auto_attachments(
            &workspace_root,
            &prompt,
            &mut seen_hashes,
            2 * 1024 * 1024,
        ) {
            outbound_attachments.push(auto.abs_path);
            attachment_metas.push(AttachmentMeta {
                id: format!("auto-{}", &auto.sha256[..12]),
                name: auto.rel_path,
                size_bytes: auto.size_bytes as i64,
                mime_type: "text/plain".to_string(),
            });
        }
        let attachments_json = if attachment_metas.is_empty() {
            None
        } else {
            serde_json::to_string(&attachment_metas).ok()
        };

        // Store clean user prompt
        let user_msg =
            self.store
                .add_message(&session.id, "user", &prompt, false, attachments_json)?;
        self.emit(ServerEvent::MessageAdded { message: user_msg });

        // Prepend system bootstrap on Turn 1 (stored as internal for Raw Protocol view)
        let mut outbound_text = if is_first_turn {
            let bootstrapped = self
                .build_bootstrapped_prompt(&session, &workspace_root, &prompt)
                .await;
            let raw_msg = self.store.add_message(
                &session.id,
                "system_bootstrap",
                &bootstrapped,
                true,
                None,
            )?;
            self.emit(ServerEvent::MessageAdded { message: raw_msg });
            bootstrapped
        } else {
            prompt.clone()
        };

        let mut auto_turn: usize = 0;
        let mut final_prose = String::new();
        let mut consecutive_same_error: Option<(String, usize)> = None;
        let mut consecutive_parse_only_errors: usize = 0;
        let mut pending_inline_fallback: Option<String> = None;

        loop {
            if *cancel_rx.borrow() {
                self.set_state(
                    &session.id,
                    AgentState::Paused,
                    auto_turn,
                    Some("Stopped by user".to_string()),
                )
                .await;
                return Ok(RunSummary {
                    turns_executed: auto_turn,
                    final_state: AgentState::Paused,
                    final_prose,
                });
            }

            let wait_state = if auto_turn == 0 {
                AgentState::WaitingForGemini
            } else {
                AgentState::AutoReplying
            };
            self.set_state(&session.id, wait_state, auto_turn, None)
                .await;

            // Reconcile browser tab readiness & URL with this session before sending the user prompt
            if auto_turn == 0
                && let Ok(Some(tab)) = self
                    .browser
                    .wait_for_ready_tab(Duration::from_secs(10))
                    .await
                && !tab.needs_login
                && !tab.rate_limited
            {
                let expected_url = session.gemini_chat_url.as_deref();
                let expected_id = expected_url.and_then(crate::browser::extract_gemini_chat_id);
                let tab_id = crate::browser::extract_gemini_chat_id(&tab.url);

                if let (Some(exp_url), Some(exp_id)) = (expected_url, expected_id.as_deref()) {
                    if !crate::browser::is_auth_or_internal_url(&tab.url)
                        && tab_id.as_deref() != Some(exp_id)
                    {
                        tracing::info!(
                            "Resyncing Gemini tab ({}) -> bound session chat ({})",
                            tab.url,
                            exp_url
                        );
                        if self.browser.navigate(exp_url).await.is_ok() {
                            let _ = self
                                .browser
                                .wait_for_ready_tab(Duration::from_secs(12))
                                .await;
                        }
                    }
                } else if (is_first_turn && tab_id.is_some())
                    || tab_id.as_deref().is_some_and(|tid| {
                        self.store
                            .find_session_id_by_chat_id(tid, &session.id)
                            .ok()
                            .flatten()
                            .is_some()
                    })
                {
                    tracing::info!(
                        "Starting fresh Gemini chat for session {} (leaving {})",
                        session.id,
                        tab.url
                    );
                    if self.browser.new_chat().await.is_ok() {
                        let _ = self
                            .browser
                            .wait_for_ready_tab(Duration::from_secs(12))
                            .await;
                    }
                    if !is_first_turn {
                        let bootstrapped = self
                            .build_bootstrapped_prompt(&session, &workspace_root, &prompt)
                            .await;
                        let raw_msg = self.store.add_message(
                            &session.id,
                            "system_bootstrap",
                            &bootstrapped,
                            true,
                            None,
                        )?;
                        self.emit(ServerEvent::MessageAdded { message: raw_msg });
                        outbound_text = bootstrapped;
                    }
                } else if !is_first_turn
                    && expected_id.is_none()
                    && tab.response_count == 0
                    && crate::browser::is_bare_gemini_app_url(&tab.url)
                {
                    let bootstrapped = self
                        .build_bootstrapped_prompt(&session, &workspace_root, &prompt)
                        .await;
                    let raw_msg = self.store.add_message(
                        &session.id,
                        "system_bootstrap",
                        &bootstrapped,
                        true,
                        None,
                    )?;
                    self.emit(ServerEvent::MessageAdded { message: raw_msg });
                    outbound_text = bootstrapped;
                }
            }

            // Send prompt + attachments to Gemini via CDP.
            // Large [TOOL_RESULTS] payloads are transported via an auto-deleting temp .md upload with inline fallback.
            let prev_count = if let Some(inline_fallback) = pending_inline_fallback.take() {
                let tmp_dir = self.data_dir.join("tmp");
                let session_short: String = session
                    .id
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .take(8)
                    .collect();
                let short_id = if session_short.is_empty() {
                    "sess".to_string()
                } else {
                    session_short
                };
                let nonce: String = uuid::Uuid::new_v4()
                    .simple()
                    .to_string()
                    .chars()
                    .take(6)
                    .collect();
                let file_name = format!("turn_{short_id}_{auto_turn}_{nonce}.md");
                let temp_path = tmp_dir.join(&file_name);

                let mut temp_guard = if std::fs::create_dir_all(&tmp_dir).is_ok()
                    && std::fs::write(&temp_path, &outbound_text).is_ok()
                {
                    Some(TempPayloadGuard::new(temp_path.clone()))
                } else {
                    None
                };

                if temp_guard.is_some() {
                    let mut upload_attachments = outbound_attachments.clone();
                    upload_attachments.push(temp_path);
                    let stub = format!(
                        "[TOOL_RESULTS attached as {file_name} — read the attached .md file in full and continue with the next tool call or final answer.]"
                    );
                    let upload_res = self.browser.send_message(&stub, &upload_attachments).await;
                    if let Some(mut guard) = temp_guard.take() {
                        guard.cleanup();
                    }
                    match upload_res {
                        Ok(c) => c,
                        Err(e) => {
                            let snap = self.browser.snapshot().await;
                            let is_auth_or_limit =
                                matches!(
                                    snap.status,
                                    BrowserStatus::NeedsLogin | BrowserStatus::RateLimited(_)
                                ) || e.to_string().contains("Google Sign-In required")
                                    || e.to_string().contains("Gemini rate limit");
                            if is_auth_or_limit {
                                self.record_cooldown_if_rate_limited(&session, &snap);
                                self.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                                return Err(e);
                            }
                            tracing::warn!(
                                "Temp .md tool-result upload failed ({e}); falling back to atomic paste"
                            );
                            outbound_text = inline_fallback;
                            match self
                                .browser
                                .send_message(&outbound_text, &outbound_attachments)
                                .await
                            {
                                Ok(c) => c,
                                Err(fallback_err) => {
                                    let snap = self.browser.snapshot().await;
                                    self.record_cooldown_if_rate_limited(&session, &snap);
                                    self.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                                    return Err(fallback_err);
                                }
                            }
                        }
                    }
                } else {
                    outbound_text = inline_fallback;
                    match self
                        .browser
                        .send_message(&outbound_text, &outbound_attachments)
                        .await
                    {
                        Ok(c) => c,
                        Err(e) => {
                            let snap = self.browser.snapshot().await;
                            self.record_cooldown_if_rate_limited(&session, &snap);
                            self.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                            return Err(e);
                        }
                    }
                }
            } else {
                match self
                    .browser
                    .send_message(&outbound_text, &outbound_attachments)
                    .await
                {
                    Ok(c) => c,
                    Err(e) => {
                        let snap = self.browser.snapshot().await;
                        self.record_cooldown_if_rate_limited(&session, &snap);
                        self.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                        return Err(e);
                    }
                }
            };

            // Stream thoughts + answer until completion (with 1 automatic retry on transient CDP or empty reply)
            let mut collect_attempt = 0u8;
            let turn_output = loop {
                let this_for_stream = self.clone();
                let sid_for_stream = session.id.clone();
                let this_for_thought = self.clone();
                let sid_for_thought = session.id.clone();
                let res = self
                    .browser
                    .wait_for_response_full(
                        prev_count,
                        move |partial| {
                            this_for_stream.emit(ServerEvent::StreamingDelta {
                                session_id: sid_for_stream.clone(),
                                text: partial,
                            });
                        },
                        move |thought_partial| {
                            this_for_thought.emit(ServerEvent::ThinkingDelta {
                                session_id: sid_for_thought.clone(),
                                thoughts: thought_partial,
                            });
                        },
                        cancel_rx.clone(),
                    )
                    .await;
                match res {
                    Ok(r) if !r.text.trim().is_empty() || !r.thoughts.trim().is_empty() => {
                        break r;
                    }
                    Ok(r) if collect_attempt == 0 && !*cancel_rx.borrow() => {
                        collect_attempt += 1;
                        tracing::warn!(
                            "Empty Gemini reply captured; retrying response extraction once"
                        );
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        if let Ok(fresh) = self.browser.extract_latest_response().await
                            && (!fresh.text.trim().is_empty() || !fresh.thoughts.trim().is_empty())
                        {
                            break fresh;
                        }
                        if !r.text.trim().is_empty() {
                            break r;
                        }
                        continue;
                    }
                    Ok(r) => break r,
                    Err(e) => {
                        let err_s = e.to_string();
                        let is_transient = err_s.contains("Execution context was destroyed")
                            || err_s.contains("Cannot find context")
                            || err_s.contains("CDP response channel dropped")
                            || err_s.contains("CDP WebSocket connection closed");
                        if is_transient && collect_attempt == 0 && !*cancel_rx.borrow() {
                            collect_attempt += 1;
                            tracing::warn!(
                                "Transient browser error during wait ({err_s}); retrying once"
                            );
                            tokio::time::sleep(Duration::from_millis(700)).await;
                            continue;
                        }
                        let snap = self.browser.snapshot().await;
                        self.record_cooldown_if_rate_limited(&session, &snap);
                        self.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                        if *cancel_rx.borrow() {
                            self.set_state(
                                &session.id,
                                AgentState::Paused,
                                auto_turn,
                                Some("Stopped by user".to_string()),
                            )
                            .await;
                            return Ok(RunSummary {
                                turns_executed: auto_turn,
                                final_state: AgentState::Paused,
                                final_prose,
                            });
                        }
                        return Err(e);
                    }
                }
            };

            let raw_response = turn_output.text;
            let raw_thoughts = turn_output.thoughts;

            // Clear streaming & live thinking indicators
            self.emit(ServerEvent::StreamingDelta {
                session_id: session.id.clone(),
                text: String::new(),
            });
            self.emit(ServerEvent::ThinkingDelta {
                session_id: session.id.clone(),
                thoughts: String::new(),
            });

            // Record quota event & broadcast updated summary
            {
                let snap = self.browser.snapshot().await;
                let model_label = if !snap.active_model.trim().is_empty() {
                    snap.active_model.clone()
                } else {
                    session
                        .model_name
                        .clone()
                        .unwrap_or_else(|| "Gemini Web".to_string())
                };
                let tier = self.resolve_active_tier(&session, &model_label);
                let kind = if auto_turn == 0 { "user" } else { "tool_loop" };
                let out_chars = raw_response.len() + raw_thoughts.len();
                let _ = self.store.record_quota_event(
                    Some(&session.id),
                    tier,
                    Some(&model_label),
                    kind,
                    outbound_text.len(),
                    out_chars,
                );
                if let Ok(quota) = self.store.get_quota_summary_for_account(
                    Some(&session.id),
                    tier,
                    &snap.account_name,
                ) {
                    self.emit(ServerEvent::QuotaUpdated { quota });
                }
            }

            // Persist chat URL (critical after Turn 1 when /app becomes /app/<id>)
            let mut resolved_url = self.browser.get_current_url().await;
            if session
                .gemini_chat_url
                .as_deref()
                .and_then(crate::browser::extract_gemini_chat_id)
                .is_none()
                && resolved_url
                    .as_deref()
                    .is_some_and(crate::browser::is_bare_gemini_app_url)
            {
                for _ in 0..10 {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let candidate = self.browser.get_current_url().await;
                    if candidate
                        .as_deref()
                        .and_then(crate::browser::extract_gemini_chat_id)
                        .is_some()
                    {
                        resolved_url = candidate;
                        break;
                    }
                }
            }
            if let Some(current_url) = resolved_url
                && !crate::browser::is_auth_or_internal_url(&current_url)
                && !crate::browser::is_bare_gemini_app_url(&current_url)
                && session.gemini_chat_url.as_deref() != Some(current_url.as_str())
            {
                let collision =
                    crate::browser::extract_gemini_chat_id(&current_url).and_then(|cid| {
                        self.store
                            .find_session_id_by_chat_id(&cid, &session.id)
                            .ok()
                            .flatten()
                    });
                if let Some(other_sid) = collision {
                    tracing::warn!(
                        "Refusing to bind session {} to {} because it already belongs to session {}",
                        session.id,
                        current_url,
                        other_sid
                    );
                } else {
                    let _ = self.store.update_session_url(&session.id, &current_url);
                    session.gemini_chat_url = Some(current_url);
                }
            }
            if let Ok(tc) = self.store.increment_session_turn(&session.id) {
                session.turn_count = tc;
            }
            self.emit(ServerEvent::SessionUpdated {
                session: session.clone(),
            });

            // Record raw assistant response for Raw Protocol tab
            let raw_asst = self.store.add_message_with_thoughts(
                &session.id,
                "assistant_raw",
                &raw_response,
                true,
                None,
                Some(raw_thoughts.clone()),
            )?;
            self.emit(ServerEvent::MessageAdded { message: raw_asst });

            // Parse prose and structured tool calls (thoughts remain strictly excluded from tool parser)
            let parsed = parse_response(&raw_response);
            if !parsed.prose.is_empty() || !raw_thoughts.trim().is_empty() {
                if !parsed.prose.is_empty() {
                    final_prose = parsed.prose.clone();
                }
                let visible_msg = self.store.add_message_with_thoughts(
                    &session.id,
                    "assistant",
                    &parsed.prose,
                    false,
                    None,
                    Some(raw_thoughts),
                )?;
                self.emit(ServerEvent::MessageAdded {
                    message: visible_msg,
                });
            }

            // If Gemini emitted no tool calls and no parse errors, turn is complete!
            if parsed.tool_calls.is_empty() && parsed.parse_errors.is_empty() {
                self.set_state(&session.id, AgentState::Idle, auto_turn, None)
                    .await;
                return Ok(RunSummary {
                    turns_executed: auto_turn + 1,
                    final_state: AgentState::Idle,
                    final_prose,
                });
            }

            if parsed.tool_calls.is_empty() && !parsed.parse_errors.is_empty() {
                consecutive_parse_only_errors += 1;
                if consecutive_parse_only_errors >= 3 {
                    let msg = "Paused: Gemini produced malformed tool JSON 3 times in a row. Check Raw Protocol or send guidance to continue.".to_string();
                    let notice =
                        self.store
                            .add_message(&session.id, "system", &msg, false, None)?;
                    self.emit(ServerEvent::MessageAdded { message: notice });
                    self.set_state(&session.id, AgentState::Paused, auto_turn + 1, Some(msg))
                        .await;
                    return Ok(RunSummary {
                        turns_executed: auto_turn + 1,
                        final_state: AgentState::Paused,
                        final_prose,
                    });
                }
            } else {
                consecutive_parse_only_errors = 0;
            }

            // Enforce max_auto_turns circuit breaker
            if auto_turn >= self.max_auto_turns {
                let msg = format!(
                    "Paused after reaching max_auto_turns ({}). Send a follow-up message to continue.",
                    self.max_auto_turns
                );
                let notice = self
                    .store
                    .add_message(&session.id, "system", &msg, false, None)?;
                self.emit(ServerEvent::MessageAdded { message: notice });
                self.set_state(&session.id, AgentState::Paused, auto_turn, Some(msg))
                    .await;
                return Ok(RunSummary {
                    turns_executed: auto_turn,
                    final_state: AgentState::Paused,
                    final_prose,
                });
            }

            // Execute parsed tool calls (parallelize pure read-only batches; run others sequentially)
            self.set_state(&session.id, AgentState::ExecutingTools, auto_turn + 1, None)
                .await;

            let mut results: Vec<ToolResultEnvelope> = Vec::new();
            let mut next_attachments: Vec<PathBuf> = Vec::new();
            let mut attached_display_names: Vec<String> = Vec::new();
            let mut prior_mutating_blocked = false;
            let mut repeated_error_paused = false;

            let batch_mode = self.safety_mode().await;
            let batch_allow_self_edit = self.allow_self_edit().await;
            let is_parallel_read_only_batch = parsed.tool_calls.len() > 1
                && parsed.tool_calls.iter().all(|c| {
                    matches!(
                        c.kind,
                        ToolKind::ReadFile { .. }
                            | ToolKind::FileOutline { .. }
                            | ToolKind::GitStatus { .. }
                            | ToolKind::GitDiff { .. }
                            | ToolKind::ListDir { .. }
                            | ToolKind::SearchFiles { .. }
                    ) && !evaluate_safety_with_policy(
                        c,
                        &workspace_root,
                        batch_mode,
                        batch_allow_self_edit,
                    )
                    .requires_approval()
                });

            if is_parallel_read_only_batch {
                let mut started_recs: Vec<ToolExecutionRecord> =
                    Vec::with_capacity(parsed.tool_calls.len());
                for call in &parsed.tool_calls {
                    let exec_rec = ToolExecutionRecord {
                        id: call.call_id.clone(),
                        session_id: session.id.clone(),
                        turn_number: (auto_turn + 1) as i64,
                        tool_name: call.kind.name().to_string(),
                        args_json: call.raw_json.clone(),
                        dangerous: call.dangerous,
                        danger_reason: call.danger_reason.clone(),
                        status: "running".to_string(),
                        summary: None,
                        output: None,
                        log_path: None,
                        diff: None,
                        snapshot_id: None,
                        exit_code: None,
                        created_at: Utc::now().to_rfc3339(),
                        finished_at: None,
                    };
                    let _ = self.store.insert_tool_execution(&exec_rec);
                    self.emit(ServerEvent::ToolCallStarted {
                        execution: exec_rec.clone(),
                    });
                    started_recs.push(exec_rec);
                }

                let futs = parsed.tool_calls.iter().map(|call| {
                    let ev_this = self.clone();
                    let ev_emit = self.clone();
                    let ev_sid = session.id.clone();
                    let ev_emit_sid = session.id.clone();
                    let ev_cid = call.call_id.clone();
                    let ws = workspace_root.clone();
                    let cancel_clone = cancel_rx.clone();
                    async move {
                        let outcome = ev_this
                            .executor
                            .execute(
                                &ev_sid,
                                &ws,
                                call,
                                move |chunk| {
                                    ev_emit.emit(ServerEvent::ToolOutputChunk {
                                        session_id: ev_emit_sid.clone(),
                                        call_id: ev_cid.clone(),
                                        chunk,
                                    });
                                },
                                cancel_clone,
                            )
                            .await;
                        (call, outcome)
                    }
                });

                let outcomes = join_all(futs).await;
                let mut any_failed = false;
                for (mut exec_rec, (call, outcome)) in started_recs.into_iter().zip(outcomes) {
                    let _ = self.store.update_tool_execution(
                        &exec_rec.id,
                        &outcome.status,
                        Some(&outcome.summary),
                        Some(&outcome.output),
                        outcome.log_path.as_deref(),
                        outcome.diff.as_deref(),
                        outcome.snapshot_id.as_deref(),
                        outcome.exit_code,
                    );
                    exec_rec.status = outcome.status.clone();
                    exec_rec.summary = Some(outcome.summary.clone());
                    exec_rec.output = Some(outcome.output.clone());
                    exec_rec.log_path = outcome.log_path.clone();
                    exec_rec.diff = outcome.diff.clone();
                    exec_rec.snapshot_id = outcome.snapshot_id.clone();
                    exec_rec.exit_code = outcome.exit_code;
                    exec_rec.finished_at = Some(Utc::now().to_rfc3339());
                    self.emit(ServerEvent::ToolCallFinished {
                        execution: exec_rec,
                    });
                    if outcome.status == "failed" {
                        any_failed = true;
                        let sig = format!("{}:{}", call.kind.name(), call.raw_json);
                        match &mut consecutive_same_error {
                            Some((prev_sig, count)) if *prev_sig == sig => {
                                *count += 1;
                                if *count >= 3 {
                                    repeated_error_paused = true;
                                }
                            }
                            _ => {
                                consecutive_same_error = Some((sig, 1));
                            }
                        }
                    }
                    results.push(ToolResultEnvelope {
                        call_id: call.call_id.clone(),
                        tool_name: call.kind.name().to_string(),
                        status: outcome.status,
                        exit_code: outcome.exit_code,
                        summary: outcome.summary,
                        output: outcome.output,
                        log_path: outcome.log_path,
                    });
                }
                if !any_failed {
                    consecutive_same_error = None;
                }
                if *cancel_rx.borrow() {
                    self.set_state(&session.id, AgentState::Idle, auto_turn + 1, None)
                        .await;
                    return Ok(RunSummary {
                        turns_executed: auto_turn + 1,
                        final_state: AgentState::Idle,
                        final_prose,
                    });
                }
            } else {
                for call in &parsed.tool_calls {
                    if *cancel_rx.borrow() {
                        break;
                    }

                    let mode = self.safety_mode().await;
                    let allow_self_edit = self.allow_self_edit().await;
                    let safety =
                        evaluate_safety_with_policy(call, &workspace_root, mode, allow_self_edit);
                    let needs_approval = safety.requires_approval();

                    let mut exec_rec = ToolExecutionRecord {
                        id: call.call_id.clone(),
                        session_id: session.id.clone(),
                        turn_number: (auto_turn + 1) as i64,
                        tool_name: call.kind.name().to_string(),
                        args_json: call.raw_json.clone(),
                        status: if prior_mutating_blocked {
                            "skipped".to_string()
                        } else if needs_approval {
                            "awaiting_approval".to_string()
                        } else {
                            "running".to_string()
                        },
                        dangerous: call.dangerous || needs_approval,
                        danger_reason: if needs_approval {
                            Some(safety.reasons().join("; "))
                        } else {
                            call.danger_reason.clone()
                        },
                        summary: None,
                        output: None,
                        log_path: None,
                        diff: None,
                        snapshot_id: None,
                        exit_code: None,
                        created_at: Utc::now().to_rfc3339(),
                        finished_at: None,
                    };
                    let _ = self.store.insert_tool_execution(&exec_rec);
                    self.emit(ServerEvent::ToolCallStarted {
                        execution: exec_rec.clone(),
                    });

                    // Skip remaining calls in this turn if an earlier mutating call failed or was denied
                    if prior_mutating_blocked {
                        let msg = "Skipped because an earlier mutating tool call in this turn failed or was denied by the user.".to_string();
                        let _ = self.store.update_tool_execution(
                            &exec_rec.id,
                            "skipped",
                            Some("Skipped due to prior failure/denial"),
                            Some(&msg),
                            None,
                            None,
                            None,
                            None,
                        );
                        exec_rec.status = "skipped".to_string();
                        exec_rec.summary = Some("Skipped due to prior failure/denial".to_string());
                        exec_rec.output = Some(msg.clone());
                        exec_rec.finished_at = Some(Utc::now().to_rfc3339());
                        self.emit(ServerEvent::ToolCallFinished {
                            execution: exec_rec,
                        });
                        results.push(ToolResultEnvelope {
                            call_id: call.call_id.clone(),
                            tool_name: call.kind.name().to_string(),
                            status: "skipped".to_string(),
                            exit_code: None,
                            summary: "Skipped due to prior error/denial".to_string(),
                            output: msg,
                            log_path: None,
                        });
                        continue;
                    }

                    // Interactive Antigravity-style user question card
                    if let ToolKind::AskUser { title, questions } = &call.kind {
                        let card_title = title
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| "Question from Agent".to_string());
                        self.set_state(
                            &session.id,
                            AgentState::AwaitingApproval,
                            auto_turn + 1,
                            Some(card_title.clone()),
                        )
                        .await;

                        let (tx, rx) = oneshot::channel();
                        let pending_q = PendingQuestion {
                            call_id: call.call_id.clone(),
                            session_id: session.id.clone(),
                            title: card_title,
                            questions: questions.clone(),
                        };
                        {
                            let mut rt = self.runtime.lock().await;
                            rt.pending_questions.insert(
                                call.call_id.clone(),
                                PendingQuestionEntry {
                                    info: pending_q.clone(),
                                    tx,
                                },
                            );
                        }
                        self.emit(ServerEvent::UserQuestionRequired {
                            question: pending_q,
                        });

                        let submission = match rx.await {
                            Ok(s) => s,
                            Err(_) => QuestionAnswerSubmission {
                                answers: HashMap::new(),
                                skipped: true,
                            },
                        };

                        let formatted_answers = if submission.skipped {
                            "User skipped the question prompt — proceed with your best judgment."
                                .to_string()
                        } else if submission.answers.is_empty() {
                            "User submitted without selecting options.".to_string()
                        } else {
                            let mut lines = Vec::new();
                            for q in questions {
                                if let Some(vals) = submission.answers.get(&q.id) {
                                    let cleaned: Vec<&str> = vals
                                        .iter()
                                        .map(|v| v.trim())
                                        .filter(|v| !v.is_empty())
                                        .collect();
                                    if !cleaned.is_empty() {
                                        lines.push(format!(
                                            "- {} ({}): {}",
                                            q.prompt,
                                            q.id,
                                            cleaned.join(", ")
                                        ));
                                    }
                                }
                            }
                            for (k, vals) in &submission.answers {
                                if !questions.iter().any(|q| &q.id == k) {
                                    let cleaned: Vec<&str> = vals
                                        .iter()
                                        .map(|v| v.trim())
                                        .filter(|v| !v.is_empty())
                                        .collect();
                                    if !cleaned.is_empty() {
                                        lines.push(format!("- {}: {}", k, cleaned.join(", ")));
                                    }
                                }
                            }
                            if lines.is_empty() {
                                "User submitted without selecting options.".to_string()
                            } else {
                                format!("[USER_ANSWERS]\n{}", lines.join("\n"))
                            }
                        };

                        let summary = if submission.skipped {
                            "Question skipped by user".to_string()
                        } else {
                            "Answered by user".to_string()
                        };
                        let _ = self.store.update_tool_execution(
                            &exec_rec.id,
                            "succeeded",
                            Some(&summary),
                            Some(&formatted_answers),
                            None,
                            None,
                            None,
                            None,
                        );
                        exec_rec.status = "succeeded".to_string();
                        exec_rec.summary = Some(summary.clone());
                        exec_rec.output = Some(formatted_answers.clone());
                        exec_rec.finished_at = Some(Utc::now().to_rfc3339());
                        self.emit(ServerEvent::ToolCallFinished {
                            execution: exec_rec,
                        });
                        results.push(ToolResultEnvelope {
                            call_id: call.call_id.clone(),
                            tool_name: call.kind.name().to_string(),
                            status: "succeeded".to_string(),
                            exit_code: None,
                            summary,
                            output: formatted_answers,
                            log_path: None,
                        });
                        self.set_state(
                            &session.id,
                            AgentState::ExecutingTools,
                            auto_turn + 1,
                            None,
                        )
                        .await;
                        continue;
                    }

                    // Multi-agent secondary-tab subagent orchestration
                    if let ToolKind::InvokeSubagent {
                        role,
                        prompt,
                        model,
                    } = &call.kind
                    {
                        let sub_res = self
                            .browser
                            .run_subagent_tab(role, prompt, model.as_deref(), cancel_rx.clone())
                            .await;
                        let (status, summary, output) = match sub_res {
                            Ok(turn) => (
                                "succeeded".to_string(),
                                format!("Subagent ({role}) completed ({} chars)", turn.text.len()),
                                turn.text,
                            ),
                            Err(e) => (
                                "failed".to_string(),
                                format!("Subagent ({role}) failed"),
                                e.to_string(),
                            ),
                        };
                        let _ = self.store.update_tool_execution(
                            &exec_rec.id,
                            &status,
                            Some(&summary),
                            Some(&output),
                            None,
                            None,
                            None,
                            None,
                        );
                        exec_rec.status = status.clone();
                        exec_rec.summary = Some(summary.clone());
                        exec_rec.output = Some(output.clone());
                        exec_rec.finished_at = Some(Utc::now().to_rfc3339());
                        self.emit(ServerEvent::ToolCallFinished {
                            execution: exec_rec,
                        });
                        results.push(ToolResultEnvelope {
                            call_id: call.call_id.clone(),
                            tool_name: call.kind.name().to_string(),
                            status,
                            exit_code: None,
                            summary,
                            output,
                            log_path: None,
                        });
                        continue;
                    }

                    // Hybrid danger confirmation gate
                    if let SafetyDecision::RequireApproval { reasons } = safety {
                        self.set_state(
                            &session.id,
                            AgentState::AwaitingApproval,
                            auto_turn + 1,
                            Some(format!("Awaiting approval for {}", call.kind.name())),
                        )
                        .await;

                        let (tx, rx) = oneshot::channel();
                        let approval = PendingApproval {
                            call_id: call.call_id.clone(),
                            session_id: session.id.clone(),
                            tool_name: call.kind.name().to_string(),
                            args_json: call.raw_json.clone(),
                            reasons: reasons.clone(),
                        };
                        {
                            let mut rt = self.runtime.lock().await;
                            rt.pending_approvals.insert(
                                call.call_id.clone(),
                                PendingEntry {
                                    info: approval.clone(),
                                    tx,
                                },
                            );
                        }
                        self.emit(ServerEvent::ConfirmationRequired { approval });

                        let decision = match rx.await {
                            Ok(d) => d,
                            Err(_) => ApprovalDecision {
                                approved: false,
                                note: Some("Approval channel cancelled".to_string()),
                            },
                        };

                        if !decision.approved {
                            let note_str = decision
                                .note
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .map(|s| format!(" User note: {s}"))
                                .unwrap_or_default();
                            let deny_out = format!(
                                "User denied execution of {}.{}",
                                call.kind.name(),
                                note_str
                            );
                            let _ = self.store.update_tool_execution(
                                &exec_rec.id,
                                "denied",
                                Some("Denied by user"),
                                Some(&deny_out),
                                None,
                                None,
                                None,
                                None,
                            );
                            exec_rec.status = "denied".to_string();
                            exec_rec.summary = Some("Denied by user".to_string());
                            exec_rec.output = Some(deny_out.clone());
                            exec_rec.finished_at = Some(Utc::now().to_rfc3339());
                            self.emit(ServerEvent::ToolCallFinished {
                                execution: exec_rec,
                            });
                            results.push(ToolResultEnvelope {
                                call_id: call.call_id.clone(),
                                tool_name: call.kind.name().to_string(),
                                status: "denied".to_string(),
                                exit_code: None,
                                summary: "Denied by user".to_string(),
                                output: deny_out,
                                log_path: None,
                            });
                            prior_mutating_blocked = true;
                            continue;
                        }

                        // Approved: transition back to ExecutingTools
                        self.set_state(
                            &session.id,
                            AgentState::ExecutingTools,
                            auto_turn + 1,
                            None,
                        )
                        .await;
                        let _ = self.store.update_tool_execution(
                            &exec_rec.id,
                            "running",
                            Some("Approved by user"),
                            None,
                            None,
                            None,
                            None,
                            None,
                        );
                    }

                    // Execute local tool with live output streaming
                    let ev_this = self.clone();
                    let ev_sid = session.id.clone();
                    let ev_cid = call.call_id.clone();
                    let outcome = self
                        .executor
                        .execute(
                            &session.id,
                            &workspace_root,
                            call,
                            move |chunk| {
                                ev_this.emit(ServerEvent::ToolOutputChunk {
                                    session_id: ev_sid.clone(),
                                    call_id: ev_cid.clone(),
                                    chunk,
                                });
                            },
                            cancel_rx.clone(),
                        )
                        .await;

                    let _ = self.store.update_tool_execution(
                        &exec_rec.id,
                        &outcome.status,
                        Some(&outcome.summary),
                        Some(&outcome.output),
                        outcome.log_path.as_deref(),
                        outcome.diff.as_deref(),
                        outcome.snapshot_id.as_deref(),
                        outcome.exit_code,
                    );
                    exec_rec.status = outcome.status.clone();
                    exec_rec.summary = Some(outcome.summary.clone());
                    exec_rec.output = Some(outcome.output.clone());
                    exec_rec.log_path = outcome.log_path.clone();
                    exec_rec.diff = outcome.diff.clone();
                    exec_rec.snapshot_id = outcome.snapshot_id.clone();
                    exec_rec.exit_code = outcome.exit_code;
                    exec_rec.finished_at = Some(Utc::now().to_rfc3339());

                    self.emit(ServerEvent::ToolCallFinished {
                        execution: exec_rec,
                    });

                    if let Some(ref snap_id) = outcome.snapshot_id
                        && let Ok(Some(snap)) = self.store.get_snapshot(snap_id)
                    {
                        self.emit(ServerEvent::FileDiff {
                            session_id: session.id.clone(),
                            call_id: call.call_id.clone(),
                            snapshot: snap,
                        });
                    }

                    if let Some(artifact) = outcome.delivered_artifact {
                        self.emit(ServerEvent::DeliveredFile {
                            session_id: session.id.clone(),
                            call_id: call.call_id.clone(),
                            artifact,
                        });
                    }

                    if let Some(attach_path) = outcome.attach_path {
                        attached_display_names.push(normalize_display_path(&attach_path));
                        next_attachments.push(attach_path);
                    }

                    if outcome.status == "failed" {
                        let sig = format!("{}:{}", call.kind.name(), call.raw_json);
                        match &mut consecutive_same_error {
                            Some((prev_sig, count)) if *prev_sig == sig => {
                                *count += 1;
                                if *count >= 3 {
                                    repeated_error_paused = true;
                                }
                            }
                            _ => {
                                consecutive_same_error = Some((sig, 1));
                            }
                        }
                        if call.kind.is_mutating() {
                            prior_mutating_blocked = true;
                        }
                    } else {
                        consecutive_same_error = None;
                    }

                    results.push(ToolResultEnvelope {
                        call_id: call.call_id.clone(),
                        tool_name: call.kind.name().to_string(),
                        status: outcome.status,
                        exit_code: outcome.exit_code,
                        summary: outcome.summary,
                        output: outcome.output,
                        log_path: outcome.log_path,
                    });
                }
            }

            if *cancel_rx.borrow() {
                self.set_state(
                    &session.id,
                    AgentState::Paused,
                    auto_turn + 1,
                    Some("Stopped by user".to_string()),
                )
                .await;
                return Ok(RunSummary {
                    turns_executed: auto_turn + 1,
                    final_state: AgentState::Paused,
                    final_prose,
                });
            }

            if repeated_error_paused {
                let msg = "Paused: the exact same tool call failed 3 times in a row. Review the error and send guidance to continue.".to_string();
                let notice = self
                    .store
                    .add_message(&session.id, "system", &msg, false, None)?;
                self.emit(ServerEvent::MessageAdded { message: notice });
                self.set_state(&session.id, AgentState::Paused, auto_turn + 1, Some(msg))
                    .await;
                return Ok(RunSummary {
                    turns_executed: auto_turn + 1,
                    final_state: AgentState::Paused,
                    final_prose,
                });
            }

            auto_turn += 1;
            let include_drift_reminder = auto_turn.is_multiple_of(8);
            let inline_reply = format_tool_results(
                &results,
                &parsed.parse_errors,
                &attached_display_names,
                self.max_tool_result_bytes,
                include_drift_reminder,
            );

            let auto_reply = if self.prompt_upload_threshold_bytes > 0
                && inline_reply.len() > self.prompt_upload_threshold_bytes
            {
                let uploaded_reply = format_tool_results(
                    &results,
                    &parsed.parse_errors,
                    &attached_display_names,
                    self.max_uploaded_tool_result_bytes
                        .max(self.max_tool_result_bytes),
                    include_drift_reminder,
                );
                pending_inline_fallback = Some(inline_reply);
                uploaded_reply
            } else {
                pending_inline_fallback = None;
                inline_reply
            };

            // Store raw auto-reply as internal so default UI stays clean
            let reply_msg =
                self.store
                    .add_message(&session.id, "tool_reply", &auto_reply, true, None)?;
            self.emit(ServerEvent::MessageAdded { message: reply_msg });

            outbound_text = auto_reply;
            outbound_attachments = next_attachments;
        }
    }

    async fn build_bootstrapped_prompt(
        &self,
        session: &SessionRecord,
        workspace_root: &Path,
        prompt: &str,
    ) -> String {
        let safety_mode = self.safety_mode().await;
        let allow_self_edit = self.allow_self_edit().await;
        let browser_snap = self.browser.snapshot().await;
        let active_model_opt = session
            .model_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                let bm = browser_snap.active_model.trim();
                if bm.is_empty() { None } else { Some(bm) }
            });
        let reasoning_str = session
            .reasoning_level
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.default_reasoning);
        let mut knowledge_items = self
            .store
            .search_knowledge_items(prompt, 5)
            .unwrap_or_default();
        if knowledge_items.is_empty() {
            knowledge_items = self.store.list_knowledge_items(5).unwrap_or_default();
        }
        let ctx = PromptContext {
            workspace_root,
            data_dir: &self.data_dir,
            safety_mode,
            reasoning_level: reasoning_str,
            model_name: active_model_opt,
            allow_self_edit,
            max_instruction_chars: self.max_instruction_chars,
            knowledge_items: &knowledge_items,
        };
        build_bootstrap_prompt_rich(&ctx, prompt)
    }

    async fn set_state(
        &self,
        session_id: &str,
        state: AgentState,
        auto_turn: usize,
        detail: Option<String>,
    ) {
        {
            let mut rt = self.runtime.lock().await;
            rt.state = state;
            rt.auto_turn = auto_turn;
            rt.detail = detail.clone();
        }
        self.emit(ServerEvent::AgentStateChanged {
            session_id: session_id.to_string(),
            state,
            auto_turn,
            max_auto_turns: self.max_auto_turns,
            detail,
        });
    }

    fn resolve_active_tier(&self, session: &SessionRecord, model_label: &str) -> &'static str {
        let reasoning = session
            .reasoning_level
            .as_deref()
            .unwrap_or(&self.default_reasoning)
            .to_ascii_lowercase();
        if reasoning == "deep" || reasoning == "thinking" {
            "thinking"
        } else if reasoning == "fast" && model_label == "Gemini Web" {
            "fast"
        } else {
            normalize_model_tier(model_label)
        }
    }

    fn record_cooldown_if_rate_limited(
        &self,
        session: &SessionRecord,
        snap: &crate::browser::BrowserSnapshot,
    ) {
        if let BrowserStatus::RateLimited(ref msg) = snap.status {
            let tier = self.resolve_active_tier(session, &snap.active_model);
            if let Some(until) = parse_cooldown_until(msg, Utc::now()) {
                let _ = self
                    .store
                    .set_cooldown(tier, &until.to_rfc3339(), Some(msg));
                if let Ok(quota) = self.store.get_quota_summary_for_account(
                    Some(&session.id),
                    tier,
                    &snap.account_name,
                ) {
                    self.emit(ServerEvent::QuotaUpdated { quota });
                }
            }
        }
    }
}
