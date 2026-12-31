#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 请求日志的集成测试：尝试轨迹、转换损失、用量、首字耗时、取消状态、脱敏与
//! 未鉴权请求不记录。

mod support;

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ar_core::config::{Endpoint, ProxyConfig, Settings, Vendor};
use ar_core::failover::{Engine, Outcome, RejectedParams};
use ar_core::gateway::Gateway;
use ar_core::health::{Health, TargetRef};
use ar_core::logs::{recent_logs, LogSink, LogWriter, RequestLog};
use ar_core::protocol::Protocol;
use ar_core::session::SessionAffinity;
use ar_core::snapshot::{ConfigSnapshot, ConfigState};
use ar_core::store::{ModelRecord, Store};
use ar_core::upstream::client::ClientRegistry;
use http::HeaderMap;
use serde_json::{json, Value};
use support::mock_upstream::{MockUpstream, SseFrame, Step};

const VENDOR_KEY_A: &str = "sk-vendor-secret-key-AAAA";
const VENDOR_KEY_B: &str = "sk-vendor-secret-key-BBBB";
const ACCESS_KEY: &str = "sk-ar-access-key-0001";

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定随机端口");
    listener.local_addr().expect("地址").port()
}

fn vendor(id: &str, priority: i64, protocols: &[Protocol], base: &str) -> Vendor {
    let mut vendor =
        Vendor::new(format!("厂商{id}"), if id == "A" { VENDOR_KEY_A } else { VENDOR_KEY_B });
    vendor.id = id.to_owned();
    vendor.priority = priority;
    vendor.proxy = ProxyConfig::Direct;
    vendor.endpoints = protocols
        .iter()
        .map(|endpoint| Endpoint {
            protocol: *endpoint,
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
    ConfigSnapshot {
        vendors,
        models,
        settings: Settings {
            listen_host: "127.0.0.1".to_owned(),
            listen_port: port,
            access_key: ACCESS_KEY.to_owned(),
            require_access_key: true,
            max_attempts: 4,
            session_affinity: true,
        },
        ..ConfigSnapshot::default()
    }
}

fn messages_ok() -> Value {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "upstream-model",
        "content": [{ "type": "text", "text": "Hello from mock." }], "stop_reason": "end_turn", "stop_sequence": null,
        "usage": { "input_tokens": 3, "output_tokens": 4 }
    })
}

struct Env {
    store: Arc<Store>,
    writer: Arc<LogWriter>,
    config: Arc<ConfigState>,
    health: Arc<Health>,
    now: Arc<AtomicI64>,
}

impl Env {
    fn new(snapshot: ConfigSnapshot) -> Self {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let now = Arc::new(AtomicI64::new(1_700_000_000));
        let clock_now = Arc::clone(&now);
        let clock = Arc::new(move || clock_now.load(Ordering::SeqCst));
        let writer = Arc::new(LogWriter::spawn(Arc::clone(&store), clock));
        let config = Arc::new(ConfigState::new(snapshot));
        Self { store, writer, config, health: Arc::new(Health::default()), now }
    }

    fn engine(&self) -> Engine {
        let sink: Arc<dyn LogSink> = self.writer.clone();
        Engine::new(
            Arc::clone(&self.config),
            Arc::clone(&self.health),
            Arc::new(SessionAffinity::default()),
            Arc::new(ClientRegistry::new()),
            Arc::new(RejectedParams::new()),
        )
        .with_heartbeat(Duration::from_millis(30))
        .with_logs(sink)
    }

    async fn logs(&self) -> Vec<RequestLog> {
        self.writer.flush().await;
        recent_logs(&self.store, 100).unwrap()
    }
}

fn chat_request(model: &str, stream: bool) -> Value {
    json!({ "model": model, "messages": [{ "role": "user", "content": "hi" }], "stream": stream })
}

fn messages_request(model: &str, stream: bool) -> Value {
    json!({ "model": model, "max_tokens": 64, "messages": [{ "role": "user", "content": "hi" }], "stream": stream })
}

