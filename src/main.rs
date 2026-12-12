use anyhow::{Context, Result};
use clap::Parser;
use gemini_harness::agent::{AgentOrchestrator, ServerEvent};
use gemini_harness::browser::selectors::SelectorsConfig;
use gemini_harness::browser::{BrowserManager, launch_app_window};
use gemini_harness::config::{HarnessConfig, SafetyMode, normalize_display_path};
use gemini_harness::server::{AppState, build_router};
use gemini_harness::store::Store;
use gemini_harness::tools::ToolExecutor;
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

    /// Path to Chrome/Edge executable
    #[arg(long)]
    chrome: Option<PathBuf>,

    /// Custom Chrome persistent user-data-dir
    #[arg(long)]
    profile_dir: Option<PathBuf>,

    /// Default to Safe Auto mode (confirm non-allowlisted shell commands)
    #[arg(long)]
    safe_auto: bool,

    /// Launch the Antigravity Web UI in a standalone Chrome --app window
    #[arg(long)]
    app: bool,

    /// Custom target URL (defaults to https://gemini.google.com/app)
    #[arg(long)]
    gemini_url: Option<String>,

    /// Start server without immediately spawning Chrome
    #[arg(long)]
    no_browser: bool,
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
    let safety_override = if cli.safe_auto {
        Some(SafetyMode::SafeAuto)
    } else {
        None
    };

    let config = HarnessConfig::load_with_overrides(
        cli.workspace,
        cli.port,
        headless_override,
        cli.chrome,
        cli.profile_dir,
        safety_override,
        cli.app,
        cli.gemini_url,
        cli.no_browser,
    )?;
    config.ensure_dirs()?;

    let store = Store::open(&config.db_path())?;
    let initial_session = match store.list_sessions()?.into_iter().next() {
        Some(existing) => existing,
        None => store.create_session(
            "New Agent Chat",
            &normalize_display_path(&config.workspace_root),
        )?,
    };

    let chrome_path = config.chrome_path.clone().unwrap_or_else(|| {
        PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
    });
    let selectors = SelectorsConfig::load(config.selectors_path.as_deref(), &config.data_dir);
    let browser = BrowserManager::new(
        chrome_path.clone(),
        config.resolved_profile_dir(),
        config.gemini_url.clone(),
        selectors,
        config.headless,
    );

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
    );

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

    // Background health monitor (detects login completion / session expiry / quota alerts)
    {
        let b_mon = browser.clone();
        let o_mon = orchestrator.clone();
        tokio::spawn(async move {
            let mut last_status = None;
            let mut last_url = String::new();
            loop {
                tokio::time::sleep(Duration::from_secs(4)).await;
                if let Ok(snap) = b_mon.inspect_health().await {
                    let changed = last_status.as_ref() != Some(&snap.status)
                        || last_url != snap.current_url;
                    if changed {
                        last_status = Some(snap.status.clone());
                        last_url = snap.current_url.clone();
                        o_mon.emit(ServerEvent::BrowserStateChanged { snapshot: snap });
                    }
                }
            }
        });
    }

    let port = config.port;
    let ui_url = format!("http://127.0.0.1:{port}/?token={auth_token}");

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
    println!("  Workspace : {}", normalize_display_path(&config.workspace_root));
    println!("  Open UI   : {ui_url}");
    println!("  Auth Token: {auth_token}");
    println!("================================================================");

    if config.open_app_window {
        if let Err(e) = launch_app_window(&chrome_path, &ui_url, &config.data_dir) {
            tracing::warn!("Could not launch standalone app window: {e}");
        }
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
