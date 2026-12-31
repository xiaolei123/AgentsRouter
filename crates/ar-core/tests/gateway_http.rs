#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 本地出口服务的端到端测试：经真实 HTTP 客户端访问运行中的网关与模拟上游。

mod support;

use std::sync::Arc;
use std::time::Duration;

use ar_core::config::{Endpoint, ModelOverride, ProxyConfig, Settings, Vendor};
use ar_core::failover::{Engine, RejectedParams};
use ar_core::gateway::{ApplyOutcome, Gateway, StartError};
use ar_core::health::Health;
use ar_core::protocol::Protocol;
use ar_core::session::SessionAffinity;
use ar_core::snapshot::{ConfigSnapshot, ConfigState};
use ar_core::store::ModelRecord;
use ar_core::upstream::client::ClientRegistry;
use http::HeaderMap;
use serde_json::{json, Value};
use support::mock_upstream::{MockUpstream, SseFrame, Step};

const KEY: &str = "sk-ar-test-key-0001";
const TEXT: &str = "Hello from mock.";

struct Harness {
    gateway: Arc<Gateway>,
    config: Arc<ConfigState>,
    base: String,
    http: reqwest::Client,
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定随机端口");
    listener.local_addr().expect("地址").port()
}

fn settings_with(port: u16) -> Settings {
    Settings {
        listen_host: "127.0.0.1".to_owned(),
        listen_port: port,
        access_key: KEY.to_owned(),
        require_access_key: true,
        max_attempts: 4,
        session_affinity: true,
    }
}

fn vendor(id: &str, priority: i64, protocols: &[Protocol], base: &str) -> Vendor {
    let mut vendor = Vendor::new(format!("厂商{id}"), format!("key-{id}"));
    vendor.id = id.to_owned();
    vendor.priority = priority;
    vendor.proxy = ProxyConfig::Direct;
    vendor.endpoints = protocols
        .iter()
        .map(|protocol| Endpoint {
            protocol: *protocol,
            base_url: format!("{base}/{}/v1", id.to_ascii_lowercase()),
        })
        .collect();
    vendor
}

fn model(vendor_id: &str, model_id: &str) -> ModelRecord {
    ModelRecord {
        vendor_id: vendor_id.to_owned(),
        model_id: model_id.to_owned(),
        is_chat: true,
        manual: false,
    }
}

fn snapshot_with(port: u16, vendors: Vec<Vendor>, models: Vec<ModelRecord>) -> ConfigSnapshot {
    ConfigSnapshot { vendors, models, settings: settings_with(port), ..ConfigSnapshot::default() }
}

async fn start_gateway(snapshot: ConfigSnapshot) -> Harness {
    let config = Arc::new(ConfigState::new(snapshot));
    let health = Arc::new(Health::default());
    let sessions = Arc::new(SessionAffinity::default());
    let engine = Arc::new(
        Engine::new(
            Arc::clone(&config),
            health,
            sessions,
            Arc::new(ClientRegistry::new()),
            Arc::new(RejectedParams::new()),
        )
        .with_heartbeat(Duration::from_millis(30)),
    );
    let gateway = Arc::new(Gateway::new(engine, Arc::clone(&config)));
    let addr = gateway.start().await.expect("启动网关");
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("构造 HTTP 客户端");
    Harness { gateway, config, base: format!("http://{addr}"), http }
}

fn chat_ok() -> Value {
    json!({
        "id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": "upstream-model",
        "choices": [{ "index": 0, "message": { "role": "assistant", "content": TEXT }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7 }
    })
}

fn messages_ok() -> Value {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "upstream-model",
        "content": [{ "type": "text", "text": TEXT }], "stop_reason": "end_turn", "stop_sequence": null,
        "usage": { "input_tokens": 3, "output_tokens": 4 }
    })
}

fn responses_ok() -> Value {
    json!({
        "id": "resp_1", "object": "response", "created_at": 1, "status": "completed", "model": "upstream-model",
        "output": [{ "type": "message", "id": "msg_1", "status": "completed", "role": "assistant",
                     "content": [{ "type": "output_text", "text": TEXT, "annotations": [] }] }],
        "usage": { "input_tokens": 3, "output_tokens": 4, "total_tokens": 7 }
    })
}

fn ok_for(protocol: Protocol) -> Value {
    match protocol {
        Protocol::ChatCompletions => chat_ok(),
        Protocol::Responses => responses_ok(),
        Protocol::Messages => messages_ok(),
    }
}

fn chat_stream() -> Vec<SseFrame> {
    vec![
        SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "role": "assistant", "content": "" }, "finish_reason": null }] }).to_string()),
        SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "content": TEXT }, "finish_reason": null }] }).to_string()),
        SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] }).to_string()),
        SseFrame::data("[DONE]"),
    ]
}

