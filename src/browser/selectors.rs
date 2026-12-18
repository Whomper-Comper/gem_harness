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
    pub user_query: Vec<String>,
    pub model_response: Vec<String>,
    pub response_markdown: Vec<String>,
    pub thought_container: Vec<String>,
    pub thought_toggle_button: Vec<String>,
    pub thought_content: Vec<String>,
    pub thought_header: Vec<String>,
    pub exclude_containers: Vec<String>,
    pub response_action_bar: Vec<String>,
    pub model_picker_trigger: Vec<String>,
    pub model_picker_menu: Vec<String>,
    pub model_picker_option: Vec<String>,
    pub model_picker_active_label: Vec<String>,
    pub reasoning_toggle: Vec<String>,
    pub rate_limit_banner: Vec<String>,
    pub login_indicators: Vec<String>,
    pub rate_limit_phrases: Vec<String>,
}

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
    user_query: Vec<String>,
    model_response: Vec<String>,
    response_markdown: Vec<String>,
    thought_container: Vec<String>,
    thought_toggle_button: Vec<String>,
    thought_content: Vec<String>,
    thought_header: Vec<String>,
    exclude_containers: Vec<String>,
    response_action_bar: Vec<String>,
    model_picker_trigger: Vec<String>,
    model_picker_menu: Vec<String>,
    model_picker_option: Vec<String>,
    model_picker_active_label: Vec<String>,
    reasoning_toggle: Vec<String>,
    rate_limit_banner: Vec<String>,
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
            user_query: raw.user_query,
            model_response: raw.model_response,
            response_markdown: raw.response_markdown,
            thought_container: raw.thought_container,
            thought_toggle_button: raw.thought_toggle_button,
            thought_content: raw.thought_content,
            thought_header: raw.thought_header,
            exclude_containers: raw.exclude_containers,
            response_action_bar: raw.response_action_bar,
            model_picker_trigger: raw.model_picker_trigger,
            model_picker_menu: raw.model_picker_menu,
            model_picker_option: raw.model_picker_option,
            model_picker_active_label: raw.model_picker_active_label,
            reasoning_toggle: raw.reasoning_toggle,
            rate_limit_banner: raw.rate_limit_banner,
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
            if path.is_file()
                && let Ok(raw) = std::fs::read_to_string(&path)
            {
                if let Ok(parsed) = serde_json::from_str::<SelectorsConfig>(&raw) {
                    tracing::info!("Loaded DOM selectors from {}", path.display());
                    return parsed;
                }
                tracing::warn!("Failed to parse selectors file at {}", path.display());
            }
        }
        Self::default()
    }
}
