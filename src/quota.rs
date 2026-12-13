use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierLimit {
    pub per_3h: u32,
    pub per_24h: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QuotaLimits {
    pub plan: String,
    pub warn_threshold_pct: u8,
    pub pro: TierLimit,
    pub thinking: TierLimit,
    pub fast: TierLimit,
}

impl Default for QuotaLimits {
    fn default() -> Self {
        Self::for_preset("ai_pro")
    }
}

impl QuotaLimits {
    pub fn for_preset(plan: &str) -> Self {
        match plan.to_ascii_lowercase().as_str() {
            "free" => Self {
                plan: "free".to_string(),
                warn_threshold_pct: 80,
                pro: TierLimit {
                    per_3h: 10,
                    per_24h: 25,
                },
                thinking: TierLimit {
                    per_3h: 15,
                    per_24h: 40,
                },
                fast: TierLimit {
                    per_3h: 100,
                    per_24h: 500,
                },
            },
            "ai_ultra" | "ultra" => Self {
                plan: "ai_ultra".to_string(),
                warn_threshold_pct: 80,
                pro: TierLimit {
                    per_3h: 200,
                    per_24h: 500,
                },
                thinking: TierLimit {
                    per_3h: 250,
                    per_24h: 600,
                },
                fast: TierLimit {
                    per_3h: 500,
                    per_24h: 2500,
                },
            },
            _ => Self {
                plan: "ai_pro".to_string(),
                warn_threshold_pct: 80,
                pro: TierLimit {
                    per_3h: 50,
                    per_24h: 100,
                },
                thinking: TierLimit {
                    per_3h: 75,
                    per_24h: 150,
                },
                fast: TierLimit {
                    per_3h: 250,
                    per_24h: 1000,
                },
            },
        }
    }

    pub fn limit_for(&self, tier: &str) -> &TierLimit {
        match tier {
            "thinking" => &self.thinking,
            "fast" => &self.fast,
            _ => &self.pro,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierQuotaStatus {
    pub tier: String,
    pub label: String,
    pub used_3h: u32,
    pub limit_3h: u32,
    pub used_24h: u32,
    pub limit_24h: u32,
    pub pct_3h: u8,
    pub pct_24h: u8,
    pub cooldown_until: Option<String>,
    pub cooldown_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionQuotaStats {
    pub user_turns: u32,
    pub tool_loop_turns: u32,
    pub est_input_tokens: u64,
    pub est_output_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuotaSummary {
    pub plan: String,
    pub warn_threshold_pct: u8,
    pub active_tier: String,
    pub tiers: Vec<TierQuotaStatus>,
    pub session: SessionQuotaStats,
}

pub fn normalize_model_tier(model_label: &str) -> &'static str {
    let lower = model_label.to_ascii_lowercase();
    if lower.contains("deep") || lower.contains("think") || lower.contains("reason") {
        "thinking"
    } else if lower.contains("flash") || lower.contains("fast") {
        "fast"
    } else {
        "pro"
    }
}

pub fn tier_display_label(tier: &str) -> &'static str {
    match tier {
        "thinking" => "Thinking",
        "fast" => "Fast",
        _ => "Pro",
    }
}

pub fn estimate_tokens(chars: usize) -> u64 {
    (chars as u64).div_ceil(4)
}

pub fn calc_pct(used: u32, limit: u32) -> u8 {
    if limit == 0 {
        return 100;
    }
    ((used.saturating_mul(100)) / limit).min(100) as u8
}

/// Extracts an estimated cooldown reset timestamp from a Gemini rate-limit banner.
pub fn parse_cooldown_until(banner: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    static RE_HOURS: OnceLock<Regex> = OnceLock::new();
    static RE_MINS: OnceLock<Regex> = OnceLock::new();

    let re_h = RE_HOURS.get_or_init(|| Regex::new(r"(?i)(\d+)\s*(?:hr|hrs|hour|hours)\b").unwrap());
    let re_m =
        RE_MINS.get_or_init(|| Regex::new(r"(?i)(\d+)\s*(?:m|min|mins|minute|minutes)\b").unwrap());

    let mut total_mins: i64 = 0;
    if let Some(cap) = re_h.captures(banner)
        && let Ok(h) = cap[1].parse::<i64>()
    {
        total_mins += h.clamp(0, 72) * 60;
    }
    if let Some(cap) = re_m.captures(banner)
        && let Ok(m) = cap[1].parse::<i64>()
    {
        total_mins += m.clamp(0, 1440);
    }

    if total_mins > 0 {
        return Some(now + Duration::minutes(total_mins));
    }

    let lower = banner.to_ascii_lowercase();
    if lower.contains("limit") || lower.contains("too many requests") || lower.contains("try again")
    {
        return Some(now + Duration::minutes(30));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_model_tiers_and_parses_cooldowns() {
        assert_eq!(normalize_model_tier("Gemini 2.5 Pro"), "pro");
        assert_eq!(normalize_model_tier("2.5 Flash"), "fast");
        assert_eq!(normalize_model_tier("Flash Thinking"), "thinking");
        assert_eq!(normalize_model_tier("Deep Think"), "thinking");

        let now = Utc::now();
        let reset = parse_cooldown_until(
            "You've reached your limit. Try again in 2 hours 15 minutes.",
            now,
        )
        .unwrap();
        assert_eq!((reset - now).num_minutes(), 135);
    }
}
