// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Opt-in live transport check. Inputs and diagnostics stay in private files.
use rmcp::{
    ClientLifecycleMode, ClientServiceExt,
    model::{CallToolRequest, CallToolRequestParams, ClientRequest},
    service::PeerRequestOptions,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::Value;
use std::{collections::HashMap, fs::OpenOptions, io::Write, time::Duration};

#[tokio::test]
#[ignore = "requires private EXOHARNESS_TEST_READONLY_MCP file and a live authorized service"]
async fn negotiated_readonly_call_preserves_the_live_protocol() {
    let path = std::env::var("EXOHARNESS_TEST_READONLY_MCP").expect("private test input required");
    let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut headers = HashMap::new();
    for (key, value) in value["headers"].as_object().unwrap() {
        let mut header = http::HeaderValue::from_str(value.as_str().unwrap()).unwrap();
        header.set_sensitive(true);
        headers.insert(
            http::HeaderName::from_bytes(key.as_bytes()).unwrap(),
            header,
        );
    }
    let mut config =
        StreamableHttpClientTransportConfig::with_uri(value["url"].as_str().unwrap().to_owned())
            .custom_headers(headers);
    config.reinit_on_expired_session = false;
    config.max_sse_event_size = 8 * 1024 * 1024;
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .unwrap();
    let transport = StreamableHttpClientTransport::with_client(http, config);
    let mut service =
        ().serve_with_lifecycle(transport, ClientLifecycleMode::Initialize)
            .await
            .unwrap();
    let tools = service.list_tools(None).await.unwrap();
    let name = value["tool"].as_str().unwrap();
    let live = tools.tools.iter().find(|tool| tool.name == name).unwrap();
    assert_eq!(
        serde_json::to_value(live).unwrap()["annotations"]["readOnlyHint"],
        true
    );
    let request = ClientRequest::CallToolRequest(CallToolRequest::new(
        CallToolRequestParams::new(name.to_owned())
            .with_arguments(value["arguments"].as_object().unwrap().clone()),
    ));
    let handle = service
        .peer()
        .send_request_with_option(
            request,
            PeerRequestOptions::with_timeout(Duration::from_secs(45)).reset_timeout_on_progress(),
        )
        .await
        .unwrap();
    let result = handle.await_response().await;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(format!("{path}.diagnostic")).unwrap();
    writeln!(file, "{result:?}").unwrap();
    assert!(
        result.is_ok(),
        "Live transport failed; details retained in the private diagnostic file"
    );
    service.close().await.unwrap();
}