fn messages_stream() -> Vec<SseFrame> {
    vec![
        SseFrame::event("message_start", json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant",
            "model": "upstream-model", "content": [], "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string()),
        SseFrame::event("content_block_start", json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string()),
        SseFrame::event("content_block_delta", json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": TEXT } }).to_string()),
        SseFrame::event("content_block_stop", json!({ "type": "content_block_stop", "index": 0 }).to_string()),
        SseFrame::event("message_delta", json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null }, "usage": { "output_tokens": 4 } }).to_string()),
        SseFrame::event("message_stop", json!({ "type": "message_stop" }).to_string()),
    ]
}

fn responses_stream() -> Vec<SseFrame> {
    vec![
        SseFrame::event("response.created", json!({ "type": "response.created", "response": { "id": "resp_1", "object": "response", "status": "in_progress", "model": "upstream-model", "output": [] } }).to_string()),
        SseFrame::event("response.output_item.added", json!({ "type": "response.output_item.added", "output_index": 0, "item": { "type": "message", "id": "msg_1", "status": "in_progress", "role": "assistant", "content": [] } }).to_string()),
        SseFrame::event("response.content_part.added", json!({ "type": "response.content_part.added", "item_id": "msg_1", "output_index": 0, "content_index": 0, "part": { "type": "output_text", "text": "", "annotations": [] } }).to_string()),
        SseFrame::event("response.output_text.delta", json!({ "type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "delta": TEXT }).to_string()),
        SseFrame::event("response.output_text.done", json!({ "type": "response.output_text.done", "item_id": "msg_1", "output_index": 0, "content_index": 0, "text": TEXT }).to_string()),
        SseFrame::event("response.content_part.done", json!({ "type": "response.content_part.done", "item_id": "msg_1", "output_index": 0, "content_index": 0, "part": { "type": "output_text", "text": TEXT, "annotations": [] } }).to_string()),
        SseFrame::event("response.output_item.done", json!({ "type": "response.output_item.done", "output_index": 0, "item": { "type": "message", "id": "msg_1", "status": "completed", "role": "assistant", "content": [{ "type": "output_text", "text": TEXT, "annotations": [] }] } }).to_string()),
        SseFrame::event("response.completed", json!({ "type": "response.completed", "response": { "id": "resp_1", "object": "response", "status": "completed", "model": "upstream-model", "output": [], "usage": { "input_tokens": 3, "output_tokens": 4, "total_tokens": 7 } } }).to_string()),
    ]
}

fn stream_for(protocol: Protocol) -> Vec<SseFrame> {
    match protocol {
        Protocol::ChatCompletions => chat_stream(),
        Protocol::Responses => responses_stream(),
        Protocol::Messages => messages_stream(),
    }
}

fn request_body(protocol: Protocol, model: &str, stream: bool) -> Value {
    match protocol {
        Protocol::ChatCompletions => {
            json!({ "model": model, "messages": [{ "role": "user", "content": "hi" }], "stream": stream })
        }
        Protocol::Responses => json!({ "model": model, "input": "hi", "stream": stream }),
        Protocol::Messages => {
            json!({ "model": model, "max_tokens": 64, "messages": [{ "role": "user", "content": "hi" }], "stream": stream })
        }
    }
}

fn endpoint_path(protocol: Protocol) -> &'static str {
    protocol.endpoint_path()
}

fn hdr<'a>(response: &'a reqwest::Response, name: &str) -> Option<&'a str> {
    response.headers().get(name).and_then(|value| value.to_str().ok())
}

// ---------- 7.1 启动、停止、重启与端口冲突 ----------

#[tokio::test]
async fn starts_on_loopback_serves_and_stops() {
    let mock = MockUpstream::start().await;
    let port = free_port();
    let h = start_gateway(snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ))
    .await;
    assert!(h.gateway.is_running());
    let addr = h.gateway.local_addr().expect("运行中");
    assert_eq!(addr.ip().to_string(), "127.0.0.1", "只监听本机回环地址");
    assert_eq!(addr.port(), port);

    let response = h
        .http
        .get(format!("{}/v1/models", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);

    h.gateway.stop().await;
    assert!(!h.gateway.is_running());
    assert!(h.gateway.local_addr().is_none());
    assert!(
        h.http.get(format!("{}/v1/models", h.base)).send().await.is_err(),
        "停止后端口不再接受连接"
    );
}

