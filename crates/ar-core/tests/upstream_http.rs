#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 上游 HTTP 层的集成测试：代理转发、三层超时、错误归一、模型列表拉取与连通性测试。

mod support;

use std::time::Duration;

use ar_core::config::{Endpoint, ProxyConfig, Vendor};
use ar_core::protocol::Protocol;
use ar_core::upstream::client::build_client;
use ar_core::upstream::models::{fetch_models, FetchError};
use ar_core::upstream::probe::{probe, ProbeOutcome};
use ar_core::upstream::transport::{self, Timeouts, TransportErrorKind};
use serde_json::json;
use support::mock_proxy::MockProxy;
use support::mock_upstream::{MockUpstream, SseFrame, Step};

fn vendor(protocol: Protocol, base_url: &str, proxy: ProxyConfig) -> Vendor {
    let mut vendor = Vendor::new("测试厂商", "sk-test-key");
    vendor.endpoints = vec![Endpoint { protocol, base_url: base_url.to_owned() }];
    vendor.proxy = proxy;
    vendor
}

/// 拿一个当前没人监听的本地端口。
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定");
    let port = listener.local_addr().expect("地址").port();
    drop(listener);
    port
}

fn fast() -> Timeouts {
    Timeouts::for_test(2000, 2000, None)
}

/// 连接被拒绝在部分系统上要等上几秒才返回，连接类测试给足首字节时间。
fn patient() -> Timeouts {
    Timeouts::for_test(8000, 2000, None)
}

// ---------- 4.1 每厂商 HTTP 客户端与代理 ----------

#[tokio::test]
async fn custom_proxy_forwards_requests_and_direct_bypasses_it() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::ok(json!({ "data": [{ "id": "m1" }] })));
    let proxy = MockProxy::start().await;

    // 自定义代理：请求经本地测试代理到达模拟上游。
    let proxied = vendor(
        Protocol::ChatCompletions,
        &mock.url("/v1"),
        ProxyConfig::Custom { url: proxy.url() },
    );
    let client = build_client(&proxied).expect("构建客户端");
    assert!(client.has_proxy);
    let response =
        transport::send(client.client.get(mock.url("/v1/models")), &fast(), client.has_proxy)
            .await
            .expect("经代理请求成功");
    assert_eq!(response.status, 200);
    let _ = response.read_to_end(1 << 20).await.expect("读体");
    assert!(proxy.hits() >= 1, "请求经过代理");
    assert_eq!(mock.requests().len(), 1);

    // 直连：不经代理。
    let before = proxy.hits();
    let direct = vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct);
    let client = build_client(&direct).expect("构建客户端");
    assert!(!client.has_proxy);
    let response =
        transport::send(client.client.get(mock.url("/v1/models")), &fast(), client.has_proxy)
            .await
            .expect("直连请求成功");
    assert_eq!(response.status, 200);
    let _ = response.read_to_end(1 << 20).await.expect("读体");
    assert_eq!(proxy.hits(), before, "直连不经过代理");
    assert_eq!(mock.requests().len(), 2);
}

#[tokio::test]
async fn client_rebuilds_when_proxy_changes() {
    let registry = ar_core::upstream::client::ClientRegistry::new();
    let mut vendor =
        vendor(Protocol::ChatCompletions, "https://api.example.com/v1", ProxyConfig::Direct);
    let first = registry.client_for(&vendor).expect("构建");
    let same = registry.client_for(&vendor).expect("复用");
    assert!(std::sync::Arc::ptr_eq(&first, &same));
    vendor.proxy = ProxyConfig::Custom { url: "http://127.0.0.1:7890".to_owned() };
    let rebuilt = registry.client_for(&vendor).expect("重建");
    assert!(!std::sync::Arc::ptr_eq(&first, &rebuilt));
    assert!(rebuilt.has_proxy);
}

// ---------- 4.3 传输层 ----------

