pub mod safety;

use crate::config::{normalize_display_path, strip_verbatim_prefix};
use crate::process_tree::{ProcessJob, kill_process_tree};
use crate::protocol::{ToolCall, ToolKind};
use crate::store::{ArtifactRecord, Store};
use anyhow::{Context, Result, anyhow};
use ignore::WalkBuilder;
use ignore::overrides::OverrideBuilder;
use regex::Regex;
use similar::{ChangeTag, TextDiff};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;
use uuid::Uuid;

pub use safety::{SafetyDecision, evaluate_safety, evaluate_safety_with_policy};

#[derive(Debug, Clone)]
pub struct ToolExecutionOutcome {
    pub status: String,
    pub summary: String,
    pub output: String,
    pub exit_code: Option<i32>,
    pub log_path: Option<String>,
    pub diff: Option<String>,
    pub snapshot_id: Option<String>,
    pub file_path: Option<String>,
    pub added_lines: i64,
    pub removed_lines: i64,
    pub attach_path: Option<PathBuf>,
    pub delivered_artifact: Option<ArtifactRecord>,
}

impl ToolExecutionOutcome {
    pub fn failed(summary: impl Into<String>, output: impl Into<String>) -> Self {
        Self {
            status: "failed".to_string(),
            summary: summary.into(),
            output: output.into(),
            exit_code: None,
            log_path: None,
            diff: None,
            snapshot_id: None,
            file_path: None,
            added_lines: 0,
            removed_lines: 0,
            attach_path: None,
            delivered_artifact: None,
        }
    }
}

#[derive(Clone)]
pub struct ToolExecutor {
    pub store: Store,
    pub logs_dir: PathBuf,
    pub artifacts_dir: PathBuf,
    pub default_timeout_secs: u64,
}

impl ToolExecutor {
    pub fn new(
        store: Store,
        logs_dir: PathBuf,
        artifacts_dir: PathBuf,
        default_timeout_secs: u64,
    ) -> Self {
        Self {
            store,
            logs_dir,
            artifacts_dir,
            default_timeout_secs,
        }
    }

    pub async fn execute<F>(
        &self,
        session_id: &str,
        workspace_root: &Path,
        call: &ToolCall,
        on_stream_chunk: F,
        cancel_rx: watch::Receiver<bool>,
    ) -> ToolExecutionOutcome
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        match &call.kind {
            ToolKind::RunCommand {
                command,
                cwd,
                timeout_secs,
            } => {
                self.exec_run_command(
                    workspace_root,
                    &call.call_id,
                    command,
                    cwd,
                    timeout_secs.unwrap_or(self.default_timeout_secs),
                    Arc::new(on_stream_chunk),
                    cancel_rx,
                )
                .await
            }
            ToolKind::ReadFile {
                path,
                start_line,
                end_line,
            } => self.exec_read_file(workspace_root, path, *start_line, *end_line),
            ToolKind::WriteFile { path, content } => {
                self.exec_write_file(session_id, &call.call_id, workspace_root, path, content)
            }
            ToolKind::EditFile {
                path,
                target,
                replacement,
            } => self.exec_edit_file(
                session_id,
                &call.call_id,
                workspace_root,
                path,
                target,
                replacement,
            ),
            ToolKind::ListDir { path, depth } => self.exec_list_dir(workspace_root, path, *depth),
            ToolKind::SearchFiles {
                pattern,
                path,
                glob,
            } => self.exec_search_files(workspace_root, pattern, path, glob.as_deref()),
            ToolKind::AttachFile { path } => self.exec_attach_file(workspace_root, path),
            ToolKind::SendFile { path, caption } => {
                self.exec_send_file(session_id, workspace_root, path, caption.as_deref())
            }
            ToolKind::RequestContinue { reason } => {
                let note = reason
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Continue from where you left off.");
                ToolExecutionOutcome {
                    status: "succeeded".to_string(),
                    summary: format!("Auto-continue: {note}"),
                    output: format!("[AUTO_CONTINUE] {note}"),
                    exit_code: None,
                    log_path: None,
                    diff: None,
                    snapshot_id: None,
                    file_path: None,
                    added_lines: 0,
                    removed_lines: 0,
                    attach_path: None,
                    delivered_artifact: None,
                }
            }
            ToolKind::AskUser { .. } => ToolExecutionOutcome::failed(
                "ask_user must be handled by AgentOrchestrator",
                "ask_user was dispatched to ToolExecutor directly",
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn exec_run_command(
        &self,
        workspace_root: &Path,
        call_id: &str,
        command: &str,
        cwd: &str,
        timeout_secs: u64,
        on_chunk: Arc<dyn Fn(String) + Send + Sync>,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> ToolExecutionOutcome {
        let resolved_cwd = match resolve_workspace_path(workspace_root, cwd) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid cwd", e.to_string()),
        };
        if !resolved_cwd.is_dir() {
            return ToolExecutionOutcome::failed(
                "Working directory does not exist",
                format!("Directory not found: {}", resolved_cwd.display()),
            );
        }

        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-Command", command]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", command]);
            c
        };

