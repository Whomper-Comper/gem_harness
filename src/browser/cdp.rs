use anyhow::{Context, Result, anyhow};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

#[derive(Debug, Clone)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CdpTargetInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub target_type: String,
    pub url: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    pub ws_url: Option<String>,
}

pub struct CdpClient {
    next_id: AtomicU64,
    tx: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>,
    events_tx: broadcast::Sender<CdpEvent>,
    closed: Arc<AtomicBool>,
    io_handle: tokio::task::JoinHandle<()>,
}

impl Drop for CdpClient {
    fn drop(&mut self) {
        self.io_handle.abort();
    }
}

impl CdpClient {
    pub async fn connect(ws_url: &str) -> Result<Self> {
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(64 * 1024 * 1024);
        config.max_frame_size = Some(16 * 1024 * 1024);

        let (ws_stream, _) =
            tokio_tungstenite::connect_async_with_config(ws_url, Some(config), false)
                .await
                .with_context(|| format!("Failed to connect CDP WebSocket at {ws_url}"))?;

        let (mut ws_sink, mut ws_source) = ws_stream.split();
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (events_tx, _) = broadcast::channel::<CdpEvent>(256);
        let closed = Arc::new(AtomicBool::new(false));

        let pending_reader = pending.clone();
        let events_reader = events_tx.clone();
        let closed_reader = closed.clone();

        let io_handle = tokio::spawn(async move {
            let writer = tokio::spawn(async move {
                while let Some(payload) = rx.recv().await {
                    if ws_sink.send(Message::Text(payload.into())).await.is_err() {
                        break;
                    }
                }
            });

            while let Some(msg_res) = ws_source.next().await {
                let Ok(msg) = msg_res else {
                    break;
                };
                if let Message::Text(txt) = msg {
                    if let Ok(val) = serde_json::from_str::<Value>(txt.as_str()) {
                        if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                            let sender = pending_reader.lock().await.remove(&id);
                            if let Some(s) = sender {
                                if let Some(err) = val.get("error") {
                                    let msg = err
                                        .get("message")
                                        .and_then(|m| m.as_str())
                                        .unwrap_or("Unknown CDP error");
                                    let _ = s.send(Err(anyhow!("CDP error: {msg}")));
                                } else {
                                    let _ = s.send(Ok(val
                                        .get("result")
                                        .cloned()
                                        .unwrap_or(Value::Null)));
                                }
                            }
                        } else if let Some(method) = val.get("method").and_then(|v| v.as_str()) {
                            let params = val.get("params").cloned().unwrap_or(Value::Null);
                            let _ = events_reader.send(CdpEvent {
                                method: method.to_string(),
                                params,
                            });
                        }
                    }
                } else if matches!(msg, Message::Close(_)) {
                    break;
                }
            }

            writer.abort();
            closed_reader.store(true, Ordering::Release);
            let mut map = pending_reader.lock().await;
            for (_, waiter) in map.drain() {
                let _ = waiter.send(Err(anyhow!("CDP WebSocket connection closed")));
            }
        });

        Ok(Self {
            next_id: AtomicU64::new(1),
            tx,
            pending,
            events_tx,
            closed,
            io_handle,
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.io_handle.is_finished()
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<CdpEvent> {
        self.events_tx.subscribe()
    }

    pub async fn send_command(&self, method: &str, params: Value) -> Result<Value> {
        self.send_command_timeout(method, params, Duration::from_secs(30))
            .await
    }

    pub async fn send_command_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending.lock().await.insert(id, resp_tx);

        let payload = json!({
            "id": id,
            "method": method,
            "params": params,
        })
        .to_string();

        if self.tx.send(payload).is_err() {
            self.pending.lock().await.remove(&id);
            return Err(anyhow!("CDP writer channel closed"));
        }

        match tokio::time::timeout(timeout, resp_rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(anyhow!("CDP response channel dropped for {method}")),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(anyhow!("CDP command timed out: {method}"))
            }
        }
    }

