import { iconHtml } from "./icons.js";
import { highlightCode } from "./highlight.js";

const state = {
  sessions: [],
  activeSessionId: null,
  messages: [],
  rawMessages: [],
  toolExecutions: new Map(),
  snapshots: [],
  artifacts: [],
  knowledgeItems: [],
  pendingApprovals: new Map(),
  pendingQuestions: new Map(),
  queuedMessages: [],
  stagedUploads: [],
  browser: null,
  accounts: [],
  agent: null,
  ws: null,
  activeTab: "diffs",
  workspaces: [],
  workspaceMeta: null,
  models: { activeModel: "Gemini Web", reasoningLevel: "medium", options: [] },
  quota: null,
  instructions: null,
  rulesEditor: {
    activeScope: "global",
    globalRaw: "",
    workspaceRaw: "",
    starterTemplate: "",
  },
};

const els = {
  workspaceGrid: document.getElementById("workspace-grid"),
  toggleSidebarBtn: document.getElementById("toggle-sidebar-btn"),
  workspaceBtn: document.getElementById("workspace-btn"),
  workspaceName: document.getElementById("workspace-name"),
  workspaceGitBadge: document.getElementById("workspace-git-badge"),
  protectedRepoBadge: document.getElementById("protected-repo-badge"),
  activeConvTitle: document.getElementById("active-conv-title"),
  chatUrlBadge: document.getElementById("chat-url-badge"),
  turnCounter: document.getElementById("turn-counter"),
  topbarRulesBtn: document.getElementById("topbar-rules-btn"),
  topbarRulesLabel: document.getElementById("topbar-rules-label"),
  agentGroupLabel: document.getElementById("agent-group-label"),
  convCount: document.getElementById("conv-count"),
  safetyModeSelect: document.getElementById("safety-mode-select"),
  showBrowserToggle: document.getElementById("show-browser-toggle"),
  browserPillBtn: document.getElementById("browser-pill-btn"),
  browserDot: document.getElementById("browser-dot"),
  browserAccountAvatar: document.getElementById("browser-account-avatar"),
  browserAccountInitial: document.getElementById("browser-account-initial"),
  browserStatusText: document.getElementById("browser-status-text"),
  modelPickerBtn: document.getElementById("model-picker-btn"),
  modelPickerLabel: document.getElementById("model-picker-label"),
  modelPopover: document.getElementById("model-popover"),
  refreshModelsBtn: document.getElementById("refresh-models-btn"),
  modelOptionsList: document.getElementById("model-options-list"),
  reasoningSelect: document.getElementById("reasoning-select"),
  quotaPillBtn: document.getElementById("quota-pill-btn"),
  quotaPillDot: document.getElementById("quota-pill-dot"),
  quotaPillLabel: document.getElementById("quota-pill-label"),
  quotaPopover: document.getElementById("quota-popover"),
  quotaPlanBadge: document.getElementById("quota-plan-badge"),
  quotaRefreshBtn: document.getElementById("quota-refresh-btn"),
  quotaLiveList: document.getElementById("quota-live-list"),
  quotaTiersList: document.getElementById("quota-tiers-list"),
  quotaSessionStats: document.getElementById("quota-session-stats"),
  quotaSyncedAt: document.getElementById("quota-synced-at"),
  quotaResetBtn: document.getElementById("quota-reset-btn"),
  navBrowserBtn: document.getElementById("nav-browser-btn"),
  navBrowserLabel: document.getElementById("nav-browser-label"),
  navTerminalBtn: document.getElementById("nav-terminal-btn"),
  navProtocolBtn: document.getElementById("nav-protocol-btn"),
  navRulesBtn: document.getElementById("nav-rules-btn"),
  navRulesLabel: document.getElementById("nav-rules-label"),
  settingsBtn: document.getElementById("settings-btn"),
  refreshBrowserBtn: document.getElementById("refresh-browser-btn"),
  stopAgentBtn: document.getElementById("stop-agent-btn"),
  toggleInspectorBtn: document.getElementById("toggle-inspector-btn"),
  maximizeInspectorBtn: document.getElementById("maximize-inspector-btn"),
  closeInspectorBtn: document.getElementById("close-inspector-btn"),
  newSessionBtn: document.getElementById("new-session-btn"),
  sessionsList: document.getElementById("sessions-list"),
  browserAlertBanner: document.getElementById("browser-alert-banner"),
  alertTitle: document.getElementById("alert-title"),
  alertMessage: document.getElementById("alert-message"),
  alertShowBrowserBtn: document.getElementById("alert-show-browser-btn"),
  alertSwitchAccountBtn: document.getElementById("alert-switch-account-btn"),
  alertCheckBtn: document.getElementById("alert-check-btn"),
  chatStream: document.getElementById("chat-stream"),
  liveThoughtCard: document.getElementById("live-thought-card"),
  liveThoughtLabel: document.getElementById("live-thought-label"),
  liveThoughtBody: document.getElementById("live-thought-body"),
  streamingBar: document.getElementById("streaming-bar"),
  streamingLabel: document.getElementById("streaming-label"),
  streamingPreview: document.getElementById("streaming-preview"),
  turnRecoveryBar: document.getElementById("turn-recovery-bar"),
  turnRecoveryTitle: document.getElementById("turn-recovery-title"),
  turnRecoveryMsg: document.getElementById("turn-recovery-msg"),
  forceCollectBtn: document.getElementById("force-collect-btn"),
  retryTurnBtn: document.getElementById("retry-turn-btn"),
  filesChangedBar: document.getElementById("files-changed-bar"),
  filesChangedTrigger: document.getElementById("files-changed-trigger"),
  filesChangedCount: document.getElementById("files-changed-count"),
  filesChangedAdd: document.getElementById("files-changed-add"),
  filesChangedDel: document.getElementById("files-changed-del"),
  undoAllBarBtn: document.getElementById("undo-all-bar-btn"),
  reviewBtn: document.getElementById("review-btn"),
  messageQueueBar: document.getElementById("message-queue-bar"),
  messageQueueCount: document.getElementById("message-queue-count"),
  messageQueueList: document.getElementById("message-queue-list"),
  clearQueueBtn: document.getElementById("clear-queue-btn"),
  composerForm: document.getElementById("composer-form"),
  dropOverlay: document.getElementById("drop-overlay"),
  attachmentChips: document.getElementById("attachment-chips"),
  filePicker: document.getElementById("file-picker"),
  attachBtn: document.getElementById("attach-btn"),
  promptInput: document.getElementById("prompt-input"),
  sendBtn: document.getElementById("send-btn"),
  overviewContainer: document.getElementById("overview-container"),
  diffsContainer: document.getElementById("diffs-container"),
  agentsContainer: document.getElementById("agents-container"),
  artifactsContainer: document.getElementById("artifacts-container"),
  knowledgeContainer: document.getElementById("knowledge-container"),
  terminalOutput: document.getElementById("terminal-output"),
  clearTerminalBtn: document.getElementById("clear-terminal-btn"),
  protocolContainer: document.getElementById("protocol-container"),
  workspaceDialog: document.getElementById("workspace-dialog"),
  workspaceForm: document.getElementById("workspace-form"),
  workspaceInput: document.getElementById("workspace-input"),
  recentWorkspacesList: document.getElementById("recent-workspaces-list"),
  selfRepoGuardRow: document.getElementById("self-repo-guard-row"),
  allowSelfEditToggle: document.getElementById("allow-self-edit-toggle"),
  newProjName: document.getElementById("new-proj-name"),
  newProjParent: document.getElementById("new-proj-parent"),
  newProjGit: document.getElementById("new-proj-git"),
  newProjAgents: document.getElementById("new-proj-agents"),
  createProjBtn: document.getElementById("create-proj-btn"),
  activeAccountCard: document.getElementById("active-account-card"),
  accountPillsList: document.getElementById("account-pills-list"),
  newAccountInput: document.getElementById("new-account-input"),
  switchAccountBtn: document.getElementById("switch-account-btn"),
  workspaceError: document.getElementById("workspace-error"),
  workspaceCancelBtn: document.getElementById("workspace-cancel-btn"),
  rulesDialog: document.getElementById("rules-dialog"),
  rulesSummaryDesc: document.getElementById("rules-summary-desc"),
  rulesLayersList: document.getElementById("rules-layers-list"),
  rulesTabGlobal: document.getElementById("rules-tab-global"),
  rulesTabWorkspace: document.getElementById("rules-tab-workspace"),
  rulesTargetPath: document.getElementById("rules-target-path"),
  rulesEditorTextarea: document.getElementById("rules-editor-textarea"),
  rulesStatusMsg: document.getElementById("rules-status-msg"),
  rulesTemplateBtn: document.getElementById("rules-template-btn"),
  rulesCloseBtn: document.getElementById("rules-close-btn"),
  rulesSaveBtn: document.getElementById("rules-save-btn"),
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

const SESSION_TOKEN_KEY = "gh_launch_token";
let wsHasConnectedOnce = false;
let resyncInFlight = false;
let resyncPending = false;

function getSessionToken() {
  try {
    return sessionStorage.getItem(SESSION_TOKEN_KEY) || "";
  } catch {
    return "";
  }
}

function setSessionToken(token) {
  try {
    if (token) sessionStorage.setItem(SESSION_TOKEN_KEY, token);
    else sessionStorage.removeItem(SESSION_TOKEN_KEY);
  } catch {}
}

function extractLaunchTokenFromUrl() {
  try {
    const hash = String(location.hash || "");
    if (hash.startsWith("#")) {
      const hp = new URLSearchParams(hash.slice(1));
      const hTok = (hp.get("token") || "").trim();
      if (hTok) {
        history.replaceState(null, "", location.pathname);
        return hTok;
      }
    }
    const sp = new URLSearchParams(location.search || "");
    const qTok = (sp.get("token") || "").trim();
    if (qTok) {
      history.replaceState(null, "", location.pathname);
      return qTok;
    }
  } catch {}
  return "";
}

function getAuthHeaders() {
  const tok = getSessionToken();
  return tok ? { Authorization: `Bearer ${tok}` } : {};
}

async function api(path, options = {}) {
  const authHeaders = getAuthHeaders();
  const headers = options.body instanceof FormData
    ? authHeaders
    : { "Content-Type": "application/json", ...authHeaders, ...(options.headers || {}) };
  const res = await fetch(path, {
    credentials: "same-origin",
    ...options,
    headers,
  });
  if (res.status === 401) {
    setSessionToken("");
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
    "table", "thead", "tbody", "tr", "th", "td",
  ],
  attributes: ["href", "target", "rel", "class", "data-lang", "tabindex", "role", "aria-label"],
};

function isTableSeparatorLine(line) {
  const clean = line.replace(/^\|/, "").replace(/\|$/, "").trim();
  if (!clean) return false;
  const cells = clean.split("|").map((c) => c.trim());
  return cells.length > 0 && cells.every((c) => /^:?-{3,}:?$/.test(c));
}

function splitTableCells(line) {
  return line
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((c) => c.trim());
}

function renderMarkdownToHtml(md) {
  const normalized = String(md || "").replace(/\r\n/g, "\n");
  const codeBlocks = [];
  let text = normalized.replace(/(`{3,})([a-zA-Z0-9_+-]*)\n([\s\S]*?)\1/g, (_, _fence, lang, code) => {
    const idx = codeBlocks.length;
    const cleanLang = escapeHtml(lang || "text");
    const highlighted = highlightCode(code.replace(/\n$/, ""), lang || "text");
    codeBlocks.push(
      `<div class="code-fence" data-lang="${cleanLang}"><div class="code-fence-header"><span>${cleanLang}</span></div><pre><code>${highlighted}</code></pre></div>`
    );
    return `\u0000CODEBLOCK_${idx}\u0000`;
  });

  const escaped = escapeHtml(text);
  const lines = escaped.split("\n");
  const htmlParts = [];
  let listTag = null;
  const closeList = () => {
    if (listTag) {
      htmlParts.push(`</${listTag}>`);
      listTag = null;
    }
  };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].trim();
    if (/^\u0000CODEBLOCK_\d+\u0000$/.test(line)) {
      closeList();
      htmlParts.push(line);
      continue;
    }
    if (!line) {
      closeList();
      continue;
    }

    // Markdown pipe table: header row + separator row + body rows
    if (
      line.includes("|") &&
      i + 1 < lines.length &&
      isTableSeparatorLine(lines[i + 1].trim())
    ) {
      closeList();
      const headers = splitTableCells(line);
      i += 2;
      const bodyRows = [];
      while (i < lines.length) {
        const rowLine = lines[i].trim();
        if (!rowLine || !rowLine.includes("|") || /^\u0000CODEBLOCK_\d+\u0000$/.test(rowLine)) {
          i -= 1;
          break;
        }
        bodyRows.push(splitTableCells(rowLine));
        i += 1;
      }
      const ths = headers.map((h) => `<th>${formatInline(h)}</th>`).join("");
      const trs = bodyRows
        .map((r) => {
          const tds = headers
            .map((_, colIdx) => `<td>${formatInline(r[colIdx] || "")}</td>`)
            .join("");
          return `<tr>${tds}</tr>`;
        })
        .join("");
      htmlParts.push(
        `<div tabindex="0" role="region" aria-label="Markdown table" class="md-table-wrap scroller"><table><thead><tr>${ths}</tr></thead><tbody>${trs}</tbody></table></div>`
      );
      continue;
    }

    if (line.startsWith("- ") || line.startsWith("* ")) {
      if (listTag !== "ul") {
        closeList();
        htmlParts.push("<ul>");
        listTag = "ul";
      }
      htmlParts.push(`<li>${formatInline(line.slice(2))}</li>`);
      continue;
    }
    const orderedMatch = line.match(/^\d+\.\s+(.*)$/);
    if (orderedMatch) {
      if (listTag !== "ol") {
        closeList();
        htmlParts.push("<ol>");
        listTag = "ol";
      }
      htmlParts.push(`<li>${formatInline(orderedMatch[1])}</li>`);
      continue;
    }
    closeList();
    const heading = line.match(/^(#{1,4})\s+(.*)$/);
    if (heading) {
      const level = heading[1].length;
      htmlParts.push(`<h${level}>${formatInline(heading[2])}</h${level}>`);
    } else if (line.startsWith("&gt; ")) {
      htmlParts.push(`<blockquote>${formatInline(line.slice(5))}</blockquote>`);
    } else if (/^-{3,}$/.test(line)) {
      htmlParts.push("<hr>");
    } else {
      htmlParts.push(`<p>${formatInline(line)}</p>`);
    }
  }
  closeList();

  let result = htmlParts.join("\n");
  for (let i = 0; i < codeBlocks.length; i++) {
    // Use replacer callback so `$&`, `$$`, or `` $` `` in code never trigger regex backreferences
    result = result.replace(`\u0000CODEBLOCK_${i}\u0000`, () => codeBlocks[i]);
  }
  return result;
}

function formatInline(escapedLine) {
  const inlineCodes = [];
  let text = escapedLine.replace(/`([^`]+)`/g, (_, code) => {
    const idx = inlineCodes.length;
    inlineCodes.push(`<code>${code}</code>`);
    return `\u0000INLINECODE_${idx}\u0000`;
  });
  text = text
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/\*([^*]+)\*/g, "<em>$1</em>")
    .replace(
      /\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g,
      '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>'
    );
  for (let i = 0; i < inlineCodes.length; i++) {
    text = text.replace(`\u0000INLINECODE_${i}\u0000`, () => inlineCodes[i]);
  }
  return text;
}

function setSafeMarkdown(el, markdown) {
  const html = renderMarkdownToHtml(markdown);
  if ("setHTML" in Element.prototype) {
    el.setHTML(html, { sanitizer: MARKDOWN_SANITIZER_CONFIG });
  } else {
    const parsed = new DOMParser().parseFromString(html, "text/html");
    for (const bad of parsed.body.querySelectorAll("script, iframe, object, embed, style, link, meta")) {
      bad.remove();
    }
    for (const node of parsed.body.querySelectorAll("*")) {
      for (const attr of Array.from(node.attributes)) {
        const name = attr.name.toLowerCase();
        if (name.startsWith("on") || name === "style" || name === "srcdoc") {
          node.removeAttribute(attr.name);
        } else if (name === "href" && !/^https?:\/\//i.test(attr.value.trim())) {
          node.removeAttribute(attr.name);
        }
      }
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
    els.workspaceBtn.title = `${active.workspace_root} — click to switch or create project`;
    els.activeConvTitle.textContent = active.title;
    els.chatUrlBadge.textContent = active.gemini_chat_url || "New Gemini chat (not submitted yet)";
  }

  // Top-bar git branch badge & self-repo protection badge
  if (state.workspaceMeta && state.workspaceMeta.git && state.workspaceMeta.git.branch) {
    const g = state.workspaceMeta.git;
    els.workspaceGitBadge.textContent = `(${g.branch}${g.dirty_files > 0 ? "*" : ""})`;
    els.workspaceGitBadge.classList.remove("hidden");
  } else {
    els.workspaceGitBadge.classList.add("hidden");
  }

  const isProtectedSelfRepo = Boolean(
    state.workspaceMeta && state.workspaceMeta.is_self_repo && !state.workspaceMeta.allow_self_edit
  );
  els.protectedRepoBadge.classList.toggle("hidden", !isProtectedSelfRepo);

  // Rules count badge in topbar & sidebar
  const enabledLayersCount = state.instructions && Array.isArray(state.instructions.layers)
    ? state.instructions.layers.filter((l) => l.enabled && l.exists).length
    : 0;
  const rulesText = `Rules (${enabledLayersCount})`;
  els.topbarRulesLabel.textContent = rulesText;
  els.navRulesLabel.textContent = rulesText;

  // Model & reasoning controls
  const modelLabel =
    (state.models && state.models.activeModel) ||
    (state.browser && state.browser.active_model) ||
    (active && active.model_name) ||
    "Gemini Web";
  els.modelPickerLabel.textContent = modelLabel;

  const rLevel = normalizeReasoningValue(
    (state.models && state.models.reasoningLevel) || (active && active.reasoning_level) || "medium"
  );
  els.reasoningSelect.value = rLevel;

  renderModelPopover();
  renderQuotaChrome();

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

    // Show Stop alongside Queue-enabled Send button while active
    els.stopAgentBtn.classList.toggle("hidden", !isActive);
    els.sendBtn.classList.remove("hidden");
    els.sendBtn.title = isActive ? "Queue message (runs next)" : "Send prompt (Enter)";
    els.sendBtn.classList.toggle("queue-mode", isActive);
    syncAgentActivityBar();
  }

  if (state.browser) {
    const isVisible = !state.browser.headless;
    els.showBrowserToggle.checked = isVisible;
    const acct = state.browser.account_name && state.browser.account_name !== "default"
      ? state.browser.account_name
      : "";
    const activeAcctMeta = (state.accounts || []).find((a) => a.name === (state.browser.account_name || "default")) || {};
    const email = state.browser.account_email || activeAcctMeta.email || "";
    const displayName = state.browser.account_display_name || activeAcctMeta.display_name || "";
    const avatarUrl = state.browser.account_avatar_url || activeAcctMeta.avatar_url || "";
    const modeLabel = isVisible ? "Visible" : "Headless";
    const shortIdentity = email ? email.split("@")[0] : acct;
    const baseLabel = shortIdentity ? `${modeLabel} · ${shortIdentity}` : modeLabel;
    els.navBrowserLabel.textContent = isVisible ? "Hide Browser" : "Show Browser";

    if (els.browserAccountAvatar && els.browserAccountInitial) {
      if (avatarUrl) {
        if (els.browserAccountAvatar.src !== avatarUrl) {
          els.browserAccountAvatar.src = avatarUrl;
        }
        els.browserAccountAvatar.alt = displayName || email || state.browser.account_name || "Google account";
        els.browserAccountAvatar.classList.remove("hidden");
        els.browserAccountInitial.classList.add("hidden");
      } else if (email || displayName || acct) {
        const ch = (displayName || email || acct).trim().charAt(0).toUpperCase() || "G";
        els.browserAccountInitial.textContent = ch;
        els.browserAccountInitial.classList.remove("hidden");
        els.browserAccountAvatar.classList.add("hidden");
      } else {
        els.browserAccountAvatar.classList.add("hidden");
        els.browserAccountInitial.classList.add("hidden");
      }
    }

    const statusObj = state.browser.status || { state: "stopped" };
    const s = statusObj.state;

    els.browserAlertBanner.classList.add("hidden");
    els.browserPillBtn.classList.remove("pill-blue");
    const acctSummary = [displayName, email ? `<${email}>` : ""].filter(Boolean).join(" ") || (state.browser.account_name || "default");
    const engineLabel = state.browser.engine === "firefox" ? "Firefox" : "Chrome";
    els.browserPillBtn.title = `Google Account: ${acctSummary} (${engineLabel}) — click to toggle Show / Hide browser window`;

    let dotCls = "dot-muted";
    let text = baseLabel;

    if (s === "ready") {
      dotCls = "dot-ready";
      text = baseLabel;
    } else if (s === "needs_login") {
      dotCls = "dot-warn";
      text = acct ? `Sign In (${acct}) →` : "Sign In →";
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
      try {
        await api(`/api/sessions/${encodeURIComponent(s.id)}`, { method: "DELETE" });
        await loadFullState();
      } catch (err) {
        showToast(err.message, "error");
      }
    });

    right.append(age, delBtn);
    li.append(titleSpan, right);

    li.addEventListener("click", () => switchSession(s.id));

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

  if (items.length === 0 && state.pendingApprovals.size === 0 && state.pendingQuestions.size === 0) {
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

  for (const question of state.pendingQuestions.values()) {
    col.appendChild(buildQuestionCardEl(question));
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

  // Assistant turn: flush directly on #070708 black canvas + collapsible thoughts + bottom action row
  const turn = document.createElement("article");
  turn.className = "assistant-turn";

  if (m.thoughts && String(m.thoughts).trim()) {
    const thoughtDetails = document.createElement("details");
    thoughtDetails.className = "thought-card";
    const summary = document.createElement("summary");
    summary.textContent = "Thought process";
    const thoughtBody = document.createElement("div");
    thoughtBody.className = "thought-body prose-body scroller";
    setSafeMarkdown(thoughtBody, m.thoughts);
    thoughtDetails.append(summary, thoughtBody);
    turn.appendChild(thoughtDetails);
  }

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

function buildQuestionCardEl(question) {
  const card = document.createElement("section");
  card.className = "approval-card question-card";
  card.setAttribute("aria-label", question.title || "Question from Agent");

  const header = document.createElement("div");
  header.className = "approval-header question-header";
  header.textContent = question.title || "Question from Agent";
  card.appendChild(header);

  const items = Array.isArray(question.questions) ? question.questions : [];
  const selectedMap = new Map();
  const customMap = new Map();

  for (const q of items) {
    const group = document.createElement("div");
    group.className = "question-group";

    const promptEl = document.createElement("div");
    promptEl.className = "question-prompt";
    promptEl.textContent = q.prompt || q.id;
    group.appendChild(promptEl);

    const qType = String(q.question_type || q.type || "single_select").toLowerCase();
    const isMulti = qType === "multi_select";
    selectedMap.set(q.id, new Set());

    if (qType !== "text" && Array.isArray(q.options) && q.options.length > 0) {
      const optsWrap = document.createElement("div");
      optsWrap.className = "question-options";

      for (const opt of q.options) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "question-opt-btn";

        const labelSpan = document.createElement("span");
        labelSpan.className = "question-opt-label";
        labelSpan.textContent = opt.label;
        btn.appendChild(labelSpan);

        if (opt.description) {
          const descSpan = document.createElement("span");
          descSpan.className = "question-opt-desc";
          descSpan.textContent = opt.description;
          btn.appendChild(descSpan);
        }

        btn.addEventListener("click", () => {
          const set = selectedMap.get(q.id);
          if (isMulti) {
            if (set.has(opt.label)) {
              set.delete(opt.label);
              btn.classList.remove("selected");
            } else {
              set.add(opt.label);
              btn.classList.add("selected");
            }
          } else {
            set.clear();
            for (const sibling of optsWrap.querySelectorAll(".question-opt-btn")) {
              sibling.classList.remove("selected");
            }
            set.add(opt.label);
            btn.classList.add("selected");
          }
        });

        optsWrap.appendChild(btn);
      }
      group.appendChild(optsWrap);
    }

    if (qType === "text" || q.allow_custom !== false) {
      const input = document.createElement("input");
      input.type = "text";
      input.className = "text-input question-custom-input";
      input.placeholder = qType === "text" ? "Type your answer…" : "Or type a custom answer…";
      input.addEventListener("input", () => {
        customMap.set(q.id, input.value);
      });
      group.appendChild(input);
    }

    card.appendChild(group);
  }

  const controls = document.createElement("div");
  controls.className = "approval-controls";

  const skipBtn = document.createElement("button");
  skipBtn.type = "button";
  skipBtn.className = "flat-btn";
  skipBtn.textContent = "Skip / Let AI Decide";

  const submitBtn = document.createElement("button");
  submitBtn.type = "button";
  submitBtn.className = "flat-btn flat-btn-primary";
  submitBtn.textContent = "Submit Answers";

  const sendAnswers = async (skipped) => {
    skipBtn.disabled = true;
    submitBtn.disabled = true;
    const answers = {};
    if (!skipped) {
      for (const q of items) {
        const vals = Array.from(selectedMap.get(q.id) || []);
        const custom = String(customMap.get(q.id) || "").trim();
        if (custom) vals.push(custom);
        answers[q.id] = vals;
      }
    }
    try {
      await api(`/api/agent/answer/${encodeURIComponent(question.call_id)}`, {
        method: "POST",
        body: JSON.stringify({ answers, skipped }),
      });
      state.pendingQuestions.delete(question.call_id);
      renderTimeline();
    } catch (err) {
      showToast(err.message, "error");
      skipBtn.disabled = false;
      submitBtn.disabled = false;
    }
  };

  skipBtn.addEventListener("click", () => sendAnswers(true));
  submitBtn.addEventListener("click", () => sendAnswers(false));

  controls.append(skipBtn, submitBtn);
  card.appendChild(controls);
  return card;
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
      showToast(err.message, "error");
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

  const actions = document.createElement("div");
  actions.style.display = "flex";
  actions.style.gap = "6px";
  actions.style.alignItems = "center";

  const isTextLike =
    art.mime_type &&
    (art.mime_type.startsWith("text/") ||
      art.mime_type.includes("json") ||
      art.mime_type.includes("markdown") ||
      /\.(md|txt|json|html|css|js|rs|ts|py|toml|ya?ml)$/i.test(art.name || ""));

  const previewWrap = document.createElement("div");
  previewWrap.className = "artifact-inline-preview hidden";

  if (isTextLike) {
    const prevBtn = document.createElement("button");
    prevBtn.type = "button";
    prevBtn.className = "flat-btn flat-btn-xs";
    prevBtn.textContent = "Preview";
    prevBtn.addEventListener("click", async () => {
      if (!previewWrap.classList.contains("hidden")) {
        previewWrap.classList.add("hidden");
        prevBtn.textContent = "Preview";
        return;
      }
      prevBtn.textContent = "Loading...";
      try {
        const res = await fetch(`/api/artifacts/${encodeURIComponent(art.id)}`, {
          credentials: "same-origin",
          headers: getAuthHeaders(),
        });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const text = await res.text();
        previewWrap.replaceChildren();
        const bar = document.createElement("div");
        bar.className = "artifact-preview-bar";
        const commentBtn = document.createElement("button");
        commentBtn.type = "button";
        commentBtn.className = "flat-btn flat-btn-xs";
        commentBtn.textContent = "Comment in Chat";
        commentBtn.addEventListener("click", () => {
          const sel = window.getSelection()?.toString()?.trim();
          const snippet = sel ? `\n> ${sel.replace(/\n/g, "\n> ")}` : "";
          const prefix = `[Artifact feedback: ${art.name}]${snippet}\n`;
          els.promptInput.value = `${prefix}${els.promptInput.value}`;
          els.promptInput.focus();
          showToast(`Added ${art.name} to chat for inline feedback`, "info");
        });
        const printBtn = document.createElement("button");
        printBtn.type = "button";
        printBtn.className = "flat-btn flat-btn-xs";
        printBtn.textContent = "Export PDF";
        printBtn.addEventListener("click", () => {
          const w = window.open("", "_blank");
          if (w) {
            w.document.write(`<title>${art.name}</title><pre style="white-space:pre-wrap;font-family:monospace;padding:24px">${text.replace(/</g, "&lt;")}</pre>`);
            w.document.close();
            w.print();
          }
        });
        bar.append(commentBtn, printBtn);
        const pre = document.createElement("pre");
        pre.className = "tool-pre scroller";
        pre.style.maxHeight = "260px";
        pre.textContent = text.slice(0, 40000);
        previewWrap.append(bar, pre);
        previewWrap.classList.remove("hidden");
        prevBtn.textContent = "Hide";
      } catch (err) {
        prevBtn.textContent = "Preview";
        showToast(`Preview failed: ${err.message}`, "error");
      }
    });
    actions.appendChild(prevBtn);
  }

  const dl = document.createElement("a");
  dl.href = `/api/artifacts/${encodeURIComponent(art.id)}?download=1`;
  dl.className = "flat-btn flat-btn-xs";
  dl.textContent = "Download";
  actions.appendChild(dl);

  row.append(info, actions);
  card.appendChild(row);
  card.appendChild(previewWrap);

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

  // Overview quick-launcher tiles
  if (els.overviewContainer) {
    els.overviewContainer.replaceChildren();
    const subagentRuns = getToolExecutionsList().filter((t) => t.tool_name === "invoke_subagent");
    const artifacts = state.artifacts || [];
    const grid = document.createElement("div");
    grid.className = "overview-grid";
    const tiles = [
      { label: "Review Changes", count: state.snapshots.length, tab: "diffs" },
      { label: "Subagents", count: subagentRuns.length, tab: "agents" },
      { label: "Artifacts", count: artifacts.length, tab: "artifacts" },
      { label: "Knowledge", count: (state.knowledgeItems || []).length, tab: "knowledge" },
      { label: "Terminal", count: els.terminalOutput?.textContent ? "Live" : "Idle", tab: "terminal" },
    ];
    for (const t of tiles) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "overview-tile";
      btn.innerHTML = `<span class="overview-tile-count mono">${t.count}</span><span class="overview-tile-label">${t.label}</span>`;
      btn.addEventListener("click", () => selectInspectorTab(t.tab));
      grid.appendChild(btn);
    }
    els.overviewContainer.appendChild(grid);
  }

  // Subagents tab
  if (els.agentsContainer) {
    els.agentsContainer.replaceChildren();
    const subagentRuns = getToolExecutionsList().filter((t) => t.tool_name === "invoke_subagent");
    if (subagentRuns.length === 0) {
      const hint = document.createElement("div");
      hint.className = "empty-hint muted";
      hint.textContent = "No subagent runs in this conversation yet.";
      els.agentsContainer.appendChild(hint);
    } else {
      for (const run of subagentRuns) {
        const card = document.createElement("div");
        card.className = "proto-card";
        const head = document.createElement("div");
        head.className = "proto-card-header mono";
        const title = document.createElement("strong");
        title.textContent = run.summary || `Subagent (${run.status})`;
        const status = document.createElement("span");
        status.className = "muted";
        status.textContent = run.status;
        head.append(title, status);
        const pre = document.createElement("pre");
        pre.className = "tool-pre scroller";
        pre.textContent = run.output || "(running in secondary tab...)";
        card.append(head, pre);
        els.agentsContainer.appendChild(card);
      }
    }
  }

  // Artifacts tab
  if (els.artifactsContainer) {
    els.artifactsContainer.replaceChildren();
    const artifacts = state.artifacts || [];
    if (artifacts.length === 0) {
      const hint = document.createElement("div");
      hint.className = "empty-hint muted";
      hint.textContent = "No artifacts delivered in this conversation yet.";
      els.artifactsContainer.appendChild(hint);
    } else {
      for (const art of artifacts) {
        els.artifactsContainer.appendChild(buildArtifactEl(art));
      }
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
    showToast(`Revert failed: ${err.message}`, "error");
  }
}

function selectInspectorTab(tabName) {
  state.activeTab = tabName;
  for (const btn of document.querySelectorAll(".tab-btn")) {
    const active = btn.dataset.tab === tabName;
    btn.classList.toggle("active", active);
    btn.setAttribute("aria-selected", String(active));
  }
  for (const name of ["overview", "diffs", "agents", "artifacts", "knowledge", "terminal", "protocol"]) {
    const panel = document.getElementById(`tab-${name}`);
    if (panel) panel.classList.toggle("hidden", tabName !== name);
  }
  if (tabName === "knowledge") {
    loadKnowledgeItems();
  }
}

async function loadKnowledgeItems(query = "") {
  try {
    const q = query ? `?q=${encodeURIComponent(query)}` : "";
    const resp = await api(`/api/knowledge${q}`);
    state.knowledgeItems = (resp && resp.items) || [];
    renderKnowledgeTab(query);
  } catch (err) {
    showToast(`Failed to load knowledge: ${err.message}`, "error");
  }
}

function renderKnowledgeTab(currentQuery = "") {
  if (!els.knowledgeContainer) return;
  els.knowledgeContainer.replaceChildren();

  const controls = document.createElement("div");
  controls.className = "proto-card";
  controls.innerHTML = `
    <div class="inline-field-row">
      <input type="text" id="knowledge-search-input" class="text-input" placeholder="Search knowledge (FTS5)..." value="${escapeHtml(currentQuery)}">
      <button type="button" id="knowledge-search-btn" class="flat-btn flat-btn-xs">Search</button>
    </div>
    <details style="margin-top:8px;">
      <summary class="muted" style="cursor:pointer;font-size:12px;">+ Add Knowledge Item</summary>
      <div style="display:flex;flex-direction:column;gap:6px;margin-top:8px;">
        <input type="text" id="knowledge-title-input" class="text-input" placeholder="Title (e.g. Build workflow, Architecture note)">
        <div class="inline-field-row">
          <select id="knowledge-kind-select" class="toolbar-select">
            <option value="explicit">Explicit Knowledge</option>
            <option value="procedure">Abstract Procedure</option>
          </select>
          <input type="text" id="knowledge-tags-input" class="text-input" placeholder="tags (comma-separated)">
          <label class="check-inline"><input type="checkbox" id="knowledge-pinned-check" class="native-check"> <span>Pin</span></label>
        </div>
        <textarea id="knowledge-content-input" class="text-input mono" rows="4" placeholder="Reusable notes, conventions, or verified steps..."></textarea>
        <button type="button" id="knowledge-save-btn" class="flat-btn flat-btn-primary flat-btn-xs">Save Item</button>
      </div>
    </details>
  `;
  els.knowledgeContainer.appendChild(controls);

  const searchInput = controls.querySelector("#knowledge-search-input");
  const searchBtn = controls.querySelector("#knowledge-search-btn");
  const doSearch = () => loadKnowledgeItems(searchInput.value.trim());
  searchBtn.addEventListener("click", doSearch);
  searchInput.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); doSearch(); } });

  const saveBtn = controls.querySelector("#knowledge-save-btn");
  saveBtn.addEventListener("click", async () => {
    const title = controls.querySelector("#knowledge-title-input").value.trim();
    const kind = controls.querySelector("#knowledge-kind-select").value;
    const tags = controls.querySelector("#knowledge-tags-input").value.trim();
    const pinned = controls.querySelector("#knowledge-pinned-check").checked;
    const content = controls.querySelector("#knowledge-content-input").value.trim();
    if (!title || !content) {
      showToast("Title and content are required.", "error");
      return;
    }
    try {
      await api("/api/knowledge", {
        method: "POST",
        body: JSON.stringify({ title, kind, tags, pinned, content }),
      });
      await loadKnowledgeItems(searchInput.value.trim());
      showToast("Knowledge item saved.", "info");
    } catch (err) {
      showToast(`Save failed: ${err.message}`, "error");
    }
  });

  const items = state.knowledgeItems || [];
  if (items.length === 0) {
    const hint = document.createElement("div");
    hint.className = "empty-hint muted";
    hint.textContent = currentQuery ? "No matching knowledge items." : "No knowledge items saved yet.";
    els.knowledgeContainer.appendChild(hint);
    return;
  }

  for (const item of items) {
    const card = document.createElement("div");
    card.className = "proto-card";
    const head = document.createElement("div");
    head.className = "proto-card-header mono";
    const title = document.createElement("strong");
    title.textContent = `${item.pinned ? "[Pinned] " : ""}${item.title}`;
    const actions = document.createElement("div");
    actions.style.display = "flex";
    actions.style.gap = "6px";

    const pinBtn = document.createElement("button");
    pinBtn.type = "button";
    pinBtn.className = "flat-btn flat-btn-xs";
    pinBtn.textContent = item.pinned ? "Unpin" : "Pin";
    pinBtn.addEventListener("click", async () => {
      try {
        await api("/api/knowledge", {
          method: "POST",
          body: JSON.stringify({ ...item, pinned: !item.pinned }),
        });
        await loadKnowledgeItems(searchInput.value.trim());
      } catch (err) {
        showToast(`Update failed: ${err.message}`, "error");
      }
    });

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.className = "flat-btn flat-btn-xs";
    delBtn.textContent = "Delete";
    delBtn.addEventListener("click", async () => {
      try {
        await api(`/api/knowledge/${encodeURIComponent(item.id)}`, { method: "DELETE" });
        await loadKnowledgeItems(searchInput.value.trim());
      } catch (err) {
        showToast(`Delete failed: ${err.message}`, "error");
      }
    });

    actions.append(pinBtn, delBtn);
    head.append(title, actions);

    const meta = document.createElement("div");
    meta.className = "muted mono";
    meta.style.fontSize = "11px";
    meta.textContent = `${item.kind}${item.tags ? ` · ${item.tags}` : ""}`;

    const pre = document.createElement("pre");
    pre.className = "tool-pre scroller";
    pre.textContent = item.content;

    card.append(head, meta, pre);
    els.knowledgeContainer.appendChild(card);
  }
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
      showToast(`Upload failed for ${file.name}: ${err.message}`, "error");
    }
  }
}

function getToolExecutionsList() {
  if (state.toolExecutions instanceof Map) {
    return Array.from(state.toolExecutions.values());
  }
  return Array.isArray(state.toolExecutions) ? state.toolExecutions : [];
}

function upsertById(list, item, prepend = false) {
  if (!item || item.id == null) {
    if (prepend) list.unshift(item);
    else list.push(item);
    return;
  }
  const idx = list.findIndex((x) => x && x.id === item.id);
  if (idx >= 0) {
    list[idx] = item;
  } else if (prepend) {
    list.unshift(item);
  } else {
    list.push(item);
  }
}

function safeRender(name, fn) {
  try {
    fn();
  } catch (err) {
    console.error(`Render error (${name}):`, err);
    showToast(`UI render warning (${name}): ${(err && err.message) || err}`, "error");
  }
}

function syncAgentActivityBar() {
  if (!state.agent) return;
  const st = state.agent.state;
  const detail = String(state.agent.detail || "");
  const isStalledOrErr = st === "error" || /stalled|timed out|empty response/i.test(detail);
  if (st === "waiting_for_gemini" || st === "auto_replying") {
    els.streamingBar.classList.remove("hidden");
    if (!els.streamingPreview.textContent) {
      els.streamingLabel.textContent = st === "auto_replying" ? "Submitting tool output…" : "Thinking…";
    }
    els.turnRecoveryBar?.classList.add("hidden");
  } else if (st === "idle" || st === "paused" || st === "error") {
    els.streamingBar.classList.add("hidden");
    els.streamingPreview.textContent = "";
    hideLiveThoughtCard();
    if (els.turnRecoveryBar) {
      if (isStalledOrErr) {
        els.turnRecoveryTitle.textContent = /stalled|timed out/i.test(detail) ? "Turn Stalled" : "Turn Failed";
        els.turnRecoveryMsg.textContent = detail || "Try Force Collect or Retry Turn.";
        els.turnRecoveryBar.classList.remove("hidden");
      } else {
        els.turnRecoveryBar.classList.add("hidden");
      }
    }
  }
}

async function switchSession(sessionId) {
  if (!sessionId || sessionId === state.activeSessionId) return;
  try {
    await api(`/api/sessions/${encodeURIComponent(sessionId)}/switch`, { method: "POST" });
    await loadFullState();
  } catch (err) {
    showToast(err.message, "error");
  }
}

async function scheduleStateResync() {
  if (resyncInFlight) {
    resyncPending = true;
    return;
  }
  resyncInFlight = true;
  try {
    await loadFullState();
  } catch (err) {
    console.error("State resync error:", err);
  } finally {
    resyncInFlight = false;
    if (resyncPending) {
      resyncPending = false;
      scheduleStateResync();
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
        hideLiveThoughtCard();
      }
      renderTopAndComposerChrome();
      break;
    case "message_added":
      if (ev.message.session_id === state.activeSessionId) {
        upsertById(state.rawMessages, ev.message);
        if (!ev.message.internal) {
          hideLiveThoughtCard();
          upsertById(state.messages, ev.message);
          renderTimeline();
        }
        safeRender("inspector", renderInspector);
      }
      break;
    case "thinking_delta":
      if (ev.session_id === state.activeSessionId) {
        if (!ev.thoughts || !ev.thoughts.trim()) {
          hideLiveThoughtCard();
        } else {
          els.liveThoughtCard.classList.remove("hidden");
          els.liveThoughtLabel.textContent = "Thinking…";
          setSafeMarkdown(els.liveThoughtBody, ev.thoughts);
          els.liveThoughtBody.scrollTop = els.liveThoughtBody.scrollHeight;
        }
      }
      break;
    case "model_state_changed":
      state.models = {
        activeModel: ev.active_model || (state.models && state.models.activeModel) || "Gemini Web",
        reasoningLevel: ev.reasoning_level || "medium",
        options: Array.isArray(ev.options) && ev.options.length > 0
          ? ev.options
          : (state.models && state.models.options) || [],
      };
      renderTopAndComposerChrome();
      break;
    case "quota_updated":
      state.quota = ev.quota;
      renderQuotaChrome();
      break;
    case "instructions_updated":
      state.instructions = ev.instructions;
      renderTopAndComposerChrome();
      if (els.rulesDialog.open) {
        renderRulesLayersList();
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
        safeRender("inspector", renderInspector);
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
    case "user_question_required":
      if (ev.question && ev.question.session_id === state.activeSessionId) {
        state.pendingQuestions.set(ev.question.call_id, ev.question);
        renderTimeline();
      }
      break;
    case "user_question_resolved":
      state.pendingQuestions.delete(ev.call_id);
      renderTimeline();
      break;
    case "tool_call_finished":
      if (ev.execution.session_id === state.activeSessionId) {
        state.toolExecutions.set(ev.execution.id, ev.execution);
        state.pendingApprovals.delete(ev.execution.id);
        renderTimeline();
        safeRender("inspector", renderInspector);
      }
      break;
    case "file_diff":
      if (ev.session_id === state.activeSessionId) {
        upsertById(state.snapshots, ev.snapshot, true);
        renderTopAndComposerChrome();
        safeRender("inspector", renderInspector);
      }
      break;
    case "delivered_file":
      if (ev.session_id === state.activeSessionId) {
        upsertById(state.artifacts, ev.artifact, true);
        renderTimeline();
        safeRender("inspector", renderInspector);
      }
      break;
    case "resync_required":
      scheduleStateResync();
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
      hideLiveThoughtCard();
      els.streamingBar.classList.add("hidden");
      els.streamingPreview.textContent = "";
      if (!ev.session_id || ev.session_id === state.activeSessionId) {
        addLocalSystemNotice(`Error: ${ev.message}`);
      }
      break;
  }
}

function connectWebSocket() {
  if (state.ws) {
    try { state.ws.close(); } catch {}
  }
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  const tok = getSessionToken();
  const qs = tok ? `?token=${encodeURIComponent(tok)}` : "";
  const ws = new WebSocket(`${proto}//${location.host}/ws${qs}`);
  state.ws = ws;
  ws.addEventListener("open", () => {
    if (wsHasConnectedOnce) {
      scheduleStateResync();
    }
    wsHasConnectedOnce = true;
  });
  ws.addEventListener("message", (msg) => {
    try {
      handleServerEvent(JSON.parse(msg.data));
    } catch (err) {
      console.error("WS event handler error:", err);
    }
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
  state.accounts = data.accounts || [];
  state.agent = data.agent;
  state.workspaces = data.workspaces || [];
  state.workspaceMeta = data.workspace_meta || null;
  state.models = data.models || { activeModel: "Gemini Web", reasoningLevel: "medium", options: [] };
  state.quota = data.quota || null;
  state.instructions = data.instructions || null;
  state.pendingApprovals = new Map(
    ((data.agent && data.agent.pending_approvals) || []).map((p) => [p.call_id, p])
  );
  state.pendingQuestions = new Map(
    ((data.agent && data.agent.pending_questions) || []).map((q) => [q.call_id, q])
  );

  hideLiveThoughtCard();
  safeRender("chrome", renderTopAndComposerChrome);
  safeRender("sidebar", renderSidebar);
  safeRender("timeline", renderTimeline);
  safeRender("inspector", renderInspector);
}

function hideLiveThoughtCard() {
  els.liveThoughtCard.classList.add("hidden");
  els.liveThoughtBody.replaceChildren();
}

function normalizeReasoningValue(v) {
  const s = String(v || "").trim().toLowerCase();
  if (s === "fast" || s === "low") return "fast";
  if (s === "deep" || s === "high" || s === "thinking" || s === "deep_think") return "deep";
  return "medium";
}

function formatCooldownRemaining(isoUntil) {
  if (!isoUntil) return null;
  const diffMs = new Date(isoUntil).getTime() - Date.now();
  if (Number.isNaN(diffMs) || diffMs <= 0) return null;
  const totalMins = Math.ceil(diffMs / 60000);
  if (totalMins >= 60) {
    const h = Math.floor(totalMins / 60);
    const m = totalMins % 60;
    return m > 0 ? `${h}h ${m}m` : `${h}h`;
  }
  return `${totalMins}m`;
}

function closeComposerPopovers() {
  els.modelPopover.classList.add("hidden");
  els.quotaPopover.classList.add("hidden");
  els.modelPickerBtn.setAttribute("aria-expanded", "false");
  els.quotaPillBtn.setAttribute("aria-expanded", "false");
}

function togglePopover(popoverEl, btnEl) {
  const willOpen = popoverEl.classList.contains("hidden");
  closeComposerPopovers();
  if (willOpen) {
    popoverEl.classList.remove("hidden");
    btnEl.setAttribute("aria-expanded", "true");
  }
}

function renderModelPopover() {
  els.modelOptionsList.replaceChildren();
  const options = (state.models && state.models.options) || [];
  const activeLabel = ((state.models && state.models.activeModel) || "Gemini Web").toLowerCase();

  if (options.length === 0) {
    const hint = document.createElement("div");
    hint.className = "muted";
    hint.style.fontSize = "11.5px";
    hint.style.padding = "6px 4px";
    hint.textContent = "Click Refresh Models once Gemini loads in Chrome.";
    els.modelOptionsList.appendChild(hint);
    return;
  }

  for (const opt of options) {
    const btn = document.createElement("button");
    btn.type = "button";
    const isSel = Boolean(opt.selected) || String(opt.label || "").toLowerCase() === activeLabel;
    btn.className = `model-opt-btn ${isSel ? "selected" : ""}`;

    const title = document.createElement("strong");
    title.textContent = opt.label;
    btn.appendChild(title);

    if (opt.description) {
      const sub = document.createElement("span");
      sub.className = "model-opt-sub";
      sub.textContent = opt.description;
      btn.appendChild(sub);
    }

    btn.addEventListener("click", async () => {
      closeComposerPopovers();
      await selectGeminiModel(opt.label, els.reasoningSelect.value);
    });
    els.modelOptionsList.appendChild(btn);
  }
}

async function refreshGeminiModels() {
  els.refreshModelsBtn.disabled = true;
  els.refreshModelsBtn.textContent = "Refreshing…";
  try {
    const data = await api("/api/models?refresh=1");
    state.models = data;
    renderTopAndComposerChrome();
  } catch (err) {
    appendTerminal(`\n[Models] ${err.message}\n`);
  } finally {
    els.refreshModelsBtn.disabled = false;
    els.refreshModelsBtn.textContent = "Refresh Models";
  }
}

async function selectGeminiModel(modelQuery, reasoningLevel) {
  try {
    const data = await api("/api/models/select", {
      method: "POST",
      body: JSON.stringify({
        model: modelQuery ?? "",
        reasoning_level: reasoningLevel || null,
      }),
    });
    state.models = {
      activeModel: data.activeModel || (state.models && state.models.activeModel) || "Gemini Web",
      reasoningLevel: data.reasoningLevel || reasoningLevel || "medium",
      options: Array.isArray(data.options) && data.options.length > 0
        ? data.options
        : (state.models && state.models.options) || [],
    };
    renderTopAndComposerChrome();
  } catch (err) {
    showToast(`Model switch failed: ${err.message}`, "error");
  }
}

function renderQuotaChrome() {
  const q = state.quota;
  els.quotaPillBtn.classList.remove("quota-warn", "quota-crit");
  if (!q || !Array.isArray(q.tiers)) {
    els.quotaPillDot.className = "status-dot dot-muted";
    els.quotaPillLabel.textContent = "Quota —";
    return;
  }

  const live = q.live && q.live.source === "live_quota_page" ? q.live : null;
  if (els.quotaPlanBadge) {
    els.quotaPlanBadge.textContent = (live && live.plan_label) || q.plan || "Gemini Web";
  }

  const activeTierObj =
    q.tiers.find((t) => t.tier === q.active_tier) || q.tiers[0];
  const liveActiveEntry = live && Array.isArray(live.entries)
    ? live.entries.find((e) => e.tier === q.active_tier) || live.entries[0]
    : null;

  const cdRem = activeTierObj ? formatCooldownRemaining(activeTierObj.cooldown_until) : null;
  if (cdRem) {
    els.quotaPillDot.className = "status-dot dot-error";
    els.quotaPillBtn.classList.add("quota-crit");
    els.quotaPillLabel.textContent = `Cooldown ${cdRem}`;
  } else if (liveActiveEntry && typeof liveActiveEntry.remaining_pct === "number") {
    const rem = liveActiveEntry.remaining_pct;
    const used = typeof liveActiveEntry.used_pct === "number" ? liveActiveEntry.used_pct : 100 - rem;
    els.quotaPillLabel.textContent = `${liveActiveEntry.label} ${rem}% left`;
    if (used >= 95) {
      els.quotaPillDot.className = "status-dot dot-error";
      els.quotaPillBtn.classList.add("quota-crit");
    } else if (used >= 80) {
      els.quotaPillDot.className = "status-dot dot-warn";
      els.quotaPillBtn.classList.add("quota-warn");
    } else {
      els.quotaPillDot.className = "status-dot dot-ready";
    }
  } else if (liveActiveEntry && liveActiveEntry.status_text) {
    els.quotaPillDot.className = "status-dot dot-ready";
    els.quotaPillLabel.textContent = liveActiveEntry.status_text.slice(0, 26);
  } else if (activeTierObj) {
    els.quotaPillDot.className = "status-dot dot-ready";
    els.quotaPillLabel.textContent = `${activeTierObj.label} · ${activeTierObj.used_3h} sent`;
  } else {
    els.quotaPillDot.className = "status-dot dot-muted";
    els.quotaPillLabel.textContent = "Quota";
  }

  if (els.quotaLiveList) {
    els.quotaLiveList.replaceChildren();
    if (live && Array.isArray(live.entries) && live.entries.length > 0) {
      for (const entry of live.entries) {
        const row = document.createElement("div");
        row.className = "quota-tier-row";

        const head = document.createElement("div");
        head.className = "quota-tier-head";
        const nameEl = document.createElement("strong");
        nameEl.textContent = entry.label;
        const valEl = document.createElement("span");
        valEl.className = "mono";
        valEl.textContent =
          typeof entry.remaining_pct === "number"
            ? `${entry.remaining_pct}% left`
            : entry.status_text;
        head.append(nameEl, valEl);
        row.appendChild(head);

        if (typeof entry.used_pct === "number") {
          const track = document.createElement("div");
          track.className = "quota-bar-track";
          const fill = document.createElement("div");
          fill.className = "quota-bar-fill";
          if (entry.used_pct >= 95) fill.classList.add("crit");
          else if (entry.used_pct >= 80) fill.classList.add("warn");
          fill.style.width = `${Math.min(100, Math.max(0, entry.used_pct))}%`;
          track.appendChild(fill);
          row.appendChild(track);
        }

        if (entry.reset_text || entry.status_text) {
          const sub = document.createElement("div");
          sub.className = "quota-live-sub mono";
          sub.textContent = entry.reset_text || entry.status_text;
          row.appendChild(sub);
        }
        els.quotaLiveList.appendChild(row);
      }
    } else if (live && live.raw_summary) {
      const box = document.createElement("div");
      box.className = "quota-tier-row quota-live-note";
      box.textContent = live.raw_summary;
      els.quotaLiveList.appendChild(box);
    } else {
      const note = document.createElement("div");
      note.className = "quota-tier-row quota-live-note";
      note.textContent =
        (q.live && q.live.error) ||
        "Click Sync to read live limits directly from Gemini Settings → Usage Limits (no guessed caps).";
      els.quotaLiveList.appendChild(note);
    }
  }

  els.quotaTiersList.replaceChildren();
  for (const t of q.tiers) {
    if (t.used_3h === 0 && t.used_24h === 0 && !t.cooldown_until && t.tier !== q.active_tier) {
      continue;
    }
    const row = document.createElement("div");
    row.className = "quota-tier-row";

    const head = document.createElement("div");
    head.className = "quota-tier-head";
    const nameEl = document.createElement("strong");
    nameEl.textContent = t.label + (t.tier === q.active_tier ? " • active" : "");
    head.appendChild(nameEl);

    const tierCd = formatCooldownRemaining(t.cooldown_until);
    if (tierCd) {
      const cdSpan = document.createElement("span");
      cdSpan.className = "quota-cooldown-tag mono";
      cdSpan.textContent = `Cooldown ${tierCd}`;
      head.appendChild(cdSpan);
    } else {
      const countsSpan = document.createElement("span");
      countsSpan.className = "quota-live-sub mono";
      countsSpan.textContent = `3h: ${t.used_3h} • 24h: ${t.used_24h}`;
      head.appendChild(countsSpan);
    }
    row.appendChild(head);
    els.quotaTiersList.appendChild(row);
  }

  const s = q.session || { user_turns: 0, tool_loop_turns: 0, est_input_tokens: 0, est_output_tokens: 0 };
  const totalTok = (s.est_input_tokens || 0) + (s.est_output_tokens || 0);
  els.quotaSessionStats.textContent =
    `User turns: ${s.user_turns} • Tool loops: ${s.tool_loop_turns} • Est. tokens: ${totalTok.toLocaleString()}`;

  if (els.quotaSyncedAt) {
    if (q.live && q.live.fetched_at) {
      const dt = new Date(q.live.fetched_at);
      els.quotaSyncedAt.textContent = Number.isNaN(dt.getTime())
        ? "Synced"
        : `Synced ${dt.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
    } else {
      els.quotaSyncedAt.textContent = "Not synced yet";
    }
  }
}

async function syncLiveQuotaFromGemini() {
  if (els.quotaRefreshBtn) {
    els.quotaRefreshBtn.disabled = true;
    els.quotaRefreshBtn.textContent = "Syncing…";
  }
  try {
    state.quota = await api("/api/quota/refresh", { method: "POST" });
    renderQuotaChrome();
  } catch (err) {
    showToast(`Quota sync failed: ${err.message}`, "error");
  } finally {
    if (els.quotaRefreshBtn) {
      els.quotaRefreshBtn.disabled = false;
      els.quotaRefreshBtn.textContent = "Sync";
    }
  }
}

function openSettingsDialog() {
  const active = state.sessions.find((s) => s.id === state.activeSessionId);
  const activePath = active ? active.workspace_root : "";
  els.workspaceInput.value = activePath;
  els.workspaceError.textContent = "";

  if (state.workspaceMeta) {
    if (!els.newProjParent.value) {
      els.newProjParent.value = state.workspaceMeta.projects_parent || "";
    }
    els.selfRepoGuardRow.classList.toggle("hidden", !state.workspaceMeta.is_self_repo);
    els.allowSelfEditToggle.checked = Boolean(state.workspaceMeta.allow_self_edit);
  } else {
    els.selfRepoGuardRow.classList.add("hidden");
  }

  renderRecentWorkspacesList(activePath);
  renderAccountPills();
  els.workspaceDialog.showModal();
  refreshAccountsList();
}

async function refreshAccountsList() {
  try {
    const data = await api("/api/browser/accounts");
    state.accounts = data.accounts || [];
    renderAccountPills();
  } catch {}
}

function createAccountAvatarNode(avatarUrl, label) {
  if (avatarUrl) {
    const img = document.createElement("img");
    img.className = "account-avatar-mini";
    img.src = avatarUrl;
    img.alt = label || "Google account";
    img.referrerPolicy = "no-referrer";
    return img;
  }
  const badge = document.createElement("span");
  badge.className = "account-initial-mini";
  badge.textContent = (String(label || "G").trim().charAt(0) || "G").toUpperCase();
  return badge;
}

function renderAccountPills() {
  if (!els.accountPillsList) return;
  els.accountPillsList.replaceChildren();
  const activeAcct = (state.browser && state.browser.account_name) || "default";
  const list = state.accounts && state.accounts.length > 0
    ? state.accounts
    : [{
        name: activeAcct,
        active: true,
        initialized: true,
        email: state.browser && state.browser.account_email,
        display_name: state.browser && state.browser.account_display_name,
        avatar_url: state.browser && state.browser.account_avatar_url,
      }];

  if (els.activeAccountCard) {
    const activeMeta = list.find((a) => a.name === activeAcct) || {};
    const email = (state.browser && state.browser.account_email) || activeMeta.email || "";
    const displayName = (state.browser && state.browser.account_display_name) || activeMeta.display_name || "";
    const avatarUrl = (state.browser && state.browser.account_avatar_url) || activeMeta.avatar_url || "";
    els.activeAccountCard.replaceChildren();
    if (email || displayName || avatarUrl) {
      els.activeAccountCard.classList.remove("hidden");
      const avatar = createAccountAvatarNode(avatarUrl, displayName || email || activeAcct);
      avatar.classList.add("account-avatar-lg");
      const info = document.createElement("div");
      info.className = "active-account-info";
      const line1 = document.createElement("div");
      line1.className = "active-account-name";
      line1.textContent = displayName || email || activeAcct;
      const line2 = document.createElement("div");
      line2.className = "active-account-email mono";
      line2.textContent = email ? `${email} • profile: ${activeAcct}` : `profile: ${activeAcct}`;
      info.append(line1, line2);
      els.activeAccountCard.append(avatar, info);
    } else {
      els.activeAccountCard.classList.add("hidden");
    }
  }

  for (const acct of list) {
    const btn = document.createElement("button");
    btn.type = "button";
    const isAct = acct.name === activeAcct;
    const email = isAct ? ((state.browser && state.browser.account_email) || acct.email) : acct.email;
    const displayName = isAct ? ((state.browser && state.browser.account_display_name) || acct.display_name) : acct.display_name;
    const avatarUrl = isAct ? ((state.browser && state.browser.account_avatar_url) || acct.avatar_url) : acct.avatar_url;
    btn.className = `account-pill ${isAct ? "active" : ""}`;
    btn.appendChild(createAccountAvatarNode(avatarUrl, displayName || email || acct.name));
    const lbl = document.createElement("span");
    lbl.textContent = acct.initialized ? acct.name : `${acct.name} (new)`;
    btn.appendChild(lbl);
    if (email) {
      const em = document.createElement("span");
      em.className = "account-pill-email";
      em.textContent = email;
      btn.appendChild(em);
    }
    btn.title = [displayName, email, acct.profile_dir].filter(Boolean).join(" • ") || acct.name;
    btn.addEventListener("click", () => switchGoogleAccount(acct.name, false));
    els.accountPillsList.appendChild(btn);
  }
}

async function switchGoogleAccount(accountName, openSignin = false) {
  const name = String(accountName || "").trim();
  if (!name) return;
  els.workspaceError.textContent = "";
  els.browserStatusText.textContent = "Switching…";
  try {
    const res = await api("/api/browser/accounts/switch", {
      method: "POST",
      body: JSON.stringify({ account: name, open_signin: openSignin }),
    });
    if (res.snapshot) state.browser = res.snapshot;
    if (res.accounts) state.accounts = res.accounts;
    if (els.newAccountInput) els.newAccountInput.value = "";
    renderAccountPills();
    renderTopAndComposerChrome();
  } catch (err) {
    els.workspaceError.textContent = err.message;
    renderTopAndComposerChrome();
  }
}

function renderRecentWorkspacesList(activePath) {
  els.recentWorkspacesList.replaceChildren();
  const list = state.workspaces || [];
  if (list.length === 0) {
    const empty = document.createElement("div");
    empty.className = "muted";
    empty.style.fontSize = "11.5px";
    empty.textContent = "No recent workspaces recorded yet.";
    els.recentWorkspacesList.appendChild(empty);
    return;
  }

  for (const w of list) {
    const btn = document.createElement("button");
    btn.type = "button";
    const isAct = String(w.path).toLowerCase() === String(activePath).toLowerCase();
    btn.className = `ws-list-item ${isAct ? "active" : ""}`;

    const left = document.createElement("strong");
    left.textContent = w.name || basename(w.path);

    const right = document.createElement("span");
    right.className = "mono muted truncate";
    right.textContent = w.path;

    btn.append(left, right);
    btn.addEventListener("click", async () => {
      if (!state.activeSessionId) return;
      els.workspaceError.textContent = "";
      try {
        await api(`/api/sessions/${encodeURIComponent(state.activeSessionId)}/workspace`, {
          method: "POST",
          body: JSON.stringify({ workspace_root: w.path }),
        });
        els.workspaceDialog.close("switched");
        await loadFullState();
      } catch (err) {
        els.workspaceError.textContent = err.message;
      }
    });
    els.recentWorkspacesList.appendChild(btn);
  }
}

async function openRulesDialog() {
  els.rulesStatusMsg.textContent = "";
  try {
    const data = await api("/api/instructions");
    state.instructions = data.bundle;
    state.rulesEditor.globalRaw = data.global_raw || "";
    state.rulesEditor.workspaceRaw = data.workspace_raw || "";
    state.rulesEditor.starterTemplate = data.starter_template || "";
    renderTopAndComposerChrome();
    renderRulesLayersList();
    selectRulesScopeTab(state.rulesEditor.activeScope || "global");
    if (!els.rulesDialog.open) {
      els.rulesDialog.showModal();
    }
  } catch (err) {
    showToast(`Failed to load instructions: ${err.message}`, "error");
  }
}

function renderRulesLayersList() {
  els.rulesLayersList.replaceChildren();
  const bundle = state.instructions;
  if (!bundle) return;

  els.rulesSummaryDesc.textContent =
    `${bundle.layers.length} active file(s) discovered • ${bundle.total_chars.toLocaleString()} chars merged${bundle.truncated ? " (truncated)" : ""}`;

  if (bundle.layers.length === 0) {
    const hint = document.createElement("div");
    hint.className = "muted";
    hint.style.fontSize = "11.5px";
    hint.textContent = "No AGENTS.md or .antigravity/rules/*.md files exist yet. Create one below.";
    els.rulesLayersList.appendChild(hint);
    return;
  }

  for (const l of bundle.layers) {
    const row = document.createElement("div");
    row.className = "ws-list-item";
    row.style.cursor = "default";

    const left = document.createElement("span");
    left.textContent = `[${l.scope === "global" ? "Global" : "Workspace"}] ${l.name}`;

    const right = document.createElement("span");
    right.className = "mono muted truncate";
    right.textContent = `${l.chars} chars • ${l.path}`;

    row.append(left, right);
    els.rulesLayersList.appendChild(row);
  }
}

function selectRulesScopeTab(scope) {
  state.rulesEditor.activeScope = scope;
  const isGlobal = scope === "global";
  els.rulesTabGlobal.classList.toggle("active", isGlobal);
  els.rulesTabWorkspace.classList.toggle("active", !isGlobal);

  const bundle = state.instructions;
  if (bundle) {
    els.rulesTargetPath.textContent = isGlobal
      ? bundle.primary_global_path
      : bundle.primary_workspace_path;
  }
  els.rulesEditorTextarea.value = isGlobal
    ? state.rulesEditor.globalRaw
    : state.rulesEditor.workspaceRaw;
}

function addLocalSystemNotice(content) {
  state.messages.push({
    id: `local-${Date.now()}`,
    session_id: state.activeSessionId,
    role: "system",
    content,
    internal: false,
    created_at: new Date().toISOString(),
  });
  renderTimeline();
}

async function tryHandleSlashCommand(rawPrompt) {
  if (!rawPrompt.startsWith("/")) return false;
  const parts = rawPrompt.trim().split(/\s+/);
  const cmd = parts[0].toLowerCase();
  const arg = parts.slice(1).join(" ").trim();

  switch (cmd) {
    case "/model":
      if (!arg) {
        togglePopover(els.modelPopover, els.modelPickerBtn);
        if (!state.models || !state.models.options || state.models.options.length === 0) {
          await refreshGeminiModels();
        }
      } else {
        await selectGeminiModel(arg, els.reasoningSelect.value);
        addLocalSystemNotice(`Switched Gemini model target to "${state.models.activeModel}".`);
      }
      return true;
    case "/think": {
      const norm = normalizeReasoningValue(arg || "medium");
      els.reasoningSelect.value = norm;
      await selectGeminiModel("", norm);
      addLocalSystemNotice(`Reasoning effort set to ${norm === "medium" ? "balanced" : norm}.`);
      return true;
    }
    case "/quota":
      try {
        state.quota = await api("/api/quota");
        renderQuotaChrome();
      } catch {}
      togglePopover(els.quotaPopover, els.quotaPillBtn);
      return true;
    case "/rules":
      await openRulesDialog();
      return true;
    case "/workspace":
      openSettingsDialog();
      return true;
    case "/browser":
      flipBrowserVisibility();
      return true;
    case "/new":
      els.newSessionBtn.click();
      return true;
    case "/export": {
      if (!state.activeSessionId) return true;
      const fmt = arg.toLowerCase() === "json" ? "json" : "md";
      window.open(`/api/sessions/${encodeURIComponent(state.activeSessionId)}/export?format=${fmt}`, "_blank");
      showToast(`Exported session as ${fmt.toUpperCase()}.`, "success");
      return true;
    }
    case "/handoff": {
      if (!state.activeSessionId) return true;
      const res = await fetch(`/api/sessions/${encodeURIComponent(state.activeSessionId)}/export?format=md`, {
        credentials: "same-origin",
        headers: getAuthHeaders(),
      });
      if (res.ok) {
        const md = await res.text();
        await navigator.clipboard?.writeText(md).catch(() => {});
        showToast("Copied session handoff Markdown to clipboard.", "success");
      }
      return true;
    }
    default:
      return false;
  }
}

function openAuthDialog() {
  if (!els.authDialog.open) {
    els.authError.textContent = "";
    els.authTokenInput.value = "";
    els.authDialog.showModal();
  }
}

// Event bindings
els.authDialog.addEventListener("cancel", (e) => {
  e.preventDefault();
});

els.authForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  els.authError.textContent = "";
  const token = els.authTokenInput.value.trim();
  try {
    await fetch("/api/auth/login", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token }),
    }).then(async (r) => {
      if (!r.ok) {
        const d = await r.json().catch(() => ({}));
        throw new Error(d.error || "Invalid token");
      }
    });
    setSessionToken(token);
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
  try {
    const snap = await api("/api/browser/toggle-headless", {
      method: "POST",
      body: JSON.stringify({ headless: !showVisible }),
    });
    state.browser = snap;
    renderTopAndComposerChrome();
  } catch (err) {
    showToast(`Failed to toggle browser mode: ${err.message}`, "error");
    renderTopAndComposerChrome();
  }
}

function flipBrowserVisibility() {
  const currentlyVisible = state.browser ? !state.browser.headless : false;
  toggleBrowserVisibility(!currentlyVisible);
}

els.browserPillBtn.addEventListener("click", flipBrowserVisibility);
els.navBrowserBtn.addEventListener("click", flipBrowserVisibility);

// Bottom-bar Model, Reasoning, and Quota bindings
els.modelPickerBtn.addEventListener("click", async (e) => {
  e.stopPropagation();
  togglePopover(els.modelPopover, els.modelPickerBtn);
  if (!els.modelPopover.classList.contains("hidden")) {
    if (!state.models || !state.models.options || state.models.options.length === 0) {
      await refreshGeminiModels();
    }
  }
});

els.refreshModelsBtn.addEventListener("click", (e) => {
  e.stopPropagation();
  refreshGeminiModels();
});

els.reasoningSelect.addEventListener("change", async (e) => {
  await selectGeminiModel("", e.target.value);
});

els.quotaPillBtn.addEventListener("click", async (e) => {
  e.stopPropagation();
  togglePopover(els.quotaPopover, els.quotaPillBtn);
  if (!els.quotaPopover.classList.contains("hidden")) {
    try {
      state.quota = await api("/api/quota");
      renderQuotaChrome();
      if (!state.quota || !state.quota.live || state.quota.live.source !== "live_quota_page") {
        syncLiveQuotaFromGemini();
      }
    } catch {}
  }
});

els.quotaRefreshBtn?.addEventListener("click", async () => {
  await syncLiveQuotaFromGemini();
});

els.quotaResetBtn.addEventListener("click", async () => {
  try {
    state.quota = await api("/api/quota/reset", { method: "POST" });
    renderQuotaChrome();
  } catch (err) {
    showToast(err.message, "error");
  }
});

document.addEventListener("click", (e) => {
  if (
    !els.modelPopover.contains(e.target) &&
    !els.modelPickerBtn.contains(e.target) &&
    !els.quotaPopover.contains(e.target) &&
    !els.quotaPillBtn.contains(e.target)
  ) {
    closeComposerPopovers();
  }
});

function showToast(message, kind = "info", timeoutMs = 4500) {
  const region = document.getElementById("toast-region");
  if (!region) {
    console.warn(`[toast:${kind}]`, message);
    return;
  }
  const item = document.createElement("div");
  item.className = `toast-item toast-${kind}`;
  const text = document.createElement("span");
  text.textContent = String(message || "");
  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "toast-close";
  closeBtn.setAttribute("aria-label", "Dismiss notification");
  closeBtn.innerHTML = iconHtml("close");
  closeBtn.addEventListener("click", () => item.remove());
  item.append(text, closeBtn);
  region.appendChild(item);
  if (timeoutMs > 0) {
    setTimeout(() => item.remove(), timeoutMs);
  }
}

function showConfirm(title, message) {
  const dlg = document.getElementById("confirm-dialog");
  const titleEl = document.getElementById("confirm-dialog-title");
  const msgEl = document.getElementById("confirm-dialog-message");
  const okBtn = document.getElementById("confirm-ok-btn");
  const cancelBtn = document.getElementById("confirm-cancel-btn");
  if (!dlg || !titleEl || !msgEl || !okBtn || !cancelBtn) {
    return Promise.resolve(false);
  }
  titleEl.textContent = title || "Confirm";
  msgEl.textContent = message || "";
  return new Promise((resolve) => {
    const cleanup = (val) => {
      okBtn.removeEventListener("click", onOk);
      cancelBtn.removeEventListener("click", onCancel);
      dlg.removeEventListener("cancel", onCancel);
      if (dlg.open) dlg.close();
      resolve(val);
    };
    const onOk = () => cleanup(true);
    const onCancel = () => cleanup(false);
    okBtn.addEventListener("click", onOk);
    cancelBtn.addEventListener("click", onCancel);
    dlg.addEventListener("cancel", onCancel);
    dlg.showModal();
  });
}

function getPaletteItems() {
  const items = [
    { label: "New Conversation", hint: "Action", run: () => els.newSessionBtn?.click() },
    { label: "Switch Workspace / Settings", hint: "Dialog", run: () => els.workspaceBtn?.click() },
    { label: "Edit AGENTS.md Rules", hint: "Dialog", run: () => els.topbarRulesBtn?.click() },
    { label: "Toggle Inspector Pane", hint: "View", run: () => els.toggleInspectorBtn?.click() },
    { label: "Toggle Browser Visibility", hint: "Browser", run: () => els.browserPillBtn?.click() },
    { label: "Toggle Sidebar", hint: "View", run: () => els.toggleSidebarBtn?.click() },
  ];
  for (const s of state.sessions || []) {
    items.push({
      label: `Session: ${s.title || s.id}`,
      hint: s.id === state.activeSessionId ? "Active" : "Switch",
      run: () => switchSession(s.id),
    });
  }
  return items;
}

function openCommandPalette() {
  const dlg = document.getElementById("command-palette-dialog");
  const input = document.getElementById("palette-input");
  const list = document.getElementById("palette-list");
  if (!dlg || !input || !list) return;
  let activeIdx = 0;
  let filtered = getPaletteItems();
  const render = () => {
    list.innerHTML = "";
    filtered.forEach((it, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `palette-item${idx === activeIdx ? " active" : ""}`;
      btn.innerHTML = `<span>${escapeHtml(it.label)}</span><span class="palette-item-hint">${escapeHtml(it.hint)}</span>`;
      btn.addEventListener("click", () => {
        dlg.close();
        it.run();
      });
      list.appendChild(btn);
    });
  };
  input.value = "";
  input.oninput = () => {
    const q = input.value.trim().toLowerCase();
    filtered = getPaletteItems().filter((it) => !q || it.label.toLowerCase().includes(q));
    activeIdx = 0;
    render();
  };
  input.onkeydown = (e) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      activeIdx = Math.min(filtered.length - 1, activeIdx + 1);
      render();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      activeIdx = Math.max(0, activeIdx - 1);
      render();
    } else if (e.key === "Enter" && filtered[activeIdx]) {
      e.preventDefault();
      dlg.close();
      filtered[activeIdx].run();
    }
  };
  render();
  if (!dlg.open) dlg.showModal();
  input.focus();
}

const jumpLatestBtn = document.getElementById("jump-latest-btn");
const jumpLatestIcon = document.getElementById("jump-latest-icon");
if (jumpLatestIcon) jumpLatestIcon.innerHTML = iconHtml("arrowDown");
if (jumpLatestBtn && els.chatStream) {
  els.chatStream.addEventListener("scroll", () => {
    const dist = els.chatStream.scrollHeight - els.chatStream.scrollTop - els.chatStream.clientHeight;
    jumpLatestBtn.classList.toggle("hidden", dist < 160);
  });
  jumpLatestBtn.addEventListener("click", () => {
    els.chatStream.scrollTo({ top: els.chatStream.scrollHeight, behavior: "smooth" });
  });
}

document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    openCommandPalette();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.altKey && e.key.toLowerCase() === "o") {
    e.preventDefault();
    const grid = document.getElementById("workspace-grid");
    if (grid) grid.classList.remove("inspector-hidden");
    selectInspectorTab("overview");
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "b") {
    e.preventDefault();
    els.toggleInspectorBtn?.click();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "m") {
    e.preventDefault();
    const grid = document.getElementById("workspace-grid");
    if (grid) {
      grid.classList.remove("inspector-hidden");
      grid.classList.toggle("inspector-maximized");
    }
    return;
  }
  if (e.key === "Escape") {
    closeComposerPopovers();
  }
});

els.maximizeInspectorBtn?.addEventListener("click", () => {
  const grid = document.getElementById("workspace-grid");
  if (grid) {
    grid.classList.remove("inspector-hidden");
    grid.classList.toggle("inspector-maximized");
  }
});

for (const projInput of [els.newProjName, els.newProjParent]) {
  projInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      els.createProjBtn.click();
    }
  });
}

// Workspace create & self-edit bindings
els.createProjBtn.addEventListener("click", async () => {
  const name = els.newProjName.value.trim();
  if (!name) {
    els.workspaceError.textContent = "Enter a new project name first.";
    return;
  }
  els.workspaceError.textContent = "";
  try {
    await api("/api/workspaces/create", {
      method: "POST",
      body: JSON.stringify({
        name,
        parent_dir: els.newProjParent.value.trim() || null,
        git_init: els.newProjGit.checked,
        create_agents_md: els.newProjAgents.checked,
        switch_active_session: true,
      }),
    });
    els.newProjName.value = "";
    els.workspaceDialog.close("created");
    await loadFullState();
  } catch (err) {
    els.workspaceError.textContent = err.message;
  }
});

els.allowSelfEditToggle.addEventListener("change", async (e) => {
  try {
    const res = await api("/api/workspaces/self-edit", {
      method: "POST",
      body: JSON.stringify({ allow_self_edit: e.target.checked }),
    });
    state.workspaceMeta = res.workspace_meta;
    renderTopAndComposerChrome();
  } catch (err) {
    els.workspaceError.textContent = err.message;
  }
});

// Rules (AGENTS.md) dialog bindings
els.topbarRulesBtn.addEventListener("click", openRulesDialog);
els.navRulesBtn.addEventListener("click", openRulesDialog);
els.rulesCloseBtn.addEventListener("click", () => els.rulesDialog.close());

els.rulesTabGlobal.addEventListener("click", () => {
  state.rulesEditor.workspaceRaw = els.rulesEditorTextarea.value;
  selectRulesScopeTab("global");
});

els.rulesTabWorkspace.addEventListener("click", () => {
  state.rulesEditor.globalRaw = els.rulesEditorTextarea.value;
  selectRulesScopeTab("workspace");
});

els.rulesTemplateBtn.addEventListener("click", () => {
  const tpl = state.rulesEditor.starterTemplate || "# Agent Instructions\n\n- Inspect files before editing.\n";
  const cur = els.rulesEditorTextarea.value.trim();
  els.rulesEditorTextarea.value = cur ? `${cur}\n\n${tpl}` : tpl;
});

els.rulesSaveBtn.addEventListener("click", async () => {
  els.rulesStatusMsg.style.color = "var(--text-muted)";
  els.rulesStatusMsg.textContent = "Saving…";
  const scope = state.rulesEditor.activeScope || "global";
  const content = els.rulesEditorTextarea.value;
  try {
    const res = await api("/api/instructions/save", {
      method: "POST",
      body: JSON.stringify({ scope, content }),
    });
    if (scope === "global") state.rulesEditor.globalRaw = content;
    else state.rulesEditor.workspaceRaw = content;
    state.instructions = res.bundle;
    renderTopAndComposerChrome();
    renderRulesLayersList();
    els.rulesStatusMsg.style.color = "var(--green-stat)";
    els.rulesStatusMsg.textContent = `Saved ${res.saved}`;
  } catch (err) {
    els.rulesStatusMsg.style.color = "var(--red-stat)";
    els.rulesStatusMsg.textContent = err.message;
  }
});

// Refresh active cooldown label every 30s if a cooldown is active
setInterval(() => {
  if (state.quota) renderQuotaChrome();
}, 30000);

els.showBrowserToggle.addEventListener("change", (e) => {
  toggleBrowserVisibility(e.target.checked);
});

els.alertShowBrowserBtn.addEventListener("click", () => {
  toggleBrowserVisibility(true);
});

els.alertSwitchAccountBtn?.addEventListener("click", () => {
  openSettingsDialog();
  els.newAccountInput?.focus();
});

els.switchAccountBtn?.addEventListener("click", () => {
  const name = els.newAccountInput?.value.trim();
  if (name) {
    switchGoogleAccount(name, false);
  } else {
    els.newAccountInput?.focus();
  }
});

els.newAccountInput?.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    els.switchAccountBtn?.click();
  }
});

els.alertCheckBtn.addEventListener("click", async () => {
  try {
    state.browser = await api("/api/browser/refresh-health", { method: "POST" });
    renderTopAndComposerChrome();
  } catch (err) {
    showToast(err.message, "error");
  }
});

els.refreshBrowserBtn.addEventListener("click", async () => {
  try {
    state.browser = await api("/api/browser/refresh-health", { method: "POST" });
    renderTopAndComposerChrome();
  } catch (err) {
    showToast(err.message, "error");
  }
});

els.safetyModeSelect.addEventListener("change", async (e) => {
  try {
    await api("/api/agent/safety-mode", {
      method: "POST",
      body: JSON.stringify({ mode: e.target.value }),
    });
  } catch (err) {
    showToast(err.message, "error");
  }
});

els.stopAgentBtn.addEventListener("click", async () => {
  try {
    await api("/api/agent/stop", { method: "POST" });
  } catch (err) {
    showToast(err.message, "error");
  }
});

els.forceCollectBtn?.addEventListener("click", async () => {
  try {
    const res = await api("/api/agent/force-collect", { method: "POST" });
    showToast(res.collected ? "Collected reply from Gemini tab." : "No reply found to collect.", "info");
    els.turnRecoveryBar?.classList.add("hidden");
  } catch (err) {
    showToast(`Force collect failed: ${err.message}`, "error");
  }
});

els.retryTurnBtn?.addEventListener("click", async () => {
  try {
    els.turnRecoveryBar?.classList.add("hidden");
    await api("/api/agent/retry", { method: "POST" });
    showToast("Retrying last turn…", "info");
  } catch (err) {
    showToast(`Retry failed: ${err.message}`, "error");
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
    showToast(err.message, "error");
  }
});

for (const btn of document.querySelectorAll(".inspector-tabs .tab-btn")) {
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
  if (e.key === "Escape") {
    if (!els.modelPopover.hidden || !els.quotaPopover.hidden) {
      e.preventDefault();
      e.stopPropagation();
      closeComposerPopovers();
      return;
    }
  }
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    els.composerForm.requestSubmit();
  }
});

els.composerForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  const prompt = els.promptInput.value.trim();
  const previousStaged = [...state.stagedUploads];
  const attachmentIds = previousStaged.map((a) => a.id);
  if (!prompt && attachmentIds.length === 0) return;

  if (attachmentIds.length === 0 && prompt.startsWith("/")) {
    const handled = await tryHandleSlashCommand(prompt);
    if (handled) {
      els.promptInput.value = "";
      els.promptInput.style.height = "auto";
      return;
    }
  }

  els.promptInput.value = "";
  els.promptInput.style.height = "auto";
  state.stagedUploads = [];
  renderStagedUploads();

  try {
    if (!state.ws || state.ws.readyState === WebSocket.CLOSED) {
      connectWebSocket();
    }
    if (state.ws && state.ws.readyState !== WebSocket.OPEN) {
      showToast("Reconnecting live updates…", "info", 2500);
    }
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
    state.stagedUploads = previousStaged;
    renderStagedUploads();
    showToast(err.message, "error");
  }
});

// Boot
(async function init() {
  try {
    const urlToken = extractLaunchTokenFromUrl();
    if (urlToken) {
      setSessionToken(urlToken);
    }
    const auth = await fetch("/api/auth/status", {
      credentials: "same-origin",
      headers: getAuthHeaders(),
    }).then((r) => r.json());
    if (!auth.authenticated) {
      setSessionToken("");
      openAuthDialog();
      return;
    }
    let authFailed = false;
    try {
      await loadFullState();
    } catch (loadErr) {
      if (String((loadErr && loadErr.message) || "").includes("Authentication required")) {
        authFailed = true;
      }
      throw loadErr;
    } finally {
      if (!authFailed) {
        connectWebSocket();
      }
    }
  } catch (err) {
    console.error("Init error:", err);
    if (String((err && err.message) || "").includes("Authentication required")) {
      openAuthDialog();
    } else {
      showToast(`Failed to load harness state: ${(err && err.message) || err}`, "error");
    }
  }
})();
