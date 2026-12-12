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

    let executor = ToolExecutor::new(store.clone(), logs, artifacts, 30);
    let orchestrator = AgentOrchestrator::new(
        store.clone(),
        browser.clone(),
        executor,
        session.id.clone(),
        10,
        14_000,
        SafetyMode::FullAutoDangerGuard,
    );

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
    assert!(visible_msgs.iter().all(|m| !m.content.contains("[TOOL_RESULTS]")));
    assert!(visible_msgs.iter().all(|m| !m.content.contains("Antigravity Gemini Harness")));
    assert!(all_msgs.len() > visible_msgs.len());
}
