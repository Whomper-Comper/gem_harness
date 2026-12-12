const state = {
  sessions: [],
  activeSessionId: null,
  messages: [],
  rawMessages: [],
  toolExecutions: new Map(),
  snapshots: [],
  artifacts: [],
  pendingApprovals: new Map(),
  stagedUploads: [],
  browser: null,
  agent: null,
  ws: null,
  activeTab: "diffs",
};

const els = {
  workspaceGrid: document.getElementById("workspace-grid"),
  toggleSidebarBtn: document.getElementById("toggle-sidebar-btn"),
  workspaceBtn: document.getElementById("workspace-btn"),
  workspaceName: document.getElementById("workspace-name"),
  activeConvTitle: document.getElementById("active-conv-title"),
  chatUrlBadge: document.getElementById("chat-url-badge"),
  turnCounter: document.getElementById("turn-counter"),
  agentGroupLabel: document.getElementById("agent-group-label"),
  convCount: document.getElementById("conv-count"),
  safetyModeSelect: document.getElementById("safety-mode-select"),
  showBrowserToggle: document.getElementById("show-browser-toggle"),
  browserPillBtn: document.getElementById("browser-pill-btn"),
  browserDot: document.getElementById("browser-dot"),
  browserStatusText: document.getElementById("browser-status-text"),
  composerBrowserToggle: document.getElementById("composer-browser-toggle"),
  composerModeSub: document.getElementById("composer-mode-sub"),
  navBrowserBtn: document.getElementById("nav-browser-btn"),
  navBrowserLabel: document.getElementById("nav-browser-label"),
  navTerminalBtn: document.getElementById("nav-terminal-btn"),
  navProtocolBtn: document.getElementById("nav-protocol-btn"),
  settingsBtn: document.getElementById("settings-btn"),
  refreshBrowserBtn: document.getElementById("refresh-browser-btn"),
  stopAgentBtn: document.getElementById("stop-agent-btn"),
  toggleInspectorBtn: document.getElementById("toggle-inspector-btn"),
  closeInspectorBtn: document.getElementById("close-inspector-btn"),
  newSessionBtn: document.getElementById("new-session-btn"),
  sessionsList: document.getElementById("sessions-list"),
  browserAlertBanner: document.getElementById("browser-alert-banner"),
  alertTitle: document.getElementById("alert-title"),
  alertMessage: document.getElementById("alert-message"),
  alertShowBrowserBtn: document.getElementById("alert-show-browser-btn"),
  alertCheckBtn: document.getElementById("alert-check-btn"),
  chatStream: document.getElementById("chat-stream"),
  streamingBar: document.getElementById("streaming-bar"),
  streamingLabel: document.getElementById("streaming-label"),
  streamingPreview: document.getElementById("streaming-preview"),
  filesChangedBar: document.getElementById("files-changed-bar"),
  filesChangedTrigger: document.getElementById("files-changed-trigger"),
  filesChangedCount: document.getElementById("files-changed-count"),
  filesChangedAdd: document.getElementById("files-changed-add"),
  filesChangedDel: document.getElementById("files-changed-del"),
  reviewBtn: document.getElementById("review-btn"),
  composerForm: document.getElementById("composer-form"),
  dropOverlay: document.getElementById("drop-overlay"),
  attachmentChips: document.getElementById("attachment-chips"),
  filePicker: document.getElementById("file-picker"),
  attachBtn: document.getElementById("attach-btn"),
  promptInput: document.getElementById("prompt-input"),
  sendBtn: document.getElementById("send-btn"),
  diffsContainer: document.getElementById("diffs-container"),
  terminalOutput: document.getElementById("terminal-output"),
  clearTerminalBtn: document.getElementById("clear-terminal-btn"),
  protocolContainer: document.getElementById("protocol-container"),
  workspaceDialog: document.getElementById("workspace-dialog"),
  workspaceForm: document.getElementById("workspace-form"),
  workspaceInput: document.getElementById("workspace-input"),
  workspaceError: document.getElementById("workspace-error"),
  workspaceCancelBtn: document.getElementById("workspace-cancel-btn"),
  authDialog: document.getElementById("auth-dialog"),
  authForm: document.getElementById("auth-form"),
  authTokenInput: document.getElementById("auth-token-input"),
  authError: document.getElementById("auth-error"),
};

// Light-dismiss fallback for browsers without native <dialog closedby>
if (!("closedBy" in HTMLDialogElement.prototype)) {
  const outside = (e, dialog) => {
    const r = dialog.getBoundingClientRect();
    return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
  };
  for (const dialog of document.querySelectorAll('dialog[closedby="any"]')) {
    let pressedOutside = false;
    dialog.addEventListener("pointerdown", (e) => {
      pressedOutside = outside(e, dialog);
    });
    dialog.addEventListener("pointerup", (e) => {
      if (pressedOutside && outside(e, dialog)) dialog.close();
    });
  }
}

async function api(path, options = {}) {
  const res = await fetch(path, {
    credentials: "same-origin",
    headers: options.body instanceof FormData
      ? undefined
      : { "Content-Type": "application/json", ...(options.headers || {}) },
    ...options,
  });
  if (res.status === 401) {
    openAuthDialog();
    throw new Error("Authentication required");
  }
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = { error: text };
  }
  if (!res.ok) {
    throw new Error((data && data.error) || `HTTP ${res.status}`);
  }
  return data;
}