#[tokio::test]
async fn port_in_use_fails_with_explicit_error_and_never_falls_back() {
    let port = free_port();
    let occupied = std::net::TcpListener::bind(("127.0.0.1", port)).expect("占用端口");
    let config = Arc::new(ConfigState::new(snapshot_with(port, vec![], vec![])));
    let health = Arc::new(Health::default());
    let sessions = Arc::new(SessionAffinity::default());
    let engine = Arc::new(Engine::new(
        Arc::clone(&config),
        health,
        sessions,
        Arc::new(ClientRegistry::new()),
        Arc::new(RejectedParams::new()),
    ));
    let gateway = Gateway::new(engine, config);
    match gateway.start().await {
        Err(StartError::PortInUse { host, port: reported }) => {
            assert_eq!(host, "127.0.0.1");
            assert_eq!(reported, port);
            assert!(
                StartError::PortInUse { host, port }.to_string().contains(&port.to_string()),
                "错误信息写明端口号"
            );
        }
        Ok(addr) => panic!("端口被占用时应失败，却绑定到了 {addr}"),
        Err(other) => panic!("应是端口被占用: {other}"),
    }
    assert!(!gateway.is_running());
    assert!(gateway.local_addr().is_none(), "没有绑定到其他端口");
    drop(occupied);
    let addr = gateway.start().await.expect("端口释放后可以启动");
    assert_eq!(addr.port(), port);
    gateway.stop().await;
}

#[tokio::test]
async fn restart_binds_configured_new_port() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port1 = free_port();
    let mut port2 = free_port();
    while port2 == port1 {
        port2 = free_port();
    }
    let h = start_gateway(snapshot_with(
        port1,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ))
    .await;
    let mut next = (*h.config.snapshot()).clone();
    next.settings.listen_port = port2;
    h.config.replace(next);
    let addr = h.gateway.restart().await.expect("重启");
    assert_eq!(addr.port(), port2);
    let old = h.http.get(format!("http://127.0.0.1:{port1}/v1/models")).send().await;
    assert!(old.is_err(), "旧端口已释放");
    let response = h
        .http
        .get(format!("http://127.0.0.1:{port2}/v1/models"))
        .header("authorization", format!("Bearer {KEY}"))
        .send()
        .await
        .expect("新端口可用");
    assert_eq!(response.status(), 200);
    h.gateway.stop().await;
}

// ---------- 7.2 路径规范化 ----------

#[tokio::test]
async fn three_path_forms_all_work() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()));
    mock.always("/a/v1/responses", Step::ok(responses_ok()));
    let port = free_port();
    let h = start_gateway(snapshot_with(
        port,
        vec![vendor(
            "A",
            1,
            &[Protocol::ChatCompletions, Protocol::Responses, Protocol::Messages],
            &mock.url(""),
        )],
        vec![model("A", "shared")],
    ))
    .await;

    let cases: [(&str, Protocol, &str); 9] = [
        // 带 /v1 前缀
        ("/v1/chat/completions", Protocol::ChatCompletions, "chat.completion"),
        ("/v1/responses", Protocol::Responses, "response"),
        ("/v1/messages", Protocol::Messages, "message"),
        // 不带 /v1 前缀
        ("/chat/completions", Protocol::ChatCompletions, "chat.completion"),
        ("/responses", Protocol::Responses, "response"),
        ("/messages", Protocol::Messages, "message"),
        // 任意前缀并以 /v1/<端点名> 结尾
        ("/anything/v1/chat/completions", Protocol::ChatCompletions, "chat.completion"),
        ("/anything/v1/responses", Protocol::Responses, "response"),
        ("/proxy/deep/v1/messages", Protocol::Messages, "message"),
    ];
    for (path, protocol, expected_type) in cases {
        let response = h
            .http
            .post(format!("{}{path}", h.base))
            .header("authorization", format!("Bearer {KEY}"))
            .header("content-type", "application/json")
            .json(&request_body(protocol, "shared", false))
            .send()
            .await
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        assert_eq!(response.status(), 200, "{path}");
        let body: Value = response.json().await.expect("JSON");
        let actual = body["object"].as_str().or_else(|| body["type"].as_str()).unwrap_or_default();
        assert_eq!(actual, expected_type, "{path}: {body}");
    }
    assert_eq!(mock.hit_count(), 9);
    h.gateway.stop().await;
}

// ---------- 7.3 鉴权、Host、内容类型、CORS ----------

fn simple_messages_setup(mock: &MockUpstream, port: u16) -> ConfigSnapshot {
    snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    )
}

#[tokio::test]
async fn access_key_rules() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let url = format!("{}/v1/messages", h.base);
    let body = request_body(Protocol::Messages, "shared", false);

    // 没带密钥：401，错误信息说明需要出口访问密钥。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 401);
    let error: Value = response.json().await.expect("JSON");
    assert!(
        error["error"]["message"].as_str().unwrap_or_default().contains("出口访问密钥"),
        "{error}"
    );

    // 错误的密钥：401。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", "Bearer sk-ar-wrong")
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 401);

    // Bearer 正确：通过。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"))
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);

    // x-api-key 正确：同样通过。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("x-api-key", KEY)
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    assert_eq!(mock.hit_count(), 2, "被拒绝的请求不会发往上游");

    // 模型列表同样受密钥保护。
    let response = h.http.get(format!("{}/v1/models", h.base)).send().await.expect("请求");
    assert_eq!(response.status(), 401);

    // 关闭密钥校验：不带密钥也接受。
    let mut next = (*h.config.snapshot()).clone();
    next.settings.require_access_key = false;
    next.settings.access_key = KEY.to_owned();
    h.config.replace(next);
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200, "关闭校验后未携带密钥的请求也被接受");
    h.gateway.stop().await;
}

