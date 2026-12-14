use std::collections::HashSet;
use std::path::{Path, PathBuf};

use regex::Regex;
use sha2::{Digest, Sha256};

/// Extract `@relative/path` file references from a user prompt and resolve them
/// safely inside `workspace_root`, deduplicating by SHA-256 content hash.
#[derive(Debug, Clone)]
pub struct AutoAttachedFile {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub sha256: String,
    pub size_bytes: u64,
}

pub fn extract_at_file_mentions(prompt: &str) -> Vec<String> {
    let re = Regex::new(r"(?:^|\s)@([A-Za-z0-9_./\\-]+)").expect("valid @file regex");
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for cap in re.captures_iter(prompt) {
        if let Some(m) = cap.get(1) {
            let raw = m
                .as_str()
                .trim_end_matches(&['.', ',', ';', ':', ')', ']', '"', '\''][..]);
            if !raw.is_empty() && seen.insert(raw.to_string()) {
                out.push(raw.to_string());
            }
        }
    }
    out
}

pub fn resolve_auto_attachments(
    workspace_root: &Path,
    prompt: &str,
    already_attached_hashes: &mut HashSet<String>,
    max_bytes_per_file: u64,
) -> Vec<AutoAttachedFile> {
    let Ok(canon_ws) = workspace_root.canonicalize() else {
        return Vec::new();
    };
    let mut results = Vec::new();
    for rel in extract_at_file_mentions(prompt) {
        let candidate = workspace_root.join(&rel);
        let Ok(canon) = candidate.canonicalize() else {
            continue;
        };
        if !canon.starts_with(&canon_ws) || !canon.is_file() {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&canon) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > max_bytes_per_file {
            continue;
        }
        let Ok(bytes) = std::fs::read(&canon) else {
            continue;
        };
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let sha256 = format!("{:x}", hasher.finalize());
        if !already_attached_hashes.insert(sha256.clone()) {
            continue;
        }
        results.push(AutoAttachedFile {
            rel_path: rel.replace('\\', "/"),
            abs_path: canon,
            sha256,
            size_bytes: meta.len(),
        });
    }
    results
}