function escapeHtml(str) {
  return String(str ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

const MARKDOWN_SANITIZER_CONFIG = {
  elements: [
    "p", "br", "div", "span", "pre", "code", "strong", "em",
    "ul", "ol", "li", "h1", "h2", "h3", "h4", "blockquote", "a", "hr",
  ],
  attributes: ["href", "target", "rel", "class", "data-lang"],
};

function renderMarkdownToHtml(md) {
  const normalized = String(md || "").replace(/\r\n/g, "\n");
  const codeBlocks = [];
  let text = normalized.replace(/```([a-zA-Z0-9_+-]*)\n([\s\S]*?)```/g, (_, lang, code) => {
    const idx = codeBlocks.length;
    const cleanLang = escapeHtml(lang || "text");
    const cleanCode = escapeHtml(code.replace(/\n$/, ""));
    codeBlocks.push(
      `<div class="code-fence" data-lang="${cleanLang}"><div class="code-fence-header"><span>${cleanLang}</span></div><pre><code>${cleanCode}</code></pre></div>`
    );
    return `\u0000CODEBLOCK_${idx}\u0000`;
  });

  const escaped = escapeHtml(text);
  const lines = escaped.split("\n");
  const htmlParts = [];
  let inList = false;

  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (/^\u0000CODEBLOCK_\d+\u0000$/.test(line)) {
      if (inList) {
        htmlParts.push("</ul>");
        inList = false;
      }
      htmlParts.push(line);
      continue;
    }
    if (!line) {
      if (inList) {
        htmlParts.push("</ul>");
        inList = false;
      }
      continue;
    }
    if (line.startsWith("- ") || line.startsWith("* ")) {
      if (!inList) {
        htmlParts.push("<ul>");
        inList = true;
      }
      htmlParts.push(`<li>${formatInline(line.slice(2))}</li>`);
      continue;
    }
    if (inList) {
      htmlParts.push("</ul>");
      inList = false;
    }
    const heading = line.match(/^(#{1,4})\s+(.*)$/);
    if (heading) {
      const level = heading[1].length;
      htmlParts.push(`<h${level}>${formatInline(heading[2])}</h${level}>`);
    } else if (line.startsWith("&gt; ")) {
      htmlParts.push(`<blockquote>${formatInline(line.slice(5))}</blockquote>`);
    } else {
      htmlParts.push(`<p>${formatInline(line)}</p>`);
    }
  }
  if (inList) htmlParts.push("</ul>");

  let result = htmlParts.join("\n");
  for (let i = 0; i < codeBlocks.length; i++) {
    result = result.replace(`\u0000CODEBLOCK_${i}\u0000`, codeBlocks[i]);
  }
  return result;
}

function formatInline(escapedLine) {
  return escapedLine
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/\*([^*]+)\*/g, "<em>$1</em>")
    .replace(
      /\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g,
      '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>'
    );
}

function setSafeMarkdown(el, markdown) {
  const html = renderMarkdownToHtml(markdown);
  if ("setHTML" in Element.prototype) {
    el.setHTML(html, { sanitizer: MARKDOWN_SANITIZER_CONFIG });
  } else {
    const parsed = new DOMParser().parseFromString(html, "text/html");
    for (const bad of parsed.body.querySelectorAll("script, iframe, object, embed, style")) {
      bad.remove();
    }
    el.replaceChildren(...parsed.body.childNodes);
  }

  // Attach interactive Copy buttons to fenced code block headers post-sanitization
  for (const fence of el.querySelectorAll(".code-fence")) {
    const header = fence.querySelector(".code-fence-header");
    const codeEl = fence.querySelector("pre code");
    if (header && codeEl && !header.querySelector(".code-copy-btn")) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "code-copy-btn";
      btn.textContent = "Copy";
      btn.addEventListener("click", () => {
        navigator.clipboard?.writeText(codeEl.textContent || "");
        btn.textContent = "Copied";
        setTimeout(() => {
          btn.textContent = "Copy";
        }, 1200);
      });
      header.appendChild(btn);
    }
  }
}

function formatRelativeAge(iso) {
  if (!iso) return "";
  try {
    const diffSec = Math.max(0, Math.floor((Date.now() - new Date(iso).getTime()) / 1000));
    if (diffSec < 45) return "now";
    if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m`;
    if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h`;
    return `${Math.floor(diffSec / 86400)}d`;
  } catch {
    return "";
  }
}

function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function basename(p) {
  const parts = String(p || "").replace(/\\/g, "/").split("/").filter(Boolean);
  return parts[parts.length - 1] || p || "workspace";
}

function buildDiffPre(diffText) {
  const pre = document.createElement("pre");
  pre.className = "diff-code scroller";
  for (const line of String(diffText || "").split("\n")) {
    const span = document.createElement("span");
    span.className = "diff-line";
    if (line.startsWith("+") && !line.startsWith("+++")) {
      span.classList.add("add");
    } else if (line.startsWith("-") && !line.startsWith("---")) {
      span.classList.add("del");
    } else if (line.startsWith("@@")) {
      span.classList.add("hunk");
    }
    span.textContent = line;
    pre.appendChild(span);
  }
  return pre;
}

function setInspectorOpen(open, tabName) {
  els.workspaceGrid.classList.toggle("inspector-hidden", !open);
  els.toggleInspectorBtn.setAttribute("aria-pressed", String(open));
  if (open && tabName) {
    selectInspectorTab(tabName);
  }
}

function renderTopAndComposerChrome() {
  const active = state.sessions.find((s) => s.id === state.activeSessionId);
  if (active) {
    els.workspaceName.textContent = basename(active.workspace_root);
    els.workspaceBtn.title = `${active.workspace_root} — click to change`;
    els.activeConvTitle.textContent = active.title;
    els.chatUrlBadge.textContent = active.gemini_chat_url || "New Gemini chat (not submitted yet)";
  }

  if (state.agent) {
    els.safetyModeSelect.value = state.agent.safety_mode;
    const st = state.agent.state;
    const isActive = ["waiting_for_gemini", "executing_tools", "awaiting_approval", "auto_replying"].includes(st);

    if (state.agent.auto_turn > 0 || isActive) {
      els.turnCounter.textContent = `Turn ${state.agent.auto_turn}/${state.agent.max_auto_turns}`;
      els.turnCounter.classList.remove("hidden");
    } else {
      els.turnCounter.classList.add("hidden");
    }

    const groupLabels = {
      idle: "Idle",
      waiting_for_gemini: "Running",
      executing_tools: "Running",
      awaiting_approval: "Approval Needed",
      auto_replying: "Running",
      paused: "Paused",
      error: "Error",
    };
    els.agentGroupLabel.textContent = groupLabels[st] || "Idle";

    // Swap circular Send vs Stop button inside composer (Antigravity style)
    els.stopAgentBtn.classList.toggle("hidden", !isActive);
    els.sendBtn.classList.toggle("hidden", isActive);
  }

  if (state.browser) {
    const isVisible = !state.browser.headless;
    els.showBrowserToggle.checked = isVisible;
    const modeLabel = isVisible ? "Visible" : "Headless";
    els.composerModeSub.textContent = modeLabel;
    els.navBrowserLabel.textContent = isVisible ? "Hide Browser" : "Show Browser";

    const statusObj = state.browser.status || { state: "stopped" };
    const s = statusObj.state;

    els.browserAlertBanner.classList.add("hidden");
    els.browserPillBtn.classList.remove("pill-blue");

    let dotCls = "dot-muted";
    let text = modeLabel;

    if (s === "ready") {
      dotCls = "dot-ready";
      text = modeLabel;
    } else if (s === "needs_login") {
      dotCls = "dot-warn";
      text = "Sign In →";
      els.browserPillBtn.classList.add("pill-blue");
      els.alertTitle.textContent = "Google Sign-In Required";
      els.alertMessage.textContent = "Open the visible Chrome window to sign into gemini.google.com, then switch back to headless.";
      els.browserAlertBanner.classList.remove("hidden");
    } else if (s === "rate_limited") {
      dotCls = "dot-error";
      text = "Limit Reached";
      els.alertTitle.textContent = "Gemini Limit";
      els.alertMessage.textContent = statusObj.detail || "Usage limit reported on gemini.google.com.";
      els.browserAlertBanner.classList.remove("hidden");
    } else if (s === "starting") {
      dotCls = "dot-busy";
      text = `${modeLabel}…`;
    } else if (s === "error") {
      dotCls = "dot-error";
      text = "Browser Error";
      els.alertTitle.textContent = "Browser Error";
      els.alertMessage.textContent = statusObj.detail || "Could not attach to Chrome.";
      els.browserAlertBanner.classList.remove("hidden");
    }

    els.browserDot.className = `status-dot ${dotCls}`;
    els.browserStatusText.textContent = text;
  }

  // Update "N files changed +X -Y >  [Review]" bar
  const activeSnaps = state.snapshots.filter((s) => !s.reverted);
  if (activeSnaps.length === 0) {
    els.filesChangedBar.classList.add("hidden");
  } else {
    const files = new Set();
    let added = 0;
    let removed = 0;
    for (const snap of activeSnaps) {
      files.add(snap.file_path);
      added += snap.added_lines;
      removed += snap.removed_lines;
    }
    els.filesChangedCount.textContent = `${files.size} ${files.size === 1 ? "file" : "files"} changed`;
    els.filesChangedAdd.textContent = `+${added}`;
    els.filesChangedDel.textContent = `-${removed}`;
    els.filesChangedBar.classList.remove("hidden");
  }
}

function renderSidebar() {
  els.convCount.textContent = state.sessions.length > 0 ? String(state.sessions.length) : "";
  els.sessionsList.replaceChildren();

  for (const s of state.sessions) {
    const li = document.createElement("li");
    li.className = `session-item ${s.id === state.activeSessionId ? "active" : ""}`;

    const titleSpan = document.createElement("span");
    titleSpan.className = "truncate";
    titleSpan.textContent = s.title === "New Agent Chat" ? "New Conversation" : s.title;
    titleSpan.title = s.title;

    const right = document.createElement("span");
    right.className = "session-right";

    const age = document.createElement("span");
    age.className = "session-age";
    age.textContent = formatRelativeAge(s.updated_at);

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.className = "session-del";
    delBtn.textContent = "×";
    delBtn.title = "Delete conversation";
    delBtn.addEventListener("click", async (e) => {
      e.stopPropagation();
      await api(`/api/sessions/${encodeURIComponent(s.id)}`, { method: "DELETE" });
      await loadFullState();
    });

    right.append(age, delBtn);
    li.append(titleSpan, right);

    li.addEventListener("click", async () => {
      if (s.id === state.activeSessionId) return;
      try {
        await api(`/api/sessions/${encodeURIComponent(s.id)}/switch`, { method: "POST" });
        await loadFullState();
      } catch (err) {
        alert(err.message);
      }
    });

    els.sessionsList.appendChild(li);
  }
}

function renderTimeline() {
  els.chatStream.replaceChildren();

  const col = document.createElement("div");
  col.className = "chat-column";

  const items = [];
  for (const m of state.messages) {
    items.push({ kind: "message", ts: m.created_at, data: m });
  }
  for (const t of state.toolExecutions.values()) {
    items.push({ kind: "tool", ts: t.created_at, data: t });
  }
  for (const a of state.artifacts.filter((x) => x.kind === "delivered")) {
    items.push({ kind: "artifact", ts: a.created_at, data: a });
  }
  items.sort((a, b) => String(a.ts).localeCompare(String(b.ts)));

  if (items.length === 0 && state.pendingApprovals.size === 0) {
    const empty = document.createElement("div");
    empty.className = "empty-state";
    const iconWrap = document.createElement("div");
    iconWrap.className = "empty-logo";
    iconWrap.textContent = "▲";
    iconWrap.style.fontSize = "22px";
    const h2 = document.createElement("h2");
    h2.textContent = "Antigravity";
    const p = document.createElement("p");
    p.textContent = "Local coding & terminal execution powered by your Gemini web session.";
    empty.append(iconWrap, h2, p);
    els.chatStream.appendChild(empty);
    return;
  }

  for (const item of items) {
    if (item.kind === "message") {
      col.appendChild(buildMessageEl(item.data));
    } else if (item.kind === "tool") {
      col.appendChild(buildToolCardEl(item.data));
    } else if (item.kind === "artifact") {
      col.appendChild(buildArtifactEl(item.data));
    }
  }

  for (const approval of state.pendingApprovals.values()) {
    col.appendChild(buildApprovalCardEl(approval));
  }

  els.chatStream.appendChild(col);
  els.chatStream.scrollTop = els.chatStream.scrollHeight;
}

function buildMessageEl(m) {
  // User turn: right-aligned #26262a pill bubble
  if (m.role === "user") {
    const wrap = document.createElement("div");
    wrap.className = "user-turn";

    if (m.attachments_json) {
      try {
        const list = JSON.parse(m.attachments_json);
        if (Array.isArray(list) && list.length > 0) {
          const chips = document.createElement("div");
          chips.className = "attachment-chips";
          for (const a of list) {
            const chip = document.createElement("span");
            chip.className = "attachment-chip mono";
            chip.textContent = `${a.name} (${formatBytes(a.size_bytes || 0)})`;
            chips.appendChild(chip);
          }
          wrap.appendChild(chips);
        }
      } catch {}
    }

    const bubble = document.createElement("div");
    bubble.className = "user-bubble";
    setSafeMarkdown(bubble, m.content);
    wrap.appendChild(bubble);
    return wrap;
  }

  if (m.role === "system") {
    const notice = document.createElement("div");
    notice.className = "system-notice";
    notice.textContent = m.content;
    return notice;
  }

  // Assistant turn: flush directly on #070708 black canvas + subtle bottom action row
  const turn = document.createElement("article");
  turn.className = "assistant-turn";

  const body = document.createElement("div");
  body.className = "prose-body";
  setSafeMarkdown(body, m.content);

  const actions = document.createElement("div");
  actions.className = "turn-actions";

  const copyBtn = document.createElement("button");
  copyBtn.type = "button";
  copyBtn.className = "turn-action-btn";
  copyBtn.title = "Copy response";
  copyBtn.setAttribute("aria-label", "Copy response");
  copyBtn.textContent = "⧉";
  copyBtn.addEventListener("click", () => {
    navigator.clipboard?.writeText(m.content || "");
  });

  const age = document.createElement("span");
  age.textContent = formatRelativeAge(m.created_at) + (m.created_at ? " ago" : "");
  if (age.textContent === "now ago") age.textContent = "just now";

  actions.append(copyBtn, age);
  turn.append(body, actions);
  return turn;
}

function toolVerbLabel(name) {
  const verbs = {
    run_command: "Ran command",
    read_file: "Read",
    write_file: "Wrote",
    edit_file: "Edited",
    list_dir: "Listed",
    search_files: "Searched",
    attach_file: "Attached",
    send_file: "Delivered",
  };
  return verbs[name] || name;
}

function buildToolCardEl(exec) {
  const details = document.createElement("details");
  details.className = "tool-card";
  details.dataset.callId = exec.id;
  if (exec.status === "running" || exec.status === "failed") {
    details.open = true;
  }

  const summary = document.createElement("summary");

  const verb = document.createElement("span");
  verb.className = "tool-verb";
  verb.textContent = exec.status === "running" ? `${exec.tool_name}…` : toolVerbLabel(exec.tool_name);

  const target = document.createElement("span");
  target.className = "tool-target mono";
  target.textContent = summarizeArgs(exec.tool_name, exec.args_json) || exec.summary || "";

  const meta = document.createElement("span");
  meta.className = "tool-meta-right mono";
  if (exec.status === "failed") {
    meta.classList.add("err");
    meta.textContent = exec.exit_code != null ? `exit ${exec.exit_code}` : "failed";
  } else if (exec.status === "denied" || exec.status === "awaiting_approval") {
    meta.classList.add("warn");
    meta.textContent = exec.status === "denied" ? "denied" : "approval";
  } else if (exec.status === "running") {
    meta.textContent = "running";
  } else if (exec.status === "skipped") {
    meta.textContent = "skipped";
  } else {
    meta.classList.add("ok");
    meta.textContent = exec.exit_code === 0 ? "0" : "done";
  }

  summary.append(verb, target, meta);
  details.appendChild(summary);

  const body = document.createElement("div");
  body.className = "tool-body";

  if (exec.diff) {
    const diffWrap = document.createElement("div");
    diffWrap.className = "diff-card";
    diffWrap.appendChild(buildDiffPre(exec.diff));
    body.appendChild(diffWrap);
  } else if (exec.output) {
    const outPre = document.createElement("pre");
    outPre.className = "tool-pre scroller";
    outPre.dataset.outputFor = exec.id;
    outPre.textContent = exec.output;
    body.appendChild(outPre);
  } else {
    const argsPre = document.createElement("pre");
    argsPre.className = "tool-pre scroller";
    try {
      argsPre.textContent = JSON.stringify(JSON.parse(exec.args_json), null, 2);
    } catch {
      argsPre.textContent = exec.args_json;
    }
    body.appendChild(argsPre);
  }

  if (exec.snapshot_id) {
    const snap = state.snapshots.find((s) => s.id === exec.snapshot_id);
    const btnRow = document.createElement("div");
    const revBtn = document.createElement("button");
    revBtn.type = "button";
    revBtn.className = "flat-btn flat-btn-xs";
    revBtn.textContent = snap && snap.reverted ? "Reverted" : "Revert edit";
    revBtn.disabled = Boolean(snap && snap.reverted);
    revBtn.addEventListener("click", () => handleRevertSnapshot(exec.snapshot_id));
    btnRow.appendChild(revBtn);
    body.appendChild(btnRow);
  }

  details.appendChild(body);
  return details;
}

function summarizeArgs(toolName, argsJson) {
  try {
    const a = JSON.parse(argsJson);
    if (toolName === "run_command") return a.command || "";
    if (a.path) return a.path;
    if (a.pattern) return `/${a.pattern}/`;
  } catch {}
  return "";
}

function buildApprovalCardEl(approval) {
  const card = document.createElement("section");
  card.className = "approval-card";
  card.setAttribute("aria-label", `Approval required for ${approval.tool_name}`);

  const header = document.createElement("div");
  header.className = "approval-header";
  header.textContent = `Approve ${approval.tool_name}?`;
  card.appendChild(header);

  const ul = document.createElement("ul");
  ul.className = "approval-reasons";
  for (const r of approval.reasons || []) {
    const li = document.createElement("li");
    li.textContent = r;
    ul.appendChild(li);
  }
  card.appendChild(ul);

  const pre = document.createElement("pre");
  pre.className = "tool-pre scroller";
  try {
    pre.textContent = JSON.stringify(JSON.parse(approval.args_json), null, 2);
  } catch {
    pre.textContent = approval.args_json;
  }
  card.appendChild(pre);

  const controls = document.createElement("div");
  controls.className = "approval-controls";

  const noteInput = document.createElement("input");
  noteInput.type = "text";
  noteInput.className = "text-input approval-note-input";
  noteInput.placeholder = "Optional note if denying…";

  const denyBtn = document.createElement("button");
  denyBtn.type = "button";
  denyBtn.className = "flat-btn flat-btn-danger";
  denyBtn.textContent = "Deny";

  const approveBtn = document.createElement("button");
  approveBtn.type = "button";
  approveBtn.className = "flat-btn flat-btn-primary";
  approveBtn.textContent = "Approve & Run";

  const submitDecision = async (approved) => {
    approveBtn.disabled = true;
    denyBtn.disabled = true;
    try {
      await api(`/api/agent/approve/${encodeURIComponent(approval.call_id)}`, {
        method: "POST",
        body: JSON.stringify({ approved, note: noteInput.value || null }),
      });
      state.pendingApprovals.delete(approval.call_id);
      renderTimeline();
    } catch (err) {
      alert(err.message);
      approveBtn.disabled = false;
      denyBtn.disabled = false;
    }
  };

  approveBtn.addEventListener("click", () => submitDecision(true));
  denyBtn.addEventListener("click", () => submitDecision(false));

  controls.append(noteInput, denyBtn, approveBtn);
  card.appendChild(controls);
  return card;
}

function buildArtifactEl(art) {
  const card = document.createElement("div");
  card.className = "artifact-card";

  const row = document.createElement("div");
  row.className = "artifact-row";

  const info = document.createElement("div");
  const title = document.createElement("strong");
  title.className = "mono";
  title.textContent = art.name;
  const sub = document.createElement("div");
  sub.className = "muted";
  sub.style.fontSize = "11.5px";
  sub.textContent = `${art.caption ? art.caption + " • " : ""}${formatBytes(art.size_bytes)} • ${art.mime_type}`;
  info.append(title, sub);

  const dl = document.createElement("a");
  dl.href = `/api/artifacts/${encodeURIComponent(art.id)}?download=1`;
  dl.className = "flat-btn flat-btn-xs";
  dl.textContent = "Download";

  row.append(info, dl);
  card.appendChild(row);

  if (art.mime_type && art.mime_type.startsWith("image/") && art.mime_type !== "image/svg+xml") {
    const img = document.createElement("img");
    img.className = "artifact-preview-img";
    img.src = `/api/artifacts/${encodeURIComponent(art.id)}`;
    img.alt = art.caption || art.name;
    card.appendChild(img);
  }

  return card;
}

function renderInspector() {
  els.diffsContainer.replaceChildren();
  if (state.snapshots.length === 0) {
    const hint = document.createElement("div");
    hint.className = "empty-hint muted";
    hint.textContent = "No modified files in this conversation.";
    els.diffsContainer.appendChild(hint);
  } else {
    for (const snap of state.snapshots) {
      const card = document.createElement("div");
      card.className = "diff-card";

      const head = document.createElement("div");
      head.className = "diff-card-header";
      const pathSpan = document.createElement("span");
      pathSpan.className = "mono truncate";
      pathSpan.textContent = basename(snap.file_path);
      pathSpan.title = snap.file_path;

      const right = document.createElement("div");
      right.style.display = "flex";
      right.style.alignItems = "center";
      right.style.gap = "8px";

      const counts = document.createElement("span");
      counts.className = "mono";
      const a = document.createElement("span");
      a.className = "stat-add";
      a.textContent = `+${snap.added_lines} `;
      const d = document.createElement("span");
      d.className = "stat-del";
      d.textContent = `-${snap.removed_lines}`;
      counts.append(a, d);

      const revBtn = document.createElement("button");
      revBtn.type = "button";
      revBtn.className = "flat-btn flat-btn-xs";
      revBtn.textContent = snap.reverted ? "Reverted" : "Revert";
      revBtn.disabled = snap.reverted;
      revBtn.addEventListener("click", () => handleRevertSnapshot(snap.id));

      right.append(counts, revBtn);
      head.append(pathSpan, right);
      card.append(head, buildDiffPre(snap.diff));
      els.diffsContainer.appendChild(card);
    }
  }

  els.protocolContainer.replaceChildren();
  const internalMsgs = state.rawMessages.filter((m) => m.internal);
  if (internalMsgs.length === 0) {
    const hint = document.createElement("div");
    hint.className = "empty-hint muted";
    hint.textContent = "Internal Turn-1 bootstrap and automatic [TOOL_RESULTS] payloads appear here.";
    els.protocolContainer.appendChild(hint);
  } else {
    for (const m of internalMsgs) {
      const card = document.createElement("div");
      card.className = "proto-card";
      const head = document.createElement("div");
      head.className = "proto-card-header mono";
      const role = document.createElement("strong");
      role.textContent = m.role;
      const tm = document.createElement("span");
      tm.className = "muted";
      tm.textContent = formatRelativeAge(m.created_at);
      head.append(role, tm);

      const pre = document.createElement("pre");
      pre.className = "tool-pre scroller";
      pre.textContent = m.content;
      card.append(head, pre);
      els.protocolContainer.appendChild(card);
    }
  }
}

function renderStagedUploads() {
  els.attachmentChips.replaceChildren();
  els.attachmentChips.classList.toggle("hidden", state.stagedUploads.length === 0);
  for (const art of state.stagedUploads) {
    const chip = document.createElement("span");
    chip.className = "attachment-chip mono";
    const label = document.createElement("span");
    label.textContent = `${art.name} (${formatBytes(art.size_bytes)})`;
    const rm = document.createElement("button");
    rm.type = "button";
    rm.textContent = "×";
    rm.title = "Remove attachment";
    rm.addEventListener("click", () => {
      state.stagedUploads = state.stagedUploads.filter((x) => x.id !== art.id);
      renderStagedUploads();
    });
    chip.append(label, rm);
    els.attachmentChips.appendChild(chip);
  }
}

async function handleRevertSnapshot(snapshotId) {
  try {
    await api(`/api/files/revert/${encodeURIComponent(snapshotId)}`, { method: "POST" });
    await loadFullState();
  } catch (err) {
    alert(`Revert failed: ${err.message}`);
  }
}

function selectInspectorTab(tabName) {
  state.activeTab = tabName;
  for (const btn of document.querySelectorAll(".tab-btn")) {
    const active = btn.dataset.tab === tabName;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-selected", String(active));
  }
  document.getElementById("tab-diffs").classList.toggle("hidden", tabName !== "diffs");
  document.getElementById("tab-terminal").classList.toggle("hidden", tabName !== "terminal");
  document.getElementById("tab-protocol").classList.toggle("hidden", tabName !== "protocol");
}

function appendTerminal(text) {
  els.terminalOutput.textContent += text;
  els.terminalOutput.scrollTop = els.terminalOutput.scrollHeight;
}

async function uploadFiles(fileList) {
  for (const file of fileList) {
    const fd = new FormData();
    fd.append("file", file, file.name);
    try {
      const resp = await api("/api/upload", { method: "POST", body: fd });
      if (resp && resp.artifact) {
        state.stagedUploads.push(resp.artifact);
        renderStagedUploads();
      }
    } catch (err) {
      alert(`Upload failed for ${file.name}: ${err.message}`);
    }
  }
}

function handleServerEvent(ev) {
  switch (ev.type) {
    case "browser_state_changed":
      state.browser = ev.snapshot;
      renderTopAndComposerChrome();
      break;
    case "safety_mode_changed":
      if (state.agent) state.agent.safety_mode = ev.mode;
      renderTopAndComposerChrome();
      break;
    case "agent_state_changed":
      state.agent = {
        ...(state.agent || {}),
        active_session_id: ev.session_id,
        state: ev.state,
        auto_turn: ev.auto_turn,
        max_auto_turns: ev.max_auto_turns,
        detail: ev.detail,
      };
      if (ev.state === "waiting_for_gemini" || ev.state === "auto_replying") {
        els.streamingBar.classList.remove("hidden");
        els.streamingLabel.textContent = ev.state === "auto_replying" ? "Submitting tool output…" : "Thinking…";
      } else if (ev.state === "idle" || ev.state === "paused" || ev.state === "error") {
        els.streamingBar.classList.add("hidden");
        els.streamingPreview.textContent = "";
      }
      renderTopAndComposerChrome();
      break;
    case "message_added":
      if (ev.message.session_id === state.activeSessionId) {
        state.rawMessages.push(ev.message);
        if (!ev.message.internal) {
          state.messages.push(ev.message);
          renderTimeline();
        }
        renderInspector();
      }
      break;
    case "streaming_delta":
      if (ev.session_id === state.activeSessionId) {
        if (!ev.text) {
          els.streamingBar.classList.add("hidden");
          els.streamingPreview.textContent = "";
        } else {
          els.streamingBar.classList.remove("hidden");
          els.streamingLabel.textContent = "Responding";
          const lastLine = ev.text.trim().split("\n").pop() || "";
          els.streamingPreview.textContent = lastLine;
        }
      }
      break;
    case "tool_call_started":
      if (ev.execution.session_id === state.activeSessionId) {
        state.toolExecutions.set(ev.execution.id, ev.execution);
        if (ev.execution.tool_name === "run_command") {
          appendTerminal(`\n$ ${summarizeArgs("run_command", ev.execution.args_json)}\n`);
        }
        renderTimeline();
      }
      break;
    case "tool_output_chunk":
      if (ev.session_id === state.activeSessionId) {
        appendTerminal(ev.chunk);
        const existing = state.toolExecutions.get(ev.call_id);
        if (existing) {
          existing.output = (existing.output || "") + ev.chunk;
          const livePre = els.chatStream.querySelector(`[data-output-for="${CSS.escape(ev.call_id)}"]`);
          if (livePre) {
            livePre.textContent = existing.output;
            livePre.scrollTop = livePre.scrollHeight;
          } else {
            renderTimeline();
          }
        }
      }
      break;
    case "confirmation_required":
      if (ev.approval.session_id === state.activeSessionId) {
        state.pendingApprovals.set(ev.approval.call_id, ev.approval);
        renderTimeline();
      }
      break;
    case "confirmation_resolved":
      state.pendingApprovals.delete(ev.call_id);
      renderTimeline();
      break;
    case "tool_call_finished":
      if (ev.execution.session_id === state.activeSessionId) {
        state.toolExecutions.set(ev.execution.id, ev.execution);
        state.pendingApprovals.delete(ev.execution.id);
        renderTimeline();
      }
      break;
    case "file_diff":
      if (ev.session_id === state.activeSessionId) {
        state.snapshots.unshift(ev.snapshot);
        renderTopAndComposerChrome();
        renderInspector();
      }
      break;
    case "delivered_file":
      if (ev.session_id === state.activeSessionId) {
        state.artifacts.unshift(ev.artifact);
        renderTimeline();
      }
      break;
    case "session_updated": {
      const idx = state.sessions.findIndex((s) => s.id === ev.session.id);
      if (idx >= 0) {
        state.sessions[idx] = ev.session;
      } else {
        state.sessions.unshift(ev.session);
      }
      renderTopAndComposerChrome();
      renderSidebar();
      break;
    }
    case "error":
      appendTerminal(`\n[ERROR] ${ev.message}\n`);
      break;
  }
}

function connectWebSocket() {
  if (state.ws) {
    try { state.ws.close(); } catch {}
  }
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  const ws = new WebSocket(`${proto}//${location.host}/ws`);
  state.ws = ws;
  ws.addEventListener("message", (msg) => {
    try {
      handleServerEvent(JSON.parse(msg.data));
    } catch {}
  });
  ws.addEventListener("close", () => {
    setTimeout(() => {
      if (state.ws === ws) connectWebSocket();
    }, 2000);
  });
}

async function loadFullState() {
  const data = await api("/api/state");
  state.sessions = data.sessions || [];
  state.activeSessionId = data.active_session_id;
  state.messages = data.messages || [];
  state.rawMessages = data.raw_messages || [];
  state.toolExecutions = new Map((data.tool_executions || []).map((t) => [t.id, t]));
  state.snapshots = data.snapshots || [];
  state.artifacts = data.artifacts || [];
  state.browser = data.browser;
  state.agent = data.agent;
  state.pendingApprovals = new Map(
    ((data.agent && data.agent.pending_approvals) || []).map((p) => [p.call_id, p])
  );

  renderTopAndComposerChrome();
  renderSidebar();
  renderTimeline();
  renderInspector();
}

function openAuthDialog() {
  if (!els.authDialog.open) {
    els.authError.textContent = "";
    els.authTokenInput.value = "";
    els.authDialog.showModal();
  }
}

function openSettingsDialog() {
  const active = state.sessions.find((s) => s.id === state.activeSessionId);
  els.workspaceInput.value = active ? active.workspace_root : "";
  els.workspaceError.textContent = "";
  els.workspaceDialog.showModal();
}

// Event bindings
els.authDialog.addEventListener("cancel", (e) => {
  e.preventDefault();
});

els.authForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  els.authError.textContent = "";
  try {
    await fetch("/api/auth/login", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token: els.authTokenInput.value.trim() }),
    }).then(async (r) => {
      if (!r.ok) {
        const d = await r.json().catch(() => ({}));
        throw new Error(d.error || "Invalid token");
      }
    });
    els.authDialog.close();
    await loadFullState();
    connectWebSocket();
  } catch (err) {
    els.authError.textContent = err.message;
  }
});

