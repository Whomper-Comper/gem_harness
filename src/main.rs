use anyhow::{Context, Result};
use clap::Parser;
use gemini_harness::agent::{AgentOrchestrator, ServerEvent, sweep_stale_tmp_payloads};
use gemini_harness::browser::selectors::SelectorsConfig;
use gemini_harness::browser::{BrowserManager, launch_app_window};
use gemini_harness::config::{HarnessConfig, SafetyMode, normalize_display_path};
use gemini_harness::server::{AppState, build_router};
use gemini_harness::store::Store;
use gemini_harness::tools::ToolExecutor;
use gemini_harness::workspace::{
    default_scratch_workspace, is_inside_harness_repo, workspace_display_name,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

#[derive(Parser, Debug)]
#[command(
    name = "gemini-harness",
    version,
    about = "Antigravity-style local agentic coding harness powered by your authenticated gemini.google.com web session"
)]
struct Cli {
    /// Port for the local Web UI & API server
    #[arg(long)]
    port: Option<u16>,

    /// Workspace root directory for local tools
    #[arg(short, long)]
    workspace: Option<PathBuf>,

    /// Launch Chrome visibly on startup instead of headless
    #[arg(long)]
    headed: bool,

    /// Explicitly force headless mode on startup
    #[arg(long)]
    headless: bool,

    /// Browser engine to use (chrome or firefox)
    #[arg(long)]
    browser: Option<String>,

    /// Path to Chrome/Edge/Firefox executable
    #[arg(long, alias = "browser-path")]
    chrome: Option<PathBuf>,

    /// Custom Chrome persistent user-data-dir
    #[arg(long)]
    profile_dir: Option<PathBuf>,

    /// Named Google account profile slot (e.g. default, work, personal)
    #[arg(long)]
    account: Option<String>,

    /// Default to Safe Auto mode (confirm non-allowlisted shell commands)
    #[arg(long)]
    safe_auto: bool,

    /// Default to Turbo mode (allow working outside the workspace sandbox)
    #[arg(long)]
    turbo: bool,

    /// Default to Dangerous mode (bypass all safety prompts and sandbox limits)
    #[arg(long)]
    dangerous: bool,

    /// Launch the Antigravity Web UI in a standalone Chrome --app window
    #[arg(long)]
    app: bool,

    /// Custom target URL (defaults to https://gemini.google.com/app)
    #[arg(long)]
    gemini_url: Option<String>,

    /// Start server without immediately spawning Chrome
    #[arg(long)]
    no_browser: bool,

