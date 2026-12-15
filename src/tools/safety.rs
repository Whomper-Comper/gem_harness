use crate::config::SafetyMode;
use crate::protocol::{ToolCall, ToolKind};
use crate::tools::resolve_workspace_path;
use crate::workspace::is_inside_harness_repo;
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyDecision {
    Allow,
    RequireApproval { reasons: Vec<String> },
}

impl SafetyDecision {
    pub fn requires_approval(&self) -> bool {
        matches!(self, SafetyDecision::RequireApproval { .. })
    }

    pub fn reasons(&self) -> &[String] {
        match self {
            SafetyDecision::Allow => &[],
            SafetyDecision::RequireApproval { reasons } => reasons,
        }
    }
}

struct DangerRule {
    regex: Regex,
    description: &'static str,
}

fn danger_command_rules() -> &'static [DangerRule] {
    static RULES: OnceLock<Vec<DangerRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let patterns: &[(&str, &'static str)] = &[
            (
                r"(?i)\brm\s+-[a-z]*[rf][a-z]*\b",
                "Recursive or forced file removal (rm)",
            ),
            (
                r"(?i)\b(remove-item|ri|del|erase|rd|rmdir)\b.*(-recurse|-force|-r\b|-fo\b|/s\b|/q\b)",
                "Recursive or forced PowerShell/CMD deletion",
            ),
            (
                r"(?i)\b(format|diskpart|bcdedit|cipher\s+/w)\b",
                "Disk or system boot modification command",
            ),
            (
                r"(?i)\b(shutdown|restart-computer|stop-computer)\b",
                "System shutdown or reboot command",
            ),
            (
                r"(?i)\breg\s+(delete|add|import)\b",
                "Windows Registry modification",
            ),
            (
                r"(?i)\bgit\s+reset\s+--hard\b",
                "Destructive git reset --hard",
            ),
            (
                r"(?i)\bgit\s+push\b.*(--force\b|-f\b|--force-with-lease\b)",
                "Force pushing git history",
            ),
            (
                r"(?i)\bgit\s+clean\s+-[a-z]*f",
                "Destructive git clean removing untracked files",
            ),
            (
                r"(?i)\bgit\s+branch\s+-D\b",
                "Force deleting a git branch",
            ),
            (
                r"(?i)\b(invoke-expression|iex)\b",
                "Dynamic PowerShell code execution (Invoke-Expression / iex)",
            ),
            (
                r"(?i)\b(invoke-webrequest|iwr|irm|curl|wget)\b.*\|\s*(iex|invoke-expression|powershell|pwsh|sh|bash)\b",
                "Downloading and piping remote script directly into shell",
            ),
            (
                r"(?i)-(encodedcommand|enc|e)\s+[A-Za-z0-9+/=]{12,}",
                "Encoded PowerShell command payload",
            ),
            (
                r"(?i)\b(sudo|runas)\b|start-process\b.*-verb\s+runas\b",
                "Privilege elevation requested",
            ),
            (
                r"(?i)\bset-executionpolicy\b",
                "Modifying PowerShell execution policy",
            ),
            (
                r"(?i)\b(npm\s+i(nstall)?\s+(-g|--global)|winget\s+(install|uninstall)|choco\s+(install|uninstall)|scoop\s+(install|uninstall)|cargo\s+install)\b",
                "Global package installation or removal",
            ),
            (
                r"(?i)(\.ssh\\|\.ssh/|\$profile\b|c:\\windows\\|system32|/etc/passwd|/etc/sudoers)",
                "References sensitive system or user credential paths",
            ),
        ];
        patterns
            .iter()
            .map(|(pat, desc)| DangerRule {
                regex: Regex::new(pat).expect("valid safety regex"),
                description: desc,
            })
            .collect()
    })
}

fn safe_auto_allowlist() -> &'static [Regex] {
    static ALLOW: OnceLock<Vec<Regex>> = OnceLock::new();
    ALLOW.get_or_init(|| {
        let patterns = [
            r"(?i)^cargo\s+(test|check|build|clippy|fmt\s+--check|doc|--version)\b",
            r"(?i)^rustc\s+(--version|-vV)\b",
            r"(?i)^git\s+(status|diff|log|branch|show|rev-parse)\b",
            r"(?i)^(pytest|python\s+-m\s+pytest|python\s+--version|py\s+--version)\b",
            r"(?i)^(npm|pnpm|yarn)\s+(test|run\s+test|run\s+lint|run\s+build|--version)\b",
            r"(?i)^(node|go|java|dotnet)\s+(--version|version|test)\b",
            r"(?i)^(rg|ls|dir|pwd|get-childitem|get-location|where\.exe|which)\b",
        ];
        patterns
            .iter()
            .map(|p| Regex::new(p).expect("valid allowlist regex"))
            .collect()
    })
}