els.toggleSidebarBtn.addEventListener("click", () => {
  els.workspaceGrid.classList.toggle("sidebar-collapsed");
});

els.workspaceBtn.addEventListener("click", openSettingsDialog);
els.settingsBtn.addEventListener("click", openSettingsDialog);

els.workspaceCancelBtn.addEventListener("click", () => {
  els.workspaceDialog.close("cancel");
});

els.workspaceDialog.addEventListener("close", () => {
  els.workspaceDialog.returnValue = "";
});

els.workspaceForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (!state.activeSessionId) return;
  els.workspaceError.textContent = "";
  try {
    await api(`/api/sessions/${encodeURIComponent(state.activeSessionId)}/workspace`, {
      method: "POST",
      body: JSON.stringify({ workspace_root: els.workspaceInput.value.trim() }),
    });
    els.workspaceDialog.close("saved");
    await loadFullState();
  } catch (err) {
    els.workspaceError.textContent = err.message;
  }
});

async function toggleBrowserVisibility(showVisible) {
  els.browserStatusText.textContent = "Switching…";
  els.composerModeSub.textContent = "Switching…";
  try {
    const snap = await api("/api/browser/toggle-headless", {
      method: "POST",
      body: JSON.stringify({ headless: !showVisible }),
    });
    state.browser = snap;
    renderTopAndComposerChrome();
  } catch (err) {
    alert(`Failed to toggle browser mode: ${err.message}`);
    renderTopAndComposerChrome();
  }
}

