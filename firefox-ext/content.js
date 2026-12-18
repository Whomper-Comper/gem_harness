// Content script injected into gemini.google.com tabs by Gemini Harness Bridge.
// Relays structured bridge_call, check_bridge, text insertion, Enter dispatch, and file upload
// commands from background.js via direct method dispatch (CSP-safe, zero dynamic code execution).
(function () {
  if (window.__geminiHarnessContentInstalled) return;
  window.__geminiHarnessContentInstalled = true;

  function base64ToUint8Array(b64) {
    const binary = atob(b64);
    const len = binary.length;
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
      bytes[i] = binary.charCodeAt(i);
    }
    return bytes;
  }

  function insertTextIntoActiveElement(text) {
    const el = document.activeElement;
    if (!el) return false;
    if (el.isContentEditable) {
      try {
        document.execCommand("insertText", false, text);
        el.dispatchEvent(
          new InputEvent("input", { bubbles: true, data: text, inputType: "insertText" })
        );
        return true;
      } catch (_e) {
        el.textContent = (el.textContent || "") + text;
        el.dispatchEvent(new Event("input", { bubbles: true }));
        return true;
      }
    }
    if (typeof el.value === "string") {
      const start = el.selectionStart ?? el.value.length;
      const end = el.selectionEnd ?? el.value.length;
      el.value = el.value.slice(0, start) + text + el.value.slice(end);
      el.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    }
    return false;
  }

  function dispatchEnterKey() {
    const el = document.activeElement || document.body;
    const opts = {
      key: "Enter",
      code: "Enter",
      keyCode: 13,
      which: 13,
      bubbles: true,
      cancelable: true,
    };
    el.dispatchEvent(new KeyboardEvent("keydown", opts));
    el.dispatchEvent(new KeyboardEvent("keypress", opts));
    el.dispatchEvent(new KeyboardEvent("keyup", opts));
    return true;
  }

  function uploadFilesToInput(selectors, files) {
    let input = null;
    for (const sel of selectors || []) {
      const found = document.querySelector(sel);
      if (found && found.tagName === "INPUT" && found.type === "file") {
        input = found;
        break;
      }
    }
    if (!input) {
      input = document.querySelector('input[type="file"]');
    }
    if (!input) return false;
    const dt = new DataTransfer();
    for (const f of files || []) {
      const bytes = base64ToUint8Array(f.base64 || "");
      const file = new File([bytes], f.name || "attachment.bin", {
        type: f.mime || "application/octet-stream",
      });
      dt.items.add(file);
    }
    input.files = dt.files;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  }

  browser.runtime.onMessage.addListener(async (msg) => {
    if (!msg || !msg.cmd) return undefined;
    try {
      switch (msg.cmd) {
        case "bridge_call": {
          const bridge = window.__geminiHarnessBridge;
          if (!bridge) {
            return { ok: false, error: "Gemini Harness bridge not initialized on page" };
          }
          const fn = bridge[msg.method];
          if (typeof fn !== "function") {
            return {
              ok: false,
              error: "Unknown bridge method: " + String(msg.method || ""),
            };
          }
          const args = Array.isArray(msg.args) ? msg.args : [];
          const val = await fn.apply(bridge, args);
          return { ok: true, value: val === undefined ? null : val };
        }
        case "check_bridge": {
          return {
            ok: true,
            value: {
              installed: Boolean(window.__geminiHarnessBridge),
              url: window.location.href || "",
            },
          };
        }
        case "insert_text": {
          const ok = insertTextIntoActiveElement(msg.text || "");
          return { ok: true, value: ok };
        }
        case "dispatch_enter": {
          dispatchEnterKey();
          return { ok: true, value: true };
        }
        case "upload_files": {
          const ok = uploadFilesToInput(msg.selectors, msg.files);
          return { ok: true, value: ok };
        }
        default:
          return { ok: false, error: "Unknown content command: " + msg.cmd };
      }
    } catch (err) {
      return { ok: false, error: String(err && err.message ? err.message : err) };
    }
  });
})();
