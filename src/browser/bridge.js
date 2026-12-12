(() => {
  if (window.__geminiHarnessBridge) {
    return true;
  }

  let S = {};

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
      const raw = (header.getAttribute("data-lang") || header.textContent || "")
        .replace(/copy\s*code/gi, "")
        .trim();
      const firstToken = raw.split(/\s+/)[0] || "";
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

  function extractResponseElement(respEl) {
    // Prefer markdown body container inside model-response
    let target = firstMatch(S.response_markdown, respEl, false) || respEl;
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

    return { text: md, hasActionBar };
  }

  window.__geminiHarnessBridge = {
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

      let needsLogin =
        host.includes("accounts.google.com") ||
        url.includes("/ServiceLogin") ||
        (!composer && Boolean(loginEl));

      let rateLimited = false;
      let rateLimitMessage = null;
      const phrases = Array.isArray(S.rate_limit_phrases) ? S.rate_limit_phrases : [];
      if (phrases.length > 0) {
        const alertNodes = document.querySelectorAll(
          "[role='alert'], .mat-mdc-snack-bar-label, .error-message, [data-test-id='error-banner']"
        );
        for (const el of alertNodes) {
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
      }

      return {
        url,
        ready: Boolean(composer) && !needsLogin && !rateLimited,
        needsLogin,
        rateLimited,
        rateLimitMessage,
        isStreaming: Boolean(stopEl),
        responseCount: responses.length,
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
        return (el.value || "").length;
      }
      return (el.innerText || el.textContent || "").length;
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

    clickSend() {
      const btn = firstMatch(S.send_button, document, true);
      if (btn && !btn.disabled && btn.getAttribute("aria-disabled") !== "true") {
        btn.click();
        return true;
      }
      const composer = firstMatch(S.composer, document, true);
      if (composer) {
        composer.focus();
        composer.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true })
        );
        return true;
      }
      return false;
    },

    clickStop() {
      const btn = firstMatch(S.stop_button, document, true);
      if (btn) {
        btn.click();
        return true;
      }
      return false;
    },

    async triggerUploadDialog() {
      const trigger = firstMatch(S.upload_trigger, document, true);
      if (trigger) {
        trigger.click();
        await new Promise((r) => setTimeout(r, 200));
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
      if (count === 0) {
        return {
          text: "",
          hasActionBar: false,
          isStreaming: Boolean(stopEl),
          responseCount: 0,
        };
      }
      const targetIdx = index < 0 ? count - 1 : Math.min(index, count - 1);
      const extracted = extractResponseElement(responses[targetIdx]);
      return {
        text: extracted.text,
        hasActionBar: extracted.hasActionBar,
        isStreaming: Boolean(stopEl),
        responseCount: count,
      };
    },
  };

  return true;
})();