        cmd.current_dir(&resolved_cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("CI", "true")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("PAGER", "cat")
            .env("TERM", "dumb")
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return ToolExecutionOutcome::failed(
                    "Failed to spawn command",
                    format!("Error spawning shell: {e}"),
                );
            }
        };

        let pid = child.id();
        let job = ProcessJob::new().ok();
        if let (Some(j), Some(p)) = (&job, pid) {
            let _ = j.assign_pid(p);
        }

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

        if let Some(out) = stdout {
            let tx_out = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out);
                let mut buf = Vec::new();
                while let Ok(n) = reader.read_until(b'\n', &mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    let _ = tx_out.send(text);
                    buf.clear();
                }
            });
        }
        if let Some(err) = stderr {
            let tx_err = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err);
                let mut buf = Vec::new();
                while let Ok(n) = reader.read_until(b'\n', &mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    let _ = tx_err.send(text);
                    buf.clear();
                }
            });
        }
        drop(tx);

        const MAX_CAPTURED_OUTPUT_BYTES: usize = 2 * 1024 * 1024;
        let on_chunk_reader = on_chunk.clone();
        let collector = tokio::spawn(async move {
            let mut combined = String::new();
            let mut truncated = false;
            while let Some(chunk) = rx.recv().await {
                if combined.len() < MAX_CAPTURED_OUTPUT_BYTES {
                    on_chunk_reader(chunk.clone());
                    let remaining = MAX_CAPTURED_OUTPUT_BYTES - combined.len();
                    if chunk.len() <= remaining {
                        combined.push_str(&chunk);
                    } else {
                        let mut end = remaining;
                        while end > 0 && !chunk.is_char_boundary(end) {
                            end -= 1;
                        }
                        combined.push_str(&chunk[..end]);
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            if truncated {
                let note = "\n... [command output exceeded 2 MiB capture limit; remaining output drained] ...\n";
                on_chunk_reader(note.to_string());
                combined.push_str(note);
            }
            combined
        });

        let timeout_dur = Duration::from_secs(timeout_secs.clamp(1, 3600));
        let mut timed_out = false;
        let mut cancelled = false;
        let mut exit_code: Option<i32> = None;

        tokio::select! {
            wait_res = child.wait() => {
                if let Ok(status) = wait_res {
                    exit_code = status.code();
                }
            }
            _ = tokio::time::sleep(timeout_dur) => {
                timed_out = true;
            }
            _ = async {
                loop {
                    if *cancel_rx.borrow() {
                        break;
                    }
                    if cancel_rx.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            } => {
                cancelled = true;
            }
        }

        if timed_out || cancelled {
            if let Some(j) = &job {
                j.terminate();
            }
            if let Some(p) = pid {
                kill_process_tree(p);
            }
            let _ = child.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        }

        // Wait briefly for remaining buffered pipe output to flush
        let mut combined_output = tokio::time::timeout(Duration::from_secs(2), collector)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default();

        if timed_out {
            let msg = format!(
                "\n[Command timed out after {timeout_secs}s and process tree was terminated]\n"
            );
            on_chunk(msg.clone());
            combined_output.push_str(&msg);
        } else if cancelled {
            let msg = "\n[Command aborted by user]\n".to_string();
            on_chunk(msg.clone());
            combined_output.push_str(&msg);
        }

        // Save full output to log file
        let log_path = self.write_execution_log(call_id, command, &combined_output);

        let succeeded = !timed_out && !cancelled && exit_code == Some(0);
        let summary = if timed_out {
            format!("Timed out after {timeout_secs}s: {command}")
        } else if cancelled {
            format!("Aborted: {command}")
        } else {
            format!("Exit code {}: {command}", exit_code.unwrap_or(-1))
        };

        ToolExecutionOutcome {
            status: if succeeded {
                "succeeded".to_string()
            } else {
                "failed".to_string()
            },
            summary,
            output: combined_output,
            exit_code,
            log_path,
            diff: None,
            snapshot_id: None,
            file_path: None,
            added_lines: 0,
            removed_lines: 0,
            attach_path: None,
            delivered_artifact: None,
        }
    }

    fn write_execution_log(&self, call_id: &str, command: &str, output: &str) -> Option<String> {
        let _ = std::fs::create_dir_all(&self.logs_dir);
        let log_file = self.logs_dir.join(format!("{call_id}.log"));
        let content = format!("$ {command}\n\n{output}");
        if std::fs::write(&log_file, content).is_ok() {
            Some(normalize_display_path(&log_file))
        } else {
            None
        }
    }

    fn exec_read_file(
        &self,
        workspace_root: &Path,
        path: &str,
        start_line: Option<usize>,
        end_line: Option<usize>,
    ) -> ToolExecutionOutcome {
        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };
        const MAX_READ_FILE_BYTES: u64 = 10 * 1024 * 1024;
        if let Ok(meta) = std::fs::metadata(&resolved)
            && meta.len() > MAX_READ_FILE_BYTES
        {
            return ToolExecutionOutcome::failed(
                format!("File too large to read directly: {path}"),
                format!(
                    "{} is {} bytes (exceeds 10 MiB read_file cap). Use search_files or run_command to inspect specific slices.",
                    resolved.display(),
                    meta.len()
                ),
            );
        }
        let bytes = match std::fs::read(&resolved) {
            Ok(b) => b,
            Err(e) => {
                return ToolExecutionOutcome::failed(
                    format!("Could not read {path}"),
                    format!("Failed to read {}: {e}", resolved.display()),
                );
            }
        };

        if bytes.iter().take(4096).any(|b| *b == 0) {
            return ToolExecutionOutcome::failed(
                format!("Binary file: {path}"),
                format!(
                    "{} appears to be a binary file ({} bytes). Use attach_file if you want to inspect it visually.",
                    resolved.display(),
                    bytes.len()
                ),
            );
        }

        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        let start = start_line.unwrap_or(1).max(1);
        let default_end = (start + 249).min(total.max(1));
        let end = end_line.unwrap_or(default_end).min(total);

        let mut out = if total == 0 {
            format!(
                "File: {} (empty file, 0 lines)\n",
                normalize_display_path(&resolved)
            )
        } else if start > total || start > end {
            format!(
                "File: {} (requested range {}-{} is outside 1-{}; 0 lines returned)\n",
                normalize_display_path(&resolved),
                start,
                end,
                total
            )
        } else {
            format!(
                "File: {} (lines {}-{} of {})\n",
                normalize_display_path(&resolved),
                start,
                end,
                total
            )
        };
        if start <= total && start <= end {
            for (idx, line) in lines[start - 1..end].iter().enumerate() {
                let line_num = start + idx;
                out.push_str(&format!("{line_num:>5} | {line}\n"));
            }
        }

        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("Read {path} ({total} lines)"),
            output: out,
            exit_code: None,
            log_path: None,
            diff: None,
            snapshot_id: None,
            file_path: Some(normalize_display_path(&resolved)),
            added_lines: 0,
            removed_lines: 0,
            attach_path: None,
            delivered_artifact: None,
        }
    }

    fn exec_write_file(
        &self,
        session_id: &str,
        call_id: &str,
        workspace_root: &Path,
        path: &str,
        content: &str,
    ) -> ToolExecutionOutcome {
        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };
        if resolved.is_dir() {
            return ToolExecutionOutcome::failed(
                format!("Target is a directory: {path}"),
                format!(
                    "Cannot write file to {}: path is an existing directory",
                    resolved.display()
                ),
            );
        }

        let existed = resolved.exists();
        let original_bytes = if existed {
            match std::fs::read(&resolved) {
                Ok(b) => Some(b),
                Err(e) => {
                    return ToolExecutionOutcome::failed(
                        "Failed to snapshot existing file",
                        e.to_string(),
                    );
                }
            }
        } else {
            None
        };

        let old_text = original_bytes
            .as_deref()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();

        if let Some(parent) = resolved.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return ToolExecutionOutcome::failed(
                "Failed to create parent directory",
                e.to_string(),
            );
        }

        if let Err(e) = std::fs::write(&resolved, content.as_bytes()) {
            return ToolExecutionOutcome::failed(format!("Failed to write {path}"), e.to_string());
        }

        let display_path = normalize_display_path(&resolved);
        let (diff, added, removed) = build_unified_diff(&display_path, &old_text, content);
        let snapshot_id = self
            .store
            .create_snapshot(
                session_id,
                Some(call_id),
                &display_path,
                existed,
                original_bytes,
                added,
                removed,
                &diff,
            )
            .ok()
            .map(|s| s.id);

        let action = if existed { "Updated" } else { "Created" };
        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("{action} {path} (+{added}/-{removed})"),
            output: format!(
                "{action} {display_path} ({} bytes, +{added}/-{removed})\n{diff}",
                content.len()
            ),
            exit_code: None,
            log_path: None,
            diff: Some(diff),
            snapshot_id,
            file_path: Some(display_path),
            added_lines: added,
            removed_lines: removed,
            attach_path: None,
            delivered_artifact: None,
        }
    }

    fn exec_edit_file(
        &self,
        session_id: &str,
        call_id: &str,
        workspace_root: &Path,
        path: &str,
        target: &str,
        replacement: &str,
    ) -> ToolExecutionOutcome {
        if target.is_empty() {
            return ToolExecutionOutcome::failed(
                "Empty target in edit_file",
                "edit_file requires a non-empty target string".to_string(),
            );
        }

        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };

        let original_bytes = match std::fs::read(&resolved) {
            Ok(b) => b,
            Err(e) => {
                return ToolExecutionOutcome::failed(
                    format!("Could not read {path}"),
                    format!("Failed to read {}: {e}", resolved.display()),
                );
            }
        };

        let original_text = match String::from_utf8(original_bytes.clone()) {
            Ok(s) => s,
            Err(_) => {
                return ToolExecutionOutcome::failed(
                    "Non-UTF-8 file",
                    format!(
                        "{} is not valid UTF-8 and cannot be edited with edit_file",
                        path
                    ),
                );
            }
        };

        // Detect original EOL style and normalize to LF for Windows CRLF-safe matching
        let uses_crlf = original_text.contains("\r\n");
        let norm_orig = original_text.replace("\r\n", "\n");
        let norm_target = target.replace("\r\n", "\n");
        let norm_replacement = replacement.replace("\r\n", "\n");

        let matches: Vec<_> = norm_orig.match_indices(&norm_target).collect();
        if matches.is_empty() {
            return ToolExecutionOutcome::failed(
                format!("Target not found in {path}"),
                format!(
                    "Exact target text was not found in {path}. Use read_file to inspect exact contents and retry."
                ),
            );
        }
        if matches.len() > 1 {
            return ToolExecutionOutcome::failed(
                format!("Ambiguous edit in {path} ({} matches)", matches.len()),
                format!(
                    "Target text matched {} locations in {path}. Provide more surrounding context so the edit matches exactly once.",
                    matches.len()
                ),
            );
        }

        let norm_updated = norm_orig.replacen(&norm_target, &norm_replacement, 1);
        let final_text = if uses_crlf {
            norm_updated.replace('\n', "\r\n")
        } else {
            norm_updated.clone()
        };

        if let Err(e) = std::fs::write(&resolved, final_text.as_bytes()) {
            return ToolExecutionOutcome::failed(format!("Failed to write {path}"), e.to_string());
        }

        let display_path = normalize_display_path(&resolved);
        let (diff, added, removed) = build_unified_diff(&display_path, &norm_orig, &norm_updated);
        let snapshot_id = self
            .store
            .create_snapshot(
                session_id,
                Some(call_id),
                &display_path,
                true,
                Some(original_bytes),
                added,
                removed,
                &diff,
            )
            .ok()
            .map(|s| s.id);

        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("Edited {path} (+{added}/-{removed})"),
            output: format!("Edited {display_path} (+{added}/-{removed})\n{diff}"),
            exit_code: None,
            log_path: None,
            diff: Some(diff),
            snapshot_id,
            file_path: Some(display_path),
            added_lines: added,
            removed_lines: removed,
            attach_path: None,
            delivered_artifact: None,
        }
    }

    fn exec_list_dir(
        &self,
        workspace_root: &Path,
        path: &str,
        depth: usize,
    ) -> ToolExecutionOutcome {
        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };
        if !resolved.is_dir() {
            return ToolExecutionOutcome::failed(
                format!("Not a directory: {path}"),
                format!("{} is not an existing directory", resolved.display()),
            );
        }

        let max_depth = depth.clamp(1, 8);
        let mut entries: Vec<String> = Vec::new();
        let mut truncated = false;

        let walker = WalkBuilder::new(&resolved)
            .max_depth(Some(max_depth))
            .hidden(false)
            .git_ignore(true)
            .sort_by_file_path(|a, b| a.cmp(b))
            .build();

        for dent in walker.flatten() {
            if dent.depth() == 0 {
                continue;
            }
            if entries.len() >= 400 {
                truncated = true;
                break;
            }
            let rel = dent
                .path()
                .strip_prefix(&resolved)
                .unwrap_or(dent.path())
                .to_string_lossy()
                .replace('\\', "/");
            if rel == ".git" || rel.starts_with(".git/") {
                continue;
            }
            let meta = dent.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            if is_dir {
                entries.push(format!("{rel}/"));
            } else {
                let sz = meta.map(|m| m.len()).unwrap_or(0);
                entries.push(format!("{rel} ({sz} B)"));
            }
        }

        let mut output = format!("Directory: {}\n", normalize_display_path(&resolved));
        if entries.is_empty() {
            output.push_str("(empty)\n");
        } else {
            for e in &entries {
                output.push_str(e);
                output.push('\n');
            }
        }
        if truncated {
            output.push_str("... [truncated at 400 entries]\n");
        }

        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("Listed {path} ({} entries)", entries.len()),
            output,
            exit_code: None,
            log_path: None,
            diff: None,
            snapshot_id: None,
            file_path: Some(normalize_display_path(&resolved)),
            added_lines: 0,
            removed_lines: 0,
            attach_path: None,
            delivered_artifact: None,
        }
    }

    fn exec_search_files(
        &self,
        workspace_root: &Path,
        pattern: &str,
        path: &str,
        glob: Option<&str>,
    ) -> ToolExecutionOutcome {
        let regex = match Regex::new(pattern) {
            Ok(r) => r,
            Err(e) => {
                return ToolExecutionOutcome::failed(
                    "Invalid regex pattern",
                    format!("Regex compile error for '{pattern}': {e}"),
                );
            }
        };

        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };

        let mut builder = WalkBuilder::new(&resolved);
        builder.hidden(false).git_ignore(true);

        if let Some(g) = glob.filter(|s| !s.trim().is_empty()) {
            let mut ov = OverrideBuilder::new(&resolved);
            if ov.add(g).is_ok()
                && let Ok(built) = ov.build()
            {
                builder.overrides(built);
            }
        }

        let mut matches: Vec<String> = Vec::new();
        let mut truncated = false;

        for dent in builder.build().flatten() {
            let p = dent.path();
            if !p.is_file() {
                continue;
            }
            if p.components().any(|c| c.as_os_str() == ".git") {
                continue;
            }
            if let Ok(meta) = dent.metadata()
                && meta.len() > 2 * 1024 * 1024
            {
                continue;
            }
            let Ok(bytes) = std::fs::read(p) else {
                continue;
            };
            if bytes.iter().take(1024).any(|b| *b == 0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let rel = p
                .strip_prefix(&resolved)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");

            for (idx, line) in text.lines().enumerate() {
                if regex.is_match(line) {
                    let snippet: String = line.chars().take(240).collect();
                    matches.push(format!("{rel}:{}: {snippet}", idx + 1));
                    if matches.len() >= 150 {
                        truncated = true;
                        break;
                    }
                }
            }
            if truncated {
                break;
            }
        }

        let mut output = if matches.is_empty() {
            format!("No matches for /{pattern}/ in {path}\n")
        } else {
            matches.join("\n") + "\n"
        };
        if truncated {
            output.push_str("... [truncated at 150 matches]\n");
        }

        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("Search '{pattern}' ({} matches)", matches.len()),
            output,
            exit_code: None,
            log_path: None,
            diff: None,
            snapshot_id: None,
            file_path: None,
            added_lines: 0,
            removed_lines: 0,
            attach_path: None,
            delivered_artifact: None,
        }
    }

    fn exec_attach_file(&self, workspace_root: &Path, path: &str) -> ToolExecutionOutcome {
        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };
        if !resolved.is_file() {
            return ToolExecutionOutcome::failed(
                format!("File not found: {path}"),
                format!("Cannot attach {}: file does not exist", resolved.display()),
            );
        }
        let size = std::fs::metadata(&resolved).map(|m| m.len()).unwrap_or(0);
        if size > 50 * 1024 * 1024 {
            return ToolExecutionOutcome::failed(
                format!("File too large: {path}"),
                format!("File {} is {} bytes (exceeds 50 MB limit)", path, size),
            );
        }

        let display = normalize_display_path(&resolved);
        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("Queued upload for {path} ({size} B)"),
            output: format!("Queued {display} ({size} bytes) to be attached to this reply."),
            exit_code: None,
            log_path: None,
            diff: None,
            snapshot_id: None,
            file_path: Some(display),
            added_lines: 0,
            removed_lines: 0,
            attach_path: Some(resolved),
            delivered_artifact: None,
        }
    }

    fn exec_send_file(
        &self,
        session_id: &str,
        workspace_root: &Path,
        path: &str,
        caption: Option<&str>,
    ) -> ToolExecutionOutcome {
        let resolved = match resolve_workspace_path(workspace_root, path) {
            Ok((p, _)) => p,
            Err(e) => return ToolExecutionOutcome::failed("Invalid path", e.to_string()),
        };
        if !resolved.is_file() {
            return ToolExecutionOutcome::failed(
                format!("File not found: {path}"),
                format!("Cannot send {}: file does not exist", resolved.display()),
            );
        }

        let name = resolved
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_string());
        let _ = std::fs::create_dir_all(&self.artifacts_dir);
        let stored_name = format!("{}_{}", Uuid::new_v4().simple(), sanitize_filename(&name));
        let stored_path = self.artifacts_dir.join(stored_name);

        if let Err(e) = std::fs::copy(&resolved, &stored_path) {
            return ToolExecutionOutcome::failed("Failed to stage artifact", e.to_string());
        }
        let size = std::fs::metadata(&stored_path)
            .map(|m| m.len() as i64)
            .unwrap_or(0);
        let mime = mime_guess::from_path(&resolved)
            .first_or_octet_stream()
            .to_string();

        let source_display = normalize_display_path(&resolved);
        let stored_display = normalize_display_path(&stored_path);

        let artifact = match self.store.create_artifact(
            session_id,
            "delivered",
            &name,
            caption,
            &mime,
            &stored_display,
            Some(&source_display),
            size,
        ) {
            Ok(a) => a,
            Err(e) => {
                return ToolExecutionOutcome::failed("Failed to record artifact", e.to_string());
            }
        };

        ToolExecutionOutcome {
            status: "succeeded".to_string(),
            summary: format!("Delivered {name} to user UI"),
            output: format!("Delivered file '{name}' ({size} bytes, {mime}) to user UI."),
            exit_code: None,
            log_path: None,
            diff: None,
            snapshot_id: None,
            file_path: Some(source_display),
            added_lines: 0,
            removed_lines: 0,
            attach_path: None,
            delivered_artifact: Some(artifact),
        }
    }
}

