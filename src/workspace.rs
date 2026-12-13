use crate::config::{normalize_display_path, strip_verbatim_prefix};
use ignore::WalkBuilder;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitSummary {
    pub branch: String,
    pub dirty_files: usize,
}

/// Checks whether a directory is the `gemini-harness` repository root itself.
pub fn is_harness_repo_dir(dir: &Path) -> bool {
    let cargo_toml = dir.join("Cargo.toml");
    let selectors = dir.join("selectors.json");
    if !cargo_toml.is_file() || !selectors.is_file() {
        return false;
    }
    if let Ok(raw) = std::fs::read_to_string(&cargo_toml) {
        return raw.contains("name = \"gemini-harness\"")
            || raw.contains("name = 'gemini-harness'");
    }
    false
}

/// Resolves the canonical path of `path` (or its deepest existing ancestor) without
/// Windows verbatim `\\?\` prefixes.
pub fn resolve_existing_canonical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }

    let mut cur = normalized.clone();
    let mut tail = Vec::new();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        if !cur.pop() {
            break;
        }
    }

    let mut out = if cur.exists() {
        strip_verbatim_prefix(std::fs::canonicalize(&cur).unwrap_or(cur))
    } else {
        normalized
    };
    for comp in tail.into_iter().rev() {
        out.push(comp);
    }
    out
}

/// Returns true if `path` equals or is nested inside the `gemini-harness` source repository.
pub fn is_inside_harness_repo(path: &Path) -> bool {
    let resolved = resolve_existing_canonical(path);
    for anc in resolved.ancestors() {
        if is_harness_repo_dir(anc) {
            return true;
        }
    }
    false
}

/// Returns the isolated default scratch workspace directory under `%LOCALAPPDATA%\gemini-harness\workspaces\scratch`.
pub fn default_scratch_workspace(data_dir: &Path) -> PathBuf {
    let dir = data_dir.join("workspaces").join("scratch");
    let _ = std::fs::create_dir_all(&dir);
    let readme = dir.join("README.txt");
    if !readme.exists() {
        let _ = std::fs::write(
            &readme,
            "Isolated default scratch workspace for gemini-harness.\nSwitch or create a dedicated project workspace from the top bar.\n",
        );
    }
    strip_verbatim_prefix(std::fs::canonicalize(&dir).unwrap_or(dir))
}

/// Suggested parent folder for creating new projects from the UI.
pub fn default_projects_parent(data_dir: &Path) -> PathBuf {
    if let Some(home) = dirs::home_dir() {
        let candidate = home.join("Projects");
        if candidate.is_dir() {
            return strip_verbatim_prefix(candidate);
        }
    }
    let fallback = data_dir.join("workspaces");
    let _ = std::fs::create_dir_all(&fallback);
    strip_verbatim_prefix(fallback)
}

pub fn git_summary(workspace_root: &Path) -> Option<GitSummary> {
    let branch_out = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(workspace_root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !branch_out.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&branch_out.stdout)
        .trim()
        .to_string();
    if branch.is_empty() {
        return None;
    }
    let status_out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(workspace_root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok();
    let dirty_files = status_out
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        })
        .unwrap_or(0);
    Some(GitSummary {
        branch,
        dirty_files,
    })
}

pub fn detect_project_stack(workspace_root: &Path) -> Vec<&'static str> {
    let mut stack = Vec::new();
    if workspace_root.join("Cargo.toml").is_file() {
        stack.push("Rust/Cargo");
    }
    if workspace_root.join("package.json").is_file() {
        stack.push("Node.js");
    }
    if workspace_root.join("pyproject.toml").is_file()
        || workspace_root.join("requirements.txt").is_file()
    {
        stack.push("Python");
    }
    if workspace_root.join("go.mod").is_file() {
        stack.push("Go");
    }
    if workspace_root.join("CMakeLists.txt").is_file() {
        stack.push("C/C++");
    }
    stack
}

pub fn build_workspace_tree(workspace_root: &Path, max_depth: usize, max_entries: usize) -> String {
    if !workspace_root.is_dir() {
        return "(directory not found)".to_string();
    }
    let mut lines = Vec::new();
    let mut truncated = false;
    let walker = WalkBuilder::new(workspace_root)
        .max_depth(Some(max_depth.clamp(1, 4)))
        .hidden(false)
        .git_ignore(true)
        .sort_by_file_path(|a, b| a.cmp(b))
        .build();

    for dent in walker.flatten() {
        if dent.depth() == 0 {
            continue;
        }
        let rel = dent
            .path()
            .strip_prefix(workspace_root)
            .unwrap_or(dent.path())
            .to_string_lossy()
            .replace('\\', "/");
        if rel == ".git"
            || rel.starts_with(".git/")
            || rel == "target"
            || rel.starts_with("target/")
        {
            continue;
        }
        if lines.len() >= max_entries {
            truncated = true;
            break;
        }
        let is_dir = dent.metadata().map(|m| m.is_dir()).unwrap_or(false);
        if is_dir {
            lines.push(format!("{rel}/"));
        } else {
            lines.push(rel);
        }
    }

    if lines.is_empty() {
        return "(empty workspace)".to_string();
    }
    if truncated {
        lines.push(format!("... (truncated at {max_entries} entries)"));
    }
    lines.join("\n")
}

pub fn workspace_display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| normalize_display_path(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn detects_self_repo_and_protects_nested_paths() {
        let tmp = TempDir::new().unwrap();
        let fake_repo = tmp.path().join("gem_harness");
        let nested = fake_repo.join("src").join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(
            fake_repo.join("Cargo.toml"),
            "[package]\nname = \"gemini-harness\"\n",
        )
        .unwrap();
        std::fs::write(fake_repo.join("selectors.json"), "{}").unwrap();

        let other = tmp.path().join("my_app");
        std::fs::create_dir_all(&other).unwrap();

        assert!(is_harness_repo_dir(&fake_repo));
        assert!(is_inside_harness_repo(&fake_repo));
        assert!(is_inside_harness_repo(&nested.join("new_file.rs")));
        assert!(!is_inside_harness_repo(&other));
    }

    #[test]
    fn creates_scratch_workspace_and_builds_tree() {
        let tmp = TempDir::new().unwrap();
        let scratch = default_scratch_workspace(tmp.path());
        assert!(scratch.is_dir());
        assert!(scratch.join("README.txt").is_file());
        let tree = build_workspace_tree(&scratch, 2, 20);
        assert!(tree.contains("README.txt"));
    }
}