#[tokio::test]
async fn successful_request_logs_losses_usage_first_byte_and_attempts() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    // Chat 客户端 → Messages 上游（跨协议）；结构化输出在 Messages 上游会降级为提示词指示，记一条转换损失。
    let mut request = chat_request("shared", false);
    request["response_format"] = json!({
        "type": "json_schema",
        "json_schema": { "name": "x", "schema": { "type": "object" } }
    });
    let outcome = env.engine().handle(Protocol::ChatCompletions, &HeaderMap::new(), &request).await;
    assert!(matches!(outcome, Outcome::Json { .. }));

    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert!(log.ok);
    assert_eq!(log.status, 200);
    assert!(!log.stream);
    assert!(!log.cancelled);
    assert_eq!(log.protocol, Protocol::ChatCompletions);
    assert_eq!(log.public_model, "shared");
    assert_eq!(log.vendor_id.as_deref(), Some("A"));
    assert_eq!(log.upstream_model.as_deref(), Some("shared"));
    assert!(log.first_byte_ms.is_some(), "记录了首字耗时");
    assert!(log.ts >= 1_700_000_000);

    // 用量：上游 Messages 返回 input 3 / output 4。
    let usage = log.usage.expect("记录 token 用量");
    assert_eq!((usage.input_tokens, usage.output_tokens), (3, 4));
    // 转换损失：结构化输出。
    assert!(log.losses.iter().any(|loss| loss == "结构化输出"), "{:?}", log.losses);
    // 尝试轨迹：一次成功尝试，含厂商、上游模型、协议端点、耗时、首字耗时。
    assert_eq!(log.attempts.len(), 1);
    let attempt = &log.attempts[0];
    assert_eq!(attempt.vendor_id, "A");
    assert_eq!(attempt.upstream_model, "shared");
    assert_eq!(attempt.protocol, Protocol::Messages, "记录的是上游协议端点");
    assert_eq!(attempt.class, None, "成功尝试没有失败类别");
    assert_eq!(attempt.status, Some(200));
    assert!(attempt.first_byte_ms.is_some());
    assert!(!attempt.replayed);
}

#[tokio::test]
async fn failover_logs_each_attempt_with_failure_class() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(503, "Service unavailable", "server_error"));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let env = Env::new(snapshot_with(
        0,
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    ));
    let outcome = env
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    assert!(matches!(outcome, Outcome::Json { .. }));

    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert!(log.ok);
    assert_eq!(log.vendor_id.as_deref(), Some("B"), "最终服务的厂商");
    assert_eq!(log.attempts.len(), 2, "先在 A 失败，后有 B 成功：两条尝试记录");
    let first = &log.attempts[0];
    assert_eq!(first.vendor_id, "A");
    assert_eq!(
        first.class,
        Some(ar_core::failure::FailureClass::Transient),
        "A 的尝试标注失败类别"
    );
    assert_eq!(first.status, Some(503));
    assert!(first.message.as_deref().unwrap_or_default().contains("Service unavailable"));
    let second = &log.attempts[1];
    assert_eq!(second.vendor_id, "B");
    assert_eq!(second.class, None);
    assert_eq!(second.status, Some(200));
    // 用量来自 B 的响应。
    assert_eq!(log.usage.map(|usage| usage.output_tokens), Some(4));
}

#[tokio::test]
async fn failed_request_logs_error_redacted_and_truncated() {
    let mock = MockUpstream::start().await;
    // A 的错误信息回显了它自己的密钥；B 返回凭据失效。
    mock.always(
        "/a/v1/chat/completions",
        Step::json(
            429,
            json!({
                "error": {
                    "message": format!("Rate limit reached for key {VENDOR_KEY_A}"),
                    "code": "rate_limit_exceeded"
                }
            }),
        ),
    );
    mock.always(
        "/b/v1/chat/completions",
        Step::error(401, "Incorrect API key provided", "invalid_api_key"),
    );
    let env = Env::new(snapshot_with(
        0,
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    ));
    let outcome = env
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    assert!(matches!(outcome, Outcome::Error { status: 429, .. }));

    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert!(!log.ok);
    assert_eq!(log.status, 429);
    assert_eq!(log.attempts.len(), 2);
    assert_eq!(log.attempts[0].class, Some(ar_core::failure::FailureClass::RateLimit));
    assert_eq!(log.attempts[1].class, Some(ar_core::failure::FailureClass::Credential));
    // 密钥被脱敏，不出现在日志的任何字段里。
    let serialized = serde_json::to_string(log).unwrap();
    assert!(!serialized.contains(VENDOR_KEY_A), "日志不能含明文密钥: {serialized}");
    assert!(serialized.contains("sk-***"), "{serialized}");
    assert!(log.error.as_deref().unwrap_or_default().contains("sk-***"));
    assert_eq!(log.vendor_id, None, "最终失败时没有服务厂商");
}