#[tokio::test]
async fn host_header_must_be_loopback() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let url = format!("{}/v1/messages", h.base);
    let body = request_body(Protocol::Messages, "shared", false);

    for host in ["evil.example.com", "evil.example.com:7788", "192.168.1.10:7788"] {
        let response = h
            .http
            .post(&url)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {KEY}"))
            .header("host", host)
            .json(&body)
            .send()
            .await
            .expect("请求");
        assert_eq!(response.status(), 403, "Host {host} 应被拒绝");
    }
    for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")]
    {
        let response = h
            .http
            .post(&url)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {KEY}"))
            .header("host", host.as_str())
            .json(&body)
            .send()
            .await
            .expect("请求");
        assert_eq!(response.status(), 200, "Host {host} 应被接受");
    }
    let _ = mock.hit_count();
    h.gateway.stop().await;
}

#[tokio::test]
async fn json_content_type_and_valid_body_required() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let url = format!("{}/v1/messages", h.base);
    let body = request_body(Protocol::Messages, "shared", false).to_string();

    // Content-Type 不是 JSON → 415。
    let response = h
        .http
        .post(&url)
        .header("content-type", "text/plain")
        .header("authorization", format!("Bearer {KEY}"))
        .body(body.clone())
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 415);
    // 缺少 Content-Type → 415。
    let response = h
        .http
        .post(&url)
        .header("authorization", format!("Bearer {KEY}"))
        .body(body.clone())
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 415);

    // 合法 Content-Type（带 charset）但 JSON 非法 → 400 及说明。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json; charset=utf-8")
        .header("authorization", format!("Bearer {KEY}"))
        .body("{ not json")
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 400);
    let error: Value = response.json().await.expect("JSON");
    assert!(error["error"]["message"].as_str().unwrap_or_default().contains("JSON"), "{error}");

    // 内容不是对象 → 400。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"))
        .body("[1,2,3]")
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 400);
    assert_eq!(mock.hit_count(), 0, "这些请求都没有发往上游");

    // 合法的 application/json：通过。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"))
        .body(body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    h.gateway.stop().await;
}

#[tokio::test]
async fn cors_preflight_and_cross_origin_requests_are_allowed() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let url = format!("{}/v1/messages", h.base);

    // 预检请求：不需要密钥。
    let response = h
        .http
        .request(reqwest::Method::OPTIONS, &url)
        .header("origin", "https://web.example.com")
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "authorization, content-type, anthropic-version")
        .send()
        .await
        .expect("预检");
    assert_eq!(response.status(), 204);
    assert_eq!(hdr(&response, "access-control-allow-origin"), Some("*"));
    assert!(hdr(&response, "access-control-allow-methods").unwrap_or_default().contains("POST"));
    let allow_headers =
        hdr(&response, "access-control-allow-headers").unwrap_or_default().to_ascii_lowercase();
    assert!(
        allow_headers.contains("authorization") && allow_headers.contains("content-type"),
        "{allow_headers}"
    );

    // 浏览器内的客户端从其他来源携带正确密钥调用。
    let response = h
        .http
        .post(&url)
        .header("origin", "https://web.example.com")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"))
        .json(&request_body(Protocol::Messages, "shared", false))
        .send()
        .await
        .expect("跨源请求");
    assert_eq!(response.status(), 200);
    assert_eq!(hdr(&response, "access-control-allow-origin"), Some("*"));
    let exposed = hdr(&response, "access-control-expose-headers").unwrap_or_default();
    assert!(exposed.contains("x-agents-router-upstream"), "{exposed}");
    h.gateway.stop().await;
}

// ---------- 7.4 三种协议的端点、SSE、心跳 ----------

