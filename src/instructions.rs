use crate::config::{fnv1a_hex, normalize_display_path, strip_verbatim_prefix};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionScope {
    Global,
    Workspace,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstructionLayer {
    pub scope: InstructionScope,
    pub name: String,
    pub path: String,
    pub exists: bool,
    pub enabled: bool,
    pub chars: usize,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstructionsBundle {
    pub layers: Vec<InstructionLayer>,
    pub merged_markdown: String,
    pub total_chars: usize,
    pub truncated: bool,
    pub fingerprint: String,
    pub primary_global_path: String,
    pub primary_workspace_path: String,
}

pub fn primary_global_agents_path(data_dir: &Path) -> PathBuf {
    if let Some(home) = dirs::home_dir() {
        return strip_verbatim_prefix(home.join(".antigravity").join("AGENTS.md"));
    }
    strip_verbatim_prefix(data_dir.join("AGENTS.md"))
}

pub fn primary_workspace_agents_path(workspace_root: &Path) -> PathBuf {
    strip_verbatim_prefix(workspace_root.join("AGENTS.md"))
}

pub fn starter_global_agents_md() -> &'static str {
    r#"# Global Antigravity Agent Instructions

- Read existing files before editing; make minimal, targeted changes.
- Verify builds and tests after code edits before claiming completion.
- Keep responses concise, factual, and grounded in actual tool output.
- Never run destructive commands or force-push git history without explicit approval.
"#
}

/// Discovers and merges Global Antigravity + Workspace `AGENTS.md` / `.antigravity/rules/*.md` files.
pub fn load_instructions(
    workspace_root: &Path,
    data_dir: &Path,
    max_chars: usize,
) -> InstructionsBundle {
    let primary_global = primary_global_agents_path(data_dir);
    let primary_workspace = primary_workspace_agents_path(workspace_root);

    let mut candidates: Vec<(InstructionScope, String, PathBuf)> = Vec::new();

    if let Some(home) = dirs::home_dir() {
        candidates.push((
            InstructionScope::Global,
            "Global Antigravity AGENTS.md".to_string(),
            home.join(".antigravity").join("AGENTS.md"),
        ));
        collect_rule_dir(
            InstructionScope::Global,
            &home.join(".antigravity").join("rules"),
            &mut candidates,
        );
        candidates.push((
            InstructionScope::Global,
            "Global GEMINI.md".to_string(),
            home.join(".gemini").join("GEMINI.md"),
        ));
    }

    candidates.push((
        InstructionScope::Global,
        "Harness Global AGENTS.md".to_string(),
        data_dir.join("AGENTS.md"),
    ));

    candidates.push((
        InstructionScope::Workspace,
        "Workspace AGENTS.md".to_string(),
        workspace_root.join("AGENTS.md"),
    ));
    candidates.push((
        InstructionScope::Workspace,
        "Workspace GEMINI.md".to_string(),
        workspace_root.join("GEMINI.md"),
    ));
    candidates.push((
        InstructionScope::Workspace,
        "Workspace .antigravity/AGENTS.md".to_string(),
        workspace_root.join(".antigravity").join("AGENTS.md"),
    ));
    collect_rule_dir(
        InstructionScope::Workspace,
        &workspace_root.join(".antigravity").join("rules"),
        &mut candidates,
    );

    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut seen_hashes: HashSet<String> = HashSet::new();
    let mut layers: Vec<InstructionLayer> = Vec::new();

    for (scope, default_name, path) in candidates {
        let display = normalize_display_path(&path);
        let key = display.to_ascii_lowercase();
        if !seen_paths.insert(key) {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (fm_name, enabled, body) = parse_frontmatter(&raw);
        let trimmed = body.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        let hash = fnv1a_hex(trimmed.as_bytes());
        if enabled && !seen_hashes.insert(hash) {
            continue;
        }
        layers.push(InstructionLayer {
            scope,
            name: fm_name.unwrap_or(default_name),
            path: display,
            exists: true,
            enabled,
            chars: trimmed.len(),
            content: trimmed,
        });
    }

    let mut merged = String::new();
    let mut truncated = false;
    for layer in layers.iter().filter(|l| l.enabled && l.exists) {
        let scope_tag = match layer.scope {
            InstructionScope::Global => "Global",
            InstructionScope::Workspace => "Workspace",
        };
        let section = format!(
            "### [{scope_tag}] {} ({})\n{}\n\n",
            layer.name, layer.path, layer.content
        );
        if merged.len() + section.len() > max_chars {
            let remaining = max_chars.saturating_sub(merged.len());
            if remaining > 80 {
                let end = floor_char_boundary(&section, remaining.saturating_sub(48));
                merged.push_str(&section[..end]);
                merged.push_str("\n... [instructions truncated to char budget]\n");
            }
            truncated = true;
            break;
        }
        merged.push_str(&section);
    }

    let merged_trimmed = merged.trim().to_string();
    let fingerprint = fnv1a_hex(merged_trimmed.as_bytes());

    InstructionsBundle {
        layers,
        total_chars: merged_trimmed.len(),
        merged_markdown: merged_trimmed,
        truncated,
        fingerprint,
        primary_global_path: normalize_display_path(&primary_global),
        primary_workspace_path: normalize_display_path(&primary_workspace),
    }
}

pub fn save_instruction_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content.as_bytes())?;
    Ok(())
}

