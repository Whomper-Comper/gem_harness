// Background script for Gemini Harness Bridge (Firefox WebExtension).
// Connects to gemini-harness over localhost WebSocket (ws://127.0.0.1:<port>/ws/firefox-bridge?token=...)
// without any WebDriver/remote-debugging flags so Google Sign-In works normally.

const BRIDGE_PORT = /*__HARNESS_PORT__*/ null;
const BRIDGE_TOKEN = /*__HARNESS_TOKEN__*/ "";
const DEFAULT_PORTS = BRIDGE_PORT ? [BRIDGE_PORT] : [3141, 3142, 3143];
let activeWs = null;
let activeTabId = null;
let portIdx = 0;

async function resolveActiveTab(explicitTabId) {
  if (typeof explicitTabId === "number") {
    try {
      const tab = await browser.tabs.get(explicitTabId);
      if (tab) return tab;
    } catch (_e) {}
  }
  if (typeof activeTabId === "number") {
    try {
      const tab = await browser.tabs.get(activeTabId);
      if (tab) return tab;
    } catch (_e) {
      activeTabId = null;
    }
  }
  const allTabs = await browser.tabs.query({});
  const preferred =
    allTabs.find((t) => (t.url || "").includes("gemini.google.com")) ||
    allTabs.find((t) => (t.url || "").includes("accounts.google.com")) ||
    allTabs.find((t) => t.active) ||
    allTabs[0];
  if (preferred) {
    activeTabId = preferred.id;
    return preferred;
  }
  const created = await browser.tabs.create({ url: "https://gemini.google.com/app" });
  activeTabId = created.id;
  return created;
}

async function sendTabMessageWithInject(tabId, message) {
  try {
    return await browser.tabs.sendMessage(tabId, message);
  } catch (err) {
    const msg = String((err && err.message) || err || "");
    if (
      msg.includes("Receiving end does not exist") ||
      msg.includes("Could not establish connection")
    ) {
      await browser.tabs.executeScript(tabId, { file: "bridge.js" });
      await browser.tabs.executeScript(tabId, { file: "content.js" });
      return await browser.tabs.sendMessage(tabId, message);
    }
    throw err;
  }
}

async function handleCommand(msg) {
  const { id, method, params = {} } = msg;
  try {
    let result = null;
    switch (method) {
      case "navigate": {
        const tab = await resolveActiveTab(params.tabId);
        await browser.tabs.update(tab.id, { url: params.url });
        result = { tabId: tab.id, url: params.url };
        break;
      }
      case "bridge_call": {
        const tab = await resolveActiveTab(params.tabId);
        const resp = await sendTabMessageWithInject(tab.id, {
          cmd: "bridge_call",
          method: params.method,
          args: params.args || [],
        });
        if (!resp || !resp.ok) {
          throw new Error(
            (resp && resp.error) || "bridge_call failed: " + String(params.method || "")
          );
        }
        result = resp.value;
        break;
      }
      case "check_bridge": {
        const tab = await resolveActiveTab(params.tabId);
        const resp = await sendTabMessageWithInject(tab.id, {
          cmd: "check_bridge",
        });
        if (!resp || !resp.ok) {
          throw new Error((resp && resp.error) || "check_bridge failed");
        }
        result = resp.value;
        break;
      }
      case "insert_text": {
        const tab = await resolveActiveTab(params.tabId);
        const resp = await sendTabMessageWithInject(tab.id, {
          cmd: "insert_text",
          text: params.text || "",
        });
        if (!resp || !resp.ok) {
          throw new Error((resp && resp.error) || "insert_text failed");
        }
        result = resp.value;
        break;
      }
      case "dispatch_enter": {
        const tab = await resolveActiveTab(params.tabId);
        const resp = await sendTabMessageWithInject(tab.id, {
          cmd: "dispatch_enter",
        });
        if (!resp || !resp.ok) {
          throw new Error((resp && resp.error) || "dispatch_enter failed");
        }
        result = resp.value;
        break;
      }
      case "upload_files": {
        const tab = await resolveActiveTab(params.tabId);
        const resp = await sendTabMessageWithInject(tab.id, {
          cmd: "upload_files",
          selectors: params.selectors || [],
          files: params.files || [],
        });
        if (!resp || !resp.ok) {
          throw new Error((resp && resp.error) || "upload_files failed");
        }
        result = resp.value;
        break;
      }
      case "create_tab": {
        const created = await browser.tabs.create({
          url: params.url || "https://gemini.google.com/app",
          active: false,
        });
        result = { tabId: created.id };
        break;
      }
      case "close_tab": {
        if (typeof params.tabId === "number") {
          await browser.tabs.remove(params.tabId);
        }
        result = true;
        break;
      }
      case "ping": {
        const tab = await resolveActiveTab(params.tabId);
        result = { ok: true, tabId: tab.id, url: tab.url || "" };
        break;
      }
      default:
        throw new Error("Unknown bridge method: " + method);
    }
    if (activeWs && activeWs.readyState === WebSocket.OPEN) {
      activeWs.send(JSON.stringify({ id, ok: true, result }));
    }
  } catch (err) {
    if (activeWs && activeWs.readyState === WebSocket.OPEN) {
      activeWs.send(
        JSON.stringify({
          id,
          ok: false,
          error: String(err && err.message ? err.message : err),
        })
      );
    }
  }
}

function connect() {
  const port = DEFAULT_PORTS[portIdx % DEFAULT_PORTS.length];
  portIdx++;
  const tokenQuery = BRIDGE_TOKEN ? `?token=${encodeURIComponent(BRIDGE_TOKEN)}` : "";
  const wsUrl = `ws://127.0.0.1:${port}/ws/firefox-bridge${tokenQuery}`;
  let ws;
  try {
    ws = new WebSocket(wsUrl);
  } catch (_e) {
    setTimeout(connect, 1500);
    return;
  }
  ws.onopen = () => {
    activeWs = ws;
    ws.send(JSON.stringify({ type: "hello", browser: "firefox", version: "0.4.0" }));
  };
  ws.onmessage = (ev) => {
    try {
      const msg = JSON.parse(ev.data);
      if (msg && typeof msg.id === "number" && msg.method) {
        handleCommand(msg);
      }
    } catch (_e) {}
  };
  ws.onclose = () => {
    if (activeWs === ws) activeWs = null;
    setTimeout(connect, 1500);
  };
  ws.onerror = () => {
    try {
      ws.close();
    } catch (_e) {}
  };
}

connect();
