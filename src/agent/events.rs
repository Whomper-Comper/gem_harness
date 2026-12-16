use crate::browser::{BrowserSnapshot, ModelOption};
use crate::config::SafetyMode;
use crate::instructions::InstructionsBundle;
use crate::protocol::UserQuestionItem;
use crate::quota::QuotaSummary;
use crate::store::{
    ArtifactRecord, MessageRecord, SessionRecord, SnapshotRecord, ToolExecutionRecord,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Idle,
    WaitingForGemini,
    ExecutingTools,
    AwaitingApproval,
    AutoReplying,
    Paused,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingApproval {
    pub call_id: String,
    pub session_id: String,
    pub tool_name: String,
    pub args_json: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalDecision {
    pub approved: bool,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingQuestion {
    pub call_id: String,
    pub session_id: String,
    pub title: String,
    pub questions: Vec<UserQuestionItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionAnswerSubmission {
    #[serde(default)]
    pub answers: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub id: String,
    pub session_id: String,
    pub prompt: String,
    #[serde(default)]
    pub attachment_ids: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStatusSnapshot {
    pub active_session_id: String,
    pub state: AgentState,
    pub auto_turn: usize,
    pub max_auto_turns: usize,
    pub safety_mode: SafetyMode,
    pub pending_approvals: Vec<PendingApproval>,
    #[serde(default)]
    pub pending_questions: Vec<PendingQuestion>,
    #[serde(default)]
    pub queued_messages: Vec<QueuedMessage>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    AgentStateChanged {
        session_id: String,
        state: AgentState,
        auto_turn: usize,
        max_auto_turns: usize,
        detail: Option<String>,
    },
    BrowserStateChanged {
        snapshot: BrowserSnapshot,
    },
    SafetyModeChanged {
        mode: SafetyMode,
    },
    MessageAdded {
        message: MessageRecord,
    },
    StreamingDelta {
        session_id: String,
        text: String,
    },
    ThinkingDelta {
        session_id: String,
        thoughts: String,
    },
    ModelStateChanged {
        active_model: String,
        reasoning_level: String,
        options: Vec<ModelOption>,
    },
    QuotaUpdated {
        quota: QuotaSummary,
    },
    InstructionsUpdated {
        instructions: InstructionsBundle,
    },
    ToolCallStarted {
        execution: ToolExecutionRecord,
    },
    ToolOutputChunk {
        session_id: String,
        call_id: String,
        chunk: String,
    },
    ConfirmationRequired {
        approval: PendingApproval,
    },
    ConfirmationResolved {
        call_id: String,
        approved: bool,
    },
    UserQuestionRequired {
        question: PendingQuestion,
    },
    UserQuestionResolved {
        call_id: String,
    },
    ToolCallFinished {
        execution: ToolExecutionRecord,
    },
    FileDiff {
        session_id: String,
        call_id: String,
        snapshot: SnapshotRecord,
    },
    DeliveredFile {
        session_id: String,
        call_id: String,
        artifact: ArtifactRecord,
    },
    SessionUpdated {
        session: SessionRecord,
    },
    QueueUpdated {
        session_id: String,
        queue: Vec<QueuedMessage>,
    },
    ResyncRequired {
        reason: String,
    },
    Error {
        session_id: Option<String>,
        message: String,
    },
}
