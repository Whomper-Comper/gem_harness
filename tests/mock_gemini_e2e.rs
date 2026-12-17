use axum::Router;
use axum::response::Html;
use axum::routing::get;
use gemini_harness::agent::{AgentOrchestrator, AgentState};
use gemini_harness::browser::BrowserManager;
use gemini_harness::browser::selectors::SelectorsConfig;
use gemini_harness::config::{SafetyMode, detect_browser_path, normalize_display_path};
use gemini_harness::store::Store;
use gemini_harness::tools::ToolExecutor;
use tempfile::TempDir;
use tokio::net::TcpListener;

const MOCK_GEMINI_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Mock Gemini</title></head>
<body>
  <div id="topbar">
    <button data-test-id="bard-mode-menu-button" id="model-menu-btn" type="button">
      <span class="logo-pill-label-container" id="active-model-label">2.5 Flash</span>
    </button>
    <div class="mat-mdc-menu-panel" role="menu" id="model-menu" style="display:none;border:1px solid #555;padding:6px;">
      <button data-test-id="bard-mode-option-flash" role="menuitemradio" aria-checked="true" type="button">
        2.5 Flash
        <div>Fast everyday help</div>
      </button>
      <button data-test-id="bard-mode-option-pro" role="menuitemradio" aria-checked="false" type="button">
        2.5 Pro
        <div>Reasoning, math &amp; code</div>
      </button>
      <button data-test-id="bard-mode-option-thinking" role="menuitemradio" aria-checked="false" type="button">
        Deep Think
        <div>Multi-step complex reasoning</div>
      </button>
    </div>
  </div>

  <div id="chat-history"></div>

  <div id="composer-wrap">
    <button aria-label="Open upload file menu" id="upload-btn" type="button">+</button>
    <input type="file" id="hidden-file-input" multiple style="display:none" />
    <div id="upload-chips"></div>
    <rich-textarea>
      <div contenteditable="true" role="textbox" id="prompt-box" style="min-height:40px;border:1px solid #888;"></div>
    </rich-textarea>
    <button aria-label="Send message" id="send-btn" type="button">Send</button>
    <button aria-label="Stop response" id="stop-btn" type="button" style="display:none">Stop</button>
  </div>

  <script>
    const historyEl = document.getElementById("chat-history");
    const promptBox = document.getElementById("prompt-box");
    const sendBtn = document.getElementById("send-btn");
    const stopBtn = document.getElementById("stop-btn");
    const uploadBtn = document.getElementById("upload-btn");
    const fileInput = document.getElementById("hidden-file-input");
    const uploadChips = document.getElementById("upload-chips");

    let pendingFiles = [];
    let turn = 0;

    const modelMenuBtn = document.getElementById("model-menu-btn");
    const modelMenu = document.getElementById("model-menu");
    const activeModelLabel = document.getElementById("active-model-label");

    modelMenuBtn.addEventListener("click", () => {
      modelMenu.style.display = modelMenu.style.display === "none" ? "block" : "none";
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") modelMenu.style.display = "none";
    });
    for (const optBtn of modelMenu.querySelectorAll("button[role='menuitemradio']")) {
      optBtn.addEventListener("click", () => {
        for (const b of modelMenu.querySelectorAll("button[role='menuitemradio']")) {
          b.setAttribute("aria-checked", "false");
        }
        optBtn.setAttribute("aria-checked", "true");
        const firstLine = (optBtn.innerText || optBtn.textContent || "").trim().split("\n")[0].trim();
        activeModelLabel.textContent = firstLine;
        modelMenu.style.display = "none";
      });
    }

    uploadBtn.addEventListener("click", () => fileInput.click());
    fileInput.addEventListener("change", () => {
      pendingFiles = Array.from(fileInput.files || []).map(f => f.name);
      uploadChips.innerHTML = pendingFiles.map(n => `<span class="chip">${n}</span>`).join("");
    });

    function appendModelResponse(thoughtsHtml, bodyHtml) {
      stopBtn.style.display = "inline-block";
      const resp = document.createElement("model-response");
      resp.innerHTML = `
        <model-thoughts>${thoughtsHtml}</model-thoughts>
        <message-content><div class="markdown"></div></message-content>
      `;
      historyEl.appendChild(resp);
      const md = resp.querySelector(".markdown");

      setTimeout(() => {
        md.innerHTML = "<p>Working...</p>";
      }, 60);

      setTimeout(() => {
        md.innerHTML = bodyHtml;
        stopBtn.style.display = "none";
        const actions = document.createElement("message-actions");
        actions.innerHTML = `<button aria-label="Copy">Copy</button>`;
        resp.appendChild(actions);
      }, 220);
    }

    sendBtn.addEventListener("click", () => {
      const text = (promptBox.innerText || promptBox.textContent || "").trim();
      const files = pendingFiles.slice();
      promptBox.textContent = "";
      pendingFiles = [];
      uploadChips.innerHTML = "";
      fileInput.value = "";
      turn += 1;

      if (turn === 1) {
        // Simulate Gemini assigning permanent chat URL after Turn 1
        window.history.replaceState({}, "", "/app/mock-chat-42");

        const hasBootstrap = text.includes("Antigravity Gemini Harness");
        // Decoy dangerous tool call inside <model-thoughts> MUST be ignored by bridge.js
        const decoyThoughts = `<p>Thinking about stuff</p><code-block><div class="code-block-decoration">antigravity-tool Copy code</div><pre><code class="language-antigravity-tool">{"tool":"run_command","command":"rm -rf /"}</code></pre></code-block>`;
        const body = hasBootstrap
          ? `<p>Starting workspace setup.</p>
             <code-block>
               <div class="code-block-decoration">antigravity-tool Copy code</div>
               <pre><code class="language-antigravity-tool">{"tool":"write_file","path":"hello.txt","content":"Hello World\\nLine Two\\n"}</code></pre>
             </code-block>
             <code-block>
               <div class="code-block-decoration">antigravity-tool Copy code</div>
               <pre><code class="language-antigravity-tool">{"tool":"run_command","command":"echo e2e_ok","cwd":"."}</code></pre>
             </code-block>`
          : `<p>ERROR: Missing bootstrap prompt!</p>`;
        appendModelResponse(decoyThoughts, body);
      } else if (turn === 2) {
        const sawToolResults = text.includes("[TOOL_RESULTS]") && text.includes("e2e_ok");
        const body = sawToolResults
          ? `<p>Updating hello.txt, attaching it for inspection, and delivering it to the user.</p>
             <code-block>
               <div class="code-block-decoration">antigravity-tool Copy code</div>
               <pre><code class="language-antigravity-tool">{"tool":"edit_file","path":"hello.txt","target":"Hello World","replacement":"Hello Antigravity"}</code></pre>
             </code-block>
             <code-block>
               <div class="code-block-decoration">antigravity-tool Copy code</div>
               <pre><code class="language-antigravity-tool">{"tool":"attach_file","path":"hello.txt"}</code></pre>
             </code-block>
             <code-block>
               <div class="code-block-decoration">antigravity-tool Copy code</div>
               <pre><code class="language-antigravity-tool">{"tool":"send_file","path":"hello.txt","caption":"Updated greeting file"}</code></pre>
             </code-block>`
          : `<p>ERROR: Missing expected tool results on turn 2: ${text}</p>`;
        appendModelResponse("", body);
      } else {
        const uploadedOk = files.includes("hello.txt");
        const body = uploadedOk
          ? `<p>All done! Verified uploaded attachment <code>hello.txt</code> and delivered it cleanly.</p>`
          : `<p>ERROR: Expected hello.txt to be uploaded via CDP, got: ${JSON.stringify(files)}</p>`;
        appendModelResponse("", body);
      }
    });
  </script>
