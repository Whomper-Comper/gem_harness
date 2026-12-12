use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEFAULT_SELECTORS_JSON: &str = include_str!("../../selectors.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectorsConfig {
    pub composer: Vec<String>,
    pub send_button: Vec<String>,
    pub stop_button: Vec<String>,
    pub upload_trigger: Vec<String>,
    pub upload_menu_item: Vec<String>,
    pub file_input: Vec<String>,
    pub upload_pending_indicator: Vec<String>,
    pub upload_error_banner: Vec<String>,
    pub model_response: Vec<String>,
    pub response_markdown: Vec<String>,
    pub exclude_containers: Vec<String>,
    pub response_action_bar: Vec<String>,
    pub login_indicators: Vec<String>,
    pub rate_limit_phrases: Vec<String>,
}

/// Non-defaulting mirror struct so `SelectorsConfig::default()` never recurses
/// into `#[serde(default)]` during deserialization.
#[derive(Deserialize)]
struct RawSelectorsConfig {
    composer: Vec<String>,
    send_button: Vec<String>,
    stop_button: Vec<String>,
    upload_trigger: Vec<String>,
    upload_menu_item: Vec<String>,
    file_input: Vec<String>,
    upload_pending_indicator: Vec<String>,
    upload_error_banner: Vec<String>,
    model_response: Vec<String>,
    response_markdown: Vec<String>,
    exclude_containers: Vec<String>,
    response_action_bar: Vec<String>,
    login_indicators: Vec<String>,
    rate_limit_phrases: Vec<String>,
}

impl Default for SelectorsConfig {
    fn default() -> Self {
        let raw: RawSelectorsConfig = serde_json::from_str(DEFAULT_SELECTORS_JSON)
            .expect("embedded selectors.json must be valid");
        Self {
            composer: raw.composer,
            send_button: raw.send_button,
            stop_button: raw.stop_button,
            upload_trigger: raw.upload_trigger,
            upload_menu_item: raw.upload_menu_item,
            file_input: raw.file_input,
            upload_pending_indicator: raw.upload_pending_indicator,
            upload_error_banner: raw.upload_error_banner,
            model_response: raw.model_response,
            response_markdown: raw.response_markdown,
            exclude_containers: raw.exclude_containers,
            response_action_bar: raw.response_action_bar,
            login_indicators: raw.login_indicators,
            rate_limit_phrases: raw.rate_limit_phrases,
        }
    }
}

impl SelectorsConfig {
    pub fn load(explicit_path: Option<&Path>, data_dir: &Path) -> Self {
        let mut candidates = Vec::new();
        if let Some(p) = explicit_path {
            candidates.push(p.to_path_buf());
        }
        candidates.push(Path::new("selectors.json").to_path_buf());
        candidates.push(data_dir.join("selectors.json"));

        for path in candidates {
            if path.is_file() {
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    if let Ok(parsed) = serde_json::from_str::<SelectorsConfig>(&raw) {
                        tracing::info!("Loaded DOM selectors from {}", path.display());
                        return parsed;
                    }
                    tracing::warn!("Failed to parse selectors file at {}", path.display());
                }
            }
        }
        Self::default()
    }
}
