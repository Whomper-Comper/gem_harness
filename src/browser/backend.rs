use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Unified async browser driver interface supporting Chrome CDP and Firefox WebDriver BiDi.
pub trait BrowserBackend: Send + Sync {
    fn engine_name(&self) -> &'static str;
    fn is_closed(&self) -> bool;
    fn navigate<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<()>>;
    fn eval_js_value<'a>(&'a self, expression: &'a str) -> BoxFuture<'a, Result<Value>>;
    fn install_preload_script<'a>(&'a self, script: &'a str) -> BoxFuture<'a, Result<()>>;
    fn insert_text<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<()>>;
    fn dispatch_enter<'a>(&'a self) -> BoxFuture<'a, Result<()>>;
    fn upload_files<'a>(
        &'a self,
        selectors: &'a [String],
        files: &'a [String],
    ) -> BoxFuture<'a, Result<bool>>;
    fn close_browser<'a>(&'a self) -> BoxFuture<'a, ()>;
}

pub async fn eval_js<T: DeserializeOwned>(
    backend: &dyn BrowserBackend,
    expression: &str,
) -> Result<T> {
    let value = backend.eval_js_value(expression).await?;
    serde_json::from_value(value).context("Failed to deserialize JS eval result")
}