fn has_shell_metacharacters(cmd: &str) -> bool {
    cmd.contains(';')
        || cmd.contains("&&")
        || cmd.contains("||")
        || cmd.contains('|')
        || cmd.contains('`')
        || cmd.contains("$(")
        || cmd.contains('>')
        || cmd.contains('\n')
        || cmd.contains('\r')
}

fn unwrap_shell_wrappers(command: &str) -> String {
    static WRAPPER_RE: OnceLock<Regex> = OnceLock::new();
    let re = WRAPPER_RE.get_or_init(|| {
        Regex::new(
            r#"(?is)^(?:(?:cmd(?:\.exe)?)\s+(?:/[a-z]+\s+)*/c|(?:powershell(?:\.exe)?|pwsh(?:\.exe)?)\s+(?:-[a-z]+\s+)*(?:-command|-c)|(?:sh|bash|zsh)\s+(?:-[a-z]+\s+)*-c)\s+(.+)$"#,
        )
        .expect("valid shell wrapper regex")
    });

    let mut current = command.trim().to_string();
    for _ in 0..4 {
        let Some(caps) = re.captures(&current) else {
            break;
        };
        let mut inner = caps[1].trim().to_string();
        if (inner.starts_with('"') && inner.ends_with('"') && inner.len() >= 2)
            || (inner.starts_with('\'') && inner.ends_with('\'') && inner.len() >= 2)
        {
            inner = inner[1..inner.len() - 1].trim().to_string();
        }
        if inner.is_empty() || inner == current {
            break;
        }
        current = inner;
    }
    current
}

fn is_sensitive_workspace_file(path: &Path) -> Option<&'static str> {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if normalized.contains("/.git/hooks/") || normalized.ends_with("/.git/config") {
        return Some("Targets git internal configuration or hooks");
    }
    if normalized.contains("/.ssh/")
        || normalized.ends_with("/.env")
        || normalized.contains("/.env.")
        || normalized.ends_with("/id_rsa")
        || normalized.ends_with("/id_ed25519")
        || normalized.ends_with("/.npmrc")
        || normalized.ends_with("/.pypirc")
    {
        return Some("Targets sensitive credentials or environment secrets");
    }
    None
}

/// Evaluates a tool call with self-repo protection enabled (`allow_self_edit = false`).
pub fn evaluate_safety(call: &ToolCall, workspace_root: &Path, mode: SafetyMode) -> SafetyDecision {
    evaluate_safety_with_policy(call, workspace_root, mode, false)
}

const SELF_REPO_REASON: &str = "Targets the gemini-harness source repository (self-repo protection; unlock with --allow-self-edit)";

