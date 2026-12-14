use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Default port used by the `discord-bot` Web UI; harness guards against colliding with it.
pub const DISCORD_BOT_UI_PORT: u16 = 3141;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordBridgeConfig {
    pub enabled: bool,
    pub bot_api_base: String,
    pub heartbeat_interval_secs: u64,
    pub long_work_ping_secs: u64,
}

impl Default for DiscordBridgeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_api_base: format!("http://127.0.0.1:{DISCORD_BOT_UI_PORT}"),
            heartbeat_interval_secs: 60,
            long_work_ping_secs: 45,
        }
    }
}

/// Returns true if a prompt originates from a Discord-Antigravity-MCP session context.
pub fn is_discord_session_prompt(prompt: &str) -> bool {
    prompt.contains("[Discord Session Context]")
}

/// Guard against binding the harness UI on port 3141 when Discord bridge compatibility is active.
pub fn resolve_non_colliding_port(requested_port: u16, discord_bridge_enabled: bool) -> u16 {
    if discord_bridge_enabled && requested_port == DISCORD_BOT_UI_PORT {
        3142
    } else {
        requested_port
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectConversationSummary {
    pub cascade_id: String,
    pub title: String,
    pub workspace_root: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListConversationsResponse {
    pub conversations: Vec<ConnectConversationSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateConversationRequest {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub workspace_root: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateConversationResponse {
    pub cascade_id: String,
    pub title: String,
    pub workspace_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatPayload {
    pub service: String,
    pub version: String,
    pub port: u16,
    pub active_sessions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongWorkNotifyPayload {
    pub session_id: String,
    pub message: String,
    pub elapsed_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskLifecyclePayload {
    pub session_id: String,
    pub summary: String,
}

/// Parse an `http://host:port[/prefix]` base URL into `(host, port, prefix)`.
fn parse_http_base(base: &str) -> Option<(String, u16, String)> {
    let stripped = base
        .trim()
        .strip_prefix("http://")
        .or_else(|| base.trim().strip_prefix("HTTP://"))?;
    let (authority, prefix) = match stripped.find('/') {
        Some(idx) => (
            &stripped[..idx],
            stripped[idx..].trim_end_matches('/').to_string(),
        ),
        None => (stripped, String::new()),
    };
    if authority.is_empty() {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().ok()?),
        None => (authority.to_string(), 80),
    };
    Some((host, port, prefix))
}

/// Lightweight zero-dependency HTTP/1.1 JSON POST helper for localhost Discord bridge callbacks.
pub async fn post_json<T: Serialize>(
    bot_api_base: &str,
    path: &str,
    payload: &T,
) -> anyhow::Result<u16> {
    let (host, port, prefix) = parse_http_base(bot_api_base)
        .ok_or_else(|| anyhow::anyhow!("Invalid bot_api_base URL: {bot_api_base}"))?;
    let body = serde_json::to_vec(payload)?;
    let full_path = format!("{prefix}{path}");
    let req = format!(
        "POST {full_path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );

    let mut stream = tokio::time::timeout(
        Duration::from_secs(3),
        TcpStream::connect((host.as_str(), port)),
    )
    .await??;
    stream.write_all(req.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await?;

    let mut resp_buf = [0u8; 256];
    let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut resp_buf))
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(0);
    let status_line = String::from_utf8_lossy(&resp_buf[..n]);
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(200);
    Ok(code)
}

pub async fn send_ls_heartbeat(
    cfg: &DiscordBridgeConfig,
    payload: &HeartbeatPayload,
) -> anyhow::Result<u16> {
    post_json(&cfg.bot_api_base, "/api/v1/ls-heartbeat", payload).await
}

pub async fn send_long_work_ping(
    cfg: &DiscordBridgeConfig,
    payload: &LongWorkNotifyPayload,
) -> anyhow::Result<u16> {
    post_json(&cfg.bot_api_base, "/api/v1/notify", payload).await
}

pub async fn send_claim_task(
    cfg: &DiscordBridgeConfig,
    session_id: &str,
    summary: &str,
) -> anyhow::Result<u16> {
    post_json(
        &cfg.bot_api_base,
        "/api/v1/claim-task",
        &TaskLifecyclePayload {
            session_id: session_id.to_string(),
            summary: summary.to_string(),
        },
    )
    .await
}

pub async fn send_complete_task(
    cfg: &DiscordBridgeConfig,
    session_id: &str,
    summary: &str,
) -> anyhow::Result<u16> {
    post_json(
        &cfg.bot_api_base,
        "/api/v1/complete-task",
        &TaskLifecyclePayload {
            session_id: session_id.to_string(),
            summary: summary.to_string(),
        },
    )
    .await
}
