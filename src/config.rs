use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum SafetyMode {
    /// Automatically runs normal commands and workspace edits, pausing whenever
    /// Gemini flags `dangerous: true` / `[DANGEROUS]` OR local safety rules match.
    #[default]
    FullAutoDangerGuard,
    /// Automatically runs read-only tools and workspace file edits, prompting for
    /// non-allowlisted shell commands and any high-risk operations.
    SafeAuto,
    /// Allows reading, editing, and running commands outside the workspace sandbox
    /// without prompting, while still enforcing Danger Guard on destructive commands.
    Turbo,
    /// Bypasses all safety prompts and workspace boundaries (allows all commands).
    Dangerous,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HarnessConfig {
    pub port: u16,
    pub workspace_root: PathBuf,
    pub chrome_path: Option<PathBuf>,
    pub profile_dir: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub selectors_path: Option<PathBuf>,
    pub headless: bool,
    pub max_auto_turns: usize,
    pub command_timeout_secs: u64,
    pub max_tool_result_bytes: usize,
    pub safety_mode: SafetyMode,
    pub open_app_window: bool,
    pub gemini_url: String,
    pub no_browser_autostart: bool,
    pub allow_self_edit: bool,
    pub max_instruction_chars: usize,
    pub default_reasoning: String,
}

impl Default for HarnessConfig {
    fn default() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let data_dir = default_data_dir();
        Self {
            port: 3141,
            workspace_root: cwd,
            chrome_path: detect_browser_path(),
            profile_dir: None,
            data_dir,
            selectors_path: None,
            headless: true,
            max_auto_turns: 25,
            command_timeout_secs: 120,
            max_tool_result_bytes: 14_000,
            safety_mode: SafetyMode::FullAutoDangerGuard,
            open_app_window: false,
            gemini_url: "https://gemini.google.com/app".to_string(),
            no_browser_autostart: false,
            allow_self_edit: false,
            max_instruction_chars: 24_000,
            default_reasoning: "medium".to_string(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct PartialFileConfig {
    port: Option<u16>,
    workspace_root: Option<PathBuf>,
    chrome_path: Option<PathBuf>,
    profile_dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    selectors_path: Option<PathBuf>,
    headless: Option<bool>,
    max_auto_turns: Option<usize>,
    command_timeout_secs: Option<u64>,
    max_tool_result_bytes: Option<usize>,
    safety_mode: Option<SafetyMode>,
    open_app_window: Option<bool>,
    gemini_url: Option<String>,
    allow_self_edit: Option<bool>,
    max_instruction_chars: Option<usize>,
    default_reasoning: Option<String>,
}

impl HarnessConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn load_with_overrides(
        workspace_override: Option<PathBuf>,
        port_override: Option<u16>,
        headless_override: Option<bool>,
        chrome_override: Option<PathBuf>,
        profile_override: Option<PathBuf>,
        safety_mode_override: Option<SafetyMode>,
        open_app_window: bool,
        gemini_url_override: Option<String>,
        no_browser_autostart: bool,
        allow_self_edit_override: bool,
    ) -> Result<Self> {
        let mut cfg = Self::default();

        // 1. Load global config in %LOCALAPPDATA%\gemini-harness\config.toml if present
        let global_cfg_path = cfg.data_dir.join("config.toml");
        if global_cfg_path.exists()
            && let Ok(raw) = std::fs::read_to_string(&global_cfg_path)
            && let Ok(parsed) = toml::from_str::<PartialFileConfig>(&raw)
        {
            cfg.apply_partial(parsed);
        }

        // Apply workspace override early so we can check workspace-local config
        if let Some(ws) = workspace_override {
            cfg.workspace_root = ws;
        }

        // 2. Load optional workspace-local config if user created one
        for candidate in [
            cfg.workspace_root.join(".gemini-harness.toml"),
            cfg.workspace_root
                .join(".gemini-harness")
                .join("config.toml"),
        ] {
            if candidate.exists() {
                if let Ok(raw) = std::fs::read_to_string(&candidate)
                    && let Ok(parsed) = toml::from_str::<PartialFileConfig>(&raw)
                {
                    cfg.apply_partial(parsed);
                }
                break;
            }
        }

        // 3. CLI overrides take highest precedence
        if let Some(port) = port_override {
            cfg.port = port;
        }
        if let Some(headless) = headless_override {
            cfg.headless = headless;
        }
        if let Some(chrome) = chrome_override {
            cfg.chrome_path = Some(chrome);
        }
        if let Some(profile) = profile_override {
            cfg.profile_dir = Some(profile);
        }
        if let Some(mode) = safety_mode_override {
            cfg.safety_mode = mode;
        }
        if open_app_window {
            cfg.open_app_window = true;
        }
        if let Some(url) = gemini_url_override {
            cfg.gemini_url = url;
        }
        cfg.no_browser_autostart = no_browser_autostart;
        if allow_self_edit_override {
            cfg.allow_self_edit = true;
        }

        if cfg.chrome_path.is_none() {
            cfg.chrome_path = detect_browser_path();
        }

        // Canonicalize workspace root if possible
        if let Ok(canon) = std::fs::canonicalize(&cfg.workspace_root) {
            cfg.workspace_root = strip_verbatim_prefix(canon);
        }

        Ok(cfg)
    }

    fn apply_partial(&mut self, p: PartialFileConfig) {
        if let Some(v) = p.port {
            self.port = v;
        }
        if let Some(v) = p.workspace_root {
            self.workspace_root = v;
        }
        if let Some(v) = p.chrome_path {
            self.chrome_path = Some(v);
        }
        if let Some(v) = p.profile_dir {
            self.profile_dir = Some(v);
        }
        if let Some(v) = p.data_dir {
            self.data_dir = v;
        }
        if let Some(v) = p.selectors_path {
            self.selectors_path = Some(v);
        }
        if let Some(v) = p.headless {
            self.headless = v;
        }
        if let Some(v) = p.max_auto_turns {
            self.max_auto_turns = v;
        }
        if let Some(v) = p.command_timeout_secs {
            self.command_timeout_secs = v;
        }
        if let Some(v) = p.max_tool_result_bytes {
            self.max_tool_result_bytes = v;
        }
        if let Some(v) = p.safety_mode {
            self.safety_mode = v;
        }
        if let Some(v) = p.open_app_window {
            self.open_app_window = v;
        }
        if let Some(v) = p.gemini_url {
            self.gemini_url = v;
        }
        if let Some(v) = p.allow_self_edit {
            self.allow_self_edit = v;
        }
        if let Some(v) = p.max_instruction_chars {
            self.max_instruction_chars = v;
        }
        if let Some(v) = p.default_reasoning {
            self.default_reasoning = v;
        }
    }

    /// Resolves a browser-binary-specific profile directory so Chrome and Edge
    /// never share an App-Bound-Encrypted cookie store on Windows.
    pub fn resolved_profile_dir(&self) -> PathBuf {
        if let Some(ref custom) = self.profile_dir {
            return custom.clone();
        }
        let browser_key = match self.chrome_path.as_ref() {
            Some(p) => {
                let lower = p.to_string_lossy().to_ascii_lowercase();
                if lower.contains("msedge") {
                    "edge-profile".to_string()
                } else if lower.contains("chrome") {
                    "chrome-profile".to_string()
                } else {
                    format!("browser-{}", fnv1a_hex(lower.as_bytes()))
                }
            }
            None => "chrome-profile".to_string(),
        };
        self.data_dir.join("profiles").join(browser_key)
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("gemini_harness.sqlite3")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    pub fn artifacts_dir(&self) -> PathBuf {
        self.data_dir.join("artifacts")
    }

    pub fn uploads_dir(&self) -> PathBuf {
        self.data_dir.join("uploads")
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.resolved_profile_dir())?;
        std::fs::create_dir_all(self.logs_dir())?;
        std::fs::create_dir_all(self.artifacts_dir())?;
        std::fs::create_dir_all(self.uploads_dir())?;
        Ok(())
    }
}

pub fn default_data_dir() -> PathBuf {
    if let Some(base) = dirs::data_local_dir() {
        return base.join("gemini-harness");
    }
    PathBuf::from(".gemini-harness")
}

pub fn detect_browser_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(&local)
                    .join("Google")
                    .join("Chrome")
                    .join("Application")
                    .join("chrome.exe"),
            );
        }
        candidates.push(PathBuf::from(
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        ));
        candidates.push(PathBuf::from(
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        ));
        for path in candidates {
            if path.is_file() {
                return Some(path);
            }
        }
        None
    }

    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ];
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let candidates = [
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/usr/bin/microsoft-edge",
        ];
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }
}

/// Removes the Windows `\\?\` extended-length verbatim path prefix for cleaner display
/// and compatibility with PowerShell / external tools.
pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{}", stripped));
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
        path
    }
    #[cfg(not(windows))]
    {
        path
    }
}

pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub fn normalize_display_path(path: &Path) -> String {
    strip_verbatim_prefix(path.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
}
