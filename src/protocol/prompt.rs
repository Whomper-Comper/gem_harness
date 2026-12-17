use crate::config::{SafetyMode, default_data_dir, normalize_display_path};
use crate::instructions::load_instructions;
use crate::store::KnowledgeItemRecord;
use crate::workspace::{
    build_workspace_tree, detect_project_stack, git_summary, is_inside_harness_repo,
};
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

/// Inputs for the structured Turn-1 bootstrap prompt.
pub struct PromptContext<'a> {
    pub workspace_root: &'a Path,
    pub data_dir: &'a Path,
    pub safety_mode: SafetyMode,
    pub reasoning_level: &'a str,
    pub model_name: Option<&'a str>,
    pub allow_self_edit: bool,
    pub max_instruction_chars: usize,
    pub knowledge_items: &'a [KnowledgeItemRecord],
}

pub fn build_bootstrap_prompt(workspace_root: &Path, user_prompt: &str) -> String {
    let data_dir = default_data_dir();
    let ctx = PromptContext {
        workspace_root,
        data_dir: &data_dir,
        safety_mode: SafetyMode::FullAutoDangerGuard,
        reasoning_level: "balanced",
        model_name: None,
        allow_self_edit: false,
        max_instruction_chars: 24_000,
        knowledge_items: &[],
    };
    build_bootstrap_prompt_rich(&ctx, user_prompt)
}

/// Normalizes UI/API reasoning labels to `fast` | `balanced` | `deep`.
pub fn normalize_reasoning_level(level: &str) -> &'static str {
    match level.trim().to_ascii_lowercase().as_str() {
        "fast" | "low" | "quick" => "fast",
        "deep" | "high" | "deep_think" | "deep think" | "think" | "thinking" => "deep",
        _ => "balanced",
    }
}