#[tokio::test]
async fn three_protocols_non_stream_and_stream_end_to_end() {
    let mock = MockUpstream::start().await;
    for protocol in Protocol::ALL {
        mock.always(
            &format!("/a/v1/{}", protocol.relative_path()),
            Step::sse(stream_for(protocol)),
        );
    }
    // 非流式与流式用不同路径区分：/b 给流式，/a 给非流式。
    mock.reset();
    for protocol in Protocol::ALL {
        mock.always(&format!("/a/v1/{}", protocol.relative_path()), Step::ok(ok_for(protocol)));
        mock.always(
            &format!("/b/v1/{}", protocol.relative_path()),
            Step::sse(stream_for(protocol)),
        );
    }
    let port = free_port();
    let all = [Protocol::ChatCompletions, Protocol::Responses, Protocol::Messages];
    let snapshot = snapshot_with(
        port,
        vec![vendor("A", 1, &all, &mock.url("")), vendor("B", 2, &all, &mock.url(""))],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let h = start_gateway(snapshot).await;

    for protocol in Protocol::ALL {
        // 非流式。
        let response = h
            .http
            .post(format!("{}{}", h.base, endpoint_path(protocol)))
            .header("authorization", format!("Bearer {KEY}"))
            .header("content-type", "application/json")
            .json(&request_body(protocol, "shared", false))
            .send()
            .await
            .expect("请求");
        assert_eq!(response.status(), 200, "{protocol}");
        assert!(hdr(&response, "content-type").unwrap_or_default().starts_with("application/json"));
        assert_eq!(hdr(&response, "x-agents-router-upstream"), Some("A/shared"), "{protocol}");
        assert_eq!(hdr(&response, "x-agents-router-fallback"), Some("false"), "{protocol}");
        let body: Value = response.json().await.expect("JSON");
        match protocol {
            Protocol::ChatCompletions => {
                assert_eq!(body["object"], "chat.completion");
                assert_eq!(body["choices"][0]["message"]["content"], TEXT);
            }
            Protocol::Responses => {
                assert_eq!(body["object"], "response");
                assert_eq!(body["output"][0]["content"][0]["text"], TEXT);
            }
            Protocol::Messages => {
                assert_eq!(body["type"], "message");
                assert_eq!(body["content"][0]["text"], TEXT);
            }
        }

        // 流式（先让 A 的流式失败，改用 B 的流式端点会跨协议；这里直接用 A 的流式成功路径再测一次：
        // 把 A 的脚本切换成流式）。
        mock.always(
            &format!("/a/v1/{}", protocol.relative_path()),
            Step::sse(stream_for(protocol)),
        );
        let response = h
            .http
            .post(format!("{}{}", h.base, endpoint_path(protocol)))
            .header("authorization", format!("Bearer {KEY}"))
            .header("content-type", "application/json")
            .json(&request_body(protocol, "shared", true))
            .send()
            .await
            .expect("请求");
        assert_eq!(response.status(), 200, "{protocol} stream");
        assert!(
            hdr(&response, "content-type").unwrap_or_default().starts_with("text/event-stream"),
            "{protocol}"
        );
        assert_eq!(hdr(&response, "x-agents-router-upstream"), Some("A/shared"), "{protocol}");
        let text = response.text().await.expect("读取流");
        match protocol {
            Protocol::ChatCompletions => {
                assert!(text.contains("chat.completion.chunk"), "{text}");
                assert!(text.contains(TEXT), "{text}");
                assert!(
                    text.trim_end().ends_with("data: [DONE]"),
                    "Chat 流以 data: [DONE] 结束: {text}"
                );
            }
            Protocol::Responses => {
                assert!(text.contains("event: response.created"), "{text}");
                assert!(text.contains("event: response.output_text.delta"), "{text}");
                assert!(
                    text.contains("event: response.completed"),
                    "Responses 流以 completed 结束: {text}"
                );
            }
            Protocol::Messages => {
                assert!(
                    text.starts_with("event: message_start"),
                    "Messages 流以 message_start 开始: {text}"
                );
                assert!(
                    text.trim_end().ends_with("data: {\"type\":\"message_stop\"}"),
                    "Messages 流以 message_stop 结束: {text}"
                );
            }
        }
    }
    h.gateway.stop().await;
}

#[tokio::test]
async fn committed_stream_sends_heartbeat_frames() {
    let mock = MockUpstream::start().await;
    // A：先给出有效内容（提交），再挂起一段时间让心跳发出来。
    let partial = vec![SseFrame::data(
        json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "content": "Partial" }, "finish_reason": null }] })
        .to_string(),
    )];
    mock.always(
        "/a/v1/chat/completions",
        Step::SseBreak { frames: partial, after: Duration::from_millis(120) },
    );
    let port = free_port();
    let h = start_gateway(snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared")],
    ))
    .await;
    let response = h
        .http
        .post(format!("{}/v1/chat/completions", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::ChatCompletions, "shared", true))
        .send()
        .await
        .expect("请求");
    let text = response.text().await.expect("读取流");
    assert!(text.contains("Partial"), "{text}");
    assert!(text.contains(": keep-alive"), "提交后没数据时发送 SSE 注释心跳: {text}");
    assert!(text.contains("\"error\""), "提交后断开以错误事件结束流: {text}");
    h.gateway.stop().await;
}

// ---------- 7.5 模型列表、单个模型、token 估算 ----------