function flipBrowserVisibility() {
  const currentlyVisible = state.browser ? !state.browser.headless : false;
  toggleBrowserVisibility(!currentlyVisible);
}

els.browserPillBtn.addEventListener("click", flipBrowserVisibility);
els.composerBrowserToggle.addEventListener("click", flipBrowserVisibility);
els.navBrowserBtn.addEventListener("click", flipBrowserVisibility);

els.showBrowserToggle.addEventListener("change", (e) => {
  toggleBrowserVisibility(e.target.checked);
});

els.alertShowBrowserBtn.addEventListener("click", () => {
  toggleBrowserVisibility(true);
});

els.alertCheckBtn.addEventListener("click", async () => {
  try {
    state.browser = await api("/api/browser/refresh-health", { method: "POST" });
    renderTopAndComposerChrome();
  } catch (err) {
    alert(err.message);
  }
});

els.refreshBrowserBtn.addEventListener("click", async () => {
  try {
    state.browser = await api("/api/browser/refresh-health", { method: "POST" });
    renderTopAndComposerChrome();
  } catch (err) {
    alert(err.message);
  }
});

els.safetyModeSelect.addEventListener("change", async (e) => {
  try {
    await api("/api/agent/safety-mode", {
      method: "POST",
      body: JSON.stringify({ mode: e.target.value }),
    });
  } catch (err) {
    alert(err.message);
  }
});

