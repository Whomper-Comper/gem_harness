use crate::browser::backend::BrowserBackend;
use crate::browser::cdp::CdpClient;
use anyhow::Result;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub struct CdpBackend {
    client: CdpClient,
}

impl CdpBackend {
    pub fn new(client: CdpClient) -> Self {
        Self { client }
    }
}

impl BrowserBackend for CdpBackend {
    fn engine_name(&self) -> &'static str {
        "chrome"
    }

    fn is_closed(&self) -> bool {
        self.client.is_closed()
    }

    fn navigate<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.client.navigate(url).await })
    }

    fn eval_js_value<'a>(&'a self, expression: &'a str) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { self.client.eval_js::<Value>(expression).await })
    }

    fn install_preload_script<'a>(&'a self, script: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let _ = self
                .client
                .send_command(
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({ "source": script }),
                )
                .await?;
            Ok(())
        })
    }

    fn insert_text<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.client.insert_text(text).await })
    }

    fn dispatch_enter<'a>(&'a self) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.client.dispatch_enter().await })
    }

    fn upload_files<'a>(
        &'a self,
        selectors: &'a [String],
        files: &'a [String],
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            // 1. Fast path: try direct DOM <input type="file"> first if already mounted
            let has_direct: bool = self
                .client
                .eval_js("window.__geminiHarnessBridge.hasDirectFileInput()")
                .await
                .unwrap_or(false);
            if has_direct {
                for sel in selectors {
                    if let Some(node_id) = self.client.find_file_input_node_id(sel).await? {
                        self.client
                            .set_file_input_files(files, None, Some(node_id))
                            .await?;
                        return Ok(true);
                    }
                }
            }

            // 2. Fallback: file chooser dialog interception (matches Gemini's lazy '+' menu)
            let mut uploaded = false;
            let mut events = self.client.subscribe_events();
            let _ = self.client.set_intercept_file_chooser(true).await;

            let trigger_res: String = self
                .client
                .eval_js("window.__geminiHarnessBridge.triggerUploadDialog()")
                .await
                .unwrap_or_else(|_| "not_found".to_string());

            if trigger_res == "trigger_clicked" || trigger_res == "menu_clicked" {
                let deadline = Instant::now() + Duration::from_millis(2500);
                while Instant::now() < deadline {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    match tokio::time::timeout(remaining, events.recv()).await {
                        Ok(Ok(ev)) if ev.method == "Page.fileChooserOpened" => {
                            let backend_node_id =
                                ev.params.get("backendNodeId").and_then(|v| v.as_i64());
                            if let Some(bid) = backend_node_id {
                                self.client
                                    .set_file_input_files(files, Some(bid), None)
                                    .await?;
                                uploaded = true;
                            }
                            break;
                        }
                        Ok(Ok(_)) => continue,
                        _ => break,
                    }
                }
            }

            let _ = self.client.set_intercept_file_chooser(false).await;

            // 3. Final fallback: direct DOM <input type="file"> (may have mounted after '+' click)
            if !uploaded {
                for sel in selectors {
                    if let Some(node_id) = self.client.find_file_input_node_id(sel).await? {
                        self.client
                            .set_file_input_files(files, None, Some(node_id))
                            .await?;
                        uploaded = true;
                        break;
                    }
                }
            }
            Ok(uploaded)
        })
    }

    fn close_browser<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.client.close_browser().await;
        })
    }
}
