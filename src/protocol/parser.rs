use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub const KNOWN_TOOLS: &[&str] = &[
    "run_command",
    "read_file",
    "write_file",
    "edit_file",
    "multi_edit_file",
    "file_outline",
    "git_status",
    "git_diff",
    "run_verify",
    "list_dir",
    "search_files",
    "attach_file",
    "send_file",
    "request_continue",
    "ask_user",
    "invoke_subagent",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEditPatch {
    pub target: String,
    pub replacement: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserQuestionItem {
    pub id: String,
    pub prompt: String,
    #[serde(rename = "type", default = "default_question_type")]
    pub question_type: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default = "default_true")]
    pub allow_custom: bool,
}

fn default_question_type() -> String {
    "single_select".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum ToolKind {
    RunCommand {
        command: String,
        #[serde(default = "default_dot")]
        cwd: String,
        #[serde(default)]
        timeout_secs: Option<u64>,
    },
    ReadFile {
        path: String,
        #[serde(default)]
        start_line: Option<usize>,
        #[serde(default)]
        end_line: Option<usize>,
    },
    WriteFile {
        path: String,
        content: String,
    },
    EditFile {
        path: String,
        target: String,
        replacement: String,
    },
    MultiEditFile {
        path: String,
        edits: Vec<FileEditPatch>,
    },
    FileOutline {
        path: String,
        #[serde(default)]
        max_items: Option<usize>,
    },
    GitStatus {
        #[serde(default = "default_dot")]
        path: String,
    },
    GitDiff {
        #[serde(default = "default_dot")]
        path: String,
        #[serde(default)]
        staged: bool,
        #[serde(default)]
        max_lines: Option<usize>,
    },
    RunVerify {
        #[serde(default)]
        command: Option<String>,
        #[serde(default = "default_dot")]
        cwd: String,
        #[serde(default)]
        timeout_secs: Option<u64>,
    },
    ListDir {
        #[serde(default = "default_dot")]
        path: String,
        #[serde(default = "default_depth")]
        depth: usize,
    },
    SearchFiles {
        pattern: String,
        #[serde(default = "default_dot")]
        path: String,
        #[serde(default)]
        glob: Option<String>,
    },
    AttachFile {
        path: String,
    },
    SendFile {
        path: String,
        #[serde(default)]
        caption: Option<String>,
    },
    RequestContinue {
        #[serde(default)]
        reason: Option<String>,
    },
    AskUser {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        questions: Vec<UserQuestionItem>,
    },
    InvokeSubagent {
        #[serde(default = "default_subagent_role")]
        role: String,
        prompt: String,
        #[serde(default)]
        model: Option<String>,
    },
}

fn default_subagent_role() -> String {
    "research".to_string()
}

fn default_dot() -> String {
    ".".to_string()
}

fn default_depth() -> usize {
    2
}

impl ToolKind {
    pub fn name(&self) -> &'static str {
        match self {
            ToolKind::RunCommand { .. } => "run_command",
            ToolKind::ReadFile { .. } => "read_file",
            ToolKind::WriteFile { .. } => "write_file",
            ToolKind::EditFile { .. } => "edit_file",
            ToolKind::MultiEditFile { .. } => "multi_edit_file",
            ToolKind::FileOutline { .. } => "file_outline",
            ToolKind::GitStatus { .. } => "git_status",
            ToolKind::GitDiff { .. } => "git_diff",
            ToolKind::RunVerify { .. } => "run_verify",
            ToolKind::ListDir { .. } => "list_dir",
            ToolKind::SearchFiles { .. } => "search_files",
            ToolKind::AttachFile { .. } => "attach_file",
            ToolKind::SendFile { .. } => "send_file",
            ToolKind::RequestContinue { .. } => "request_continue",
            ToolKind::AskUser { .. } => "ask_user",
            ToolKind::InvokeSubagent { .. } => "invoke_subagent",
        }
    }

    pub fn is_mutating(&self) -> bool {
        matches!(
            self,
            ToolKind::RunCommand { .. }
                | ToolKind::WriteFile { .. }
                | ToolKind::EditFile { .. }
                | ToolKind::MultiEditFile { .. }
                | ToolKind::RunVerify { .. }
        )
    }

    pub fn is_read_only(&self) -> bool {
        matches!(
            self,
            ToolKind::ReadFile { .. }
                | ToolKind::FileOutline { .. }
                | ToolKind::GitStatus { .. }
                | ToolKind::GitDiff { .. }
                | ToolKind::ListDir { .. }
                | ToolKind::SearchFiles { .. }
                | ToolKind::AttachFile { .. }
                | ToolKind::SendFile { .. }
                | ToolKind::RequestContinue { .. }
                | ToolKind::AskUser { .. }
                | ToolKind::InvokeSubagent { .. }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub call_id: String,
    pub kind: ToolKind,
    pub dangerous: bool,
    pub danger_reason: Option<String>,
    pub raw_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedResponse {
    pub prose: String,
    pub tool_calls: Vec<ToolCall>,
    pub parse_errors: Vec<String>,
    pub marked_dangerous_in_prose: bool,
}

pub fn parse_response(raw: &str) -> ParsedResponse {
    let normalized = raw.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    let mut prose_lines: Vec<String> = Vec::new();
    let mut tool_calls: Vec<ToolCall> = Vec::new();
    let mut parse_errors: Vec<String> = Vec::new();

    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if let Some((fence_len, lang)) = parse_fence_open(trimmed) {
            let block_start = i;
            let mut body_lines: Vec<&str> = Vec::new();
            i += 1;
            let mut closed = false;
            while i < lines.len() {
                if is_fence_close(lines[i].trim_start(), fence_len) {
                    closed = true;
                    i += 1;
                    break;
                }
                body_lines.push(lines[i]);
                i += 1;
            }
            let body = body_lines.join("\n");
            let lang_lower = lang.to_ascii_lowercase();
            let is_explicit = lang_lower == "antigravity-tool" || lang_lower == "antigravity_tool";
            // Gemini renders unrecognized fence languages (such as `antigravity-tool`) under
            // generic or localized UI labels like `Snippet`, `Code`, `Plain`, `Trecho`, etc.
            // Allow strict JSON tool-call fallback on any fence that is not a doc/diff block.
            let is_fallback_candidate = !matches!(
                lang_lower.as_str(),
                "md" | "markdown" | "diff" | "patch" | "html" | "xml"
            );

            if is_explicit {
                parse_tool_block(&body, true, &mut tool_calls, &mut parse_errors);
                continue;
            }

            if is_fallback_candidate && looks_like_tool_json(&body) {
                let before_calls = tool_calls.len();
                let before_errs = parse_errors.len();
                parse_tool_block(&body, false, &mut tool_calls, &mut parse_errors);
                if tool_calls.len() > before_calls || parse_errors.len() > before_errs {
                    continue;
                }
            }

            // Not a tool block: preserve original markdown block in prose
            for line in &lines[block_start..if closed { i } else { lines.len() }] {
                prose_lines.push((*line).to_string());
            }
        } else {
            let candidate = lines[i]
                .trim()
                .strip_prefix('`')
                .and_then(|s| s.strip_suffix('`'))
                .map(str::trim)
                .unwrap_or_else(|| lines[i].trim());
            if candidate.starts_with('{')
                && candidate.ends_with('}')
                && looks_like_tool_json(candidate)
            {
                let before_calls = tool_calls.len();
                let mut ignored_errs = Vec::new();
                parse_tool_block(candidate, false, &mut tool_calls, &mut ignored_errs);
                if tool_calls.len() > before_calls {
                    i += 1;
                    continue;
                }
            }
            prose_lines.push(lines[i].to_string());
            i += 1;
        }
    }

    let raw_prose = prose_lines.join("\n");
    let marked_dangerous_in_prose =
        raw_prose.contains("[DANGEROUS]") || normalized.contains("[DANGEROUS]");

    if marked_dangerous_in_prose {
        for call in &mut tool_calls {
            if !call.dangerous {
                call.dangerous = true;
                if call.danger_reason.is_none() {
                    call.danger_reason =
                        Some("Flagged with [DANGEROUS] marker in response".to_string());
                }
            }
        }
    }

    let prose = collapse_blank_lines(raw_prose.trim());

    ParsedResponse {
        prose,
        tool_calls,
        parse_errors,
        marked_dangerous_in_prose,
    }
}

fn parse_fence_open(trimmed_line: &str) -> Option<(usize, &str)> {
    let bytes = trimmed_line.as_bytes();
    let mut count = 0usize;
    while count < bytes.len() && bytes[count] == b'`' {
        count += 1;
    }
    if count < 3 {
        return None;
    }
    let rest = trimmed_line[count..].trim();
    // Backticks in info string are invalid in CommonMark fenced code blocks
    if rest.contains('`') {
        return None;
    }
    let lang = rest.split_whitespace().next().unwrap_or("");
    Some((count, lang))
}

fn is_fence_close(trimmed_line: &str, open_len: usize) -> bool {
    let bytes = trimmed_line.as_bytes();
    let mut count = 0usize;
    while count < bytes.len() && bytes[count] == b'`' {
        count += 1;
    }
    count >= open_len && trimmed_line[count..].trim().is_empty()
}

fn looks_like_tool_json(body: &str) -> bool {
    let t = body.trim();
    if !(t.starts_with('{') || t.starts_with('[')) {
        return false;
    }
    if !t.contains("\"tool\"") {
        return false;
    }
    KNOWN_TOOLS
        .iter()
        .any(|name| t.contains(&format!("\"{name}\"")))
}

fn parse_tool_block(
    body: &str,
    explicit: bool,
    out_calls: &mut Vec<ToolCall>,
    out_errors: &mut Vec<String>,
) {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        if explicit {
            out_errors.push("Empty ```antigravity-tool block".to_string());
        }
        return;
    }

    let parsed_items: Result<Vec<Value>, serde_json::Error> =
        match serde_json::from_str::<Value>(trimmed) {
            Ok(Value::Array(arr)) => Ok(arr),
            Ok(other) => Ok(vec![other]),
            Err(first_err) => {
                let repaired = repair_json(trimmed);
                match serde_json::from_str::<Value>(&repaired) {
                    Ok(Value::Array(arr)) => Ok(arr),
                    Ok(other) => Ok(vec![other]),
                    Err(_) => {
                        // Support multiple concatenated JSON tool objects (NDJSON) inside one fence
                        let stream =
                            serde_json::Deserializer::from_str(&repaired).into_iter::<Value>();
                        let mut multi = Vec::new();
                        let mut stream_ok = true;
                        for entry in stream {
                            match entry {
                                Ok(Value::Array(arr)) => multi.extend(arr),
                                Ok(val) => multi.push(val),
                                Err(_) => {
                                    stream_ok = false;
                                    break;
                                }
                            }
                        }
                        if stream_ok && !multi.is_empty() {
                            Ok(multi)
                        } else {
                            Err(first_err)
                        }
                    }
                }
            }
        };

    let items = match parsed_items {
        Ok(v) => v,
        Err(e) => {
            if explicit {
                out_errors.push(format!("Invalid JSON in antigravity-tool block: {e}"));
            }
            return;
        }
    };

    for item in items {
        let Some(obj) = item.as_object() else {
            if explicit {
                out_errors
                    .push("Tool block JSON must be an object or array of objects".to_string());
            }
            continue;
        };

        let Some(tool_name) = obj.get("tool").and_then(|v| v.as_str()).map(str::to_string) else {
            if explicit {
                out_errors.push("Missing string \"tool\" field in tool call JSON".to_string());
            }
            continue;
        };

        if !KNOWN_TOOLS.contains(&tool_name.as_str()) {
            if explicit {
                out_errors.push(format!(
                    "Unknown tool \"{tool_name}\". Valid tools: {}",
                    KNOWN_TOOLS.join(", ")
                ));
            }
            continue;
        }

        let dangerous = obj
            .get("dangerous")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let danger_reason = obj
            .get("danger_reason")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let call_id = obj
            .get("call_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("tc_{}", &Uuid::new_v4().simple().to_string()[..10]));

        let raw_json = serde_json::to_string(&item).unwrap_or_else(|_| trimmed.to_string());

        match serde_json::from_value::<ToolKind>(item) {
            Ok(kind) => {
                out_calls.push(ToolCall {
                    call_id,
                    kind,
                    dangerous,
                    danger_reason,
                    raw_json,
                });
            }
            Err(e) => {
                out_errors.push(format!("Invalid arguments for tool \"{tool_name}\": {e}"));
            }
        }
    }
}

/// Best-effort repair for three very common LLM JSON mistakes on Windows:
/// 1) Unescaped backslashes in Windows paths inside JSON strings (`"C:\Projects\..."`).
/// 2) Raw unescaped newlines/tabs inside JSON string values.
/// 3) Trailing commas before `}` or `]`.
fn repair_json(input: &str) -> String {
    let fixed_escapes = repair_string_literals(input);
    strip_trailing_commas(&fixed_escapes)
}

fn repair_string_literals(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 16);
    let mut in_string = false;
    let mut i = 0usize;

    while i < chars.len() {
        let c = chars[i];
        if !in_string {
            if c == '"' {
                in_string = true;
            }
            out.push(c);
            i += 1;
            continue;
        }

        if c == '"' {
            in_string = false;
            out.push(c);
            i += 1;
            continue;
        }

        if c == '\n' {
            out.push_str("\\n");
            i += 1;
            continue;
        }
        if c == '\r' {
            out.push_str("\\r");
            i += 1;
            continue;
        }
        if c == '\t' {
            out.push_str("\\t");
            i += 1;
            continue;
        }

        if c == '\\' {
            if i + 1 < chars.len() {
                let next = chars[i + 1];
                let is_valid_escape =
                    matches!(next, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't')
                        || (next == 'u'
                            && i + 5 < chars.len()
                            && chars[i + 2..i + 6].iter().all(|h| h.is_ascii_hexdigit()));
                if is_valid_escape {
                    out.push('\\');
                    out.push(next);
                    i += 2;
                } else {
                    // Escape invalid backslash (e.g. \U in C:\Users or \P in C:\Program)
                    out.push('\\');
                    out.push('\\');
                    i += 1;
                }
            } else {
                out.push('\\');
                out.push('\\');
                i += 1;
            }
            continue;
        }

        out.push(c);
        i += 1;
    }
    out
}

fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0usize;

    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }

        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }

        out.push(c);
        i += 1;
    }
    out
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank_run = 0usize;
    for line in s.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
        }
    }
    out.trim().to_string()
}