fn collect_rule_dir(
    scope: InstructionScope,
    dir: &Path,
    out: &mut Vec<(InstructionScope, String, PathBuf)>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("md"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    for f in files {
        let label = f
            .file_name()
            .map(|n| format!("Rule: {}", n.to_string_lossy()))
            .unwrap_or_else(|| "Rule".to_string());
        out.push((scope, label, f));
    }
}

fn parse_frontmatter(raw: &str) -> (Option<String>, bool, String) {
    let norm = raw.replace("\r\n", "\n");
    let Some(rest) = norm.strip_prefix("---\n") else {
        return (None, true, norm);
    };
    let Some(end_idx) = rest.find("\n---") else {
        return (None, true, norm);
    };
    let header = &rest[..end_idx];
    let after = &rest[end_idx + 4..];
    let body = after.strip_prefix('\n').unwrap_or(after).to_string();

    let mut name: Option<String> = None;
    let mut enabled = true;
    for line in header.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        match key.as_str() {
            "name" if !val.is_empty() => name = Some(val.to_string()),
            "enabled" | "always_apply" if (val.eq_ignore_ascii_case("false") || val == "0") => {
                enabled = false;
            }
            _ => {}
        }
    }
    (name, enabled, body)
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn merges_global_and_workspace_agents_md_with_frontmatter() {
        let tmp = TempDir::new().unwrap();
        let data_dir = tmp.path().join("data");
        let ws = tmp.path().join("project");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(ws.join(".antigravity").join("rules")).unwrap();

        std::fs::write(data_dir.join("AGENTS.md"), "Global harness rule A").unwrap();
        std::fs::write(ws.join("AGENTS.md"), "Workspace rule B").unwrap();
        std::fs::write(
            ws.join(".antigravity").join("rules").join("disabled.md"),
            "---\nname: SkipMe\nenabled: false\n---\nShould not appear",
        )
        .unwrap();
        std::fs::write(
            ws.join(".antigravity").join("rules").join("rust.md"),
            "---\nname: RustStyle\nenabled: true\n---\nAlways run cargo test",
        )
        .unwrap();

        let bundle = load_instructions(&ws, &data_dir, 16_000);
        assert!(bundle.merged_markdown.contains("Global harness rule A"));
        assert!(bundle.merged_markdown.contains("Workspace rule B"));
        assert!(bundle.merged_markdown.contains("Always run cargo test"));
        assert!(!bundle.merged_markdown.contains("Should not appear"));
    }
}
