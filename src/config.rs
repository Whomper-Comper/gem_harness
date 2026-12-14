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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BrowserEngine {
    #[default]
    Chrome,
    Firefox,
}

impl BrowserEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Firefox => "firefox",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "chrome" | "chromium" | "edge" | "cdp" => Some(Self::Chrome),
            "firefox" | "gecko" | "bidi" => Some(Self::Firefox),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FirefoxContainerMode {
    #[default]
    PersistentContainer,
    EphemeralBidi,
    MultiAccount,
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
    pub prompt_upload_threshold_bytes: usize,
    pub max_uploaded_tool_result_bytes: usize,
    pub account: Option<String>,
    pub safety_mode: SafetyMode,
    pub open_app_window: bool,
    pub gemini_url: String,
    pub no_browser_autostart: bool,
    pub allow_self_edit: bool,
    pub max_instruction_chars: usize,
    pub default_reasoning: String,
    pub browser_engine: BrowserEngine,
    pub firefox_path: Option<PathBuf>,
    pub firefox_container_mode: FirefoxContainerMode,
    pub discord_bridge: crate::integrations::discord_bridge::DiscordBridgeConfig,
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
            prompt_upload_threshold_bytes: 1_024,
            max_uploaded_tool_result_bytes: 48_000,
            account: None,
            safety_mode: SafetyMode::FullAutoDangerGuard,
            open_app_window: false,
            gemini_url: "https://gemini.google.com/app".to_string(),
            no_browser_autostart: false,
            allow_self_edit: false,
            max_instruction_chars: 24_000,
            default_reasoning: "medium".to_string(),
            browser_engine: BrowserEngine::Chrome,
            firefox_path: detect_firefox_path(),
            firefox_container_mode: FirefoxContainerMode::PersistentContainer,
            discord_bridge: crate::integrations::discord_bridge::DiscordBridgeConfig::default(),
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
    prompt_upload_threshold_bytes: Option<usize>,
    max_uploaded_tool_result_bytes: Option<usize>,
    account: Option<String>,
    safety_mode: Option<SafetyMode>,
    open_app_window: Option<bool>,
    gemini_url: Option<String>,
    allow_self_edit: Option<bool>,
    max_instruction_chars: Option<usize>,
    default_reasoning: Option<String>,
    browser_engine: Option<BrowserEngine>,
    firefox_path: Option<PathBuf>,
    firefox_container_mode: Option<FirefoxContainerMode>,
    discord_bridge: Option<crate::integrations::discord_bridge::DiscordBridgeConfig>,
}