els.stopAgentBtn.addEventListener("click", async () => {
  try {
    await api("/api/agent/stop", { method: "POST" });
  } catch (err) {
    alert(err.message);
  }
});

els.toggleInspectorBtn.addEventListener("click", () => {
  const isHidden = els.workspaceGrid.classList.contains("inspector-hidden");
  setInspectorOpen(isHidden);
});

els.closeInspectorBtn.addEventListener("click", () => setInspectorOpen(false));
els.reviewBtn.addEventListener("click", () => setInspectorOpen(true, "diffs"));
els.filesChangedTrigger.addEventListener("click", () => setInspectorOpen(true, "diffs"));
els.navTerminalBtn.addEventListener("click", () => setInspectorOpen(true, "terminal"));
els.navProtocolBtn.addEventListener("click", () => setInspectorOpen(true, "protocol"));

els.newSessionBtn.addEventListener("click", async () => {
  try {
    await api("/api/sessions", {
      method: "POST",
      body: JSON.stringify({ open_new_chat: true }),
    });
    state.stagedUploads = [];
    renderStagedUploads();
    await loadFullState();
  } catch (err) {
    alert(err.message);
  }
});

for (const btn of document.querySelectorAll(".tab-btn")) {
  btn.addEventListener("click", () => selectInspectorTab(btn.dataset.tab));
}