    pub async fn enable_domains(&self) -> Result<()> {
        let _ = self.send_command("Page.enable", json!({})).await?;
        let _ = self.send_command("Runtime.enable", json!({})).await?;
        let _ = self.send_command("DOM.enable", json!({})).await?;
        Ok(())
    }

    pub async fn navigate(&self, url: &str) -> Result<()> {
        self.send_command("Page.navigate", json!({ "url": url }))
            .await?;
        Ok(())
    }

    pub async fn eval_js<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        let res = self
            .send_command(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "awaitPromise": true,
                    "returnByValue": true,
                }),
            )
            .await?;

        if let Some(exc) = res.get("exceptionDetails") {
            let desc = exc
                .pointer("/exception/description")
                .or_else(|| exc.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("JavaScript evaluation exception");
            return Err(anyhow!("JS exception: {desc}"));
        }

        let value = res.pointer("/result/value").cloned().unwrap_or(Value::Null);
        serde_json::from_value(value).context("Failed to deserialize JS eval result")
    }

    /// Sends text using CDP `Input.insertText` in chunks so large payloads insert smoothly
    /// into `contenteditable` editors without triggering premature Enter-to-send.
    pub async fn insert_text(&self, text: &str) -> Result<()> {
        let mut start = 0usize;
        let bytes = text.as_bytes();
        while start < bytes.len() {
            let mut end = (start + 4000).min(bytes.len());
            while end > start && !text.is_char_boundary(end) {
                end -= 1;
            }
            let chunk = &text[start..end];
            self.send_command("Input.insertText", json!({ "text": chunk }))
                .await?;
            start = end;
        }
        Ok(())
    }

    /// Dispatches a trusted CDP Enter keypress (`keyDown` + `keyUp`) for headless submit fallback.
    pub async fn dispatch_enter(&self) -> Result<()> {
        for event_type in ["keyDown", "keyUp"] {
            let mut params = json!({
                "type": event_type,
                "key": "Enter",
                "code": "Enter",
                "windowsVirtualKeyCode": 13,
                "nativeVirtualKeyCode": 13,
            });
            if event_type == "keyDown" {
                params["text"] = json!("\r");
                params["unmodifiedText"] = json!("\r");
            }
            self.send_command("Input.dispatchKeyEvent", params).await?;
        }
        Ok(())
    }

    pub async fn set_intercept_file_chooser(&self, enabled: bool) -> Result<()> {
        self.send_command(
            "Page.setInterceptFileChooserDialog",
            json!({ "enabled": enabled }),
        )
        .await?;
        Ok(())
    }

    pub async fn set_file_input_files(
        &self,
        files: &[String],
        backend_node_id: Option<i64>,
        node_id: Option<i64>,
    ) -> Result<()> {
        let mut params = json!({ "files": files });
        if let Some(bid) = backend_node_id {
            params["backendNodeId"] = json!(bid);
        } else if let Some(nid) = node_id {
            params["nodeId"] = json!(nid);
        } else {
            return Err(anyhow!(
                "Either backend_node_id or node_id must be provided"
            ));
        }
        self.send_command("DOM.setFileInputFiles", params).await?;
        Ok(())
    }

    pub async fn find_file_input_node_id(&self, selector: &str) -> Result<Option<i64>> {
        let doc = self
            .send_command("DOM.getDocument", json!({ "depth": -1, "pierce": true }))
            .await?;
        let Some(root_id) = doc.pointer("/root/nodeId").and_then(|v| v.as_i64()) else {
            return Ok(None);
        };
        let q = self
            .send_command(
                "DOM.querySelector",
                json!({ "nodeId": root_id, "selector": selector }),
            )
            .await?;
        let node_id = q.get("nodeId").and_then(|v| v.as_i64()).unwrap_or(0);
        if node_id > 0 {
            Ok(Some(node_id))
        } else {
            Ok(None)
        }
    }

    pub async fn close_browser(&self) {
        let _ = self
            .send_command_timeout("Browser.close", json!({}), Duration::from_secs(3))
            .await;
    }
}