#[tokio::test]
async fn first_byte_timeout() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/slow", Step::ok(json!({ "ok": true })).after(Duration::from_millis(400)));
    let client =
        build_client(&vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct))
            .expect("构建");
    let timeouts = Timeouts::for_test(60, 2000, None);
    let error =
        match transport::send(client.client.get(mock.url("/v1/slow")), &timeouts, false).await {
            Ok(_) => panic!("应触发首字节超时"),
            Err(error) => error,
        };
    assert_eq!(error.kind, TransportErrorKind::FirstByteTimeout);
    assert!(error.is_timeout());
}

#[tokio::test]
async fn idle_timeout_while_streaming() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/stall", Step::Stall);
    let client =
        build_client(&vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct))
            .expect("构建");
    let timeouts = Timeouts::for_test(2000, 80, None);
    let response = transport::send(client.client.get(mock.url("/v1/stall")), &timeouts, false)
        .await
        .expect("响应头立即到达");
    assert_eq!(response.status, 200);
    let error = response.read_to_end(1 << 20).await.expect_err("应触发空闲超时");
    assert_eq!(error.kind, TransportErrorKind::IdleTimeout);
}

#[tokio::test]
async fn total_timeout_cuts_a_slow_stream() {
    let mock = MockUpstream::start().await;
    let frame = |i: usize| {
        SseFrame::event("delta", format!("{{\"i\":{i}}}")).after(Duration::from_millis(40))
    };
    mock.always(
        "/v1/sse",
        Step::sse(vec![
            frame(0),
            frame(1),
            frame(2),
            frame(3),
            frame(4),
            frame(5),
            frame(6),
            frame(7),
        ]),
    );
    let client =
        build_client(&vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct))
            .expect("构建");
    let timeouts = Timeouts::for_test(500, 500, Some(120));
    let mut response = transport::send(client.client.get(mock.url("/v1/sse")), &timeouts, false)
        .await
        .expect("响应头到达");
    let mut chunks = 0;
    let error = loop {
        match response.body.next().await {
            Some(Ok(_)) => chunks += 1,
            Some(Err(error)) => break error,
            None => panic!("流应在总超时前被切断"),
        }
    };
    assert_eq!(error.kind, TransportErrorKind::TotalTimeout, "已读到 {chunks} 段");
}

#[tokio::test]
async fn stream_chunks_arrive_incrementally() {
    let mock = MockUpstream::start().await;
    let frame = |i: usize| {
        SseFrame::event("delta", format!("{{\"i\":{i}}}")).after(Duration::from_millis(10))
    };
    mock.always("/v1/sse", Step::sse(vec![frame(0), frame(1), frame(2)]));
    let client =
        build_client(&vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct))
            .expect("构建");
    let mut response = transport::send(client.client.get(mock.url("/v1/sse")), &fast(), false)
        .await
        .expect("响应头到达");
    let mut chunks = Vec::new();
    while let Some(chunk) = response.body.next().await {
        chunks.push(chunk.expect("读块").to_vec());
    }
    let text: String =
        chunks.iter().flat_map(|chunk| chunk.iter().copied()).map(char::from).collect();
    assert!(text.contains("\"i\":0") && text.contains("\"i\":2"), "{text}");
    assert!(chunks.len() >= 3, "分块到达（{} 块）", chunks.len());
}

#[tokio::test]
async fn upstream_disconnect_mid_stream_is_reset() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/hang", Step::Hang { duration: Duration::from_millis(40) });
    let client =
        build_client(&vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct))
            .expect("构建");
    let response = transport::send(client.client.get(mock.url("/v1/hang")), &fast(), false)
        .await
        .expect("响应头到达");
    let error = response.read_to_end(1 << 20).await.expect_err("连接中断应报错");
    assert_eq!(error.kind, TransportErrorKind::Reset, "{error}");
}