impl HarnessConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn load_with_overrides(
        workspace_override: Option<PathBuf>,
        port_override: Option<u16>,
        headless_override: Option<bool>,
        chrome_override: Option<PathBuf>,
        profile_override: Option<PathBuf>,
        account_override: Option<String>,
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
        if let Some(acc) = account_override {
            let clean = sanitize_account_name(&acc);
            if !clean.is_empty() {
                cfg.account = Some(clean);
            }
        } else if cfg.account.is_none()
            && cfg.profile_dir.is_none()
            && let Ok(saved) = std::fs::read_to_string(cfg.active_account_file())
        {
            let clean = sanitize_account_name(&saved);
            if !clean.is_empty() {
                cfg.account = Some(clean);
            }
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
        if let Some(v) = p.prompt_upload_threshold_bytes {
            self.prompt_upload_threshold_bytes = v;
        }
        if let Some(v) = p.max_uploaded_tool_result_bytes {
            self.max_uploaded_tool_result_bytes = v;
        }
        if let Some(v) = p.account {
            self.account = Some(v);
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
        if let Some(v) = p.browser_engine {
            self.browser_engine = v;
        }
        if let Some(v) = p.firefox_path {
            self.firefox_path = Some(v);
        }
        if let Some(v) = p.firefox_container_mode {
            self.firefox_container_mode = v;
        }
        if let Some(v) = p.discord_bridge {
            self.discord_bridge = v;
        }
    }

    fn browser_profile_key(&self) -> String {
        if self.browser_engine == BrowserEngine::Firefox {
            return "firefox-profile".to_string();
        }
        match self.chrome_path.as_ref() {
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
        }
    }

    pub fn active_account_name(&self) -> String {
        self.account
            .as_deref()
            .map(sanitize_account_name)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn profile_dir_for_account(&self, account: Option<&str>) -> PathBuf {
        let browser_key = self.browser_profile_key();
        let slug = account
            .map(sanitize_account_name)
            .filter(|s| !s.is_empty() && s != "default");
        match slug {
            Some(name) => self
                .data_dir
                .join("profiles")
                .join("accounts")
                .join(name)
                .join(browser_key),
            None => self.data_dir.join("profiles").join(browser_key),
        }
    }

    /// Resolves a browser-binary-specific profile directory so Chrome and Edge
    /// never share an App-Bound-Encrypted cookie store on Windows.
    pub fn resolved_profile_dir(&self) -> PathBuf {
        if let Some(ref custom) = self.profile_dir {
            return custom.clone();
        }
        self.profile_dir_for_account(self.account.as_deref())
    }

    pub fn list_saved_accounts(&self) -> Vec<(String, PathBuf, bool)> {
        let browser_key = self.browser_profile_key();
        let mut accounts = Vec::new();
        let default_dir = self.profile_dir_for_account(None);
        let default_exists = default_dir.join("Default").exists() || default_dir.exists();
        accounts.push(("default".to_string(), default_dir, default_exists));

        let accounts_root = self.data_dir.join("profiles").join("accounts");
        if let Ok(entries) = std::fs::read_dir(&accounts_root) {
            let mut named: Vec<(String, PathBuf, bool)> = entries
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if !p.is_dir() {
                        return None;
                    }
                    let raw_name = e.file_name().to_string_lossy().into_owned();
                    let name = sanitize_account_name(&raw_name);
                    if name.is_empty() || name == "default" {
                        return None;
                    }
                    let prof = p.join(&browser_key);
                    let has_data = prof.join("Default").exists() || prof.exists();
                    Some((name, prof, has_data))
                })
                .collect();
            named.sort_by(|a, b| a.0.cmp(&b.0));
            accounts.extend(named);
        }
        accounts
    }

    pub fn active_account_file(&self) -> PathBuf {
        self.data_dir.join("active_account.txt")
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

    pub fn tmp_dir(&self) -> PathBuf {
        self.data_dir.join("tmp")
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.resolved_profile_dir())?;
        std::fs::create_dir_all(self.logs_dir())?;
        std::fs::create_dir_all(self.artifacts_dir())?;
        std::fs::create_dir_all(self.uploads_dir())?;
        std::fs::create_dir_all(self.tmp_dir())?;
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

pub fn detect_firefox_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut candidates: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Mozilla Firefox\firefox.exe"),
            PathBuf::from(r"C:\Program Files\Firefox Developer Edition\firefox.exe"),
            PathBuf::from(r"C:\Program Files\Firefox Nightly\firefox.exe"),
        ];
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(&local)
                    .join("Mozilla Firefox")
                    .join("firefox.exe"),
            );
        }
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
            "/Applications/Firefox.app/Contents/MacOS/firefox",
            "/Applications/Firefox Developer Edition.app/Contents/MacOS/firefox",
            "/Applications/Firefox Nightly.app/Contents/MacOS/firefox",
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
            "/usr/bin/firefox",
            "/usr/bin/firefox-esr",
            "/snap/bin/firefox",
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

pub fn sanitize_account_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else if c.is_whitespace() || c == '.' || c == '@' {
                '-'
            } else {
                '\0'
            }
        })
        .filter(|&c| c != '\0')
        .take(40)
        .collect();
    cleaned.trim_matches('-').to_string()
}

pub fn normalize_display_path(path: &Path) -> String {
    strip_verbatim_prefix(path.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
}
