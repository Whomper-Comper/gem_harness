use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveQuotaEntry {
    pub label: String,
    pub tier: String,
    pub status_text: String,
    #[serde(default)]
    pub remaining_pct: Option<u8>,
    #[serde(default)]
    pub used_pct: Option<u8>,
    #[serde(default)]
    pub reset_text: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveQuotaSnapshot {
    /// `"live_quota_page"` when read from Gemini Web's Settings -> Usage Limits view,
    /// or `"unavailable"` if not yet fetched / could not be read.
    pub source: String,
    #[serde(default)]
    pub plan_label: Option<String>,
    #[serde(default)]
    pub fetched_at: Option<String>,
    #[serde(default)]
    pub entries: Vec<LiveQuotaEntry>,
    #[serde(default)]
    pub raw_summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierQuotaStatus {
    pub tier: String,
    pub label: String,
    /// Observed local message count sent via harness in the last 3 hours (no guessed cap).
    pub used_3h: u32,
    /// Observed local message count sent via harness in the last 24 hours (no guessed cap).
    pub used_24h: u32,
    /// Optional live limit values only when explicitly reported by Gemini's quota page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_3h: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_24h: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct_3h: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct_24h: Option<u8>,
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
    /// Source of quota limits: `"live_quota_page"` when scraped from Gemini, else `"observed_only"`.
    pub source: String,
    /// Plan label scraped directly from Gemini's quota page (empty/"Unknown" until synced).
    pub plan: String,
    pub active_tier: String,
    #[serde(default)]
    pub live: Option<LiveQuotaSnapshot>,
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

/// Parses visible text from Gemini Web's Settings -> Usage Limits page/dialog into
/// structured `LiveQuotaSnapshot` entries without inventing or guessing caps.
pub fn parse_quota_page_text(raw_text: &str, fetched_at: &str) -> LiveQuotaSnapshot {
    static RE_REMAINING_PCT: OnceLock<Regex> = OnceLock::new();
    static RE_USED_PCT: OnceLock<Regex> = OnceLock::new();
    static RE_FRACTION: OnceLock<Regex> = OnceLock::new();
    static RE_RESET: OnceLock<Regex> = OnceLock::new();

    let re_rem_pct = RE_REMAINING_PCT
        .get_or_init(|| Regex::new(r"(?i)(\d{1,3})\s*%\s*(?:left|remaining)").unwrap());
    let re_used_pct = RE_USED_PCT
        .get_or_init(|| Regex::new(r"(?i)(\d{1,3})\s*%\s*(?:used|of\s+limit)?").unwrap());
    let re_frac = RE_FRACTION.get_or_init(|| {
        Regex::new(r"(?i)(\d+)\s*(?:/|of)\s*(\d+)\s*(?:prompts?|messages?|requests?|uses?|generations?|left|remaining|used)?").unwrap()
    });
    let re_reset = RE_RESET.get_or_init(|| {
        Regex::new(r"(?i)(resets?\s+(?:in|at|on)\s+[^\n.;]+|refreshes?\s+(?:in|at|on)\s+[^\n.;]+)")
            .unwrap()
    });

    let lines: Vec<String> = raw_text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    let mut plan_label: Option<String> = None;
    for line in &lines {
        let lower = line.to_ascii_lowercase();
        if lower.contains("google ai ultra") || lower == "ai ultra" {
            plan_label = Some("Google AI Ultra".to_string());
            break;
        } else if lower.contains("google ai pro")
            || lower == "ai pro"
            || lower.contains("gemini advanced")
        {
            plan_label = Some("Google AI Pro".to_string());
            break;
        } else if lower.contains("google ai plus") || lower == "ai plus" {
            plan_label = Some("Google AI Plus".to_string());
            break;
        } else if lower.contains("free plan") || lower == "gemini free" {
            plan_label = Some("Free".to_string());
            break;
        }
    }

    let mut entries: Vec<LiveQuotaEntry> = Vec::new();
    let mut current_heading: Option<String> = None;
    let mut current_reset: Option<String> = None;

    for line in &lines {
        let lower = line.to_ascii_lowercase();
        // Skip generic UI chrome
        if matches!(
            lower.as_str(),
            "usage limits"
                | "settings"
                | "close"
                | "upgrade"
                | "manage subscription"
                | "learn more"
        ) {
            continue;
        }

        if let Some(cap) = re_reset.captures(line) {
            let reset_str = cap[1].trim().to_string();
            if let Some(last) = entries.last_mut()
                && last.reset_text.is_none()
            {
                last.reset_text = Some(reset_str);
                continue;
            }
            current_reset = Some(reset_str);
        }

        let mut remaining_pct: Option<u8> = None;
        let mut used_pct: Option<u8> = None;
        let mut status_text: Option<String> = None;

        if let Some(cap) = re_rem_pct.captures(line) {
            if let Ok(v) = cap[1].parse::<u8>() {
                let clamped = v.min(100);
                remaining_pct = Some(clamped);
                used_pct = Some(100u8.saturating_sub(clamped));
                status_text = Some(line.clone());
            }
        } else if let Some(cap) = re_used_pct.captures(line) {
            if let Ok(v) = cap[1].parse::<u8>() {
                let clamped = v.min(100);
                used_pct = Some(clamped);
                remaining_pct = Some(100u8.saturating_sub(clamped));
                status_text = Some(line.clone());
            }
        } else if let Some(cap) = re_frac.captures(line) {
            if let (Ok(a), Ok(b)) = (cap[1].parse::<u32>(), cap[2].parse::<u32>())
                && b > 0
            {
                let pct = ((a.saturating_mul(100)) / b).min(100) as u8;
                if lower.contains("left") || lower.contains("remaining") {
                    remaining_pct = Some(pct);
                    used_pct = Some(100u8.saturating_sub(pct));
                } else {
                    used_pct = Some(pct);
                    remaining_pct = Some(100u8.saturating_sub(pct));
                }
                status_text = Some(line.clone());
            }
        } else if lower.contains("limit reached")
            || lower.contains("unlimited")
            || lower.contains("available")
            || lower.contains("normal access")
            || lower.contains("higher access")
            || lower.contains("highest access")
        {
            if lower.contains("limit reached") {
                used_pct = Some(100);
                remaining_pct = Some(0);
            }
            status_text = Some(line.clone());
        }

        if let Some(st) = status_text {
            let label = current_heading
                .take()
                .unwrap_or_else(|| infer_label_from_line(line));
            let tier = normalize_model_tier(&label).to_string();
            let reset_text = re_reset
                .captures(line)
                .map(|c| c[1].trim().to_string())
                .or_else(|| current_reset.take());
            entries.push(LiveQuotaEntry {
                label,
                tier,
                status_text: st,
                remaining_pct,
                used_pct,
                reset_text,
                detail: None,
            });
        } else if line.len() <= 64
            && (lower.contains("pro")
                || lower.contains("think")
                || lower.contains("flash")
                || lower.contains("fast")
                || lower.contains("deep research")
                || lower.contains("video")
                || lower.contains("veo")
                || lower.contains("image")
                || lower.contains("gemini")
                || lower.contains("5-hour")
                || lower.contains("5 hour")
                || lower.contains("weekly")
                || lower.contains("daily"))
        {
            current_heading = Some(line.clone());
        }
    }

    let raw_summary = if lines.is_empty() {
        None
    } else {
        Some(
            lines
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | "),
        )
    };

    LiveQuotaSnapshot {
        source: if !entries.is_empty() || plan_label.is_some() || raw_summary.is_some() {
            "live_quota_page".to_string()
        } else {
            "unavailable".to_string()
        },
        plan_label,
        fetched_at: Some(fetched_at.to_string()),
        entries,
        raw_summary,
        error: None,
    }
}

fn infer_label_from_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if lower.contains("deep research") {
        "Deep Research".to_string()
    } else if lower.contains("think") {
        "Thinking".to_string()
    } else if lower.contains("flash") || lower.contains("fast") {
        "Fast".to_string()
    } else if lower.contains("pro") {
        "Pro".to_string()
    } else if lower.contains("5-hour") || lower.contains("5 hour") {
        "5-hour window".to_string()
    } else if lower.contains("weekly") {
        "Weekly window".to_string()
    } else if lower.contains("daily") {
        "Daily window".to_string()
    } else {
        "Gemini Usage".to_string()
    }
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

    #[test]
    fn parses_live_usage_limits_page_text() {
        let sample = "Usage limits\nGoogle AI Pro\nGemini 2.5 Pro\n72% remaining\nResets in 3 hours 10 minutes\nDeep Research\n4 of 20 used\nResets at 12:00 AM";
        let snap = parse_quota_page_text(sample, "2026-12-14T22:00:00Z");
        assert_eq!(snap.source, "live_quota_page");
        assert_eq!(snap.plan_label.as_deref(), Some("Google AI Pro"));
        assert_eq!(snap.entries.len(), 2);
        assert_eq!(snap.entries[0].label, "Gemini 2.5 Pro");
        assert_eq!(snap.entries[0].remaining_pct, Some(72));
        assert_eq!(snap.entries[0].used_pct, Some(28));
        assert_eq!(
            snap.entries[0].reset_text.as_deref(),
            Some("Resets in 3 hours 10 minutes")
        );
        assert_eq!(snap.entries[1].label, "Deep Research");
        assert_eq!(snap.entries[1].used_pct, Some(20));
        assert_eq!(snap.entries[1].remaining_pct, Some(80));
    }
}