#[tokio::test]
async fn connect_failure_and_proxy_failure_are_distinguished() {
    let port = closed_port();
    let unreachable = format!("http://127.0.0.1:{port}/v1/models");
    let client = build_client(&vendor(
        Protocol::ChatCompletions,
        "http://127.0.0.1/v1",
        ProxyConfig::Direct,
    ))
    .expect("构建");
    let error = match transport::send(client.client.get(&unreachable), &patient(), false).await {
        Ok(_) => panic!("连接应失败"),
        Err(error) => error,
    };
    assert_eq!(error.kind, TransportErrorKind::Connect);
    assert!(!error.via_proxy, "直连失败的 via_proxy 应为 false");

    // 经一个没人监听的代理访问可达地址：连接失败且标记经代理。
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::ok(json!({})));
    let vendor = vendor(
        Protocol::ChatCompletions,
        &mock.url("/v1"),
        ProxyConfig::Custom { url: format!("http://127.0.0.1:{port}") },
    );
    let client = build_client(&vendor).expect("构建");
    let error = match transport::send(
        client.client.get(mock.url("/v1/models")),
        &patient(),
        client.has_proxy,
    )
    .await
    {
        Ok(_) => panic!("代理不可用时应失败"),
        Err(error) => error,
    };
    assert_eq!(error.kind, TransportErrorKind::Connect);
    assert!(error.via_proxy || error.detail.to_ascii_lowercase().contains("proxy"), "{error}");
}

#[tokio::test]
async fn tls_handshake_against_plain_http_is_a_tls_error() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::ok(json!({})));
    let url = format!("https://{}/v1/models", mock.addr());
    let client = build_client(&vendor(
        Protocol::ChatCompletions,
        "https://127.0.0.1/v1",
        ProxyConfig::Direct,
    ))
    .expect("构建");
    let error = match transport::send(client.client.get(&url), &fast(), false).await {
        Ok(_) => panic!("TLS 握手对纯 HTTP 服务应失败"),
        Err(error) => error,
    };
    assert_eq!(error.kind, TransportErrorKind::Tls, "{error}");
}

// ---------- 4.4 按协议的模型列表拉取 ----------

#[tokio::test]
async fn fetches_openai_style_models_with_bad_entries() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/v1/models",
        Step::ok(json!({
            "object": "list",
            "data": [
                { "id": "gpt-5", "object": "model" },
                { "id": "text-embedding-3-small", "object": "model" },
                { "object": "model" }
            ]
        })),
    );
    let vendor = vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct);
    let client = build_client(&vendor).expect("构建");
    let outcome =
        fetch_models(&client, &vendor, &vendor.endpoints[0], &fast()).await.expect("拉取");
    assert_eq!(outcome.models.len(), 2);
    assert_eq!(outcome.skipped, 1, "缺 id 的条目被跳过并计数");
    assert!(!outcome.models[1].is_chat, "向量模型标为非对话");
    let request = &mock.requests()[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.path, "/v1/models");
    assert_eq!(request.header("authorization"), Some("Bearer sk-test-key"));
}

#[tokio::test]
async fn fetches_anthropic_style_models_with_pagination() {
    let mock = MockUpstream::start().await;
    mock.enqueue(
        "/v1/models",
        [
            Step::ok(json!({
                "data": [{ "id": "claude-a" }, { "id": "claude-b" }, { "type": "model" }],
                "has_more": true,
                "last_id": "claude-b"
            })),
            Step::ok(json!({
                "data": [{ "id": "claude-c" }],
                "has_more": false,
                "last_id": "claude-c"
            })),
        ],
    );
    let vendor = vendor(Protocol::Messages, &mock.url("/v1"), ProxyConfig::Direct);
    let client = build_client(&vendor).expect("构建");
    let outcome =
        fetch_models(&client, &vendor, &vendor.endpoints[0], &fast()).await.expect("拉取");
    assert_eq!(
        outcome.models.iter().map(|m| m.model_id.as_str()).collect::<Vec<_>>(),
        vec!["claude-a", "claude-b", "claude-c"]
    );
    assert_eq!(outcome.skipped, 1);
    let requests = mock.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].header("x-api-key"), Some("sk-test-key"));
    assert_eq!(requests[0].header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(requests[0].header("authorization"), None);
    assert!(requests[0].query.as_deref().unwrap_or_default().contains("limit=1000"));
    assert!(requests[1].query.as_deref().unwrap_or_default().contains("after_id=claude-b"));
}