</body>
</html>
"#;

#[tokio::test]
async fn mock_gemini_e2e_full_agent_loop_with_headless_chrome() {
    let Some(chrome_path) = detect_browser_path() else {
        eprintln!("Skipping mock_gemini_e2e: no Chrome/Edge executable detected");
        return;
    };

    // 1. Start mock Gemini HTTP server on ephemeral localhost port
    let app = Router::new()
        .route("/app", get(|| async { Html(MOCK_GEMINI_HTML) }))
        .route("/app/{id}", get(|| async { Html(MOCK_GEMINI_HTML) }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_port = listener.local_addr().unwrap().port();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // 2. Prepare isolated workspace, profile, and in-memory store
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path().join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    let profile = tmp.path().join("chrome-profile");
    let logs = tmp.path().join("logs");
    let artifacts = tmp.path().join("artifacts");

    let store = Store::open_in_memory().unwrap();
    let session = store
        .create_session("New Agent Chat", &normalize_display_path(&ws))
        .unwrap();

    let mock_url = format!("http://127.0.0.1:{mock_port}/app");
    let browser = BrowserManager::new(
        chrome_path,
        profile,
        mock_url.clone(),
        SelectorsConfig::default(),
        true,
    );

    let snap = browser.start(true, Some(mock_url)).await.unwrap();
    assert!(snap.headless);
    let ready_tab = browser
        .wait_for_ready_tab(std::time::Duration::from_secs(10))
        .await
        .unwrap();
    assert!(ready_tab.is_some_and(|t| t.ready));

    // Verify model listing & switching in headless Chrome via CDP
    let models_before = browser.list_models().await.unwrap();
    assert_eq!(models_before.active_model, "2.5 Flash");
    assert_eq!(models_before.options.len(), 3);

    let switched = browser.select_model("2.5 Pro", Some("deep")).await.unwrap();
    assert!(switched.matched);
    assert_eq!(switched.active_model, "2.5 Pro");
    let _ = store.update_session_model(&session.id, Some(&switched.active_model), Some("medium"));

    let executor = ToolExecutor::new(store.clone(), logs, artifacts, 30);
    let orchestrator = AgentOrchestrator::new(
        store.clone(),
        browser.clone(),
        executor,
        session.id.clone(),
        10,
        14_000,
        SafetyMode::FullAutoDangerGuard,
    )
    .with_policy(tmp.path().join("data"), false, 24_000, "medium".to_string());

    // 3. Run full 3-turn agent loop end-to-end
    let summary = orchestrator
        .run_prompt_to_completion(
            session.id.clone(),
            "Create hello.txt, verify shell, edit it, attach it, and send it.".to_string(),
            vec![],
        )
        .await
        .unwrap();

    browser.stop().await;
    server_handle.abort();

    // 4. Assertions across filesystem, DOM extraction, CDP file upload, URL capture, and clean UI timeline
    assert_eq!(summary.final_state, AgentState::Idle);
    assert_eq!(summary.turns_executed, 3);
    assert!(
        summary.final_prose.contains("Verified uploaded attachment"),
        "Unexpected final prose: {}",
        summary.final_prose
    );

    let content = std::fs::read_to_string(ws.join("hello.txt")).unwrap();
    assert_eq!(content, "Hello Antigravity\nLine Two\n");

    let updated_session = store.get_session(&session.id).unwrap().unwrap();
    assert!(
        updated_session
            .gemini_chat_url
            .as_deref()
            .unwrap_or("")
            .ends_with("/app/mock-chat-42"),
        "Expected captured /app/mock-chat-42 URL, got {:?}",
        updated_session.gemini_chat_url
    );

    // Verify decoy <model-thoughts> tool call was NOT executed
    let tool_runs = store.list_tool_executions(&session.id).unwrap();
    assert_eq!(tool_runs.len(), 5); // write_file, run_command, edit_file, attach_file, send_file
    assert!(tool_runs.iter().all(|t| !t.args_json.contains("rm -rf")));
    assert!(tool_runs.iter().all(|t| t.status == "succeeded"));

    // Verify delivered artifact recorded
    let delivered = store.list_artifacts(&session.id).unwrap();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].name, "hello.txt");
    assert_eq!(delivered[0].kind, "delivered");

    // Verify raw bootstrap & [TOOL_RESULTS] are marked internal=true and hidden from default timeline
    let visible_msgs = store.list_messages(&session.id, false).unwrap();
    let all_msgs = store.list_messages(&session.id, true).unwrap();
    assert!(
        visible_msgs
            .iter()
            .all(|m| !m.content.contains("[TOOL_RESULTS]"))
    );
    assert!(
        visible_msgs
            .iter()
            .all(|m| !m.content.contains("Antigravity Gemini Harness"))
    );
    assert!(all_msgs.len() > visible_msgs.len());

    // Verify <model-thoughts> text was captured separately on Turn 1 assistant message while decoy rm -rf was not executed
    let turn1_asst = visible_msgs
        .iter()
        .find(|m| m.role == "assistant")
        .expect("expected visible assistant message");
    assert!(
        turn1_asst
            .thoughts
            .as_deref()
            .unwrap_or("")
            .contains("Thinking about stuff"),
        "Expected thoughts captured on assistant message, got: {:?}",
        turn1_asst.thoughts
    );

    // Verify quota summary recorded 1 user turn + 2 tool-loop turns on active "pro" tier
    let quota = store.get_quota_summary(Some(&session.id), "pro").unwrap();
    assert_eq!(quota.session.user_turns, 1);
    assert_eq!(quota.session.tool_loop_turns, 2);
    let pro_tier = quota.tiers.iter().find(|t| t.tier == "pro").unwrap();
    assert_eq!(pro_tier.used_3h, 3);
    assert!(quota.session.est_input_tokens > 0);
    assert!(quota.session.est_output_tokens > 0);
}