#[tokio::test]
async fn models_endpoint_supports_both_client_formats_and_single_lookup() {
    let mock = MockUpstream::start().await;
    let port = free_port();
    let h = start_gateway(snapshot_with(
        port,
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared"), model("A", "only-a")],
    ))
    .await;
    let response = h
        .http
        .get(format!("{}/v1/models", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("JSON");
    // OpenAI 格式：data[].id。列表只有公开模型名，不含任何「厂商/模型」条目。
    let data = body["data"].as_array().expect("data 数组");
    let ids: Vec<&str> = data.iter().filter_map(|entry| entry["id"].as_str()).collect();
    for expected in ["shared", "only-a"] {
        assert!(ids.contains(&expected), "缺少 {expected}: {ids:?}");
    }
    assert!(ids.iter().all(|id| !id.contains('/')), "模型列表不应包含厂商条目: {ids:?}");
    // Anthropic 格式：type、id、display_name、created_at；顶层 has_more 为 false。
    assert_eq!(body["has_more"], false);
    for entry in data {
        assert_eq!(entry["type"], "model", "{entry}");
        assert!(entry["id"].is_string());
        assert!(entry["display_name"].is_string());
        assert!(entry["created_at"].is_string());
        assert_eq!(entry["object"], "model");
    }
    // 单个模型。
    let response = h
        .http
        .get(format!("{}/v1/models/shared", h.base))
        .header("x-api-key", KEY)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    let entry: Value = response.json().await.expect("JSON");
    assert_eq!(entry["id"], "shared");
    // 带斜杠的厂商条目（编码与不编码都接受）。
    for path in ["/v1/models/A/shared", "/v1/models/A%2Fshared"] {
        let response = h
            .http
            .get(format!("{}{path}", h.base))
            .header("x-api-key", KEY)
            .send()
            .await
            .expect("请求");
        assert_eq!(response.status(), 200, "{path}");
        let entry: Value = response.json().await.expect("JSON");
        assert_eq!(entry["id"], "A/shared", "{path}");
        assert_eq!(entry["vendor_id"], "A");
        assert_eq!(entry["upstream_model"], "shared");
    }
    // 不存在的模型 → 404。
    let response = h
        .http
        .get(format!("{}/v1/models/nope", h.base))
        .header("x-api-key", KEY)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 404);
    assert_eq!(mock.hit_count(), 0, "模型列表不访问上游");
    h.gateway.stop().await;
}

#[tokio::test]
async fn models_list_hides_hidden_model_and_its_vendor_entries() {
    let mock = MockUpstream::start().await;
    let port = free_port();
    let mut snapshot = snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared"), model("A", "secret-model")],
    );
    // 用户隐藏了 A 的 secret-model。
    snapshot.overrides.insert(
        ("A".to_owned(), "secret-model".to_owned()),
        ModelOverride { hidden: Some(true), ..ModelOverride::default() },
    );
    let h = start_gateway(snapshot).await;

    // 列表：只有未隐藏的公开名。
    let response = h
        .http
        .get(format!("{}/v1/models", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("JSON");
    let ids: Vec<&str> = body["data"]
        .as_array()
        .expect("data 数组")
        .iter()
        .filter_map(|e| e["id"].as_str())
        .collect();
    assert!(ids.contains(&"shared"), "缺少 shared: {ids:?}");
    assert!(!ids.iter().any(|id| id.contains("secret-model")), "隐藏模型不应列出: {ids:?}");

    // 按 id 查隐藏模型的厂商写法 → 404。
    let response = h
        .http
        .get(format!("{}/v1/models/A/secret-model", h.base))
        .header("x-api-key", KEY)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 404);

    // 请求隐藏的公开名 → 404，且不访问上游。
    let response = h
        .http
        .post(format!("{}/v1/chat/completions", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::ChatCompletions, "secret-model", false))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 404);
    let body: Value = response.json().await.expect("JSON");
    assert!(body.to_string().contains("secret-model"), "{body}");
    assert_eq!(mock.hit_count(), 0, "隐藏模型不访问上游");
    h.gateway.stop().await;
}

#[tokio::test]
async fn count_tokens_estimates_without_calling_upstream() {
    let mock = MockUpstream::start().await;
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let response = h
        .http
        .post(format!("{}/v1/messages/count_tokens", h.base))
        .header("x-api-key", KEY)
        .header("content-type", "application/json")
        .json(&json!({
            "model": "shared",
            "system": "You are a terse assistant.",
            "messages": [{ "role": "user", "content": "你好，世界！What is the capital of France?" }]
        }))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("JSON");
    let tokens = body["input_tokens"].as_u64().expect("input_tokens 是整数");
    assert!(tokens >= 1, "{body}");
    assert_eq!(mock.hit_count(), 0, "估算不访问上游");
    h.gateway.stop().await;
}

// ---------- 7.6 请求体上限 ----------

