(() => {
  const BRIDGE_VERSION = 6;
  if (window.__geminiHarnessBridge && window.__geminiHarnessBridge.__version === BRIDGE_VERSION) {
    return true;
  }

  let S = {};
  let lastDomMutationAt = Date.now();
  try {
    if (window.__geminiHarnessObserver) {
      window.__geminiHarnessObserver.disconnect();
    }
    const obs = new MutationObserver(() => {
      lastDomMutationAt = Date.now();
    });
    if (document.body) {
      obs.observe(document.body, { childList: true, subtree: true, characterData: true });
    } else {
      document.addEventListener(
        "DOMContentLoaded",
        () => {
          try {
            obs.observe(document.body, { childList: true, subtree: true, characterData: true });
          } catch (_) {}
        },
        { once: true }
      );
    }
    window.__geminiHarnessObserver = obs;
  } catch (_) {}

  function isVisible(el) {
    if (!el || !el.isConnected) return false;
    const style = window.getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden" || style.opacity === "0") {
      return false;
    }
    const rect = el.getBoundingClientRect();
    return rect.width > 0 || rect.height > 0;
  }

  function firstMatch(selectors, root = document, requireVisible = true) {
    if (!Array.isArray(selectors)) return null;
    for (const sel of selectors) {
      try {
        const list = root.querySelectorAll(sel);
        for (const el of list) {
          if (!requireVisible || isVisible(el)) {
            return el;
          }
        }
      } catch (_) {}
    }
    return null;
  }

  function queryAllFirst(selectors, root = document) {
    if (!Array.isArray(selectors)) return [];
    for (const sel of selectors) {
      try {
        const list = Array.from(root.querySelectorAll(sel));
        if (list.length > 0) return list;
      } catch (_) {}
    }
    return [];
  }

  function detectCodeLang(blockEl) {
    const codeEl = blockEl.querySelector("code");
    if (codeEl && codeEl.className) {
      const m = String(codeEl.className).match(/language-([A-Za-z0-9_+-]+)/i);
      if (m) return m[1];
    }
    const header = blockEl.querySelector(
      ".code-block-decoration, .header-formatted, [data-lang], .code-header"
    );
    if (header) {
      let raw = header.getAttribute("data-lang") || "";
      if (!raw) {
        const hdrClone = header.cloneNode(true);
        try {
          hdrClone
            .querySelectorAll("button, mat-icon, svg, [aria-hidden='true']")
            .forEach((el) => el.remove());
        } catch (_) {}
        raw = hdrClone.textContent || "";
      }
      raw = raw.replace(/copy\s*code/gi, "").trim();
      const firstToken = raw.split(/\s+/)[0] || "";
      const lower = firstToken.toLowerCase();
      // Gemini renders unknown fence tags (like ```antigravity-tool) with generic UI labels
      // such as "Snippet" or "Code snippet"; normalize those to an empty fence language.
      if (
        lower === "snippet" ||
        lower === "code" ||
        lower === "plain" ||
        lower === "plaintext" ||
        lower === "text" ||
        lower === "trecho" ||
        lower === "fragmento"
      ) {
        return "";
      }
      if (firstToken && /^[A-Za-z0-9_+-]{1,32}$/.test(firstToken)) {
        return firstToken;
      }
    }
    return "";
  }

  function wrapFence(code, lang) {
    const cleanCode = code.replace(/\r\n/g, "\n").replace(/\n+$/, "");
    let fence = "```";
    while (cleanCode.includes(fence)) {
      fence += "`";
    }
    return `\n${fence}${lang || ""}\n${cleanCode}\n${fence}\n`;
  }

  function stripExcluded(root) {
    const excludes = Array.isArray(S.exclude_containers) ? S.exclude_containers : [];
    for (const sel of excludes) {
      try {
        root.querySelectorAll(sel).forEach((el) => el.remove());
      } catch (_) {}
    }
  }

  function nodeToMarkdown(node) {
    if (!node) return "";
    if (node.nodeType === Node.TEXT_NODE) {
      return node.nodeValue || "";
    }
    if (node.nodeType !== Node.ELEMENT_NODE) {
      return "";
    }

    const tag = node.tagName.toLowerCase();

    // Handle code-block custom elements and <pre> before stripping headers
    if (tag === "code-block" || tag === "pre") {
      const lang = detectCodeLang(node);
      const clone = node.cloneNode(true);
      stripExcluded(clone);
      const codeEl = clone.querySelector("code");
      const raw = codeEl ? codeEl.textContent || "" : clone.textContent || "";
      return wrapFence(raw, lang);
    }

    if (tag === "code") {
      const raw = node.textContent || "";
      if (raw.includes("\n")) {
        return wrapFence(raw, "");
      }
      return "`" + raw + "`";
    }

    if (tag === "br") return "\n";
    if (tag === "hr") return "\n---\n";

    if (tag === "table") {
      const rows = Array.from(node.querySelectorAll("tr"));
      if (rows.length === 0) return "";
      const matrix = rows
        .map((tr) =>
          Array.from(tr.children)
            .filter((c) => c.tagName === "TH" || c.tagName === "TD")
            .map((cell) =>
              nodeToMarkdown(cell)
                .replace(/\r\n/g, "\n")
                .replace(/\n+/g, " ")
                .replace(/\|/g, "\\|")
                .trim()
            )
        )
        .filter((r) => r.length > 0);
      if (matrix.length === 0) return "";
      const colCount = Math.max(...matrix.map((r) => r.length));
      const padRow = (r) => {
        const out = [];
        for (let i = 0; i < colCount; i++) out.push(r[i] || "");
        return `| ${out.join(" | ")} |`;
      };
      const sep = `| ${Array(colCount).fill("---").join(" | ")} |`;
      const lines = [padRow(matrix[0]), sep, ...matrix.slice(1).map(padRow)];
      return `\n${lines.join("\n")}\n`;
    }

    let inner = "";
    for (const child of node.childNodes) {
      inner += nodeToMarkdown(child);
    }

    switch (tag) {
      case "h1":
        return `\n# ${inner.trim()}\n`;
      case "h2":
        return `\n## ${inner.trim()}\n`;
      case "h3":
        return `\n### ${inner.trim()}\n`;
      case "h4":
      case "h5":
      case "h6":
        return `\n#### ${inner.trim()}\n`;
      case "p":
        return `\n${inner.trim()}\n`;
      case "li":
        return `\n- ${inner.trim()}`;
      case "ul":
      case "ol":
        return `\n${inner.trim()}\n`;
      case "blockquote":
        return (
          "\n" +
          inner
            .trim()
            .split("\n")
            .map((l) => `> ${l}`)
            .join("\n") +
          "\n"
        );
      case "strong":
      case "b":
        return inner.trim() ? `**${inner}**` : inner;
      case "em":
      case "i":
        return inner.trim() ? `*${inner}*` : inner;
      case "a": {
        const href = node.getAttribute("href");
        const text = inner.trim();
        if (href && text && !href.startsWith("javascript:")) {
          return `[${text}](${href})`;
        }
        return inner;
      }
      case "div":
      case "section":
      case "article":
        return inner.endsWith("\n") ? inner : `${inner}\n`;
      default:
        return inner;
    }
  }

  function extractThoughtsFromResponse(respEl) {
    const containers = queryAllFirst(S.thought_container, respEl);
    if (!containers || containers.length === 0) return "";
    const parts = [];
    for (const c of containers) {
      const target = firstMatch(S.thought_content, c, false) || c;
      const clone = target.cloneNode(true);
      const codeExcludes = (S.exclude_containers || []).filter(
        (sel) =>
          sel.includes("code-block") ||
          sel.includes("header-formatted") ||
          sel.includes("copy-button") ||
          sel.includes("mat-icon")
      );
      for (const sel of codeExcludes) {
        try {
          clone.querySelectorAll(sel).forEach((el) => el.remove());
        } catch (_) {}
      }
      if (Array.isArray(S.thought_header)) {
        for (const sel of S.thought_header) {
          try {
            clone.querySelectorAll(sel).forEach((el) => el.remove());
          } catch (_) {}
        }
      }
      const md = nodeToMarkdown(clone)
        .replace(/\r\n/g, "\n")
        .replace(/\n{3,}/g, "\n\n")
        .trim();
      if (md) parts.push(md);
    }
    return parts.join("\n\n").trim();
  }

  function extractResponseElement(respEl) {
    const thoughts = extractThoughtsFromResponse(respEl);

    // Prefer markdown body container inside model-response (making sure not to pick one inside thoughts)
    let target = null;
    if (Array.isArray(S.response_markdown)) {
      for (const sel of S.response_markdown) {
        try {
          for (const candidate of respEl.querySelectorAll(sel)) {
            if (!candidate.closest("model-thoughts, .model-thoughts, .thought-container, [data-test-id='model-thoughts'], thoughts-container")) {
              target = candidate;
              break;
            }
          }
          if (target) break;
        } catch (_) {}
      }
    }
    if (!target) target = respEl;

    const clone = target.cloneNode(true);
    // Strip excluded thinking/decoration containers before walking, EXCEPT keep
    // code-block header detection working inside nodeToMarkdown by removing non-code excludes first
    const nonCodeExcludes = (S.exclude_containers || []).filter(
      (sel) => !sel.includes("code-block") && !sel.includes("header-formatted")
    );
    for (const sel of nonCodeExcludes) {
      try {
        clone.querySelectorAll(sel).forEach((el) => el.remove());
      } catch (_) {}
    }

    const md = nodeToMarkdown(clone)
      .replace(/\r\n/g, "\n")
      .replace(/\n{3,}/g, "\n\n")
      .trim();

    const hasActionBar =
      Boolean(firstMatch(S.response_action_bar, respEl, true)) ||
      Boolean(
        respEl.parentElement &&
          firstMatch(S.response_action_bar, respEl.parentElement, true)
      );

    return { text: md, thoughts, hasActionBar };
  }

  function cleanElementLines(el) {
    if (!el) return [];
    const clone = el.cloneNode(true);
    clone.querySelectorAll("mat-icon, svg, [aria-hidden='true']").forEach((n) => n.remove());
    const raw = (clone.innerText || clone.textContent || "").trim();
    return raw
      .split("\n")
      .map((s) => s.trim())
      .filter(Boolean);
  }

  function readGoogleAccountInfo() {
    const out = { email: null, displayName: null, avatarUrl: null };
    const acctSelectors = [
      "a[aria-label*='Google Account' i]",
      "button[aria-label*='Google Account' i]",
      "a[aria-label*='Conta do Google' i]",
      "button[aria-label*='Conta do Google' i]",
      "a.gb_B",
      "a.gb_A",
      "[data-ogsr-up] a[aria-label]",
      "header a[href*='SignOutOptions']",
      "header button[aria-label*='@']",
      "header a[aria-label*='@']",
    ];
    let trigger = null;
    for (const sel of acctSelectors) {
      try {
        const candidates = Array.from(document.querySelectorAll(sel));
        for (const el of candidates) {
          if (isVisible(el)) {
            trigger = el;
            break;
          }
        }
        if (trigger) break;
      } catch (_) {}
    }
    if (trigger) {
      const label = (trigger.getAttribute("aria-label") || trigger.getAttribute("title") || "").trim();
      const emailMatch = label.match(/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/);
      if (emailMatch) out.email = emailMatch[0];
      const lines = label
        .replace(/^Google Account:\s*/i, "")
        .replace(/^Conta do Google:\s*/i, "")
        .split(/[\n\r]+/)
        .map((s) => s.trim())
        .filter(Boolean);
      if (lines.length > 0) {
        let nameCandidate = lines[0].replace(/\s*\([^)]*@[^)]*\)\s*$/, "").trim();
        if (nameCandidate && nameCandidate !== out.email) {
          out.displayName = nameCandidate;
        }
      }
      const img = trigger.querySelector("img");
      if (img) {
        const src = (img.currentSrc || img.getAttribute("src") || "").trim();
        if (src && /^https?:\/\//i.test(src)) {
          out.avatarUrl = src;
        }
      }
    }
    if (!out.avatarUrl) {
      try {
        const imgs = Array.from(document.querySelectorAll("img[src*='googleusercontent.com']"));
        for (const img of imgs) {
          if (!isVisible(img)) continue;
          const r = img.getBoundingClientRect();
          if (r.width >= 20 && r.width <= 64 && Math.abs(r.width - r.height) <= 6) {
            const src = (img.currentSrc || img.getAttribute("src") || "").trim();
            if (src && /^https?:\/\//i.test(src)) {
              out.avatarUrl = src;
              break;
            }
          }
        }
      } catch (_) {}
    }
    return out;
  }

  function readActiveModelLabel() {
    const labelEl = firstMatch(S.model_picker_active_label, document, true);
    if (labelEl) {
      const lines = cleanElementLines(labelEl);
      if (lines.length > 0) return lines[0];
    }
    const trig = firstMatch(S.model_picker_trigger, document, true);
    if (trig) {
      const lines = cleanElementLines(trig);
      if (lines.length > 0) return lines[0];
      const aria = (trig.getAttribute("aria-label") || "").trim();
      if (aria) return aria.split("\n")[0].trim();
    }
    return "";
  }

  async function waitForModelTrigger(timeoutMs = 3000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const trig = firstMatch(S.model_picker_trigger, document, true);
      if (trig && !trig.disabled && trig.getAttribute("aria-disabled") !== "true") {
        return trig;
      }
      await new Promise((r) => setTimeout(r, 80));
    }
    return firstMatch(S.model_picker_trigger, document, true);
  }

  async function waitForModelOptions(timeoutMs = 1800) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const els = queryAllFirst(S.model_picker_option, document).filter(isVisible);
      if (els.length > 0) return els;
      await new Promise((r) => setTimeout(r, 60));
    }
    return queryAllFirst(S.model_picker_option, document).filter(isVisible);
  }

  function detectTransientStatus(respEl) {
    if (!respEl) return false;
    const root = respEl.parentElement || respEl;
    const spinnerSels = [
      "mat-progress-spinner",
      "mat-progress-bar",
      "[role='progressbar']",
      ".searching-indicator",
      "[data-test-id='web-search-indicator']",
      "[data-test-id='tool-call-progress']"
    ];
    for (const sel of spinnerSels) {
      try {
        const nodes = root.querySelectorAll(sel);
        for (const n of nodes) {
          if (isVisible(n)) return true;
        }
      } catch (_) {}
    }
    const statusSels = [
      "[role='status']",
      ".status-message",
      ".tool-status",
      ".search-status",
      "tool-call-chip",
      ".processing-state"
    ];
    const transientRe = /\b(searching the web|pesquisando na web|searching\.{0,3}|looking up|browsing|running code|analyzing|thinking\.{0,3}|generating)\b/i;
    for (const sel of statusSels) {
      try {
        const nodes = root.querySelectorAll(sel);
        for (const n of nodes) {
          if (!isVisible(n)) continue;
          const txt = (n.innerText || n.textContent || "").trim();
          if (txt && txt.length <= 140 && transientRe.test(txt)) {
            return true;
          }
        }
      } catch (_) {}
    }
    return false;
  }

  function closeModelMenuIfOpen(trigger) {
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
    const backdrop = document.querySelector(".cdk-overlay-backdrop");
    if (backdrop && isVisible(backdrop)) {
      backdrop.click();
      return;
    }
    const menu = firstMatch(S.model_picker_menu, document, true);
    if (menu && isVisible(menu) && trigger) {
      trigger.click();
    }
  }

  window.__geminiHarnessBridge = {
    __version: BRIDGE_VERSION,
    setSelectors(cfg) {
      S = cfg || {};
      return true;
    },

    inspectState() {
      const url = window.location.href || "";
      const host = window.location.hostname || "";
      const composer = firstMatch(S.composer, document, true);
      const loginEl = firstMatch(S.login_indicators, document, true);
      const stopEl = firstMatch(S.stop_button, document, true);
      const responses = queryAllFirst(S.model_response, document);
      const userQuerySels =
        Array.isArray(S.user_query) && S.user_query.length > 0
          ? S.user_query
          : ["user-query", ".user-query-container", "[data-test-id='user-query']"];
      const userQueries = queryAllFirst(userQuerySels, document);

      let needsLogin =
        host.includes("accounts.google.com") ||
        url.includes("/ServiceLogin") ||
        (!composer && Boolean(loginEl));

      let rateLimited = false;
      let rateLimitMessage = null;
      const phrases = Array.isArray(S.rate_limit_phrases) ? S.rate_limit_phrases : [];
      if (phrases.length > 0) {
        const bannerSels =
          Array.isArray(S.rate_limit_banner) && S.rate_limit_banner.length > 0
            ? S.rate_limit_banner
            : [
                "[role='alert']",
                ".mat-mdc-snack-bar-label",
                ".error-message",
                "[data-test-id='error-banner']",
              ];
        for (const sel of bannerSels) {
          let nodes = [];
          try {
            nodes = Array.from(document.querySelectorAll(sel));
          } catch (_) {
            continue;
          }
          for (const el of nodes) {
            if (!isVisible(el)) continue;
            const txt = (el.innerText || "").trim();
            for (const phrase of phrases) {
              if (txt.toLowerCase().includes(phrase.toLowerCase())) {
                rateLimited = true;
                rateLimitMessage = txt;
                break;
              }
            }
            if (rateLimited) break;
          }
          if (rateLimited) break;
        }
      }

      const acct = readGoogleAccountInfo();
      return {
        url,
        ready: Boolean(composer) && !needsLogin && !rateLimited,
        needsLogin,
        rateLimited,
        rateLimitMessage,
        isStreaming: Boolean(stopEl),
        responseCount: responses.length,
        userQueryCount: userQueries.length,
        activeModel: readActiveModelLabel(),
        accountEmail: acct.email,
        accountDisplayName: acct.displayName,
        accountAvatarUrl: acct.avatarUrl,
      };
    },

    focusAndClearComposer() {
      const el = firstMatch(S.composer, document, true);
      if (!el) return false;
      el.scrollIntoView({ block: "center" });
      el.focus();
      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        el.value = "";
        el.dispatchEvent(new Event("input", { bubbles: true }));
      } else {
        el.textContent = "";
        el.dispatchEvent(new Event("input", { bubbles: true }));
        const range = document.createRange();
        range.selectNodeContents(el);
        range.collapse(false);
        const sel = window.getSelection();
        if (sel) {
          sel.removeAllRanges();
          sel.addRange(range);
        }
      }
      return true;
    },

    composerTextLength() {
      const el = firstMatch(S.composer, document, true);
      if (!el) return 0;
      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        return (el.value || "").trim().length;
      }
      return (el.innerText || el.textContent || "").trim().length;
    },

    notifyComposerInput() {
      const el = firstMatch(S.composer, document, true);
      if (!el) return false;
      el.focus();
      const val = el.tagName === "TEXTAREA" || el.tagName === "INPUT"
        ? el.value || ""
        : el.innerText || el.textContent || "";
      try {
        el.dispatchEvent(new InputEvent("beforeinput", { bubbles: true, cancelable: true, inputType: "insertText", data: val }));
      } catch (_) {}
      try {
        el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: val }));
      } catch (_) {
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }
      el.dispatchEvent(new Event("change", { bubbles: true }));
      return true;
    },

    insertTextFallback(text) {
      const el = firstMatch(S.composer, document, true);
      if (!el) return false;
      el.focus();
      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        el.value = text;
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
        return true;
      }
      try {
        if (document.execCommand("insertText", false, text)) {
          return true;
        }
      } catch (_) {}
      el.textContent = text;
      el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: text }));
      return true;
    },

    pasteTextAtomic(text) {
      const el = firstMatch(S.composer, document, true);
      if (!el) return false;
      el.focus();
      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        el.value = text;
        el.dispatchEvent(new Event("input", { bubbles: true }));
        el.dispatchEvent(new Event("change", { bubbles: true }));
        return true;
      }
      try {
        const dt = new DataTransfer();
        dt.setData("text/plain", text);
        const evt = new ClipboardEvent("paste", {
          clipboardData: dt,
          bubbles: true,
          cancelable: true,
        });
        el.dispatchEvent(evt);
        if ((el.innerText || el.textContent || "").trim().length > 0) {
          return true;
        }
      } catch (_) {}
      return this.insertTextFallback(text);
    },

    async clickSend() {
      const uploadActive = () => Boolean(firstMatch(S.upload_pending_indicator, document, true));
      const maxWaitMs = uploadActive() ? 5000 : 2500;
      const deadline = Date.now() + maxWaitMs;
      const findEnabledSend = () => {
        const primary = firstMatch(S.send_button, document, true);
        if (primary && !primary.disabled && primary.getAttribute("aria-disabled") !== "true") {
          return primary;
        }
        const composer = firstMatch(S.composer, document, true);
        const scope = composer
          ? composer.closest("form, .input-area-container, .input-area, .composer-container") || document
          : document;
        const candidates = Array.from(scope.querySelectorAll("button")).filter(isVisible);
        for (const b of candidates) {
          if (b.disabled || b.getAttribute("aria-disabled") === "true") continue;
          const meta = `${b.getAttribute("aria-label") || ""} ${b.getAttribute("title") || ""} ${b.getAttribute("data-test-id") || ""} ${b.className || ""}`;
          if (/\b(send|enviar|submit)\b/i.test(meta)) return b;
        }
        return null;
      };
      while (Date.now() < deadline) {
        if (!uploadActive()) {
          const btn = findEnabledSend();
          if (btn) {
            btn.scrollIntoView({ block: "nearest" });
            btn.click();
            return { clickedButton: true, usedFallback: false };
          }
        }
        await new Promise((r) => setTimeout(r, 60));
      }
      const composer = firstMatch(S.composer, document, true);
      if (composer) {
        composer.focus();
        composer.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true })
        );
        return { clickedButton: false, usedFallback: true };
      }
      return { clickedButton: false, usedFallback: false };
    },

    clickStop() {
      const btn = firstMatch(S.stop_button, document, true);
      if (btn) {
        btn.click();
        return true;
      }
      return false;
    },

    hasDirectFileInput() {
      return Boolean(firstMatch(S.file_input, document, false));
    },

    async triggerUploadDialog() {
      const trigger = firstMatch(S.upload_trigger, document, true);
      if (trigger) {
        trigger.click();
        await new Promise((r) => setTimeout(r, 120));
        const menuItem = firstMatch(S.upload_menu_item, document, true);
        if (menuItem) {
          menuItem.click();
          return "menu_clicked";
        }
        return "trigger_clicked";
      }
      const input = firstMatch(S.file_input, document, false);
      if (input) {
        return "direct_input_present";
      }
      return "not_found";
    },

    getUploadStatus() {
      const pending = Boolean(firstMatch(S.upload_pending_indicator, document, true));
      let error = null;
      const errEl = firstMatch(S.upload_error_banner, document, true);
      if (errEl) {
        const txt = (errEl.innerText || "").trim();
        if (
          txt &&
          /unsupported|failed|error|too large|cannot upload|couldn't upload/i.test(txt)
        ) {
          error = txt;
        }
      }
      return { pending, error };
    },

    extractResponse(index) {
      const responses = queryAllFirst(S.model_response, document);
      const count = responses.length;
      const stopEl = firstMatch(S.stop_button, document, true);
      const sendEl = firstMatch(S.send_button, document, true);
      const micEl = firstMatch([
        "button[aria-label*='Microphone' i]",
        "button[aria-label*='Voice' i]",
        "button[aria-label*='Dictate' i]",
        "button[aria-label*='Use microphone' i]"
      ], document, true);
      const composerEl = firstMatch(S.composer, document, true);
      const sendInteractive = Boolean(
        !stopEl && (
          (sendEl && !sendEl.disabled && sendEl.getAttribute("aria-disabled") !== "true") ||
          (micEl && !micEl.disabled && micEl.getAttribute("aria-disabled") !== "true") ||
          (composerEl && !composerEl.disabled && composerEl.getAttribute("aria-disabled") !== "true" && !sendEl)
        )
      );
      if (count === 0) {
        return {
          text: "",
          thoughts: "",
          hasActionBar: false,
          isStreaming: Boolean(stopEl),
          isGenerating: Boolean(stopEl),
          sendReady: sendInteractive,
          isTransientStatus: false,
          lastDomMutationAt,
          domHtmlLength: 0,
          responseCount: 0,
        };
      }
      const targetIdx = index < 0 ? count - 1 : Math.min(index, count - 1);
      const respEl = responses[targetIdx];
      const extracted = extractResponseElement(respEl);
      const isTransientStatus = detectTransientStatus(respEl);
      const domHtmlLength = (respEl.innerHTML || "").length;
      return {
        text: extracted.text,
        thoughts: extracted.thoughts || "",
        hasActionBar: extracted.hasActionBar,
        isStreaming: Boolean(stopEl),
        isGenerating: Boolean(stopEl) || isTransientStatus,
        sendReady: sendInteractive,
        isTransientStatus,
        lastDomMutationAt,
        domHtmlLength,
        responseCount: count,
      };
    },

    readConversationTranscript() {
      const userQuerySels =
        Array.isArray(S.user_query) && S.user_query.length > 0
          ? S.user_query
          : ["user-query", ".user-query-container", "[data-test-id='user-query']"];
      const modelRespSels =
        Array.isArray(S.model_response) && S.model_response.length > 0
          ? S.model_response
          : ["model-response", "[data-test-id='model-response']", ".response-container"];
      const stopEl = firstMatch(S.stop_button, document, true);

      const tagged = [];
      const collect = (sels, role) => {
        const seen = new Set();
        const nodes = queryAllFirst(sels, document);
        for (const el of nodes) {
          if (seen.has(el)) continue;
          seen.add(el);
          tagged.push({ el, role });
        }
      };
      collect(userQuerySels, "user");
      collect(modelRespSels, "assistant");

      // Keep outermost nodes only and sort in exact DOM document order
      const allEls = tagged.map((t) => t.el);
      const topLevel = tagged.filter(({ el }) => {
        let p = el.parentElement;
        while (p) {
          if (allEls.includes(p)) return false;
          p = p.parentElement;
        }
        return true;
      });
      topLevel.sort((a, b) => {
        if (a.el === b.el) return 0;
        const pos = a.el.compareDocumentPosition(b.el);
        return pos & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1;
      });

      const extractUserText = (el) => {
        const target =
          el.querySelector(".query-text, [data-test-id='query-text'], .user-query-text") || el;
        const clone = target.cloneNode(true);
        try {
          clone
            .querySelectorAll("button, mat-icon, svg, [aria-hidden='true'], .cdk-visually-hidden, .sr-only, .screen-reader-only")
            .forEach((n) => n.remove());
        } catch (_) {}
        let txt = nodeToMarkdown(clone)
          .replace(/\r\n/g, "\n")
          .replace(/\n{3,}/g, "\n\n")
          .trim();
        txt = txt.replace(/^(?:You said|Você disse|Voce disse)\s*\n+/i, "").trim();
        return txt;
      };

      const turns = [];
      for (let i = 0; i < topLevel.length; i++) {
        const { el, role } = topLevel[i];
        const isLast = i === topLevel.length - 1;
        if (role === "user") {
          const text = extractUserText(el);
          if (!text) continue;
          turns.push({
            index: turns.length,
            role: "user",
            text,
            thoughts: "",
            hasActionBar: true,
            isGenerating: false,
          });
        } else {
          const extracted = extractResponseElement(el);
          const text = (extracted.text || "").trim();
          const thoughts = (extracted.thoughts || "").trim();
          const transient = detectTransientStatus(el);
          if (!text && !thoughts) continue;
          turns.push({
            index: turns.length,
            role: "assistant",
            text,
            thoughts,
            hasActionBar: extracted.hasActionBar,
            isGenerating: isLast && (Boolean(stopEl) || transient),
          });
        }
      }

      return {
        url: window.location.href || "",
        isStreaming: Boolean(stopEl),
        turns,
      };
    },

    async listModels() {
      const trigger = await waitForModelTrigger(3000);
      const activeBefore = readActiveModelLabel();
      if (!trigger) {
        return {
          activeModel: activeBefore || "Gemini Web",
          options: activeBefore
            ? [{ id: activeBefore, label: activeBefore, description: "", selected: true }]
            : [],
        };
      }

      let optionsEls = queryAllFirst(S.model_picker_option, document).filter(isVisible);
      let openedMenu = false;
      if (optionsEls.length === 0) {
        for (let attempt = 0; attempt < 2 && optionsEls.length === 0; attempt++) {
          trigger.scrollIntoView({ block: "nearest" });
          trigger.click();
          openedMenu = true;
          optionsEls = await waitForModelOptions(1800);
          if (optionsEls.length === 0 && attempt === 0) {
            await new Promise((r) => setTimeout(r, 250));
          }
        }
      }

      const activeNow = readActiveModelLabel() || activeBefore;
      const options = [];
      const seen = new Set();

      for (const el of optionsEls) {
        const lines = cleanElementLines(el);
        if (lines.length === 0) continue;
        const label = lines[0];
        const description = lines.slice(1).join(" — ");
        const id = el.getAttribute("data-test-id") || el.getAttribute("data-value") || label;
        if (seen.has(label.toLowerCase())) continue;
        seen.add(label.toLowerCase());
        const ariaChecked = el.getAttribute("aria-checked") === "true" || el.getAttribute("aria-selected") === "true" || el.classList.contains("selected") || el.classList.contains("is-selected") || Boolean(el.querySelector("[aria-checked='true'], .selected, .check-icon"));
        const selected = ariaChecked || (activeNow && label.toLowerCase() === activeNow.toLowerCase());
        options.push({ id, label, description, selected: Boolean(selected) });
      }

      if (openedMenu) {
        closeModelMenuIfOpen(trigger);
      }

      return {
        activeModel: readActiveModelLabel() || activeNow || "Gemini Web",
        options,
      };
    },

    async selectModel(query, reasoningLevel) {
      const q = String(query || "").trim().toLowerCase();
      const rLevel = String(reasoningLevel || "").trim().toLowerCase();
      let matched = false;

      if (q) {
        const trigger = await waitForModelTrigger(3000);
        if (trigger) {
          let optionsEls = queryAllFirst(S.model_picker_option, document).filter(isVisible);
          if (optionsEls.length === 0) {
            for (let attempt = 0; attempt < 2 && optionsEls.length === 0; attempt++) {
              trigger.scrollIntoView({ block: "nearest" });
              trigger.click();
              optionsEls = await waitForModelOptions(1800);
              if (optionsEls.length === 0 && attempt === 0) {
                await new Promise((r) => setTimeout(r, 250));
              }
            }
          }

          let target = optionsEls.find((el) => {
            const id = (el.getAttribute("data-test-id") || el.getAttribute("data-value") || "").toLowerCase();
            const lines = cleanElementLines(el);
            const firstLine = (lines[0] || "").toLowerCase();
            return id === q || firstLine === q;
          });
          if (!target) {
            target = optionsEls.find((el) => {
              const id = (el.getAttribute("data-test-id") || el.getAttribute("data-value") || "").toLowerCase();
              const txt = cleanElementLines(el).join(" ").toLowerCase();
              return id.includes(q) || txt.includes(q);
            });
          }

          if (target) {
            target.click();
            matched = true;
            await new Promise((r) => setTimeout(r, 250));
          } else {
            closeModelMenuIfOpen(trigger);
          }
        }
      }

      if (rLevel) {
        const toggle = firstMatch(S.reasoning_toggle, document, true);
        if (toggle) {
          const pressed = toggle.getAttribute("aria-pressed") === "true" || toggle.classList.contains("active");
          const wantDeep = rLevel === "deep" || rLevel === "high" || rLevel === "thinking";
          if (wantDeep !== pressed) {
            toggle.click();
            await new Promise((r) => setTimeout(r, 100));
          }
        } else if (!q && (rLevel === "deep" || rLevel === "fast")) {
          // If no dedicated reasoning toggle exists and no explicit model was requested, leave active model intact
        }
      }

      return {
        matched: q ? matched : true,
        activeModel: readActiveModelLabel() || "Gemini Web",
        reasoningLevel: rLevel || null,
      };
    },

    async readUsageLimitsPage() {
      const findVisibleByText = (selectors, regex) => {
        for (const sel of selectors) {
          try {
            const nodes = Array.from(document.querySelectorAll(sel));
            for (const el of nodes) {
              if (!isVisible(el)) continue;
              const txt = ((el.innerText || el.textContent || "") + " " + (el.getAttribute("aria-label") || "")).trim();
              if (regex.test(txt)) return el;
            }
          } catch (_) {}
        }
        return null;
      };

      const findUsageContainer = () => {
        const dialogSels = [
          "[role='dialog']",
          "mat-dialog-container",
          ".cdk-overlay-pane",
          "main",
        ];
        for (const sel of dialogSels) {
          try {
            const nodes = Array.from(document.querySelectorAll(sel));
            for (const el of nodes) {
              if (!isVisible(el)) continue;
              const txt = (el.innerText || "").trim();
              if (/usage\s*limits?|limites\s*de\s*uso|quota|prompts?\s+remaining|resets?\s+in/i.test(txt)) {
                if (sel !== "main" || /usage\s*limits?|limites\s*de\s*uso/i.test(txt)) {
                  return el;
                }
              }
            }
          } catch (_) {}
        }
        return null;
      };

      let openedOverlay = false;
      let container = findUsageContainer();

      if (!container) {
        // Try opening Gemini's Settings & help menu -> Usage limits
        const settingsBtn = findVisibleByText(
          [
            "button[aria-label*='Settings' i]",
            "[data-test-id*='settings' i]",
            "button[aria-label*='Configura' i]",
            "aside button",
            "nav button",
            "button",
          ],
          /settings\s*&?\s*help|^settings$|configura/i
        );
        if (settingsBtn) {
          settingsBtn.click();
          openedOverlay = true;
          await new Promise((r) => setTimeout(r, 450));
          const usageMenuItem = findVisibleByText(
            [
              "[role='menuitem']",
              ".mat-mdc-menu-panel button",
              ".mat-mdc-menu-panel a",
              ".cdk-overlay-pane button",
              ".cdk-overlay-pane a",
              "a[href*='usage' i]",
              "a[href*='limit' i]",
            ],
            /usage\s*limits?|usage|limites\s*de\s*uso|quota|limits?/i
          );
          if (usageMenuItem) {
            usageMenuItem.click();
            const deadline = Date.now() + 2600;
            while (Date.now() < deadline) {
              await new Promise((r) => setTimeout(r, 150));
              container = findUsageContainer();
              if (container) break;
            }
          }
        }
      }

      if (!container) {
        if (openedOverlay) {
          document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
        }
        return {
          available: false,
          rawText: "",
          progressBars: [],
          error: "Gemini Settings -> Usage Limits view not found on current page.",
        };
      }

      const rawText = (container.innerText || "").trim();
      const progressBars = [];
      try {
        const bars = Array.from(container.querySelectorAll("[role='progressbar'], mat-progress-bar, progress"));
        for (const bar of bars) {
          const nowAttr = bar.getAttribute("aria-valuenow") || bar.getAttribute("value");
          const maxAttr = bar.getAttribute("aria-valuemax") || bar.getAttribute("max") || "100";
          const ariaLabel = (bar.getAttribute("aria-label") || "").trim();
          const parentText = ((bar.closest("section, article, li, div") || {}).innerText || "").trim();
          const nowVal = nowAttr !== null ? Number(nowAttr) : NaN;
          const maxVal = Number(maxAttr) || 100;
          if (!Number.isNaN(nowVal) && maxVal > 0) {
            progressBars.push({
              label: ariaLabel || parentText.split("\n")[0] || "Usage",
              pct: Math.max(0, Math.min(100, Math.round((nowVal / maxVal) * 100))),
              contextText: parentText.slice(0, 240),
            });
          }
        }
      } catch (_) {}

      if (openedOverlay) {
        const closeBtn = findVisibleByText(
          ["button[aria-label*='Close' i]", "button[aria-label*='Fechar' i]", "[role='dialog'] button"],
          /^close$|^fechar$|^done$/i
        );
        if (closeBtn) closeBtn.click();
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
      }

      return {
        available: true,
        rawText,
        progressBars,
        error: null,
      };
    },
  };

  return true;
})();