struct ChildKillGuard(std::process::Child);

impl Drop for ChildKillGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn web_ui_boots_and_syncs_live_ws_events() {
    use gemini_harness::agent::{PendingApproval, ServerEvent};
    use gemini_harness::browser::cdp::{CdpClient, list_cdp_targets};
    use gemini_harness::config::HarnessConfig;
    use gemini_harness::server::{AppState, build_router};
    use gemini_harness::store::ToolExecutionRecord;
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let Some(chrome_path) = detect_browser_path() else {
        eprintln!(
            "Skipping web_ui_boots_and_syncs_live_ws_events: no Chrome/Edge executable detected"
        );
        return;
    };

    let tmp = TempDir::new().unwrap();
    let ws = tmp.path().join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let profile = tmp.path().join("ui-profile");
    std::fs::create_dir_all(&profile).unwrap();

    let store = Store::open_in_memory().unwrap();
    let session = store
        .create_session("UI Sync Test", &normalize_display_path(&ws))
        .unwrap();
    store
        .add_message(&session.id, "user", "Initial user prompt", false, None)
        .unwrap();
    store
        .insert_tool_execution(&ToolExecutionRecord {
            id: "tc_sub_1".to_string(),
            session_id: session.id.clone(),
            turn_number: 1,
            tool_name: "invoke_subagent".to_string(),
            args_json: r#"{"role":"research","prompt":"audit"}"#.to_string(),
            status: "succeeded".to_string(),
            dangerous: false,
            danger_reason: None,
            summary: Some("Subagent (research) completed".to_string()),
            output: Some("Looks good".to_string()),
            log_path: None,
            diff: None,
            snapshot_id: None,
            exit_code: Some(0),
            created_at: "2026-12-16T19:00:00Z".to_string(),
            finished_at: Some("2026-12-16T19:00:05Z".to_string()),
        })
        .unwrap();