#[tokio::test]
async fn bearer_auth_quirk_sends_authorization_instead_of_x_api_key() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::ok(json!({ "data": [], "has_more": false })));
    let mut vendor = vendor(Protocol::Messages, &mock.url("/v1"), ProxyConfig::Direct);
    vendor.quirks.bearer_auth = true;
    let client = build_client(&vendor).expect("构建");
    fetch_models(&client, &vendor, &vendor.endpoints[0], &fast()).await.expect("拉取");
    let request = &mock.requests()[0];
    assert_eq!(request.header("authorization"), Some("Bearer sk-test-key"));
    assert_eq!(request.header("x-api-key"), None);
}

#[tokio::test]
async fn model_list_http_error_is_reported() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::error(401, "invalid api key", "invalid_api_key"));
    let vendor = vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct);
    let client = build_client(&vendor).expect("构建");
    match fetch_models(&client, &vendor, &vendor.endpoints[0], &fast()).await {
        Err(FetchError::Http { status, detail }) => {
            assert_eq!(status, 401);
            assert!(detail.contains("invalid api key"));
        }
        other => panic!("应是 HTTP 错误: {other:?}"),
    }
}

// ---------- 4.6 连通性测试 ----------

#[tokio::test]
async fn probe_reports_success_with_timing() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::ok(json!({ "data": [{ "id": "m1" }, { "id": "m2" }] })));
    let vendor = vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct);
    let client = build_client(&vendor).expect("构建");
    match probe(&client, &vendor, &fast()).await {
        ProbeOutcome::Ok { models, .. } => assert_eq!(models, Some(2)),
        other => panic!("应成功: {other:?}"),
    }
    assert_eq!(mock.requests().len(), 1, "只请求模型列表，不消耗模型额度");
}

#[tokio::test]
async fn probe_reports_invalid_key() {
    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::error(401, "invalid api key", "invalid_api_key"));
    let vendor = vendor(Protocol::ChatCompletions, &mock.url("/v1"), ProxyConfig::Direct);
    let client = build_client(&vendor).expect("构建");
    assert!(matches!(
        probe(&client, &vendor, &fast()).await,
        ProbeOutcome::InvalidKey { status: 401, .. }
    ));
}

#[tokio::test]
async fn probe_reports_unreachable_and_proxy_failure() {
    let port = closed_port();
    let vendor_direct = vendor(
        Protocol::ChatCompletions,
        &format!("http://127.0.0.1:{port}/v1"),
        ProxyConfig::Direct,
    );
    let client = build_client(&vendor_direct).expect("构建");
    assert!(matches!(
        probe(&client, &vendor_direct, &patient()).await,
        ProbeOutcome::Unreachable { .. }
    ));

    let mock = MockUpstream::start().await;
    mock.always("/v1/models", Step::ok(json!({ "data": [] })));
    let proxied = vendor(
        Protocol::ChatCompletions,
        &mock.url("/v1"),
        ProxyConfig::Custom { url: format!("http://127.0.0.1:{port}") },
    );
    let client = build_client(&proxied).expect("构建");
    let outcome = probe(&client, &proxied, &patient()).await;
    assert!(
        matches!(outcome, ProbeOutcome::ProxyFailed { .. }),
        "代理连不上应是 ProxyFailed: {outcome:?}"
    );
}

#[tokio::test]
async fn probe_tries_next_endpoint_when_one_is_missing() {
    let mock = MockUpstream::start().await;
    mock.enqueue("/v1/models", [Step::error(404, "not found", "not_found")]);
    mock.always(
        "/anthropic/v1/models",
        Step::ok(json!({ "data": [{ "id": "c1" }], "has_more": false })),
    );
    let mut vendor = Vendor::new("双协议", "sk-test-key");
    vendor.endpoints = vec![
        Endpoint { protocol: Protocol::ChatCompletions, base_url: mock.url("/v1") },
        Endpoint { protocol: Protocol::Messages, base_url: mock.url("/anthropic/v1") },
    ];
    let client = build_client(&vendor).expect("构建");
    match probe(&client, &vendor, &fast()).await {
        ProbeOutcome::Ok { models, .. } => assert_eq!(models, Some(1)),
        other => panic!("第二个端点应成功: {other:?}"),
    }
}
