use crate::config::normalize_display_path;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResultEnvelope {
    pub call_id: String,
    pub tool_name: String,
    pub status: String,
    pub exit_code: Option<i32>,
    pub summary: String,
    pub output: String,
    pub log_path: Option<String>,
}

pub fn build_bootstrap_prompt(workspace_root: &Path, user_prompt: &str) -> String {
    let ws = normalize_display_path(workspace_root);
    let os_desc = if cfg!(windows) {
        "Windows (PowerShell)"
    } else if cfg!(target_os = "macos") {
        "macOS (zsh/sh)"
    } else {
        "Linux (sh)"
    };

    format!(
        r#"You are operating inside the Antigravity Gemini Harness on the user's local machine.
Workspace root: {ws}
OS: {os_desc}

To execute local tools, emit one or more fenced blocks using ```antigravity-tool containing valid JSON:
```antigravity-tool
{{"tool": "run_command", "command": "cargo test", "cwd": ".", "dangerous": false}}
```

Available tools:
- run_command: {{"tool":"run_command","command":"...","cwd":".","timeout_secs":120,"dangerous":false,"danger_reason":"..."}}
- read_file: {{"tool":"read_file","path":"...","start_line":1,"end_line":200}}
- write_file: {{"tool":"write_file","path":"...","content":"...","dangerous":false,"danger_reason":"..."}}
- edit_file: {{"tool":"edit_file","path":"...","target":"exact text","replacement":"new text"}}
- list_dir: {{"tool":"list_dir","path":".","depth":2}}
- search_files: {{"tool":"search_files","pattern":"...","path":".","glob":"*.rs"}}
- attach_file: {{"tool":"attach_file","path":"..."}} (uploads a local file into this chat on the next reply so you can inspect it)
- send_file: {{"tool":"send_file","path":"...","caption":"..."}} (delivers/previews a file to the user in the local UI)

Important rules:
1. Prefer forward slashes (/) in file paths inside JSON to avoid Windows backslash escaping issues.
2. Prefer targeted edit_file calls over full write_file rewrites whenever modifying existing files.
3. Safety rule: You MUST set "dangerous": true and provide "danger_reason" whenever a command or edit deletes data, resets git history, modifies files outside the workspace, installs global packages, or performs irreversible side effects.
4. Do NOT open Gemini Canvas, do NOT run cloud Python/code-execution sandboxes, and do NOT simulate or hallucinate tool output. Wait for the harness's automatic [TOOL_RESULTS] reply.
5. When the task is complete or you need user input, reply normally with NO ```antigravity-tool blocks.

---
User Request:
{user_prompt}"#
    )
}

pub fn build_drift_reminder() -> &'static str {
    "Protocol reminder: emit valid JSON inside ```antigravity-tool blocks (use forward slashes in paths; set \"dangerous\": true for destructive actions). Reply without tool blocks only when finished or asking the user."
}

pub fn format_tool_results(
    results: &[ToolResultEnvelope],
    parse_errors: &[String],
    attached_files: &[String],
    max_total_bytes: usize,
    include_drift_reminder: bool,
) -> String {
    let mut out = String::new();
    out.push_str("[TOOL_RESULTS]\n");

    if !parse_errors.is_empty() {
        out.push_str("\n[PARSE_ERRORS]\n");
        for err in parse_errors {
            out.push_str("- ");
            out.push_str(err);
            out.push('\n');
        }
        out.push_str("Please fix the JSON syntax and re-emit any failed tool call in ```antigravity-tool.\n");
    }

    if !attached_files.is_empty() {
        out.push_str("\n[ATTACHED_FILES]\n");
        for f in attached_files {
            out.push_str("- Uploaded into this message: ");
            out.push_str(f);
            out.push('\n');
        }
    }

    let per_item_budget = if results.is_empty() {
        max_total_bytes
    } else {
        (max_total_bytes.saturating_sub(out.len() + 600)) / results.len()
    }
    .max(512);

    for r in results {
        out.push_str(&format!(
            "\n--- call_id={} | tool={} | status={}",
            r.call_id, r.tool_name, r.status
        ));
        if let Some(code) = r.exit_code {
            out.push_str(&format!(" | exit_code={code}"));
        }
        out.push_str(" ---\n");
        if !r.summary.is_empty() {
            out.push_str("Summary: ");
            out.push_str(&r.summary);
            out.push('\n');
        }
        if !r.output.is_empty() {
            let body = truncate_head_tail(&r.output, per_item_budget, r.log_path.as_deref());
            out.push_str(&body);
            if !body.ends_with('\n') {
                out.push('\n');
            }
        }
    }

    if include_drift_reminder || !parse_errors.is_empty() {
        out.push('\n');
        out.push_str(build_drift_reminder());
        out.push('\n');
    }

    if out.len() > max_total_bytes {
        out = truncate_head_tail(&out, max_total_bytes, None);
    }

    out
}

pub fn truncate_head_tail(input: &str, max_bytes: usize, log_path: Option<&str>) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let note = match log_path {
        Some(p) => format!("\n... [truncated; full output saved at {p}] ...\n"),
        None => "\n... [output truncated] ...\n".to_string(),
    };
    if max_bytes <= note.len() + 32 {
        let end = floor_char_boundary(input, max_bytes);
        return input[..end].to_string();
    }
    let avail = max_bytes - note.len();
    let head_len = floor_char_boundary(input, (avail * 60) / 100);
    let tail_target = input.len().saturating_sub(avail - (avail * 60) / 100);
    let tail_start = ceil_char_boundary(input, tail_target);

    let mut res = String::with_capacity(max_bytes);
    res.push_str(&input[..head_len]);
    res.push_str(&note);
    if tail_start < input.len() {
        res.push_str(&input[tail_start..]);
    }
    res
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}