    /// Explicitly unlock mutating edits inside the gemini-harness repository itself
    #[arg(long)]
    allow_self_edit: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("gemini_harness=info,tower_http=warn")),
        )
        .init();

    let cli = Cli::parse();
    let headless_override = if cli.headed {
        Some(false)
    } else if cli.headless {
        Some(true)
    } else {
        None
    };
    let safety_override = if cli.dangerous {
        Some(SafetyMode::Dangerous)
    } else if cli.turbo {
        Some(SafetyMode::Turbo)
    } else if cli.safe_auto {
        Some(SafetyMode::SafeAuto)
    } else {
        None
    };

    let explicit_workspace = cli.workspace.is_some();
    let cli_browser_path = cli.chrome.clone();
    let mut config = HarnessConfig::load_with_overrides(
        cli.workspace,
        cli.port,
        headless_override,
        cli.chrome,
        cli.profile_dir,
        cli.account,
        safety_override,
        cli.app,
        cli.gemini_url,
        cli.no_browser,
        cli.allow_self_edit,
    )?;
    if let Some(ref b) = cli.browser
        && let Some(engine) = gemini_harness::config::BrowserEngine::parse_str(b)
    {
        config.browser_engine = engine;
    }
    config.ensure_dirs()?;
    let swept = sweep_stale_tmp_payloads(&config.data_dir, Duration::from_secs(600));
    if swept > 0 {
        tracing::info!("Swept {swept} stale temporary payload file(s) from tmp/");
    }

    let store = Store::open(&config.db_path())?;
    match store.fail_orphaned_tool_executions() {
        Ok(n) if n > 0 => {
            tracing::info!("Marked {n} interrupted tool execution(s) from prior run as failed");
        }
        Ok(_) => {}
        Err(e) => {
            tracing::warn!("Failed to clean up orphaned tool executions: {e}");
        }
    }

    // Self-repo protection on startup: if launched from gemini-harness without --workspace or --allow-self-edit,
    // automatically switch to the most recent non-harness workspace or the isolated scratch workspace.
    if !explicit_workspace
        && !config.allow_self_edit
        && is_inside_harness_repo(&config.workspace_root)
    {
        let recent_non_self = store
            .list_workspaces()
            .unwrap_or_default()
            .into_iter()
            .map(|w| PathBuf::from(&w.path))
            .find(|p| p.is_dir() && !is_inside_harness_repo(p));

        let safe_ws =
            recent_non_self.unwrap_or_else(|| default_scratch_workspace(&config.data_dir));
        tracing::info!(
            "Self-repo guard: CWD is gemini-harness; defaulting active workspace to {}",
            safe_ws.display()
        );
        config.workspace_root = safe_ws;
    }

    let ws_display = normalize_display_path(&config.workspace_root);
    let _ = store.upsert_workspace(&ws_display, &workspace_display_name(&config.workspace_root));

    let initial_session = match store.list_sessions()?.into_iter().next() {
        Some(mut existing) => {
            if !explicit_workspace
                && !config.allow_self_edit
                && is_inside_harness_repo(&PathBuf::from(&existing.workspace_root))
            {
                let _ = store.update_session_workspace(&existing.id, &ws_display);
                existing.workspace_root = ws_display.clone();
            } else {
                let p = PathBuf::from(&existing.workspace_root);
                if p.is_dir() {
                    let _ = store
                        .upsert_workspace(&existing.workspace_root, &workspace_display_name(&p));
                }
            }
            existing
        }
        None => store.create_session("New Agent Chat", &ws_display)?,
    };

    let browser_binary = if config.browser_engine == gemini_harness::config::BrowserEngine::Firefox
    {
        cli_browser_path
            .or_else(|| config.firefox_path.clone())
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Mozilla Firefox\firefox.exe"))
    } else {
        config.chrome_path.clone().unwrap_or_else(|| {
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
        })
    };
    let chrome_path = config
        .chrome_path
        .clone()
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
    let selectors = SelectorsConfig::load(config.selectors_path.as_deref(), &config.data_dir);
    let browser = BrowserManager::new(
        browser_binary,
        config.resolved_profile_dir(),
        config.gemini_url.clone(),
        selectors,
        config.headless,
    )
    .with_engine(config.browser_engine, config.firefox_container_mode);
    browser.set_account_name(config.active_account_name()).await;

    let executor = ToolExecutor::new(
        store.clone(),
        config.logs_dir(),
        config.artifacts_dir(),
        config.command_timeout_secs,
    );

    let orchestrator = AgentOrchestrator::new(
        store.clone(),
        browser.clone(),
        executor,
        initial_session.id.clone(),
        config.max_auto_turns,
        config.max_tool_result_bytes,
        config.safety_mode,
    )
    .with_policy(
        config.data_dir.clone(),
        config.allow_self_edit,
        config.max_instruction_chars,
        config.default_reasoning.clone(),
    )
    .with_upload_thresholds(
        config.prompt_upload_threshold_bytes,
        config.max_uploaded_tool_result_bytes,
    )
    .with_discord_bridge(config.discord_bridge.clone());

    // Per-launch 256-bit random session token protecting 127.0.0.1 API & WebSocket
    let auth_token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

    // Start Chrome in background so UI loads immediately
    if !config.no_browser_autostart {
        let b_start = browser.clone();
        let o_start = orchestrator.clone();
        let headless = config.headless;
        let initial_url = initial_session.gemini_chat_url.clone();
        tokio::spawn(async move {
            match b_start.start(headless, initial_url).await {
                Ok(snap) => {
                    tracing::info!(
                        "Chrome connected (headless={}, status={:?})",
                        snap.headless,
                        snap.status
                    );
                    o_start.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                }
                Err(e) => {
                    tracing::warn!("Initial browser startup issue: {e}");
                    let snap = b_start.snapshot().await;
                    o_start.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                }
            }
        });
    }

    // Background health monitor (detects login completion / session expiry / Google account identity)
    {
        let b_mon = browser.clone();
        let o_mon = orchestrator.clone();
        let s_mon = store.clone();
        tokio::spawn(async move {
            let mut last_status = None;
            let mut last_url = String::new();
            let mut last_email: Option<String> = None;
            let mut last_avatar: Option<String> = None;
            loop {
                tokio::time::sleep(Duration::from_secs(4)).await;
                let snap = match b_mon.inspect_health().await {
                    Ok(s) => s,
                    Err(_) => b_mon.snapshot().await,
                };
                if snap.account_email.is_some()
                    || snap.account_display_name.is_some()
                    || snap.account_avatar_url.is_some()
                {
                    let id = gemini_harness::browser::GoogleAccountIdentity {
                        email: snap.account_email.clone(),
                        display_name: snap.account_display_name.clone(),
                        avatar_url: snap.account_avatar_url.clone(),
                    };
                    let _ = s_mon.save_account_identity(&snap.account_name, &id);
                }
                let changed = last_status.as_ref() != Some(&snap.status)
                    || last_url != snap.current_url
                    || last_email != snap.account_email
                    || last_avatar != snap.account_avatar_url;
                if changed {
                    last_status = Some(snap.status.clone());
                    last_url = snap.current_url.clone();
                    last_email = snap.account_email.clone();
                    last_avatar = snap.account_avatar_url.clone();
                    o_mon.emit(ServerEvent::BrowserStateChanged {
                        snapshot: snap.clone(),
                    });
                }
                if !o_mon.is_running().await
                    && let Some(chat_id) =
                        gemini_harness::browser::extract_gemini_chat_id(&snap.current_url)
                {
                    let active_sid = o_mon.active_session_id().await;
                    if let Ok(Some(mut sess)) = s_mon.get_session(&active_sid)
                        && sess.turn_count > 0
                        && sess
                            .gemini_chat_url
                            .as_deref()
                            .and_then(gemini_harness::browser::extract_gemini_chat_id)
                            .is_none()
                        && s_mon
                            .find_session_id_by_chat_id(&chat_id, &sess.id)
                            .ok()
                            .flatten()
                            .is_none()
                        && s_mon
                            .update_session_url(&sess.id, &snap.current_url)
                            .is_ok()
                    {
                        sess.gemini_chat_url = Some(snap.current_url.clone());
                        o_mon.emit(ServerEvent::SessionUpdated { session: sess });
                    }
                }
            }
        });
    }

    let resolved_port = gemini_harness::integrations::discord_bridge::resolve_non_colliding_port(
        config.port,
        config.discord_bridge.enabled,
    );
    if resolved_port != config.port {
        tracing::warn!(
            "Discord bridge enabled: avoiding port {} collision with discord-bot UI; binding to {}",
            config.port,
            resolved_port
        );
        config.port = resolved_port;
    }
    let port = config.port;
    let ui_url = format!("http://127.0.0.1:{port}/?token={auth_token}");

    if config.discord_bridge.enabled {
        let bridge_cfg = config.discord_bridge.clone();
        let store_hb = store.clone();
        let hb_port = port;
        tokio::spawn(async move {
            let interval = Duration::from_secs(bridge_cfg.heartbeat_interval_secs.max(10));
            loop {
                let active_sessions = store_hb.list_sessions().map(|s| s.len()).unwrap_or(0);
                let payload = gemini_harness::integrations::discord_bridge::HeartbeatPayload {
                    service: "gemini-harness".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    port: hb_port,
                    active_sessions,
                };
                if let Err(e) = gemini_harness::integrations::discord_bridge::send_ls_heartbeat(
                    &bridge_cfg,
                    &payload,
                )
                .await
                {
                    tracing::debug!("Discord bridge heartbeat skipped/failed: {e}");
                }
                tokio::time::sleep(interval).await;
            }
        });
    }

    let state = AppState {
        config: Arc::new(config.clone()),
        store,
        browser: browser.clone(),
        orchestrator,
        auth_token: Arc::new(auth_token.clone()),
    };

    let router = build_router(state);
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("Failed to bind 127.0.0.1:{port}"))?;

    println!("================================================================");
    println!("  Antigravity Gemini Harness running");
    println!(
        "  Workspace : {}",
        normalize_display_path(&config.workspace_root)
    );
    println!("  Open UI   : {ui_url}");
    println!("  Auth Token: {auth_token}");
    println!("================================================================");

    if config.open_app_window
        && let Err(e) = launch_app_window(&chrome_path, &ui_url, &config.data_dir)
    {
        tracing::warn!("Could not launch standalone app window: {e}");
    }

    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("Shutting down gemini-harness and closing Chrome...");
            browser.stop().await;
        })
        .await?;

    Ok(())
}
