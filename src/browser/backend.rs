use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Unified async browser driver interface for Firefox (real profile + local WebExtension bridge).
pub trait BrowserBackend: Send + Sync {
    fn engine_name(&self) -> &'static str;
    fn is_closed(&self) -> bool;
    fn navigate<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<()>>;
    fn call_bridge<'a>(&'a self, method: &'a str, args: Vec<Value>)
    -> BoxFuture<'a, Result<Value>>;
    fn insert_text<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<()>>;
    fn dispatch_enter<'a>(&'a self) -> BoxFuture<'a, Result<()>>;
    fn upload_files<'a>(
        &'a self,
        selectors: &'a [String],
        files: &'a [String],
    ) -> BoxFuture<'a, Result<bool>>;
    fn close_browser<'a>(&'a self) -> BoxFuture<'a, ()>;
}

pub async fn call_bridge_typed<T: DeserializeOwned>(
    backend: &dyn BrowserBackend,
    method: &str,
    args: Vec<Value>,
) -> Result<T> {
    let value = backend.call_bridge(method, args).await?;
    serde_json::from_value(value).context("Failed to deserialize bridge call result")
}
