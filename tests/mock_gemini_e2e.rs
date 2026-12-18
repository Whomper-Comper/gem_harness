use gemini_harness::browser::backend::{BrowserBackend, call_bridge_typed};
use gemini_harness::browser::firefox_ext::{FirefoxExtBackend, FirefoxExtHub};
use serde_json::json;

#[tokio::test]
async fn firefox_ext_bridge_subagent_tab_lifecycle() {
    let hub = FirefoxExtHub::new();
    let (mut rx, pending, _closed) = hub.register_connection().await;

    let responder = tokio::spawn(async move {
        let mut methods = Vec::new();
        while let Some(raw) = rx.recv().await {
            let req: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let id = req["id"].as_u64().unwrap();
            let method = req["method"].as_str().unwrap().to_string();
            methods.push(method.clone());
            let result = match method.as_str() {
                "create_tab" => json!({ "tabId": 42 }),
                "bridge_call" => {
                    assert_eq!(req["params"]["tabId"], json!(42));
                    assert_eq!(req["params"]["method"], json!("inspectState"));
                    json!({ "ok": true })
                }
                "close_tab" => json!(true),
                _ => json!(true),
            };
            let resp = json!({ "id": id, "ok": true, "result": result }).to_string();
            FirefoxExtHub::handle_incoming_message(&pending, &resp).await;
            if method == "close_tab" {
                break;
            }
        }
        methods
    });

    let tab_id = hub
        .create_tab("https://gemini.google.com/app")
        .await
        .unwrap();
    assert_eq!(tab_id, 42);
    let backend = FirefoxExtBackend::new(hub.clone(), Some(tab_id));
    let res: serde_json::Value = call_bridge_typed(&backend, "inspectState", vec![])
        .await
        .unwrap();
    assert_eq!(res["ok"], json!(true));
    backend.close_browser().await;

    let methods = responder.await.unwrap();
    assert_eq!(methods, vec!["create_tab", "bridge_call", "close_tab"]);
}