/// Minimal localhost HTTP/1.1 GET helper for Chrome's `/json/list` discovery endpoint.
pub async fn list_cdp_targets(port: u16) -> Result<Vec<CdpTargetInfo>> {
    let raw = http_request_localhost(port, "GET", "/json/list").await?;
    let targets: Vec<CdpTargetInfo> =
        serde_json::from_str(&raw).context("Failed to parse /json/list JSON")?;
    Ok(targets)
}

/// Opens a new secondary browser tab in the running Chrome instance via CDP `/json/new`.
pub async fn create_cdp_target(port: u16, url: &str) -> Result<CdpTargetInfo> {
    let path = if url.trim().is_empty() {
        "/json/new".to_string()
    } else {
        format!("/json/new?{}", url.trim())
    };
    let raw = match http_request_localhost(port, "PUT", &path).await {
        Ok(r) if r.trim_start().starts_with('{') => r,
        _ => http_request_localhost(port, "GET", &path).await?,
    };
    let target: CdpTargetInfo =
        serde_json::from_str(&raw).context("Failed to parse /json/new JSON")?;
    Ok(target)
}

/// Closes a secondary browser tab by target ID via CDP `/json/close/<id>`.
pub async fn close_cdp_target(port: u16, target_id: &str) -> Result<()> {
    let path = format!("/json/close/{target_id}");
    let _ = http_request_localhost(port, "GET", &path).await;
    Ok(())
}

async fn http_request_localhost(port: u16, method: &str, path: &str) -> Result<String> {
    let mut stream = tokio::time::timeout(
        Duration::from_secs(2),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .context("Timed out connecting to CDP HTTP endpoint")??;

    let req =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await?;

    // Chrome's DevTools HTTP server often keeps HTTP/1.1 sockets open even when
    // `Connection: close` is sent, so read headers first and respect Content-Length.
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);

    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            return Err(anyhow!("Timed out reading CDP HTTP headers"));
        }
        let n = tokio::time::timeout(rem, stream.read(&mut tmp))
            .await
            .context("Timed out reading CDP HTTP headers")??;
        if n == 0 {
            return Err(anyhow!("EOF before CDP HTTP headers completed"));
        }
        buf.extend_from_slice(&tmp[..n]);
    };

    let headers_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let body_start = header_end + 4;

    let content_length = headers_str.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("content-length") {
            v.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    let is_chunked = headers_str
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");

    if let Some(len) = content_length {
        while buf.len() < body_start + len {
            let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
            if rem.is_zero() {
                return Err(anyhow!("Timed out reading CDP HTTP body"));
            }
            let n = tokio::time::timeout(rem, stream.read(&mut tmp))
                .await
                .context("Timed out reading CDP HTTP body")??;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let end = (body_start + len).min(buf.len());
        return Ok(String::from_utf8_lossy(&buf[body_start..end]).into_owned());
    }

    // Chunked or close-delimited body
    loop {
        if is_chunked && buf[body_start..].windows(5).any(|w| w == b"0\r\n\r\n") {
            break;
        }
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            break;
        }
        match tokio::time::timeout(rem, stream.read(&mut tmp)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => buf.extend_from_slice(&tmp[..n]),
            _ => break,
        }
    }

    let body = String::from_utf8_lossy(&buf[body_start..]);
    if is_chunked {
        Ok(decode_chunked_body(&body))
    } else {
        Ok(body.into_owned())
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn decode_chunked_body(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some((size_line, after)) = rest.split_once("\r\n") {
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        if len == 0 {
            break;
        }
        if after.len() < len {
            out.push_str(after);
            break;
        }
        out.push_str(&after[..len]);
        rest = after[len..].strip_prefix("\r\n").unwrap_or(&after[len..]);
    }
    out
}