pub fn revert_snapshot(store: &Store, snapshot_id: &str) -> Result<String> {
    let snap = store
        .get_snapshot(snapshot_id)?
        .ok_or_else(|| anyhow!("Snapshot {snapshot_id} not found"))?;
    if snap.reverted {
        return Ok(format!("Snapshot {} was already reverted", snap.file_path));
    }

    let target = PathBuf::from(&snap.file_path);
    if snap.existed {
        let bytes = snap.original_bytes.unwrap_or_default();
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, &bytes)
            .with_context(|| format!("Failed to restore {}", target.display()))?;
    } else if target.exists() {
        std::fs::remove_file(&target)
            .with_context(|| format!("Failed to delete newly created {}", target.display()))?;
    }

    store.mark_snapshot_reverted(snapshot_id)?;
    Ok(format!("Reverted {}", snap.file_path))
}

pub fn revert_session_snapshots(
    store: &Store,
    session_id: &str,
    limit: Option<usize>,
) -> Result<Vec<String>> {
    // list_snapshots returns snapshots newest-first (ORDER BY rowid DESC), which is the exact
    // reverse-chronological order required to safely unwind multiple edits to the same file.
    let snapshots = store.list_snapshots(session_id)?;
    let mut reverted = Vec::new();
    for snap in snapshots {
        if snap.reverted {
            continue;
        }
        let msg = revert_snapshot(store, &snap.id)?;
        reverted.push(msg);
        if let Some(max_n) = limit
            && reverted.len() >= max_n
        {
            break;
        }
    }
    Ok(reverted)
}