/// Full safety evaluation. When `allow_self_edit` is false, any mutating tool
/// (`write_file`, `edit_file`, `run_command`) that targets the gemini-harness repo
/// requires Danger Guard approval.
pub fn evaluate_safety_with_policy(
    call: &ToolCall,
    workspace_root: &Path,
    mode: SafetyMode,
    allow_self_edit: bool,
) -> SafetyDecision {
    if mode == SafetyMode::Dangerous {
        return SafetyDecision::Allow;
    }

    let allow_outside_workspace = mode == SafetyMode::Turbo;
    let mut reasons: Vec<String> = Vec::new();

    if call.dangerous {
        let reason = call
            .danger_reason
            .clone()
            .unwrap_or_else(|| "Marked dangerous by Gemini".to_string());
        reasons.push(format!("Gemini flagged dangerous: {reason}"));
    }

    match &call.kind {
        ToolKind::RunCommand { command, cwd, .. } => {
            match resolve_workspace_path(workspace_root, cwd) {
                Ok((resolved_cwd, inside)) => {
                    if !inside && !allow_outside_workspace {
                        reasons.push(format!(
                            "Command working directory is outside workspace: {}",
                            resolved_cwd.display()
                        ));
                    }
                    if !allow_self_edit && is_inside_harness_repo(&resolved_cwd) {
                        reasons.push(SELF_REPO_REASON.to_string());
                    }
                }
                Err(e) => {
                    reasons.push(format!("Could not verify workspace boundary for cwd: {e}"));
                }
            }
            let unwrapped = unwrap_shell_wrappers(command);
            for rule in danger_command_rules() {
                if rule.regex.is_match(command) || rule.regex.is_match(&unwrapped) {
                    reasons.push(format!("Local safety rule: {}", rule.description));
                }
            }
            if mode == SafetyMode::SafeAuto && reasons.is_empty() {
                let trimmed = unwrapped.trim();
                let is_allowlisted = !has_shell_metacharacters(trimmed)
                    && safe_auto_allowlist().iter().any(|re| re.is_match(trimmed));
                if !is_allowlisted {
                    reasons.push(
                        "Safe Auto mode requires confirmation for non-allowlisted shell commands"
                            .to_string(),
                    );
                }
            }
        }
        ToolKind::RunVerify { command, cwd, .. } => {
            match resolve_workspace_path(workspace_root, cwd) {
                Ok((resolved_cwd, inside)) => {
                    if !inside && !allow_outside_workspace {
                        reasons.push(format!(
                            "Verify working directory is outside workspace: {}",
                            resolved_cwd.display()
                        ));
                    }
                    if !allow_self_edit && is_inside_harness_repo(&resolved_cwd) {
                        reasons.push(SELF_REPO_REASON.to_string());
                    }
                }
                Err(e) => {
                    reasons.push(format!("Could not verify workspace boundary for cwd: {e}"));
                }
            }
            if let Some(cmd) = command.as_deref().filter(|s| !s.trim().is_empty()) {
                let unwrapped = unwrap_shell_wrappers(cmd);
                for rule in danger_command_rules() {
                    if rule.regex.is_match(cmd) || rule.regex.is_match(&unwrapped) {
                        reasons.push(format!("Local safety rule: {}", rule.description));
                    }
                }
                if mode == SafetyMode::SafeAuto && reasons.is_empty() {
                    let trimmed = unwrapped.trim();
                    let is_allowlisted = !has_shell_metacharacters(trimmed)
                        && safe_auto_allowlist().iter().any(|re| re.is_match(trimmed));
                    if !is_allowlisted {
                        reasons.push(
                            "Safe Auto mode requires confirmation for non-allowlisted verify commands"
                                .to_string(),
                        );
                    }
                }
            }
        }
        ToolKind::WriteFile { path, .. }
        | ToolKind::EditFile { path, .. }
        | ToolKind::MultiEditFile { path, .. } => {
            match resolve_workspace_path(workspace_root, path) {
                Ok((resolved, inside)) => {
                    if !inside && !allow_outside_workspace {
                        reasons.push(format!(
                            "File write target escapes workspace root: {}",
                            resolved.display()
                        ));
                    }
                    if let Some(note) = is_sensitive_workspace_file(&resolved) {
                        reasons.push(format!("Local safety rule: {note}"));
                    }
                    if !allow_self_edit && is_inside_harness_repo(&resolved) {
                        reasons.push(SELF_REPO_REASON.to_string());
                    }
                }
                Err(e) => {
                    reasons.push(format!("Could not verify workspace boundary for path: {e}"));
                }
            }
        }
        ToolKind::ReadFile { path, .. }
        | ToolKind::FileOutline { path, .. }
        | ToolKind::AttachFile { path }
        | ToolKind::SendFile { path, .. } => match resolve_workspace_path(workspace_root, path) {
            Ok((resolved, inside)) => {
                if !inside && !allow_outside_workspace {
                    reasons.push(format!(
                        "Target path is outside workspace root: {}",
                        resolved.display()
                    ));
                }
                if let Some(note) = is_sensitive_workspace_file(&resolved) {
                    reasons.push(format!("Local safety rule: {note}"));
                }
            }
            Err(e) => {
                reasons.push(format!("Could not verify workspace boundary for path: {e}"));
            }
        },
        ToolKind::ListDir { path, .. }
        | ToolKind::SearchFiles { path, .. }
        | ToolKind::GitStatus { path }
        | ToolKind::GitDiff { path, .. } => match resolve_workspace_path(workspace_root, path) {
            Ok((resolved, inside)) => {
                if !inside && !allow_outside_workspace {
                    reasons.push(format!(
                        "Target path is outside workspace root: {}",
                        resolved.display()
                    ));
                }
            }
            Err(e) => {
                reasons.push(format!("Could not verify workspace boundary for path: {e}"));
            }
        },
        ToolKind::RequestContinue { .. }
        | ToolKind::AskUser { .. }
        | ToolKind::InvokeSubagent { .. } => {}
    }

    if reasons.is_empty() {
        SafetyDecision::Allow
    } else {
        SafetyDecision::RequireApproval { reasons }
    }
}
