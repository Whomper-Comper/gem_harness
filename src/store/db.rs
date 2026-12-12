use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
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
        let mut stmt = conn.prepare(
            "SELECT id, title, workspace_root, gemini_chat_url, turn_count, created_at, updated_at
             FROM sessions ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SessionRecord {
                id: row.get(0)?,
                title: row.get(1)?,
                workspace_root: row.get(2)?,
                gemini_chat_url: row.get(3)?,
                turn_count: row.get(4)?,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_session(&self, id: &str) -> Result<Option<SessionRecord>> {
        let conn = self.conn.lock().expect("store lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, title, workspace_root, gemini_chat_url, turn_count, created_at, updated_at
             FROM sessions WHERE id = ?1",
        )?;
        let res = stmt
            .query_row(params![id], |row| {
                Ok(SessionRecord {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    workspace_root: row.get(2)?,
                    gemini_chat_url: row.get(3)?,
                    turn_count: row.get(4)?,
                    created_at: row.get(5)?,
                    updated_at: row.get(6)?,
                })
            })
            .optional()?;
        Ok(res)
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
        let now = Utc::now().to_rfc3339();
        let rec = MessageRecord {
            id: Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            internal,
            attachments_json,
            created_at: now.clone(),
        };
        let conn = self.conn.lock().expect("store lock poisoned");
        conn.execute(
            "INSERT INTO messages (id, session_id, role, content, internal, attachments_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                rec.id,
                rec.session_id,
                rec.role,
                rec.content,
                if rec.internal { 1 } else { 0 },
                rec.attachments_json,
                rec.created_at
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
            "SELECT id, session_id, role, content, internal, attachments_json, created_at
             FROM messages WHERE session_id = ?1 ORDER BY rowid ASC"
        } else {
            "SELECT id, session_id, role, content, internal, attachments_json, created_at
             FROM messages WHERE session_id = ?1 AND internal = 0 ORDER BY rowid ASC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(MessageRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                internal: row.get::<_, i64>(4)? != 0,
                attachments_json: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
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
}