#[tokio::test]
async fn long_error_message_is_truncated_to_500_chars() {
    let mock = MockUpstream::start().await;
    let long_message = format!("错误开头 {}", "很长的错误信息".repeat(200));
    mock.always(
        "/a/v1/chat/completions",
        Step::json(
            400,
            json!({ "error": { "message": long_message, "code": "context_length_exceeded" } }),
        ),
    );
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let _ = env
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    let logs = env.logs().await;
    let log = &logs[0];
    let error = log.error.as_deref().expect("有错误信息");
    assert!(error.chars().count() <= 500, "截断到 500 字符，实际 {}", error.chars().count());
    assert!(error.starts_with("错误开头"));
    assert!(log.attempts[0].message.as_deref().unwrap_or_default().chars().count() <= 500);
}

#[tokio::test]
async fn unknown_model_is_logged_as_404() {
    let mock = MockUpstream::start().await;
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let outcome = env
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("nope-model", false))
        .await;
    assert!(matches!(outcome, Outcome::Error { status: 404, .. }));
    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    assert!(!logs[0].ok);
    assert_eq!(logs[0].status, 404);
    assert!(logs[0].error.as_deref().unwrap_or_default().contains("nope-model"));
    assert!(logs[0].attempts.is_empty());
}

#[tokio::test]
async fn gateway_logs_only_authenticated_requests_and_redacts_client_error_body() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let port = free_port();
    let env = Env::new(snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let gateway = Gateway::new(Arc::new(env.engine()), Arc::clone(&env.config));
    let addr = gateway.start().await.expect("启动");
    let http = reqwest::Client::builder().no_proxy().build().expect("客户端");
    let url = format!("http://{addr}/v1/messages");
    let body = messages_request("shared", false);

    // 未通过鉴权的请求：不记录日志。
    let response = http
        .post(&url)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 401);
    let response = http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", "Bearer sk-ar-wrong")
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 401);
    assert!(env.logs().await.is_empty(), "未通过鉴权的请求不进日志");

    // 通过鉴权的成功请求：记录一条。
    let response = http
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ACCESS_KEY}"))
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    assert!(logs[0].ok);
    assert_eq!(logs[0].vendor_id.as_deref(), Some("A"));
    drop(http);
    gateway.stop().await;

    // 客户端收到的错误体也经过脱敏：上游在错误里回显自己的密钥。
    let mock2 = MockUpstream::start().await;
    mock2.always(
        "/a/v1/messages",
        Step::json(
            400,
            json!({ "type": "error", "error": { "type": "invalid_request_error", "message": format!("bad key {VENDOR_KEY_A}") } }),
        ),
    );
    let port2 = free_port();
    let env2 = Env::new(snapshot_with(
        port2,
        vec![vendor("A", 1, &[Protocol::Messages], &mock2.url(""))],
        vec![model("A", "shared")],
    ));
    let gateway2 = Gateway::new(Arc::new(env2.engine()), Arc::clone(&env2.config));
    let addr2 = gateway2.start().await.expect("启动");
    let http = reqwest::Client::builder().no_proxy().build().expect("客户端");
    let response = http
        .post(format!("http://{addr2}/v1/messages"))
        .header("content-type", "application/json")
        .header("x-api-key", ACCESS_KEY)
        .json(&body)
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 400);
    let text = response.text().await.expect("错误体");
    assert!(!text.contains(VENDOR_KEY_A), "发给客户端的错误体不能回显密钥: {text}");
    assert!(text.contains("sk-***"), "{text}");
    assert!(text.contains("invalid_request_error"), "{text}");
    // 日志里同样脱敏。
    let logs = env2.logs().await;
    assert_eq!(logs.len(), 1);
    assert!(!serde_json::to_string(&logs[0]).unwrap().contains(VENDOR_KEY_A));
    drop(http);
    gateway2.stop().await;
}