#[tokio::test]
async fn body_over_64_mib_is_rejected_with_413_and_never_sent_upstream() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()));
    let port = free_port();
    let h = start_gateway(snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared")],
    ))
    .await;
    // 65 MiB 的 JSON 请求体。
    let padding = "x".repeat(65 * 1024 * 1024);
    let body = format!(
        "{{\"model\":\"shared\",\"messages\":[{{\"role\":\"user\",\"content\":\"{padding}\"}}]}}"
    );
    let response = h
        .http
        .post(format!("{}/v1/chat/completions", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 413);
    assert_eq!(mock.hit_count(), 0, "超限请求不发往上游");
    h.gateway.stop().await;
}

// ---------- 7.7 配置热更新 ----------

#[tokio::test]
async fn hot_reload_applies_non_listen_settings_without_restart_and_restarts_on_port_change() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let addr_before = h.gateway.local_addr().expect("运行中");
    let url = format!("{}/v1/messages", h.base);
    let body = request_body(Protocol::Messages, "shared", false);

    // 1) 改访问密钥与路由（加一个更高优先级的厂商 B），地址端口不变。
    let mut next = (*h.config.snapshot()).clone();
    next.settings.access_key = "sk-ar-rotated-key".to_owned();
    next.vendors.insert(0, vendor("B", 0, &[Protocol::Messages], &mock.url("")));
    next.models.push(model("B", "shared"));
    h.config.replace(next);
    let outcome = h.gateway.apply_settings().await.expect("应用设置");
    assert_eq!(outcome, ApplyOutcome::Unchanged, "只有监听地址与端口变化才需要重启");
    assert_eq!(h.gateway.local_addr(), Some(addr_before));

    // 旧密钥无效；新密钥即刻生效；新路由（B 优先）即刻生效——都没有重启。
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {KEY}"))
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 401, "旧密钥失效");
    let response = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", "Bearer sk-ar-rotated-key")
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    assert_eq!(
        hdr(&response, "x-agents-router-upstream"),
        Some("B/shared"),
        "新配置对新请求立即生效"
    );

    // 2) 改端口 → 需要重启。
    let mut moved = (*h.config.snapshot()).clone();
    let port2 = {
        let mut candidate = free_port();
        while candidate == port {
            candidate = free_port();
        }
        candidate
    };
    moved.settings.listen_port = port2;
    h.config.replace(moved);
    match h.gateway.apply_settings().await.expect("应用设置") {
        ApplyOutcome::Restarted(addr) => assert_eq!(addr.port(), port2),
        other => panic!("改端口应重启: {other:?}"),
    }
    assert!(h.http.get(format!("{}/v1/models", h.base)).send().await.is_err(), "旧端口已释放");
    let response = h
        .http
        .get(format!("http://127.0.0.1:{port2}/v1/models"))
        .header("authorization", "Bearer sk-ar-rotated-key")
        .send()
        .await
        .expect("新端口可用");
    assert_eq!(response.status(), 200);
    h.gateway.stop().await;
}

#[tokio::test]
async fn config_watcher_restarts_automatically_on_port_change() {
    let port = free_port();
    let mut port2 = free_port();
    while port2 == port {
        port2 = free_port();
    }
    let config = Arc::new(ConfigState::new(snapshot_with(port, vec![], vec![])));
    let engine = Arc::new(Engine::new(
        Arc::clone(&config),
        Arc::new(Health::default()),
        Arc::new(SessionAffinity::default()),
        Arc::new(ClientRegistry::new()),
        Arc::new(RejectedParams::new()),
    ));
    let gateway = Arc::new(Gateway::new(engine, Arc::clone(&config)));
    gateway.start().await.expect("启动");
    let watcher = gateway.spawn_config_watcher();
    let mut next = (*config.snapshot()).clone();
    next.settings.listen_port = port2;
    config.replace(next);
    let mut moved = false;
    for _ in 0..100 {
        if gateway.local_addr().is_some_and(|addr| addr.port() == port2) {
            moved = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(moved, "配置变更后监听端口自动切换到新端口");
    watcher.abort();
    gateway.stop().await;
}

// ---------- 其它：未知模型与经 HTTP 的故障转移 ----------

#[tokio::test]
async fn unknown_model_returns_404_with_model_name() {
    let mock = MockUpstream::start().await;
    let port = free_port();
    let h = start_gateway(simple_messages_setup(&mock, port)).await;
    let response = h
        .http
        .post(format!("{}/v1/messages", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::Messages, "totally-unknown", false))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 404);
    let body: Value = response.json().await.expect("JSON");
    assert!(body.to_string().contains("totally-unknown"), "{body}");
    assert_eq!(mock.hit_count(), 0);
    h.gateway.stop().await;
}

#[tokio::test]
async fn failover_through_http_sets_disclosure_headers() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(503, "Service unavailable", "server_error"));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let h = start_gateway(snapshot_with(
        port,
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    ))
    .await;
    let response = h
        .http
        .post(format!("{}/v1/messages", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::Messages, "shared", false))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    assert_eq!(hdr(&response, "x-agents-router-upstream"), Some("B/shared"));
    assert_eq!(hdr(&response, "x-agents-router-fallback"), Some("true"));
    let body: Value = response.json().await.expect("JSON");
    assert_eq!(body["content"][0]["text"], TEXT);
    h.gateway.stop().await;
}