els.clearTerminalBtn.addEventListener("click", () => {
  els.terminalOutput.textContent = "";
});

els.attachBtn.addEventListener("click", () => els.filePicker.click());
els.filePicker.addEventListener("change", async () => {
  if (els.filePicker.files && els.filePicker.files.length > 0) {
    await uploadFiles(els.filePicker.files);
    els.filePicker.value = "";
  }
});

els.composerForm.addEventListener("dragover", (e) => {
  e.preventDefault();
  els.dropOverlay.classList.remove("hidden");
});
els.composerForm.addEventListener("dragleave", (e) => {
  if (!els.composerForm.contains(e.relatedTarget)) {
    els.dropOverlay.classList.add("hidden");
  }
});
els.composerForm.addEventListener("drop", async (e) => {
  e.preventDefault();
  els.dropOverlay.classList.add("hidden");
  if (e.dataTransfer && e.dataTransfer.files.length > 0) {
    await uploadFiles(e.dataTransfer.files);
  }
});

// Auto-grow textarea cleanly
els.promptInput.addEventListener("input", () => {
  els.promptInput.style.height = "auto";
  els.promptInput.style.height = `${Math.min(200, els.promptInput.scrollHeight)}px`;
});

els.promptInput.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    els.composerForm.requestSubmit();
  }
});

els.composerForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const prompt = els.promptInput.value.trim();
  const attachmentIds = state.stagedUploads.map((a) => a.id);
  if (!prompt && attachmentIds.length === 0) return;

  els.promptInput.value = "";
  els.promptInput.style.height = "auto";
  state.stagedUploads = [];
  renderStagedUploads();

  try {
    await api("/api/agent/prompt", {
      method: "POST",
      body: JSON.stringify({
        session_id: state.activeSessionId,
        prompt,
        attachment_ids: attachmentIds,
      }),
    });
  } catch (err) {
    els.promptInput.value = prompt;
    alert(err.message);
  }
});

// Boot
(async function init() {
  try {
    const auth = await fetch("/api/auth/status", { credentials: "same-origin" }).then((r) => r.json());
    if (!auth.authenticated) {
      openAuthDialog();
      return;
    }
    await loadFullState();
    connectWebSocket();
  } catch (err) {
    console.error("Init error:", err);
    openAuthDialog();
  }
})();