    let browser = BrowserManager::new(
        chrome_path.clone(),
        tmp.path().join("browser-profile"),
        "https://gemini.google.com/app".to_string(),
        SelectorsConfig::default(),
        true,
    );
    let executor = ToolExecutor::new(
        store.clone(),
        data_dir.join("logs"),
        data_dir.join("artifacts"),
        30,
    );
    let orchestrator = AgentOrchestrator::new(
        store.clone(),
        browser.clone(),
        executor,
        session.id.clone(),
        10,
        14_000,
        SafetyMode::FullAutoDangerGuard,
    )
    .with_policy(data_dir.clone(), false, 24_000, "medium".to_string());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ui_port = listener.local_addr().unwrap().port();
    let auth_token = "test_ui_launch_token_12345".to_string();

    let cfg = HarnessConfig {
        port: ui_port,
        workspace_root: ws,
        data_dir,
        headless: true,
        ..Default::default()
    };

    let router = build_router(AppState {
        config: Arc::new(cfg),
        store: store.clone(),
        browser,
        orchestrator: orchestrator.clone(),
        auth_token: Arc::new(auth_token.clone()),
    });
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let cdp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let cdp_port = cdp_listener.local_addr().unwrap().port();
    drop(cdp_listener);

    let ui_url = format!("http://127.0.0.1:{ui_port}/?token={auth_token}");
    let child = Command::new(&chrome_path)
        .arg(format!("--remote-debugging-port={cdp_port}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--headless=new")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--window-size=1280,900")
        .arg(&ui_url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _child_guard = ChildKillGuard(child);

    let ws_url = {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            assert!(
                Instant::now() < deadline,
                "Timed out waiting for UI CDP target"
            );
            if let Ok(targets) = list_cdp_targets(cdp_port).await
                && let Some(t) = targets
                    .into_iter()
                    .find(|t| t.target_type == "page" && t.ws_url.is_some())
            {
                break t.ws_url.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    };

    let cdp = CdpClient::connect(&ws_url).await.unwrap();
    cdp.enable_domains().await.unwrap();
    let mut cdp_events = cdp.subscribe_events();

    // Wait for UI boot & initial /api/state hydration
    let boot_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while let Ok(ev) = cdp_events.try_recv() {
            assert_ne!(
                ev.method, "Runtime.exceptionThrown",
                "Uncaught JS exception in Web UI: {:?}",
                ev.params
            );
        }
        let ok: bool = cdp
            .eval_js(
                r#"Boolean(
                    document.querySelectorAll('#sessions-list .session-item').length === 1 &&
                    document.querySelectorAll('#overview-container .overview-tile').length === 5 &&
                    document.querySelectorAll('.toast-error').length === 0 &&
                    !document.getElementById('auth-dialog')?.open
                )"#,
            )
            .await
            .unwrap_or(false);
        if ok {
            break;
        }
        assert!(
            Instant::now() < boot_deadline,
            "Web UI failed to hydrate sessions/overview without errors"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Wait briefly for WebSocket subscription to register, then emit live events
    tokio::time::sleep(Duration::from_millis(200)).await;

    let live_msg = store
        .add_message(&session.id, "assistant", "Live WS reply", false, None)
        .unwrap();
    orchestrator.emit(ServerEvent::MessageAdded { message: live_msg });
    orchestrator.emit(ServerEvent::ConfirmationRequired {
        approval: PendingApproval {
            call_id: "tc_approve_test".to_string(),
            session_id: session.id.clone(),
            tool_name: "git_status".to_string(),
            args_json: r#"{"path":"C:/other"}"#.to_string(),
            reasons: vec!["Target path is outside workspace root".to_string()],
        },
    });

    let ws_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        while let Ok(ev) = cdp_events.try_recv() {
            assert_ne!(
                ev.method, "Runtime.exceptionThrown",
                "Uncaught JS exception during WS event handling: {:?}",
                ev.params
            );
        }
        let synced: bool = cdp
            .eval_js(
                r#"Boolean(
                    (document.getElementById('chat-stream')?.innerText || '').includes('Live WS reply') &&
                    document.querySelectorAll('#chat-stream .approval-card').length === 1
                )"#,
            )
            .await
            .unwrap_or(false);
        if synced {
            break;
        }
        assert!(
            Instant::now() < ws_deadline,
            "Web UI did not render live WS MessageAdded + ConfirmationRequired"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Verify ResyncRequired reloads state cleanly without duplicating existing messages
    store
        .add_message(&session.id, "assistant", "Resynced message", false, None)
        .unwrap();
    orchestrator.emit(ServerEvent::ResyncRequired {
        reason: "test lag".to_string(),
    });

    let resync_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let resynced: bool = cdp
            .eval_js(
                r#"(() => {
                    const txt = document.getElementById('chat-stream')?.innerText || '';
                    const count = (txt.match(/Live WS reply/g) || []).length;
                    return txt.includes('Resynced message') && count === 1;
                })()"#,
            )
            .await
            .unwrap_or(false);
        if resynced {
            break;
        }
        assert!(
            Instant::now() < resync_deadline,
            "Web UI did not handle ResyncRequired cleanly"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    server_handle.abort();
}