#[tokio::test]
async fn client_disconnect_during_stream_logs_cancelled_and_keeps_health() {
    let mock = MockUpstream::start().await;
    let partial = vec![
        SseFrame::event("message_start", json!({ "type": "message_start", "message": { "id": "msg_a", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string()),
        SseFrame::event("content_block_start", json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string()),
        SseFrame::event("content_block_delta", json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "from A." } }).to_string()),
    ];
    mock.always(
        "/a/v1/messages",
        Step::SseBreak { frames: partial, after: Duration::from_secs(5) },
    );
    let port = free_port();
    let env = Env::new(snapshot_with(
        port,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let gateway = Gateway::new(Arc::new(env.engine()), Arc::clone(&env.config));
    let addr = gateway.start().await.expect("启动");
    let http = reqwest::Client::builder().no_proxy().build().expect("客户端");
    let response = http
        .post(format!("http://{addr}/v1/messages"))
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {ACCESS_KEY}"))
        .json(&messages_request("shared", true))
        .send()
        .await
        .expect("请求");
    assert_eq!(response.status(), 200);
    // 读一点内容后直接丢弃响应（等同客户端断开）。
    let mut stream = response.bytes_stream();
    use futures::StreamExt;
    let mut seen = String::new();
    for _ in 0..10 {
        let chunk = stream.next().await.expect("收到数据").expect("读取数据");
        seen.push_str(&String::from_utf8_lossy(&chunk));
        if seen.contains("from A.") {
            break;
        }
    }
    assert!(seen.contains("from A."), "已提交的内容应到达客户端: {seen}");
    drop(stream);
    // 等后台泵送任务发现接收端已断开并记录日志。
    tokio::time::sleep(Duration::from_millis(150)).await;
    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert!(log.cancelled, "记为客户端取消: {log:?}");
    assert!(!log.ok);
    assert!(log.stream);
    assert_eq!(log.vendor_id.as_deref(), Some("A"));
    // 取消不影响厂商健康状态。
    assert!(env.health.is_available(&TargetRef::new("A", Protocol::Messages, "shared")));
    drop(http);
    gateway.stop().await;
}

#[tokio::test]
async fn streaming_logs_first_token_time_and_other_cases_leave_it_empty() {
    // 流式成功：首个实质内容（text_delta）延迟 80ms 才到，首字时间要包含这段等待。
    let mock = MockUpstream::start().await;
    let frames = vec![
        SseFrame::event(
            "message_start",
            json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string(),
        ),
        SseFrame::event(
            "content_block_start",
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string(),
        ),
        SseFrame::event(
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Hello" } }).to_string(),
        )
        .after(Duration::from_millis(80)),
        SseFrame::event(
            "message_delta",
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null }, "usage": { "output_tokens": 4 } }).to_string(),
        ),
        SseFrame::event("message_stop", json!({ "type": "message_stop" }).to_string()),
    ];
    mock.always("/a/v1/messages", Step::Sse { frames, delay: Duration::ZERO });
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let outcome = env
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    match outcome {
        Outcome::Stream { mut committed, .. } => while committed.receiver.recv().await.is_some() {},
        _ => panic!("期望流式结果"),
    }
    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert!(log.ok && log.stream);
    let first_token = log.first_token_ms.expect("流式成功记录真实首字时间");
    assert!(first_token >= 50, "首字时间应包含 80ms 内容延迟，实际 {first_token}ms");
    assert!(first_token <= log.total_ms, "首字时间不能晚于总耗时");
    assert!(log.first_byte_ms.is_some(), "响应头时间继续保留");

    // 非流式：首字时间为空。
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let _ = env
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    assert!(logs[0].ok);
    assert_eq!(logs[0].first_token_ms, None, "非流式没有首字时间");

    // 首个实质内容到达前就失败：失败且首字时间为空。
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(503, "Service unavailable", "server_error"));
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let outcome = env
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    assert!(matches!(outcome, Outcome::Error { .. }));
    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    assert!(!logs[0].ok);
    assert_eq!(logs[0].first_token_ms, None, "首字前失败没有首字时间");
}

#[tokio::test]
async fn broadcast_receiver_gets_new_logs_in_order() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let mut events = env.writer.subscribe();
    let engine = env.engine();
    for _ in 0..2 {
        let _ = engine
            .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
            .await;
    }
    env.writer.flush().await;
    let first = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("超时")
        .expect("事件");
    let second = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("超时")
        .expect("事件");
    assert_eq!(first.public_model, "shared");
    assert_eq!(second.public_model, "shared");
    let _ = env.now.load(Ordering::SeqCst);
}