pub fn build_bootstrap_prompt_rich(ctx: &PromptContext<'_>, user_prompt: &str) -> String {
    let ws = normalize_display_path(ctx.workspace_root);
    let os_desc = if cfg!(windows) {
        "Windows (PowerShell)"
    } else if cfg!(target_os = "macos") {
        "macOS (zsh/sh)"
    } else {
        "Linux (sh)"
    };

    let mode_desc = match ctx.safety_mode {
        SafetyMode::FullAutoDangerGuard => "Full Auto + Danger Guard",
        SafetyMode::SafeAuto => "Safe Auto (shell confirmation enabled)",
        SafetyMode::Turbo => "Turbo (outside-sandbox allowed + Danger Guard)",
        SafetyMode::Dangerous => "Dangerous (all commands & outside-sandbox allowed)",
    };

    let git_line = match git_summary(ctx.workspace_root) {
        Some(g) => format!("branch={} (dirty_files={})", g.branch, g.dirty_files),
        None => "not a git repository".to_string(),
    };

    let stack = detect_project_stack(ctx.workspace_root);
    let stack_line = if stack.is_empty() {
        "unknown".to_string()
    } else {
        stack.join(", ")
    };

    let self_repo_note = if is_inside_harness_repo(ctx.workspace_root) {
        if ctx.allow_self_edit {
            "Active workspace IS the gemini-harness repository (self-editing explicitly unlocked)."
        } else {
            "WARNING: Active workspace is the gemini-harness repository (PROTECTED). Do NOT create or edit files here unless the user explicitly approves."
        }
    } else {
        "Isolated user project workspace (safe to edit within workspace root)."
    };

    let tree = build_workspace_tree(ctx.workspace_root, 2, 60);

    let level = normalize_reasoning_level(ctx.reasoning_level);
    let reasoning_directive = match level {
        "fast" => {
            "Reasoning mode: FAST. Be concise, minimize exploration turns, and execute direct edits quickly."
        }
        "deep" => {
            "Reasoning mode: DEEP THINK. Carefully analyze architecture, edge cases, and failure modes before editing; verify every change thoroughly with tests."
        }
        _ => {
            "Reasoning mode: BALANCED. Inspect relevant files first, make clean minimal patches, and verify with build/test checks."
        }
    };

    let model_line = ctx
        .model_name
        .filter(|m| !m.trim().is_empty())
        .unwrap_or("Gemini Web");

    let bundle = load_instructions(ctx.workspace_root, ctx.data_dir, ctx.max_instruction_chars);
    let instructions_block = if bundle.merged_markdown.is_empty() {
        String::new()
    } else {
        format!(
            "\n<antigravity_instructions>\n{}\n</antigravity_instructions>\n",
            bundle.merged_markdown
        )
    };

    let knowledge_block = if ctx.knowledge_items.is_empty() {
        String::new()
    } else {
        let mut buf = String::from("\n<knowledge_base>\n");
        let mut budget = 6_000usize;
        for item in ctx.knowledge_items {
            let entry = format!(
                "### {} [{}]{}\n{}\n\n",
                item.title,
                item.kind,
                if item.tags.trim().is_empty() {
                    String::new()
                } else {
                    format!(" (tags: {})", item.tags.trim())
                },
                item.content.trim()
            );
            if entry.len() > budget && buf.len() > 20 {
                break;
            }
            budget = budget.saturating_sub(entry.len());
            buf.push_str(&entry);
        }
        buf.push_str("</knowledge_base>\n");
        buf
    };

    format!(
        r#"<harness_environment>
You are operating inside the Antigravity Gemini Harness on the user's local machine.
- Workspace Root: {ws}
- OS / Shell: {os_desc}
- Git: {git_line}
- Detected Stack: {stack_line}
- Safety Mode: {mode_desc}
- Model / Reasoning: {model_line} ({level})
- Workspace Protection: {self_repo_note}

Top-level workspace tree (gitignore-filtered):
{tree}
</harness_environment>

<tool_protocol>
To execute local tools, emit one or more fenced blocks using ```antigravity-tool containing valid JSON (one JSON object per block):
```antigravity-tool
{{"tool": "run_command", "command": "cargo test", "cwd": ".", "dangerous": false}}
```

Available tools:
- run_command: {{"tool":"run_command","command":"...","cwd":".","timeout_secs":120,"dangerous":false,"danger_reason":"..."}}
- read_file: {{"tool":"read_file","path":"...","start_line":1,"end_line":200}}
- write_file: {{"tool":"write_file","path":"...","content":"...","dangerous":false,"danger_reason":"..."}}
- edit_file: {{"tool":"edit_file","path":"...","target":"exact text","replacement":"new text"}}
- multi_edit_file: {{"tool":"multi_edit_file","path":"...","edits":[{{"target":"...","replacement":"..."}}]}} (applies multiple atomic edits to one file in order)
- file_outline: {{"tool":"file_outline","path":"...","max_items":120}} (lists top-level symbols/functions/structs/classes with line numbers)
- git_status: {{"tool":"git_status","path":"."}} (short git status and branch info)
- git_diff: {{"tool":"git_diff","path":".","staged":false,"max_lines":400}} (git diff output)
- run_verify: {{"tool":"run_verify","command":null,"cwd":".","timeout_secs":180}} (runs project verification/test checks; auto-detects stack if command omitted)
- list_dir: {{"tool":"list_dir","path":".","depth":2}}
- search_files: {{"tool":"search_files","pattern":"...","path":".","glob":"*.rs"}}
- attach_file: {{"tool":"attach_file","path":"..."}} (uploads a local file into this chat on the next reply so you can inspect it)
- send_file: {{"tool":"send_file","path":"...","caption":"..."}} (delivers/previews a file to the user in the local UI)
- request_continue: {{"tool":"request_continue","reason":"..."}} (asks the harness to automatically send a continue prompt so you can keep thinking or finish a large task)
- ask_user: {{"tool":"ask_user","title":"...","questions":[{{"id":"q1","prompt":"...","type":"single_select","options":[{{"label":"Option A","description":"..."}}],"allow_custom":true}}]}} (pauses and shows an interactive question card to the user; types: single_select, multi_select, text)
- invoke_subagent: {{"tool":"invoke_subagent","role":"research|coder|reviewer|browser","prompt":"...","model":null}} (spawns a secondary Gemini browser tab subagent with a clean context window, prompts it, and returns its response)

Important rules:
1. Prefer forward slashes (/) in file paths inside JSON to avoid Windows backslash escaping issues.
2. Prefer targeted edit_file or multi_edit_file calls over full write_file rewrites whenever modifying existing files.
3. Safety rule: You MUST set "dangerous": true and provide "danger_reason" whenever a command or edit deletes data, resets git history, modifies files outside the workspace, installs global packages, or performs irreversible side effects.
4. Do NOT open Gemini Canvas, do NOT run cloud Python/code-execution sandboxes, and do NOT simulate or hallucinate tool output. Wait for the harness's automatic [TOOL_RESULTS] reply.
5. Parallel & multi-command batching (CRITICAL FOR SPEED): Emit ALL independent tool calls and multiple commands you want to run in ONE reply using multiple ```antigravity-tool blocks (multiple read_file, search_files, list_dir, file_outline, edits across different files, and multiple run_command calls). The harness runs the entire batch and replies with all [TOOL_RESULTS] together in a single turn. Use multi_edit_file for multiple patches to one file, and chain tightly dependent shell steps inside one run_command (e.g. fmt + lint + test) instead of spending separate turns.
6. Verification discipline: after editing code, run the relevant build/test command and read its real output before claiming success.
7. Continuation discipline: if work remains on the user's request (more edits, tests, verification, or git steps), NEVER stop with a plain prose update — always emit a tool block or `{{"tool":"request_continue","reason":"..."}}` so the harness automatically continues.
8. Only reply with NO ```antigravity-tool blocks when the entire task is genuinely finished or you are explicitly waiting for user input.
</tool_protocol>

<reasoning_directive>
{reasoning_directive}
</reasoning_directive>
{instructions_block}{knowledge_block}
---
User Request:
{user_prompt}"#
    )
}

pub fn build_drift_reminder() -> &'static str {
    "Protocol reminder: batch all independent tool calls and multiple commands together as multiple ```antigravity-tool JSON blocks in one reply so all results return faster (use forward slashes in paths; set \"dangerous\": true for destructive actions). If more work remains, emit request_continue instead of stopping. Reply without tool blocks only when finished or asking the user."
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
        out.push_str(
            "Please fix the JSON syntax and re-emit any failed tool call in ```antigravity-tool.\n",
        );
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
    let head_budget = (avail * 25) / 100;
    let head_len = floor_char_boundary(input, head_budget);
    let tail_target = input.len().saturating_sub(avail - head_budget);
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
