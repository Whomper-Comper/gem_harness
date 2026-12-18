use crate::browser::GoogleAccountIdentity;
use crate::quota::{
    LiveQuotaSnapshot, QuotaSummary, SessionQuotaStats, TierQuotaStatus, estimate_tokens,
    tier_display_label,
};
use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub title: String,
    pub workspace_root: String,
    pub gemini_chat_url: Option<String>,
    pub turn_count: i64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub reasoning_level: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRecord {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub internal: bool,
    pub attachments_json: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub thoughts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub path: String,
    pub name: String,
    pub last_used_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CooldownRecord {
    pub tier: String,
    pub until: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeItemRecord {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub content: String,
    pub tags: String,
    pub pinned: bool,
    pub created_at: String,
    pub updated_at: String,
}

const SESSION_COLS: &str = "id, title, workspace_root, gemini_chat_url, turn_count, created_at, updated_at, model_name, reasoning_level";
const MESSAGE_COLS: &str = "id, session_id, role, content, internal, attachments_json, created_at, thoughts, external_hash";
const KNOWLEDGE_COLS: &str = "id, title, kind, content, tags, pinned, created_at, updated_at";

fn map_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRecord> {
    Ok(SessionRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        workspace_root: row.get(2)?,
        gemini_chat_url: row.get(3)?,
        turn_count: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        model_name: row.get(7)?,
        reasoning_level: row.get(8)?,
    })
}

fn map_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageRecord> {
    Ok(MessageRecord {
        id: row.get(0)?,
        session_id: row.get(1)?,
        role: row.get(2)?,
        content: row.get(3)?,
        internal: row.get::<_, i64>(4)? != 0,
        attachments_json: row.get(5)?,
        created_at: row.get(6)?,
        thoughts: row.get(7)?,
        external_hash: row.get(8)?,
    })
}

/// Deterministic content hash for order-aware deduplication during Gemini Web chat sync.
pub fn compute_message_hash(role: &str, content: &str) -> String {
    let norm_role = role.trim().to_ascii_lowercase();
    let norm_content = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut hasher = Sha256::new();
    hasher.update(norm_role.as_bytes());
    hasher.update(b"\0");
    hasher.update(norm_content.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn map_knowledge_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<KnowledgeItemRecord> {
    Ok(KnowledgeItemRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        kind: row.get(2)?,
        content: row.get(3)?,
        tags: row.get(4)?,
        pinned: row.get::<_, i64>(5)? != 0,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecutionRecord {
    pub id: String,
    pub session_id: String,
    pub turn_number: i64,
    pub tool_name: String,
    pub args_json: String,
    pub status: String,
    pub dangerous: bool,
    pub danger_reason: Option<String>,
    pub summary: Option<String>,
    pub output: Option<String>,
    pub log_path: Option<String>,
    pub diff: Option<String>,
    pub snapshot_id: Option<String>,
    pub exit_code: Option<i32>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub id: String,
    pub session_id: String,
    pub tool_execution_id: Option<String>,
    pub file_path: String,
    pub existed: bool,
    #[serde(skip_serializing)]
    pub original_bytes: Option<Vec<u8>>,
    pub added_lines: i64,
    pub removed_lines: i64,
    pub diff: String,
    pub reverted: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub id: String,
    pub session_id: String,
    pub kind: String,
    pub name: String,
    pub caption: Option<String>,
    pub mime_type: String,
    pub stored_path: String,
    pub source_path: Option<String>,
    pub size_bytes: i64,
    pub created_at: String,
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite database at {}", path.display()))?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                workspace_root TEXT NOT NULL,
                gemini_chat_url TEXT,
                turn_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                internal INTEGER NOT NULL DEFAULT 0,
                attachments_json TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, created_at);

            CREATE TABLE IF NOT EXISTS tool_executions (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                turn_number INTEGER NOT NULL,
                tool_name TEXT NOT NULL,
                args_json TEXT NOT NULL,
                status TEXT NOT NULL,
                dangerous INTEGER NOT NULL DEFAULT 0,
                danger_reason TEXT,
                summary TEXT,
                output TEXT,
                log_path TEXT,
                diff TEXT,
                snapshot_id TEXT,
                exit_code INTEGER,
                created_at TEXT NOT NULL,
                finished_at TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_tools_session ON tool_executions(session_id, created_at);

            CREATE TABLE IF NOT EXISTS file_snapshots (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                tool_execution_id TEXT,
                file_path TEXT NOT NULL,
                existed INTEGER NOT NULL,
                original_bytes BLOB,
                added_lines INTEGER NOT NULL DEFAULT 0,
                removed_lines INTEGER NOT NULL DEFAULT 0,
                diff TEXT NOT NULL,
                reverted INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_snapshots_session ON file_snapshots(session_id, created_at);

            CREATE TABLE IF NOT EXISTS artifacts (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                kind TEXT NOT NULL,
                name TEXT NOT NULL,
                caption TEXT,
                mime_type TEXT NOT NULL,
                stored_path TEXT NOT NULL,
                source_path TEXT,
                size_bytes INTEGER NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_artifacts_session ON artifacts(session_id, created_at);

            CREATE TABLE IF NOT EXISTS workspaces (
                path TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                last_used_at TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS quota_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT,
                tier TEXT NOT NULL,
                model_label TEXT,
                kind TEXT NOT NULL,
                input_chars INTEGER NOT NULL DEFAULT 0,
                output_chars INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_quota_events_time ON quota_events(created_at);
            CREATE INDEX IF NOT EXISTS idx_quota_events_session ON quota_events(session_id);

            CREATE TABLE IF NOT EXISTS model_cooldowns (
                tier TEXT PRIMARY KEY,
                until TEXT NOT NULL,
                reason TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            "#,
        )?;

        // Idempotent column migrations for databases created by v0.1
        add_column_if_missing(&conn, "sessions", "model_name", "TEXT")?;
        add_column_if_missing(&conn, "sessions", "reasoning_level", "TEXT")?;
        add_column_if_missing(&conn, "messages", "thoughts", "TEXT")?;
        add_column_if_missing(&conn, "messages", "external_hash", "TEXT")?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_messages_session_ext_hash ON messages(session_id, external_hash)",
            [],
        )?;

        // Build 3: FTS5 full-text index over messages
        conn.execute_batch(
            r#"
            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                content,
                session_id UNINDEXED,
                message_id UNINDEXED,
                role UNINDEXED
            );
            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(content, session_id, message_id, role)
                VALUES (new.content, new.session_id, new.id, new.role);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                DELETE FROM messages_fts WHERE message_id = old.id;
            END;

            CREATE TABLE IF NOT EXISTS knowledge_items (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind TEXT NOT NULL DEFAULT 'explicit',
                content TEXT NOT NULL,
                tags TEXT NOT NULL DEFAULT '',
                pinned INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_knowledge_updated
                ON knowledge_items(pinned DESC, updated_at DESC);

            CREATE VIRTUAL TABLE IF NOT EXISTS knowledge_items_fts USING fts5(
                title,
                content,
                tags,
                kind UNINDEXED,
                item_id UNINDEXED
            );
            CREATE TRIGGER IF NOT EXISTS knowledge_items_ai AFTER INSERT ON knowledge_items BEGIN
                INSERT INTO knowledge_items_fts(title, content, tags, kind, item_id)
                VALUES (new.title, new.content, new.tags, new.kind, new.id);
            END;
            CREATE TRIGGER IF NOT EXISTS knowledge_items_au AFTER UPDATE ON knowledge_items BEGIN
                DELETE FROM knowledge_items_fts WHERE item_id = old.id;
                INSERT INTO knowledge_items_fts(title, content, tags, kind, item_id)
                VALUES (new.title, new.content, new.tags, new.kind, new.id);
            END;
            CREATE TRIGGER IF NOT EXISTS knowledge_items_ad AFTER DELETE ON knowledge_items BEGIN
                DELETE FROM knowledge_items_fts WHERE item_id = old.id;
            END;
            "#,
        )?;
        Ok(())
    }

    pub fn create_session(&self, title: &str, workspace_root: &str) -> Result<SessionRecord> {
        let now = Utc::now().to_rfc3339();
        let rec = SessionRecord {
            id: Uuid::new_v4().to_string(),
            title: title.to_string(),
            workspace_root: workspace_root.to_string(),
            gemini_chat_url: None,
            turn_count: 0,
            created_at: now.clone(),
            updated_at: now,
            model_name: None,
            reasoning_level: None,
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO sessions (id, title, workspace_root, gemini_chat_url, turn_count, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                rec.id,
                rec.title,
                rec.workspace_root,
                rec.gemini_chat_url,
                rec.turn_count,
                rec.created_at,
                rec.updated_at
            ],
        )?;
        Ok(rec)
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_COLS} FROM sessions ORDER BY updated_at DESC"
        ))?;
        let rows = stmt.query_map([], map_session)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_session(&self, id: &str) -> Result<Option<SessionRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {SESSION_COLS} FROM sessions WHERE id = ?1"
        ))?;
        let res = stmt.query_row(params![id], map_session).optional()?;
        Ok(res)
    }

    pub fn update_session_model(
        &self,
        id: &str,
        model_name: Option<&str>,
        reasoning_level: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE sessions
             SET model_name = COALESCE(?1, model_name),
                 reasoning_level = COALESCE(?2, reasoning_level)
             WHERE id = ?3",
            params![model_name, reasoning_level, id],
        )?;
        Ok(())
    }

    pub fn update_session_url(&self, id: &str, url: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE sessions SET gemini_chat_url = ?1, updated_at = ?2 WHERE id = ?3",
            params![url, now, id],
        )?;
        Ok(())
    }

    /// Returns another session's ID if it is already bound to `chat_id` (excluding `exclude_session_id`).
    pub fn find_session_id_by_chat_id(
        &self,
        chat_id: &str,
        exclude_session_id: &str,
    ) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, gemini_chat_url FROM sessions
             WHERE id != ?1 AND gemini_chat_url IS NOT NULL
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![exclude_session_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, url) = row?;
            if crate::browser::extract_gemini_chat_id(&url).as_deref() == Some(chat_id) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    pub fn update_session_title(&self, id: &str, title: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, now, id],
        )?;
        Ok(())
    }

    pub fn update_session_workspace(&self, id: &str, workspace_root: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE sessions SET workspace_root = ?1, updated_at = ?2 WHERE id = ?3",
            params![workspace_root, now, id],
        )?;
        Ok(())
    }

    pub fn increment_session_turn(&self, id: &str) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE sessions SET turn_count = turn_count + 1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        let count: i64 = conn.query_row(
            "SELECT turn_count FROM sessions WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    pub fn delete_session(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        internal: bool,
        attachments_json: Option<String>,
    ) -> Result<MessageRecord> {
        self.add_message_with_thoughts(session_id, role, content, internal, attachments_json, None)
    }

    pub fn add_message_with_thoughts(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        internal: bool,
        attachments_json: Option<String>,
        thoughts: Option<String>,
    ) -> Result<MessageRecord> {
        let hash = if internal {
            None
        } else {
            Some(compute_message_hash(role, content))
        };
        self.add_message_with_hash(
            session_id,
            role,
            content,
            internal,
            attachments_json,
            thoughts,
            hash,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_message_with_hash(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        internal: bool,
        attachments_json: Option<String>,
        thoughts: Option<String>,
        external_hash: Option<String>,
    ) -> Result<MessageRecord> {
        let now = Utc::now().to_rfc3339();
        let rec = MessageRecord {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            internal,
            attachments_json,
            created_at: now.clone(),
            thoughts: thoughts.filter(|t| !t.trim().is_empty()),
            external_hash,
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO messages (id, session_id, role, content, internal, attachments_json, created_at, thoughts, external_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                rec.id,
                rec.session_id,
                rec.role,
                rec.content,
                if rec.internal { 1 } else { 0 },
                rec.attachments_json,
                rec.created_at,
                rec.thoughts,
                rec.external_hash
            ],
        )?;
        conn.execute(
            "UPDATE sessions SET updated_at = ?1 WHERE id = ?2",
            params![now, session_id],
        )?;
        Ok(rec)
    }

    pub fn list_messages(
        &self,
        session_id: &str,
        include_internal: bool,
    ) -> Result<Vec<MessageRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let sql = if include_internal {
            format!("SELECT {MESSAGE_COLS} FROM messages WHERE session_id = ?1 ORDER BY rowid ASC")
        } else {
            format!(
                "SELECT {MESSAGE_COLS} FROM messages WHERE session_id = ?1 AND internal = 0 ORDER BY rowid ASC"
            )
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![session_id], map_message)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn insert_tool_execution(&self, rec: &ToolExecutionRecord) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO tool_executions
             (id, session_id, turn_number, tool_name, args_json, status, dangerous, danger_reason,
              summary, output, log_path, diff, snapshot_id, exit_code, created_at, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                rec.id,
                rec.session_id,
                rec.turn_number,
                rec.tool_name,
                rec.args_json,
                rec.status,
                if rec.dangerous { 1 } else { 0 },
                rec.danger_reason,
                rec.summary,
                rec.output,
                rec.log_path,
                rec.diff,
                rec.snapshot_id,
                rec.exit_code,
                rec.created_at,
                rec.finished_at
            ],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_tool_execution(
        &self,
        id: &str,
        status: &str,
        summary: Option<&str>,
        output: Option<&str>,
        log_path: Option<&str>,
        diff: Option<&str>,
        snapshot_id: Option<&str>,
        exit_code: Option<i32>,
    ) -> Result<()> {
        let finished_at = if matches!(status, "succeeded" | "failed" | "denied" | "skipped") {
            Some(Utc::now().to_rfc3339())
        } else {
            None
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE tool_executions
             SET status = ?1,
                 summary = COALESCE(?2, summary),
                 output = COALESCE(?3, output),
                 log_path = COALESCE(?4, log_path),
                 diff = COALESCE(?5, diff),
                 snapshot_id = COALESCE(?6, snapshot_id),
                 exit_code = COALESCE(?7, exit_code),
                 finished_at = COALESCE(?8, finished_at)
             WHERE id = ?9",
            params![
                status,
                summary,
                output,
                log_path,
                diff,
                snapshot_id,
                exit_code,
                finished_at,
                id
            ],
        )?;
        Ok(())
    }

    /// Marks any `running` or `awaiting_approval` tool rows left over from a previous process
    /// as `failed` so restarted sessions do not appear stuck awaiting unreachable approvals.
    pub fn fail_orphaned_tool_executions(&self) -> Result<usize> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        let changed = conn.execute(
            "UPDATE tool_executions
             SET status = 'failed',
                 summary = COALESCE(summary, 'Interrupted: harness restarted before completion'),
                 finished_at = COALESCE(finished_at, ?1)
             WHERE status IN ('running', 'awaiting_approval')",
            params![now],
        )?;
        Ok(changed)
    }

    pub fn list_tool_executions(&self, session_id: &str) -> Result<Vec<ToolExecutionRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, turn_number, tool_name, args_json, status, dangerous,
                    danger_reason, summary, output, log_path, diff, snapshot_id, exit_code,
                    created_at, finished_at
             FROM tool_executions WHERE session_id = ?1 ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(ToolExecutionRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                turn_number: row.get(2)?,
                tool_name: row.get(3)?,
                args_json: row.get(4)?,
                status: row.get(5)?,
                dangerous: row.get::<_, i64>(6)? != 0,
                danger_reason: row.get(7)?,
                summary: row.get(8)?,
                output: row.get(9)?,
                log_path: row.get(10)?,
                diff: row.get(11)?,
                snapshot_id: row.get(12)?,
                exit_code: row.get(13)?,
                created_at: row.get(14)?,
                finished_at: row.get(15)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_snapshot(
        &self,
        session_id: &str,
        tool_execution_id: Option<&str>,
        file_path: &str,
        existed: bool,
        original_bytes: Option<Vec<u8>>,
        added_lines: i64,
        removed_lines: i64,
        diff: &str,
    ) -> Result<SnapshotRecord> {
        let rec = SnapshotRecord {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            tool_execution_id: tool_execution_id.map(str::to_string),
            file_path: file_path.to_string(),
            existed,
            original_bytes,
            added_lines,
            removed_lines,
            diff: diff.to_string(),
            reverted: false,
            created_at: Utc::now().to_rfc3339(),
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO file_snapshots
             (id, session_id, tool_execution_id, file_path, existed, original_bytes,
              added_lines, removed_lines, diff, reverted, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)",
            params![
                rec.id,
                rec.session_id,
                rec.tool_execution_id,
                rec.file_path,
                if rec.existed { 1 } else { 0 },
                rec.original_bytes,
                rec.added_lines,
                rec.removed_lines,
                rec.diff,
                rec.created_at
            ],
        )?;
        Ok(rec)
    }

    pub fn get_snapshot(&self, id: &str) -> Result<Option<SnapshotRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, tool_execution_id, file_path, existed, original_bytes,
                    added_lines, removed_lines, diff, reverted, created_at
             FROM file_snapshots WHERE id = ?1",
        )?;
        let res = stmt
            .query_row(params![id], |row| {
                Ok(SnapshotRecord {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    tool_execution_id: row.get(2)?,
                    file_path: row.get(3)?,
                    existed: row.get::<_, i64>(4)? != 0,
                    original_bytes: row.get(5)?,
                    added_lines: row.get(6)?,
                    removed_lines: row.get(7)?,
                    diff: row.get(8)?,
                    reverted: row.get::<_, i64>(9)? != 0,
                    created_at: row.get(10)?,
                })
            })
            .optional()?;
        Ok(res)
    }

    pub fn mark_snapshot_reverted(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "UPDATE file_snapshots SET reverted = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn list_snapshots(&self, session_id: &str) -> Result<Vec<SnapshotRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, tool_execution_id, file_path, existed,
                    added_lines, removed_lines, diff, reverted, created_at
             FROM file_snapshots WHERE session_id = ?1 ORDER BY rowid DESC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(SnapshotRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                tool_execution_id: row.get(2)?,
                file_path: row.get(3)?,
                existed: row.get::<_, i64>(4)? != 0,
                original_bytes: None,
                added_lines: row.get(5)?,
                removed_lines: row.get(6)?,
                diff: row.get(7)?,
                reverted: row.get::<_, i64>(8)? != 0,
                created_at: row.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_artifact(
        &self,
        session_id: &str,
        kind: &str,
        name: &str,
        caption: Option<&str>,
        mime_type: &str,
        stored_path: &str,
        source_path: Option<&str>,
        size_bytes: i64,
    ) -> Result<ArtifactRecord> {
        let rec = ArtifactRecord {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            kind: kind.to_string(),
            name: name.to_string(),
            caption: caption.map(str::to_string),
            mime_type: mime_type.to_string(),
            stored_path: stored_path.to_string(),
            source_path: source_path.map(str::to_string),
            size_bytes,
            created_at: Utc::now().to_rfc3339(),
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO artifacts
             (id, session_id, kind, name, caption, mime_type, stored_path, source_path, size_bytes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                rec.id,
                rec.session_id,
                rec.kind,
                rec.name,
                rec.caption,
                rec.mime_type,
                rec.stored_path,
                rec.source_path,
                rec.size_bytes,
                rec.created_at
            ],
        )?;
        Ok(rec)
    }

    pub fn get_artifact(&self, id: &str) -> Result<Option<ArtifactRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, kind, name, caption, mime_type, stored_path, source_path, size_bytes, created_at
             FROM artifacts WHERE id = ?1",
        )?;
        let res = stmt
            .query_row(params![id], |row| {
                Ok(ArtifactRecord {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    kind: row.get(2)?,
                    name: row.get(3)?,
                    caption: row.get(4)?,
                    mime_type: row.get(5)?,
                    stored_path: row.get(6)?,
                    source_path: row.get(7)?,
                    size_bytes: row.get(8)?,
                    created_at: row.get(9)?,
                })
            })
            .optional()?;
        Ok(res)
    }

    pub fn list_artifacts(&self, session_id: &str) -> Result<Vec<ArtifactRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, kind, name, caption, mime_type, stored_path, source_path, size_bytes, created_at
             FROM artifacts WHERE session_id = ?1 ORDER BY rowid DESC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(ArtifactRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                kind: row.get(2)?,
                name: row.get(3)?,
                caption: row.get(4)?,
                mime_type: row.get(5)?,
                stored_path: row.get(6)?,
                source_path: row.get(7)?,
                size_bytes: row.get(8)?,
                created_at: row.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_workspace(&self, path: &str, name: &str) -> Result<WorkspaceRecord> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO workspaces (path, name, last_used_at, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(path) DO UPDATE SET
                 name = excluded.name,
                 last_used_at = excluded.last_used_at",
            params![path, name, now, now],
        )?;
        let rec = conn.query_row(
            "SELECT path, name, last_used_at, created_at FROM workspaces WHERE path = ?1",
            params![path],
            |row| {
                Ok(WorkspaceRecord {
                    path: row.get(0)?,
                    name: row.get(1)?,
                    last_used_at: row.get(2)?,
                    created_at: row.get(3)?,
                })
            },
        )?;
        Ok(rec)
    }

    pub fn list_workspaces(&self) -> Result<Vec<WorkspaceRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT path, name, last_used_at, created_at
             FROM workspaces ORDER BY last_used_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(WorkspaceRecord {
                path: row.get(0)?,
                name: row.get(1)?,
                last_used_at: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn set_app_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_app_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let val = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn get_live_quota(&self, account_name: &str) -> Option<LiveQuotaSnapshot> {
        let key = format!("live_quota:{account_name}");
        if let Ok(Some(raw)) = self.get_app_setting(&key)
            && let Ok(parsed) = serde_json::from_str::<LiveQuotaSnapshot>(&raw)
        {
            return Some(parsed);
        }
        None
    }

    pub fn save_live_quota(&self, account_name: &str, snap: &LiveQuotaSnapshot) -> Result<()> {
        let key = format!("live_quota:{account_name}");
        let raw = serde_json::to_string(snap)?;
        self.set_app_setting(&key, &raw)
    }

    pub fn get_account_identity(&self, account_name: &str) -> Option<GoogleAccountIdentity> {
        let key = format!("account_identity:{account_name}");
        if let Ok(Some(raw)) = self.get_app_setting(&key)
            && let Ok(parsed) = serde_json::from_str::<GoogleAccountIdentity>(&raw)
        {
            return Some(parsed);
        }
        None
    }

    pub fn save_account_identity(
        &self,
        account_name: &str,
        identity: &GoogleAccountIdentity,
    ) -> Result<()> {
        if identity.email.is_none()
            && identity.display_name.is_none()
            && identity.avatar_url.is_none()
        {
            return Ok(());
        }
        let mut merged = self.get_account_identity(account_name).unwrap_or_default();
        if identity.email.is_some() {
            merged.email = identity.email.clone();
        }
        if identity.display_name.is_some() {
            merged.display_name = identity.display_name.clone();
        }
        if identity.avatar_url.is_some() {
            merged.avatar_url = identity.avatar_url.clone();
        }
        let key = format!("account_identity:{account_name}");
        let raw = serde_json::to_string(&merged)?;
        self.set_app_setting(&key, &raw)
    }

    pub fn record_quota_event(
        &self,
        session_id: Option<&str>,
        tier: &str,
        model_label: Option<&str>,
        kind: &str,
        input_chars: usize,
        output_chars: usize,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO quota_events (session_id, tier, model_label, kind, input_chars, output_chars, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                session_id,
                tier,
                model_label,
                kind,
                input_chars as i64,
                output_chars as i64,
                now
            ],
        )?;
        Ok(())
    }

    pub fn set_cooldown(
        &self,
        tier: &str,
        until_rfc3339: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO model_cooldowns (tier, until, reason, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(tier) DO UPDATE SET
                 until = excluded.until,
                 reason = excluded.reason,
                 created_at = excluded.created_at",
            params![tier, until_rfc3339, reason, now],
        )?;
        Ok(())
    }

    pub fn clear_cooldown(&self, tier: &str) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute("DELETE FROM model_cooldowns WHERE tier = ?1", params![tier])?;
        Ok(())
    }

    pub fn reset_quota_counters(&self) -> Result<()> {
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute("DELETE FROM quota_events", [])?;
        conn.execute("DELETE FROM model_cooldowns", [])?;
        Ok(())
    }

    pub fn get_quota_summary(
        &self,
        active_session_id: Option<&str>,
        active_tier: &str,
    ) -> Result<QuotaSummary> {
        self.get_quota_summary_for_account(active_session_id, active_tier, "default")
    }

    pub fn get_quota_summary_for_account(
        &self,
        active_session_id: Option<&str>,
        active_tier: &str,
        account_name: &str,
    ) -> Result<QuotaSummary> {
        let live = self.get_live_quota(account_name);
        let now = Utc::now();
        let since_3h = (now - Duration::hours(3)).to_rfc3339();
        let since_24h = (now - Duration::hours(24)).to_rfc3339();
        let now_str = now.to_rfc3339();

        let conn = self.conn.lock().expect("store lock poisoned");
        let _ = conn.execute(
            "DELETE FROM model_cooldowns WHERE until <= ?1",
            params![now_str],
        );

        let mut tiers = Vec::new();
        for tier in ["pro", "thinking", "fast"] {
            let used_3h: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM quota_events WHERE tier = ?1 AND created_at >= ?2",
                    params![tier, since_3h],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let used_24h: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM quota_events WHERE tier = ?1 AND created_at >= ?2",
                    params![tier, since_24h],
                    |r| r.get(0),
                )
                .unwrap_or(0);

            let cd: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT until, reason FROM model_cooldowns WHERE tier = ?1 AND until > ?2",
                    params![tier, now_str],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .unwrap_or(None);

            let u3 = used_3h.max(0) as u32;
            let u24 = used_24h.max(0) as u32;
            let live_used_pct = live
                .as_ref()
                .and_then(|l| l.entries.iter().find(|e| e.tier == tier))
                .and_then(|e| e.used_pct);
            tiers.push(TierQuotaStatus {
                tier: tier.to_string(),
                label: tier_display_label(tier).to_string(),
                used_3h: u3,
                used_24h: u24,
                limit_3h: None,
                limit_24h: None,
                pct_3h: live_used_pct,
                pct_24h: None,
                cooldown_until: cd.as_ref().map(|x| x.0.clone()),
                cooldown_reason: cd.and_then(|x| x.1),
            });
        }

        let mut session_stats = SessionQuotaStats::default();
        if let Some(sid) = active_session_id {
            let user_turns: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM quota_events WHERE session_id = ?1 AND kind = 'user'",
                    params![sid],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let tool_turns: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM quota_events WHERE session_id = ?1 AND kind != 'user'",
                    params![sid],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let (in_chars, out_chars): (i64, i64) = conn
                .query_row(
                    "SELECT COALESCE(SUM(input_chars), 0), COALESCE(SUM(output_chars), 0)
                     FROM quota_events WHERE session_id = ?1",
                    params![sid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap_or((0, 0));

            session_stats = SessionQuotaStats {
                user_turns: user_turns.max(0) as u32,
                tool_loop_turns: tool_turns.max(0) as u32,
                est_input_tokens: estimate_tokens(in_chars.max(0) as usize),
                est_output_tokens: estimate_tokens(out_chars.max(0) as usize),
            };
        }

        let has_live = live.as_ref().is_some_and(|l| l.source == "live_quota_page");
        let plan = live
            .as_ref()
            .and_then(|l| l.plan_label.clone())
            .unwrap_or_else(|| "Gemini Web".to_string());
        Ok(QuotaSummary {
            source: if has_live {
                "live_quota_page".to_string()
            } else {
                "observed_only".to_string()
            },
            plan,
            active_tier: active_tier.to_string(),
            live,
            tiers,
            session: session_stats,
        })
    }

    pub fn search_messages(
        &self,
        query: &str,
        session_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().expect("store lock poisoned");
        let lim = limit.clamp(1, 100) as i64;
        let mut out = Vec::new();
        if let Some(sid) = session_id {
            let mut stmt = conn.prepare(
                "SELECT session_id, message_id, role, snippet(messages_fts, 0, '[', ']', '...', 18)
                 FROM messages_fts
                 WHERE messages_fts MATCH ?1 AND session_id = ?2
                 ORDER BY bm25(messages_fts)
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![q, sid, lim], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT session_id, message_id, role, snippet(messages_fts, 0, '[', ']', '...', 18)
                 FROM messages_fts
                 WHERE messages_fts MATCH ?1
                 ORDER BY bm25(messages_fts)
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![q, lim], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn upsert_knowledge_item(
        &self,
        id: Option<&str>,
        title: &str,
        kind: &str,
        content: &str,
        tags: &str,
        pinned: bool,
    ) -> Result<KnowledgeItemRecord> {
        let item_id = id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let item_kind = {
            let trimmed = kind.trim();
            if trimmed.is_empty() {
                "explicit"
            } else {
                trimmed
            }
        };
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO knowledge_items (id, title, kind, content, tags, pinned, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 kind = excluded.kind,
                 content = excluded.content,
                 tags = excluded.tags,
                 pinned = excluded.pinned,
                 updated_at = excluded.updated_at",
            params![
                item_id,
                title.trim(),
                item_kind,
                content,
                tags.trim(),
                if pinned { 1 } else { 0 },
                now,
                now
            ],
        )?;
        let rec = conn.query_row(
            &format!("SELECT {KNOWLEDGE_COLS} FROM knowledge_items WHERE id = ?1"),
            params![item_id],
            map_knowledge_item,
        )?;
        Ok(rec)
    }

    pub fn list_knowledge_items(&self, limit: usize) -> Result<Vec<KnowledgeItemRecord>> {
        let lim = limit.clamp(1, 200) as i64;
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(&format!(
            "SELECT {KNOWLEDGE_COLS} FROM knowledge_items
             ORDER BY pinned DESC, updated_at DESC
             LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![lim], map_knowledge_item)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn search_knowledge_items(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<KnowledgeItemRecord>> {
        let q = query.trim();
        if q.is_empty() {
            return self.list_knowledge_items(limit);
        }
        let lim = limit.clamp(1, 200) as i64;
        let conn = self.conn.lock().expect("store lock poisoned");
        let fts_sql =
            "SELECT k.id, k.title, k.kind, k.content, k.tags, k.pinned, k.created_at, k.updated_at
                       FROM knowledge_items_fts
                       JOIN knowledge_items k ON k.id = knowledge_items_fts.item_id
                       WHERE knowledge_items_fts MATCH ?1
                       ORDER BY k.pinned DESC, bm25(knowledge_items_fts), k.updated_at DESC
                       LIMIT ?2";
        if let Ok(mut stmt) = conn.prepare(fts_sql)
            && let Ok(rows) = stmt.query_map(params![q, lim], map_knowledge_item)
        {
            let mut out = Vec::new();
            let mut ok = true;
            for r in rows {
                match r {
                    Ok(item) => out.push(item),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                return Ok(out);
            }
        }

        // Fall back to escaped LIKE when FTS5 syntax rejects punctuation in raw user queries.
        let escaped = q
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        let mut stmt = conn.prepare(&format!(
            "SELECT {KNOWLEDGE_COLS} FROM knowledge_items
             WHERE title LIKE ?1 ESCAPE '\\'
                OR content LIKE ?1 ESCAPE '\\'
                OR tags LIKE ?1 ESCAPE '\\'
                OR kind LIKE ?1 ESCAPE '\\'
             ORDER BY pinned DESC, updated_at DESC
             LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![pattern, lim], map_knowledge_item)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_knowledge_item(&self, id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let changed = conn.execute("DELETE FROM knowledge_items WHERE id = ?1", params![id])?;
        Ok(changed > 0)
    }
}

fn add_column_if_missing(
    conn: &Connection,
    table: &str,
    column: &str,
    col_type: &str,
) -> Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for c in cols {
        if c?.eq_ignore_ascii_case(column) {
            return Ok(());
        }
    }
    conn.execute(
        &format!("ALTER TABLE {table} ADD COLUMN {column} {col_type}"),
        [],
    )?;
    Ok(())
}