/// Resolves a relative or absolute path against `workspace_root`, handling both
/// non-existent target files and symlinks by canonicalizing the deepest existing
/// ancestor directory. Returns `(resolved_path, is_inside_workspace)`.
pub fn resolve_workspace_path(workspace_root: &Path, input: &str) -> Result<(PathBuf, bool)> {
    let raw_ws =
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| lexical_normalize(workspace_root));
    let canon_ws = strip_verbatim_prefix(raw_ws);

    let candidate = {
        let p = PathBuf::from(input);
        if p.is_absolute() { p } else { canon_ws.join(p) }
    };
    let normalized = lexical_normalize(&candidate);

    // Find deepest existing ancestor to defeat symlink escapes even for new files
    let mut existing = normalized.clone();
    let mut tail_components: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        tail_components.push(name.to_os_string());
        if !existing.pop() {
            break;
        }
    }

    let mut resolved = if existing.exists() {
        strip_verbatim_prefix(std::fs::canonicalize(&existing).unwrap_or(existing))
    } else {
        normalized
    };

    for comp in tail_components.into_iter().rev() {
        resolved.push(comp);
    }

    let inside = path_starts_with_ci(&resolved, &canon_ws);
    Ok((resolved, inside))
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn path_starts_with_ci(path: &Path, base: &Path) -> bool {
    #[cfg(windows)]
    {
        let p = path
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        let mut b = base
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        while b.ends_with('/') && b.len() > 3 {
            b.pop();
        }
        p == b || p.starts_with(&format!("{b}/"))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(base)
    }
}

pub fn build_unified_diff(path: &str, old: &str, new: &str) -> (String, i64, i64) {
    let diff = TextDiff::from_lines(old, new);
    let mut added = 0i64;
    let mut removed = 0i64;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    let unified = diff
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{path}"), &format!("b/{path}"))
        .to_string();
    (unified, added, removed)
}

pub fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}