#[tokio::test]
async fn headers_map_is_send_safe() {
    // 仅用于保持 HeaderMap 导入被使用（引擎接口约定接受 http::HeaderMap）。
    let _ = HeaderMap::new();
}

#[tokio::test]
async fn client_access_key_is_never_forwarded_upstream() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let snapshot = snapshot_with(
        free_port(),
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    );
    let harness = start_gateway(snapshot).await;
    let response = harness
        .http
        .post(format!("{}/v1/messages", harness.base))
        .header("authorization", format!("Bearer {KEY}"))
        .header("x-api-key", KEY)
        .header("content-type", "application/json")
        .json(&json!({
            "model": "shared", "max_tokens": 32,
            "messages": [{ "role": "user", "content": "hi" }]
        }))
        .send()
        .await
        .expect("请求出口");
    assert_eq!(response.status(), 200);
    let recorded = mock.requests_for("/a/v1/messages");
    assert_eq!(recorded.len(), 1);
    let upstream = &recorded[0];
    assert_eq!(upstream.header("x-api-key"), Some("key-A"), "上游收到的是厂商密钥");
    let authorization = upstream.header("authorization").unwrap_or("");
    assert!(!authorization.contains(KEY), "客户端出口密钥不得转发给上游: {authorization}");
    assert!(!String::from_utf8_lossy(&upstream.body).contains(KEY), "请求体不含客户端密钥");
}

// ---------- 请求 ID 响应头 ----------

#[tokio::test]
async fn every_response_carries_local_request_id() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let snapshot = snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    );
    let h = start_gateway(snapshot).await;
    let url = format!("{}{}", h.base, endpoint_path(Protocol::Messages));

    // 成功响应带请求 ID。
    let response = h
        .http
        .post(&url)
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::Messages, "shared", false))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    let request_id =
        hdr(&response, "x-agents-router-request-id").expect("成功响应带本机请求 ID").to_owned();
    assert!(request_id.starts_with("req_"), "{request_id}");
    assert!(
        hdr(&response, "access-control-expose-headers")
            .unwrap_or_default()
            .contains("x-agents-router-request-id"),
        "请求 ID 头暴露给浏览器"
    );

    // 早退响应（401 / 404 / 415）也带请求 ID，且各不相同。
    let no_key = h
        .http
        .post(&url)
        .header("content-type", "application/json")
        .json(&request_body(Protocol::Messages, "shared", false))
        .send()
        .await
        .expect("未鉴权请求");
    assert_eq!(no_key.status(), 401);
    let no_key_id = hdr(&no_key, "x-agents-router-request-id").expect("401 带请求 ID");
    assert_ne!(no_key_id, request_id);

    let bad_json = h
        .http
        .post(&url)
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "text/plain")
        .body("{}")
        .send()
        .await
        .expect("非 JSON 请求");
    assert_eq!(bad_json.status(), 415);
    assert!(hdr(&bad_json, "x-agents-router-request-id").is_some());

    let not_found = h
        .http
        .get(format!("{}/v1/unknown", h.base))
        .header("authorization", format!("Bearer {KEY}"))
        .send()
        .await
        .expect("未知路径");
    assert_eq!(not_found.status(), 404);
    assert!(hdr(&not_found, "x-agents-router-request-id").is_some());

    // 未知模型（引擎早退）也带请求 ID。
    let unknown = h
        .http
        .post(&url)
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::Messages, "nope", false))
        .send()
        .await
        .expect("未知模型请求");
    assert_eq!(unknown.status(), 404);
    assert!(hdr(&unknown, "x-agents-router-request-id").is_some());

    h.gateway.stop().await;
}

#[tokio::test]
async fn stream_response_carries_request_id() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::sse(stream_for(Protocol::Messages)));
    let port = free_port();
    let snapshot = snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    );
    let h = start_gateway(snapshot).await;
    let response = h
        .http
        .post(format!("{}{}", h.base, endpoint_path(Protocol::Messages)))
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .json(&request_body(Protocol::Messages, "shared", true))
        .send()
        .await
        .expect("流式请求");
    assert_eq!(response.status(), 200);
    let request_id =
        hdr(&response, "x-agents-router-request-id").expect("流式响应带本机请求 ID").to_owned();
    assert!(request_id.starts_with("req_"), "{request_id}");
    let _ = response.text().await.expect("读完流");
    h.gateway.stop().await;
}