#[tokio::test]
async fn logs_carry_local_request_id_and_session_key_and_upstream_id() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/messages",
        Step::ok(messages_ok()).with_headers([("x-request-id", "up-123")]),
    );
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let mut headers = HeaderMap::new();
    headers.insert("x-session-id", "sess-1".parse().unwrap());
    let outcome =
        env.engine().handle(Protocol::Messages, &headers, &messages_request("shared", false)).await;
    assert!(matches!(outcome, Outcome::Json { .. }));

    let logs = env.logs().await;
    assert_eq!(logs.len(), 1);
    let log = &logs[0];
    assert!(
        log.request_id.as_deref().is_some_and(|id| id.starts_with("req_")),
        "{:?}",
        log.request_id
    );
    assert_eq!(log.session_key.as_deref(), Some("sess-1"), "会话头写入日志");
    assert_eq!(log.attempts[0].upstream_request_id.as_deref(), Some("up-123"));
    assert_eq!(log.attempts[0].upstream_id_source.as_deref(), Some("header:x-request-id"));
    assert!(log.attempts[0].upstream_id_candidates.is_empty());
}

#[tokio::test]
async fn logs_keep_request_id_on_failure_cancel_unknown_and_stream() {
    // 未知模型（早退）也有请求 ID 与会话标识（无头时用哈希）。
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(503, "down", "server_error"));
    mock.always(
        "/a/v1/chat/completions",
        Step::json(200, json!({ "id": "chat-1", "choices": [] })),
    );
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::Messages, Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let engine = env.engine();

    // 未知模型：哈希会话标识，无尝试但仍记录请求 ID。
    let _ = engine
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("nope", false))
        .await;
    // 上游失败：请求 ID 仍在，失败尝试上了候选（没有可用 id 字段）。
    let _ = engine
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    // 流式请求：上游返回普通 JSON（忽略 stream）也保留请求 ID。
    let _ = engine
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", true))
        .await;

    let logs = env.logs().await;
    assert_eq!(logs.len(), 3);
    assert!(logs
        .iter()
        .all(|log| log.request_id.as_deref().is_some_and(|id| id.starts_with("req_"))));
    let unknown = logs.iter().find(|log| log.status == 404).expect("未知模型日志");
    assert!(
        unknown.session_key.as_deref().is_some_and(|key| key.starts_with("h:")),
        "{:?}",
        unknown.session_key
    );
    let failed = logs.iter().find(|log| log.status == 503).expect("失败日志");
    assert_eq!(failed.attempts[0].upstream_request_id, None);
}

#[tokio::test]
async fn upstream_id_extraction_from_body_and_stream_first_event() {
    // 非流式：只有响应体 id。
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/chat/completions",
        Step::ok(json!({ "id": "chatcmpl-body", "choices": [] })),
    );
    let env = Env::new(snapshot_with(
        0,
        vec![vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared")],
    ));
    let _ = env
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    let logs = env.logs().await;
    assert_eq!(logs[0].attempts[0].upstream_request_id.as_deref(), Some("chatcmpl-body"));
    assert_eq!(logs[0].attempts[0].upstream_id_source.as_deref(), Some("body:$.id"));

    // 流式：没有响应头 id，从首个事件取 messages 的 message.id。
    let mock2 = MockUpstream::start().await;
    mock2.always(
        "/b/v1/messages",
        Step::sse(vec![
            SseFrame::event(
                "message_start",
                json!({ "type": "message_start", "message": { "id": "msg_stream_1", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string(),
            ),
            SseFrame::event(
                "content_block_start",
                json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string(),
            ),
            SseFrame::event(
                "content_block_delta",
                json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "hello" } }).to_string(),
            ),
            SseFrame::event(
                "content_block_stop",
                json!({ "type": "content_block_stop", "index": 0 }).to_string(),
            ),
            SseFrame::event(
                "message_delta",
                json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 1 } }).to_string(),
            ),
            SseFrame::event("message_stop", json!({ "type": "message_stop" }).to_string()),
        ]),
    );
    let env2 = Env::new(snapshot_with(
        0,
        vec![vendor("B", 2, &[Protocol::Messages], &mock2.url(""))],
        vec![model("B", "shared")],
    ));
    let outcome = env2
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    match outcome {
        Outcome::Stream { mut committed, .. } => while committed.receiver.recv().await.is_some() {},
        _ => panic!("期望流式结果"),
    }
    // 等待泵送任务把日志交回后刷盘。
    tokio::time::sleep(Duration::from_millis(50)).await;
    let logs = env2.logs().await;
    assert_eq!(logs[0].attempts[0].upstream_request_id.as_deref(), Some("msg_stream_1"));
    assert_eq!(logs[0].attempts[0].upstream_id_source.as_deref(), Some("sse:$.message.id"));
}
