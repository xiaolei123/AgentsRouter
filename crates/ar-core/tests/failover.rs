#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 故障转移的集成测试：提交边界、探测节流、响应头、参数修正重试、取消，以及
//! 「各类失败 × 三种入口协议」的矩阵。

mod support;

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ar_core::config::{Endpoint, ProxyConfig, Settings, Vendor};
use ar_core::failover::{
    Engine, Outcome, RejectedParams, HEADER_ATTEMPTS, HEADER_FALLBACK, HEADER_UPSTREAM,
};
use ar_core::failure::FailureClass;
use ar_core::health::{Health, HealthState, TargetRef};
use ar_core::protocol::Protocol;
use ar_core::session::SessionAffinity;
use ar_core::snapshot::{ConfigSnapshot, ConfigState};
use ar_core::store::ModelRecord;
use ar_core::upstream::client::ClientRegistry;
use http::HeaderMap;
use serde_json::{json, Value};
use support::mock_upstream::{MockUpstream, SseFrame, Step};

const TEXT: &str = "Hello from B.";

// ---------- 夹具与辅助 ----------

struct Harness {
    config: Arc<ConfigState>,
    health: Arc<Health>,
    sessions: Arc<SessionAffinity>,
    rejected: Arc<RejectedParams>,
    now: Arc<AtomicI64>,
}

impl Harness {
    fn new(snapshot: ConfigSnapshot) -> Self {
        let now = Arc::new(AtomicI64::new(1_000_000_000));
        let health_clock = {
            let now = Arc::clone(&now);
            Arc::new(move || now.load(Ordering::SeqCst))
        };
        let session_clock = {
            let now = Arc::clone(&now);
            Arc::new(move || now.load(Ordering::SeqCst))
        };
        Self {
            config: Arc::new(ConfigState::new(snapshot)),
            health: Arc::new(Health::new(health_clock)),
            sessions: Arc::new(SessionAffinity::new(session_clock)),
            rejected: Arc::new(RejectedParams::new()),
            now,
        }
    }

    fn engine(&self) -> Engine {
        Engine::new(
            Arc::clone(&self.config),
            Arc::clone(&self.health),
            Arc::clone(&self.sessions),
            Arc::new(ClientRegistry::new()),
            Arc::clone(&self.rejected),
        )
        .with_heartbeat(Duration::from_millis(40))
    }

    fn advance_ms(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }
}

/// 构造一个厂商：所有端点共用 `{base}/{id}/v1` 前缀，协议按给定列表。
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

fn snapshot(vendors: Vec<Vendor>, models: Vec<ModelRecord>) -> ConfigSnapshot {
    ConfigSnapshot {
        vendors,
        models,
        settings: Settings {
            access_key: "sk-ar-test".to_owned(),
            max_attempts: 4,
            ..Settings::default()
        },
        ..ConfigSnapshot::default()
    }
}

fn chat_request(model: &str, stream: bool) -> Value {
    json!({ "model": model, "messages": [{ "role": "user", "content": "hi" }], "stream": stream })
}

fn responses_request(model: &str, stream: bool) -> Value {
    json!({ "model": model, "input": "hi", "stream": stream })
}

fn messages_request(model: &str, stream: bool) -> Value {
    json!({ "model": model, "max_tokens": 64, "messages": [{ "role": "user", "content": "hi" }], "stream": stream })
}

fn request_for(protocol: Protocol, model: &str, stream: bool) -> Value {
    match protocol {
        Protocol::ChatCompletions => chat_request(model, stream),
        Protocol::Responses => responses_request(model, stream),
        Protocol::Messages => messages_request(model, stream),
    }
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

fn text_from_ok(protocol: Protocol, body: &Value) -> String {
    match protocol {
        Protocol::ChatCompletions => {
            body["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_owned()
        }
        Protocol::Responses => {
            body["output"][0]["content"][0]["text"].as_str().unwrap_or_default().to_owned()
        }
        Protocol::Messages => body["content"][0]["text"].as_str().unwrap_or_default().to_owned(),
    }
}

fn chat_stream() -> Vec<SseFrame> {
    vec![
        SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "role": "assistant", "content": "" }, "finish_reason": null }] }).to_string()),
        SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "content": "Hello " }, "finish_reason": null }] }).to_string()),
        SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "content": "from B." }, "finish_reason": null }] }).to_string()),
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

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn body_text(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Error { body, .. } => String::from_utf8_lossy(body).into_owned(),
        Outcome::Json { body, .. } => body.to_string(),
        Outcome::Stream { .. } => "<stream>".to_owned(),
        Outcome::Cancelled => "<cancelled>".to_owned(),
    }
}

async fn read_stream(outcome: Outcome) -> (HeaderMap, String) {
    match outcome {
        Outcome::Stream { headers, mut committed, .. } => {
            let mut text = committed.initial.join("");
            while let Some(frame) = committed.receiver.recv().await {
                text.push_str(&frame);
            }
            (headers, text)
        }
        other => panic!("期望流式结果，却是: {}", body_text(&other)),
    }
}

fn target(vendor_id: &str, protocol: Protocol, model: &str) -> TargetRef {
    TargetRef::new(vendor_id, protocol, model)
}

// ---------- 6.2 尝试循环与提交边界 ----------

#[tokio::test]
async fn primary_fails_secondary_succeeds_non_stream() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/messages",
        Step::error(503, "Service temporarily unavailable", "server_error"),
    );
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { status, body, headers } => {
            assert_eq!(status, 200);
            assert_eq!(body["content"][0]["text"], TEXT);
            assert_eq!(body["model"], "shared", "响应模型名写回客户端请求的名字");
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
            assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"));
        }
        other => panic!("期望成功响应: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/a/v1/messages").len(), 1);
    assert_eq!(mock.requests_for("/b/v1/messages").len(), 1);
    assert_eq!(
        harness.health.state_of(&target("A", Protocol::Messages, "shared")),
        HealthState::Cooling
    );
    assert_eq!(
        harness.health.state_of(&target("B", Protocol::Messages, "shared")),
        HealthState::Normal
    );
}

#[tokio::test]
async fn success_on_primary_has_fallback_false() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { headers, .. } => {
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("A/shared"));
            assert_eq!(header(&headers, HEADER_FALLBACK), Some("false"));
        }
        other => panic!("期望成功: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/b/v1/messages").len(), 0, "首选成功不尝试次选");
}

#[tokio::test]
async fn stream_error_event_before_content_switches_cleanly() {
    let mock = MockUpstream::start().await;
    // A 只发出生命周期事件，然后发出错误事件。
    let broken = vec![
        SseFrame::event(
            "message_start",
            json!({ "type": "message_start", "message": { "id": "msg_bad", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string(),
        ),
        SseFrame::event(
            "error",
            json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } }).to_string(),
        ),
    ];
    mock.always("/a/v1/messages", Step::sse(broken));
    mock.always("/b/v1/messages", Step::sse(messages_stream()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    let (headers, text) = read_stream(outcome).await;
    assert!(text.contains(TEXT), "客户端看到 B 的正文: {text}");
    assert!(!text.contains("Overloaded"), "客户端看不到 A 的失败: {text}");
    assert!(!text.contains("msg_bad"), "提交前缓冲的 A 的生命周期事件不会发给客户端");
    assert_eq!(text.matches("event: message_start").count(), 1);
    assert!(text.contains("message_stop"));
    assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
    assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"));
    assert_eq!(
        harness.health.state_of(&target("A", Protocol::Messages, "shared")),
        HealthState::Cooling
    );
    let a = mock.requests_for("/a/v1/messages");
    assert_eq!(a.len(), 1);
    // 失败原因归为瞬时故障。
    let issue = harness
        .health
        .active_issues()
        .into_iter()
        .find(|issue| issue.vendor_id == "A")
        .expect("A 有冷却记录");
    assert_eq!(issue.reason, Some(FailureClass::Transient));
}

#[tokio::test]
async fn lifecycle_only_stream_ending_before_content_switches() {
    let mock = MockUpstream::start().await;
    let empty_stream = vec![
        SseFrame::event("message_start", json!({ "type": "message_start", "message": { "id": "msg_bad", "type": "message", "role": "assistant", "model": "upstream-model", "content": [] } }).to_string()),
        SseFrame::comment("ping"),
    ];
    mock.always("/a/v1/messages", Step::sse(empty_stream));
    mock.always("/b/v1/messages", Step::sse(messages_stream()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    let (headers, text) = read_stream(outcome).await;
    assert!(text.contains(TEXT));
    assert!(!text.contains("msg_bad"));
    assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
    assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"));
    let issue = harness
        .health
        .active_issues()
        .into_iter()
        .find(|issue| issue.vendor_id == "A")
        .expect("A 有冷却记录");
    assert_eq!(issue.reason, Some(FailureClass::Unknown), "没有有效内容的流算未识别失败");
}

#[tokio::test]
async fn output_then_disconnect_does_not_switch() {
    let mock = MockUpstream::start().await;
    let partial = vec![
        SseFrame::event("message_start", json!({ "type": "message_start", "message": { "id": "msg_a", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string()),
        SseFrame::event("content_block_start", json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string()),
        SseFrame::event("content_block_delta", json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Partial from A." } }).to_string()),
    ];
    mock.always(
        "/a/v1/messages",
        Step::SseBreak { frames: partial, after: Duration::from_millis(30) },
    );
    mock.always("/b/v1/messages", Step::sse(messages_stream()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    let (headers, text) = read_stream(outcome).await;
    assert!(text.contains("Partial from A."), "已提交的内容原样发给客户端: {text}");
    assert!(!text.contains(TEXT), "提交后不切换到 B: {text}");
    assert!(text.contains("event: error"), "按客户端协议发送错误事件: {text}");
    assert!(text.contains("\"code\":\"transient\""), "{text}");
    assert_eq!(mock.requests_for("/b/v1/messages").len(), 0, "提交后不切换");
    assert_eq!(header(&headers, HEADER_UPSTREAM), Some("A/shared"));
    assert_eq!(
        harness.health.state_of(&target("A", Protocol::Messages, "shared")),
        HealthState::Normal
    );
}

#[tokio::test]
async fn buffer_over_limit_commits_before_any_substantive_content() {
    let mock = MockUpstream::start().await;
    let huge = vec![SseFrame::data(
        json!({
            "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
            "choices": [{ "index": 0, "delta": { "role": "assistant", "content": "" }, "finish_reason": null }],
            "pad": "x".repeat(300 * 1024)
        })
        .to_string(),
    )];
    mock.always(
        "/a/v1/chat/completions",
        Step::SseBreak { frames: huge, after: Duration::from_millis(300) },
    );
    mock.always("/b/v1/chat/completions", Step::sse(chat_stream()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let started = Instant::now();
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", true))
        .await;
    let elapsed = started.elapsed();
    match outcome {
        Outcome::Stream { committed, headers, .. } => {
            assert!(
                elapsed < Duration::from_millis(250),
                "超过 256 KiB 立即提交，不等上游（{elapsed:?}）"
            );
            assert!(!committed.initial.is_empty());
            assert!(committed.initial.join("").contains("pad"), "缓冲的帧随提交一起发出");
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("A/shared"));
            // 丢弃接收端：后台泵送任务随之结束。
            drop(committed.receiver);
        }
        other => panic!("期望立即提交的流: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/b/v1/chat/completions").len(), 0, "已提交不再切换");
}

#[tokio::test]
async fn non_stream_body_interruption_switches() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/chat/completions", Step::Hang { duration: Duration::from_millis(30) });
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { body, headers, .. } => {
            assert_eq!(body["choices"][0]["message"]["content"], TEXT);
            assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"));
        }
        other => panic!("响应体传输中断应切换: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/b/v1/chat/completions").len(), 1);
}

#[tokio::test]
async fn error_wrapped_in_200_json_body_is_a_failure() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/chat/completions",
        Step::ok(
            json!({ "error": { "message": "余额不足，请充值", "code": "insufficient_balance" } }),
        ),
    );
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { body, headers, .. } => {
            assert_eq!(body["choices"][0]["message"]["content"], TEXT);
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
        }
        other => panic!("200 包着的错误体应识别为失败: {}", body_text(&other)),
    }
    let issue = harness
        .health
        .active_issues()
        .into_iter()
        .find(|issue| issue.vendor_id == "A")
        .expect("A 有冷却记录");
    assert_eq!(issue.reason, Some(FailureClass::Quota));
    assert_eq!(issue.protocol, None, "额度耗尽是厂商级冷却");
}

#[tokio::test]
async fn responses_failed_event_in_stream_switches() {
    let mock = MockUpstream::start().await;
    let failed = vec![
        SseFrame::event("response.created", json!({ "type": "response.created", "response": { "id": "resp_bad", "object": "response", "status": "in_progress", "model": "upstream-model", "output": [] } }).to_string()),
        SseFrame::event(
            "response.failed",
            json!({ "type": "response.failed", "response": { "id": "resp_bad", "status": "failed", "error": { "code": "server_error", "message": "boom" } } }).to_string(),
        ),
    ];
    mock.always("/a/v1/responses", Step::sse(failed));
    mock.always("/b/v1/responses", Step::sse(responses_stream()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Responses], &mock.url("")),
            vendor("B", 2, &[Protocol::Responses], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Responses, &HeaderMap::new(), &responses_request("shared", true))
        .await;
    let (headers, text) = read_stream(outcome).await;
    assert!(text.contains(TEXT), "{text}");
    assert!(!text.contains("resp_bad"), "A 的生命周期事件不会泄露给客户端");
    assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
}

#[tokio::test]
async fn first_byte_timeout_switches_to_next_target() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()).after(Duration::from_millis(400)));
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let mut slow = vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""));
    slow.timeouts.first_byte_ms = 60;
    let snapshot = snapshot(
        vec![slow, vendor("B", 2, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let started = Instant::now();
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    assert!(started.elapsed() < Duration::from_millis(350), "按该厂商的首字节超时判定");
    match outcome {
        Outcome::Json { headers, .. } => {
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
            assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"));
        }
        other => panic!("首字节超时应按瞬时故障切换: {}", body_text(&other)),
    }
    let issue = harness
        .health
        .active_issues()
        .into_iter()
        .find(|issue| issue.vendor_id == "A")
        .expect("A 有冷却记录");
    assert_eq!(issue.reason, Some(FailureClass::Transient));
}

#[tokio::test]
async fn post_commit_idle_timeout_ends_stream_with_error_and_never_switches() {
    let mock = MockUpstream::start().await;
    let partial = vec![
        SseFrame::event("message_start", json!({ "type": "message_start", "message": { "id": "msg_a", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string()),
        SseFrame::event("content_block_start", json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string()),
        SseFrame::event("content_block_delta", json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "hi" } }).to_string()),
    ];
    mock.always(
        "/a/v1/messages",
        Step::SseBreak { frames: partial, after: Duration::from_secs(5) },
    );
    mock.always("/b/v1/messages", Step::sse(messages_stream()));
    let mut a = vendor("A", 1, &[Protocol::Messages], &mock.url(""));
    a.timeouts.idle_ms = 70;
    let snapshot = snapshot(
        vec![a, vendor("B", 2, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let started = Instant::now();
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    let (headers, text) = read_stream(outcome).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "空闲超时后立即结束流: {:?}",
        started.elapsed()
    );
    assert!(text.contains("hi"));
    assert!(text.contains("event: error"), "提交后以错误事件结束流: {text}");
    assert!(text.contains("\"code\":\"transient\""), "{text}");
    assert_eq!(header(&headers, HEADER_UPSTREAM), Some("A/shared"));
    assert_eq!(mock.requests_for("/b/v1/messages").len(), 0);
    assert_eq!(
        harness.health.state_of(&target("A", Protocol::Messages, "shared")),
        HealthState::Normal
    );
}

// ---------- 6.3 永不拒绝与探测节流 ----------

#[tokio::test]
async fn all_cooled_picks_earliest_expiring_and_probes_after_window() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let a = target("A", Protocol::Messages, "shared");
    let b = target("B", Protocol::Messages, "shared");
    // A 凭据失效冷却 30 分钟；B 限流冷却 120 秒（更早到期）。
    harness.health.record_failure(&a, FailureClass::Credential, None, Some(401), "bad key");
    harness.health.record_failure(
        &b,
        FailureClass::RateLimit,
        Some(Duration::from_secs(120)),
        Some(429),
        "slow down",
    );
    // 探测窗口过了之后请求：应选冷却最早到期的 B 发出探测。
    harness.advance_ms(2_000);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { headers, body, .. } => {
            assert_eq!(body["content"][0]["text"], TEXT);
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
        }
        other => panic!("全部冷却时仍要放行探测: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/a/v1/messages").len(), 0, "冷得更久的 A 不是最先到期的");
    assert_eq!(mock.requests_for("/b/v1/messages").len(), 1);
    // 探测成功：B 恢复；A 仍在冷却。
    assert!(harness.health.is_available(&b), "成功后清除该目标的冷却");
    assert!(!harness.health.is_available(&a));
}

#[tokio::test]
async fn all_cooled_within_probe_window_replays_last_failure() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let a = target("A", Protocol::Messages, "shared");
    let b = target("B", Protocol::Messages, "shared");
    harness.health.record_failure(&a, FailureClass::Credential, None, Some(401), "bad key");
    harness.health.record_failure(
        &b,
        FailureClass::RateLimit,
        Some(Duration::from_secs(120)),
        Some(429),
        "slow down",
    );
    // 不等待：2 秒窗口内，直接回放 B 最近一次失败，不发往上游。
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Error { status, body, headers, .. } => {
            assert_eq!(status, 429, "回放最近一次失败的状态码");
            let body = String::from_utf8_lossy(&body).into_owned();
            assert!(body.contains("slow down"), "{body}");
            assert!(body.contains("rate_limit"), "{body}");
            let attempts = header(&headers, HEADER_ATTEMPTS).unwrap_or_default();
            assert!(attempts.contains("B:rate_limit"), "{attempts}");
            assert!(attempts.contains("replay"), "{attempts}");
        }
        other => panic!("探测窗口内应直接回放失败: {}", body_text(&other)),
    }
    assert_eq!(mock.hit_count(), 0, "窗口内不发往任何上游");
}

#[tokio::test]
async fn single_cooled_target_is_still_tried() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![vendor("A", 1, &[Protocol::ChatCompletions], &mock.url(""))],
        vec![model("A", "shared")],
    );
    let harness = Harness::new(snapshot);
    let a = target("A", Protocol::ChatCompletions, "shared");
    harness.health.record_failure(&a, FailureClass::Credential, None, Some(401), "bad key");
    // 窗口内：回放。
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    assert!(matches!(outcome, Outcome::Error { status: 401, .. }), "{}", body_text(&outcome));
    assert_eq!(mock.hit_count(), 0);
    // 过了 2 秒：单个目标也照常尝试。
    harness.advance_ms(2_000);
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { body, .. } => assert_eq!(body["choices"][0]["message"]["content"], TEXT),
        other => panic!("唯一的目标在冷却也要尝试: {}", body_text(&other)),
    }
    assert_eq!(mock.hit_count(), 1);
    assert!(harness.health.is_available(&a));
}

#[tokio::test]
async fn probe_throttle_allows_one_probe_per_two_seconds_per_target() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(401, "invalid api key", "invalid_api_key"));
    let snapshot = snapshot(
        vec![vendor("A", 1, &[Protocol::Messages], &mock.url(""))],
        vec![model("A", "shared")],
    );
    let harness = Harness::new(snapshot);
    let engine = harness.engine();
    let request = messages_request("shared", false);

    // 第 1 次：健康请求 → 401 → 凭据失效冷却。
    let first = engine.handle(Protocol::Messages, &HeaderMap::new(), &request).await;
    assert!(matches!(first, Outcome::Error { status: 401, .. }), "{}", body_text(&first));
    assert_eq!(mock.hit_count(), 1);

    // 紧接着的请求在探测窗口内：回放，不发往上游。
    let second = engine.handle(Protocol::Messages, &HeaderMap::new(), &request).await;
    match &second {
        Outcome::Error { status, headers, body, .. } => {
            assert_eq!(*status, 401);
            assert!(String::from_utf8_lossy(body).contains("invalid api key"));
            let attempts = header(headers, HEADER_ATTEMPTS).unwrap_or_default();
            assert!(attempts.contains("A:credential(replay)"), "{attempts}");
        }
        other => panic!("{}", body_text(other)),
    }
    assert_eq!(mock.hit_count(), 1, "窗口内不发往上游");

    // 1.999 秒后仍在窗口内。
    harness.advance_ms(1_999);
    let _ = engine.handle(Protocol::Messages, &HeaderMap::new(), &request).await;
    assert_eq!(mock.hit_count(), 1);

    // 满 2 秒：放行一个探测；探测又失败，重新进入冷却与窗口。
    harness.advance_ms(1);
    let _ = engine.handle(Protocol::Messages, &HeaderMap::new(), &request).await;
    assert_eq!(mock.hit_count(), 2);
    let _ = engine.handle(Protocol::Messages, &HeaderMap::new(), &request).await;
    assert_eq!(mock.hit_count(), 2, "探测后的 2 秒内其余请求不再发往上游");

    // 再过 2 秒：又放行一个探测。
    harness.advance_ms(2_000);
    let _ = engine.handle(Protocol::Messages, &HeaderMap::new(), &request).await;
    assert_eq!(mock.hit_count(), 3);
}

#[tokio::test]
async fn max_attempts_limits_targets() {
    let mock = MockUpstream::start().await;
    for id in ["A", "B", "C"] {
        mock.always(
            &format!("/{}/v1/messages", id.to_ascii_lowercase()),
            Step::error(500, "internal error", "server_error"),
        );
    }
    for id in ["D", "E", "F"] {
        mock.always(&format!("/{}/v1/messages", id.to_ascii_lowercase()), Step::ok(messages_ok()));
    }
    let ids = ["A", "B", "C", "D", "E", "F"];
    let vendors: Vec<Vendor> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| vendor(id, index as i64, &[Protocol::Messages], &mock.url("")))
        .collect();
    let models: Vec<ModelRecord> = ids.iter().map(|id| model(id, "shared")).collect();
    let harness = Harness::new(snapshot(vendors, models));
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { headers, .. } => {
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("D/shared"));
            assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"));
        }
        other => panic!("第 4 个目标应成功: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/d/v1/messages").len(), 1);
    assert_eq!(mock.requests_for("/e/v1/messages").len(), 0, "第 5 个目标不被尝试");
    assert_eq!(mock.requests_for("/f/v1/messages").len(), 0, "第 6 个目标不被尝试");
}

// ---------- 6.4 失败返回与响应头 ----------

#[tokio::test]
async fn all_failed_returns_primary_error_and_attempts_header() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/chat/completions",
        Step::error(429, "Rate limit reached for requests", "rate_limit_exceeded"),
    );
    mock.always(
        "/b/v1/chat/completions",
        Step::error(401, "Incorrect API key provided", "invalid_api_key"),
    );
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    match outcome {
        Outcome::Error { status, body, content_type, headers } => {
            assert_eq!(status, 429, "状态码来自首选目标 A");
            let body = String::from_utf8_lossy(&body).into_owned();
            assert!(body.contains("Rate limit reached"), "错误体来自首选目标 A: {body}");
            assert_eq!(content_type, "application/json");
            let attempts = header(&headers, HEADER_ATTEMPTS).expect("有尝试轨迹头");
            assert!(attempts.contains("A:rate_limit"), "{attempts}");
            assert!(attempts.contains("B:credential"), "{attempts}");
            assert!(header(&headers, HEADER_UPSTREAM).is_none());
        }
        other => panic!("期望全部失败的错误结果: {}", body_text(&other)),
    }
    assert_eq!(
        harness.health.state_of(&target("A", Protocol::ChatCompletions, "shared")),
        HealthState::Cooling
    );
    assert_eq!(
        harness.health.state_of(&target("B", Protocol::ChatCompletions, "shared")),
        HealthState::Cooling
    );
    // B 是凭据失效：厂商级冷却。
    let b_issues: Vec<_> =
        harness.health.active_issues().into_iter().filter(|issue| issue.vendor_id == "B").collect();
    assert_eq!(b_issues.len(), 1);
    assert_eq!(b_issues[0].protocol, None);
}

#[tokio::test]
async fn cross_protocol_failure_builds_error_in_client_protocol_shape() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(500, "boom from A", "server_error"));
    mock.always("/b/v1/messages", Step::error(503, "busy from B", "overloaded_error"));
    // Chat 客户端；两家厂商都只讲 Messages → 跨协议。
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    match outcome {
        Outcome::Error { status, body, headers, .. } => {
            assert_eq!(status, 500, "状态码来自首选目标");
            let json: Value = serde_json::from_slice(&body).expect("按 Chat 协议的错误体");
            assert!(
                json["error"]["message"].as_str().unwrap_or_default().contains("boom from A"),
                "{json}"
            );
            assert_eq!(json["error"]["code"], "transient");
            let attempts = header(&headers, HEADER_ATTEMPTS).unwrap_or_default();
            assert!(attempts.contains("A:transient"), "{attempts}");
            assert!(attempts.contains("B:transient"), "{attempts}");
        }
        other => panic!("{}", body_text(&other)),
    }
    // 跨协议时上游请求确实是 Messages 形状。
    let sent = mock.requests_for("/a/v1/messages")[0].json().expect("JSON 请求体");
    assert!(sent["messages"].is_array(), "{sent}");
    assert_eq!(sent["max_tokens"], 32_000, "Messages 缺省输出上限");
    assert_eq!(sent["stream"], false);
}

// ---------- 6.5 参数修正重试与被拒参数缓存 ----------

#[tokio::test]
async fn rejected_param_is_retried_without_it_then_remembered() {
    let mock = MockUpstream::start().await;
    let reject_temperature = json!({
        "error": {
            "message": "Unsupported parameter: 'temperature' is not supported with this model.",
            "type": "invalid_request_error", "param": "temperature", "code": "unsupported_parameter"
        }
    });
    mock.enqueue(
        "/a/v1/chat/completions",
        [Step::json(400, reject_temperature), Step::ok(chat_ok()), Step::ok(chat_ok())],
    );
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let engine = harness.engine();
    let mut request = chat_request("shared", false);
    request["temperature"] = json!(0.3);

    // 第一次：400 拒绝 temperature → 去掉后对同一目标重试 → 成功。
    let outcome = engine.handle(Protocol::ChatCompletions, &HeaderMap::new(), &request).await;
    match outcome {
        Outcome::Json { headers, body, .. } => {
            assert_eq!(body["choices"][0]["message"]["content"], TEXT);
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("A/shared"));
        }
        other => panic!("去掉被拒参数后应重试成功: {}", body_text(&other)),
    }
    let requests = mock.requests_for("/a/v1/chat/completions");
    assert_eq!(requests.len(), 2, "同一目标重试一次");
    assert_eq!(requests[0].json().unwrap()["temperature"], 0.3, "第一次带了 temperature");
    assert!(requests[1].json().unwrap().get("temperature").is_none(), "重试时去掉了 temperature");
    assert_eq!(mock.requests_for("/b/v1/chat/completions").len(), 0, "没有切换到 B");
    // 这次参数拒绝没有记入健康度。
    assert!(harness.health.is_available(&target("A", Protocol::ChatCompletions, "shared")));
    assert_eq!(harness.rejected.params_for("A", "shared"), vec!["temperature".to_owned()]);

    // 第二次：同样的请求；被拒参数被提前去掉，只发一次、不带 temperature。
    let outcome = engine.handle(Protocol::ChatCompletions, &HeaderMap::new(), &request).await;
    assert!(matches!(outcome, Outcome::Json { .. }), "{}", body_text(&outcome));
    let requests = mock.requests_for("/a/v1/chat/completions");
    assert_eq!(requests.len(), 3, "记住之后不再多一个往返");
    assert!(requests[2].json().unwrap().get("temperature").is_none());
}

#[tokio::test]
async fn invalid_value_is_not_retried_and_request_fault_returns_to_client() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/chat/completions",
        Step::json(
            400,
            json!({
                "error": {
                    "message": "Invalid value for 'temperature': must be between 0 and 2",
                    "type": "invalid_request_error", "param": "temperature"
                }
            }),
        ),
    );
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let mut request = chat_request("shared", false);
    request["temperature"] = json!(9.9);
    let outcome =
        harness.engine().handle(Protocol::ChatCompletions, &HeaderMap::new(), &request).await;
    match outcome {
        Outcome::Error { status, body, .. } => {
            assert_eq!(status, 400);
            let body = String::from_utf8_lossy(&body).into_owned();
            assert!(body.contains("Invalid value"), "错误原样返回客户端: {body}");
        }
        other => panic!("取值不合法应直接返回错误: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/a/v1/chat/completions").len(), 1, "不重试");
    assert_eq!(mock.requests_for("/b/v1/chat/completions").len(), 0, "不切换");
    assert!(harness.health.is_available(&target("A", Protocol::ChatCompletions, "shared")));
    assert!(harness.rejected.params_for("A", "shared").is_empty());
}

#[tokio::test]
async fn context_length_exceeded_does_not_switch_or_cool() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/chat/completions",
        Step::error(
            400,
            "This model's maximum context length is 128000 tokens. However, your messages resulted in 150000 tokens.",
            "context_length_exceeded",
        ),
    );
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    match outcome {
        Outcome::Error { status, body, headers, .. } => {
            assert_eq!(status, 400);
            assert!(String::from_utf8_lossy(&body).contains("maximum context length"));
            assert!(header(&headers, HEADER_ATTEMPTS).is_none(), "请求本身的问题没有尝试轨迹");
        }
        other => panic!("{}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/b/v1/chat/completions").len(), 0, "不切换");
    assert!(harness.health.active_issues().is_empty(), "不记入健康度");
}

// ---------- 6.6 客户端断开 ----------

#[tokio::test]
async fn dropping_the_handler_future_cancels_waiting_and_stops_further_attempts() {
    let mock = MockUpstream::start().await;
    mock.enqueue("/a/v1/chat/completions", [Step::ok(chat_ok()).after(Duration::from_millis(300))]);
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()));
    mock.always("/b/v1/chat/completions", Step::ok(chat_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::ChatCompletions], &mock.url("")),
            vendor("B", 2, &[Protocol::ChatCompletions], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let engine = harness.engine();
    let request = chat_request("shared", false);
    {
        let headers = HeaderMap::new();
        let future = engine.handle(Protocol::ChatCompletions, &headers, &request);
        tokio::pin!(future);
        tokio::select! {
            _ = &mut future => panic!("请求不应在 50ms 内完成"),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
        // future 在这里被丢弃，等同于客户端断开。
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(mock.requests_for("/a/v1/chat/completions").len(), 1);
    assert_eq!(mock.requests_for("/b/v1/chat/completions").len(), 0, "断开后不尝试次选目标");
    assert!(harness.health.active_issues().is_empty(), "取消不影响厂商健康状态");
    assert!(harness.health.is_available(&target("A", Protocol::ChatCompletions, "shared")));
    // 之后的新请求一切正常。
    let outcome = engine
        .handle(Protocol::ChatCompletions, &HeaderMap::new(), &chat_request("shared", false))
        .await;
    assert!(matches!(outcome, Outcome::Json { .. }), "{}", body_text(&outcome));
    assert_eq!(mock.requests_for("/a/v1/chat/completions").len(), 2);
}

#[tokio::test]
async fn dropping_stream_receiver_ends_pump_without_switching() {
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
    mock.always("/b/v1/messages", Step::sse(messages_stream()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &HeaderMap::new(), &messages_request("shared", true))
        .await;
    match outcome {
        Outcome::Stream { committed, .. } => {
            assert!(committed.initial.join("").contains("from A."));
            drop(committed);
        }
        other => panic!("{}", body_text(&other)),
    }
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(mock.requests_for("/b/v1/messages").len(), 0);
    assert!(harness.health.is_available(&target("A", Protocol::Messages, "shared")));
}

// ---------- 6.7 故障转移矩阵 ----------

struct MatrixCase {
    name: &'static str,
    step: fn() -> Step,
    expected: FailureClass,
}

fn cases() -> Vec<MatrixCase> {
    vec![
        MatrixCase {
            name: "credential",
            step: || {
                Step::json(
                    401,
                    json!({ "error": { "message": "Incorrect API key provided", "code": "invalid_api_key" } }),
                )
            },
            expected: FailureClass::Credential,
        },
        MatrixCase {
            name: "quota",
            step: || {
                Step::json(
                    429,
                    json!({ "error": { "message": "You exceeded your current quota", "code": "insufficient_quota" } }),
                )
            },
            expected: FailureClass::Quota,
        },
        MatrixCase {
            name: "model_unavailable",
            step: || {
                Step::json(
                    404,
                    json!({ "error": { "message": "The model `shared` does not exist", "code": "model_not_found" } }),
                )
            },
            expected: FailureClass::ModelUnavailable,
        },
        MatrixCase {
            name: "rate_limit",
            step: || {
                Step::json(
                    429,
                    json!({ "error": { "message": "Rate limit reached for requests", "code": "rate_limit_exceeded" } }),
                )
            },
            expected: FailureClass::RateLimit,
        },
        MatrixCase {
            name: "transient",
            step: || {
                Step::json(
                    503,
                    json!({ "error": { "message": "Service unavailable", "code": "server_error" } }),
                )
            },
            expected: FailureClass::Transient,
        },
        MatrixCase {
            name: "region_blocked",
            step: || {
                Step::json(
                    403,
                    json!({ "error": { "message": "Country, region, or territory not supported", "code": "unsupported_country_region_territory" } }),
                )
            },
            expected: FailureClass::RegionBlocked,
        },
        MatrixCase {
            name: "unknown_html_404",
            step: || Step::Text {
                status: 404,
                content_type: "text/html",
                body: "<html><body><h1>404 Not Found</h1></body></html>".to_owned(),
                delay: Duration::ZERO,
            },
            expected: FailureClass::Unknown,
        },
    ]
}

#[tokio::test]
async fn failure_matrix_every_class_times_three_ingress_protocols() {
    for protocol in Protocol::ALL {
        for case in cases() {
            let mock = MockUpstream::start().await;
            mock.always(&format!("/a/v1/{}", protocol.relative_path()), (case.step)());
            mock.always(&format!("/b/v1/{}", protocol.relative_path()), Step::ok(ok_for(protocol)));
            let snapshot = snapshot(
                vec![
                    vendor("A", 1, &[protocol], &mock.url("")),
                    vendor("B", 2, &[protocol], &mock.url("")),
                ],
                vec![model("A", "shared"), model("B", "shared")],
            );
            let harness = Harness::new(snapshot);
            let outcome = harness
                .engine()
                .handle(protocol, &HeaderMap::new(), &request_for(protocol, "shared", false))
                .await;
            let label = format!("{protocol} × {}", case.name);
            match outcome {
                Outcome::Json { headers, body, .. } => {
                    assert_eq!(
                        text_from_ok(protocol, &body),
                        TEXT,
                        "{label}: 次选目标的干净成功响应"
                    );
                    assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"), "{label}");
                    assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"), "{label}");
                    assert!(
                        header(&headers, HEADER_ATTEMPTS).is_none(),
                        "{label}: 成功响应不带尝试轨迹头"
                    );
                }
                other => panic!("{label}: 期望切换后成功，却是 {}", body_text(&other)),
            }
            assert_eq!(
                mock.requests_for(&format!("/a/v1/{}", protocol.relative_path())).len(),
                1,
                "{label}"
            );
            assert_eq!(
                mock.requests_for(&format!("/b/v1/{}", protocol.relative_path())).len(),
                1,
                "{label}"
            );
            let a = target("A", protocol, "shared");
            assert!(!harness.health.is_available(&a), "{label}: 首选目标进入冷却");
            let issue = harness
                .health
                .active_issues()
                .into_iter()
                .find(|issue| issue.vendor_id == "A")
                .unwrap_or_else(|| panic!("{label}: 缺少 A 的健康记录"));
            assert_eq!(issue.reason, Some(case.expected), "{label}");
            assert_eq!(
                harness.health.state_of(&target("B", protocol, "shared")),
                HealthState::Normal,
                "{label}"
            );
        }
    }
}

#[tokio::test]
async fn failure_matrix_request_fault_times_three_ingress_protocols() {
    for protocol in Protocol::ALL {
        let mock = MockUpstream::start().await;
        let fault = Step::json(
            400,
            json!({ "error": { "message": "This model's maximum context length is 128000 tokens", "code": "context_length_exceeded" } }),
        );
        mock.always(&format!("/a/v1/{}", protocol.relative_path()), fault.clone());
        mock.always(&format!("/b/v1/{}", protocol.relative_path()), Step::ok(ok_for(protocol)));
        let snapshot = snapshot(
            vec![
                vendor("A", 1, &[protocol], &mock.url("")),
                vendor("B", 2, &[protocol], &mock.url("")),
            ],
            vec![model("A", "shared"), model("B", "shared")],
        );
        let harness = Harness::new(snapshot);
        let outcome = harness
            .engine()
            .handle(protocol, &HeaderMap::new(), &request_for(protocol, "shared", false))
            .await;
        match outcome {
            Outcome::Error { status, body, headers, .. } => {
                assert_eq!(status, 400, "{protocol}");
                assert!(
                    String::from_utf8_lossy(&body).contains("maximum context length"),
                    "{protocol}"
                );
                assert!(header(&headers, HEADER_ATTEMPTS).is_none(), "{protocol}: 不切换");
            }
            other => panic!("{protocol}: 请求本身的问题应原样返回错误，却是 {}", body_text(&other)),
        }
        assert_eq!(
            mock.requests_for(&format!("/b/v1/{}", protocol.relative_path())).len(),
            0,
            "{protocol}: 不切换到次选"
        );
        assert!(harness.health.active_issues().is_empty(), "{protocol}: 不记入健康度");
    }
}

#[tokio::test]
async fn failure_matrix_stream_mode_primary_fails_secondary_succeeds() {
    for protocol in Protocol::ALL {
        let mock = MockUpstream::start().await;
        let bad = match protocol {
            Protocol::ChatCompletions => Step::json(
                429,
                json!({ "error": { "message": "Rate limit reached", "code": "rate_limit_exceeded" } }),
            ),
            Protocol::Responses => Step::json(
                401,
                json!({ "error": { "message": "Incorrect API key", "code": "invalid_api_key" } }),
            ),
            Protocol::Messages => Step::json(
                503,
                json!({ "error": { "message": "Service unavailable", "code": "server_error" } }),
            ),
        };
        mock.always(&format!("/a/v1/{}", protocol.relative_path()), bad);
        mock.always(
            &format!("/b/v1/{}", protocol.relative_path()),
            Step::sse(stream_for(protocol)),
        );
        let snapshot = snapshot(
            vec![
                vendor("A", 1, &[protocol], &mock.url("")),
                vendor("B", 2, &[protocol], &mock.url("")),
            ],
            vec![model("A", "shared"), model("B", "shared")],
        );
        let harness = Harness::new(snapshot);
        let outcome = harness
            .engine()
            .handle(protocol, &HeaderMap::new(), &request_for(protocol, "shared", true))
            .await;
        let (headers, text) = read_stream(outcome).await;
        assert!(text.contains("Hello ") && text.contains("from B."), "{protocol}: {text}");
        assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"), "{protocol}");
        assert_eq!(header(&headers, HEADER_FALLBACK), Some("true"), "{protocol}");
    }
}

// ---------- 会话粘性（7.x 补充） ----------

#[tokio::test]
async fn session_affinity_binds_after_successful_failover_and_can_be_disabled() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/messages", Step::error(503, "Service unavailable", "server_error"));
    mock.always("/b/v1/messages", Step::ok(messages_ok()));
    let snapshot = snapshot(
        vec![
            vendor("A", 1, &[Protocol::Messages], &mock.url("")),
            vendor("B", 2, &[Protocol::Messages], &mock.url("")),
        ],
        vec![model("A", "shared"), model("B", "shared")],
    );
    let harness = Harness::new(snapshot);
    let mut headers = HeaderMap::new();
    headers.insert("x-session-id", "s1".parse().unwrap());

    // 第一次：首选 A 失败，B 成功；会话绑定到实际成功的 B。
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &headers, &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { status, headers, .. } => {
            assert_eq!(status, 200);
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
        }
        other => panic!("期望 B 成功: {}", body_text(&other)),
    }
    assert_eq!(harness.sessions.bound_vendor("s1").as_deref(), Some("B"));

    // 恢复 A 的健康后，同一会话的下一次请求直接先试 B，不再请求 A。
    harness.health.clear_vendor("A");
    let a_requests = mock.requests_for("/a/v1/messages").len();
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &headers, &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { headers, .. } => {
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("B/shared"));
        }
        other => panic!("期望粘住 B: {}", body_text(&other)),
    }
    assert_eq!(mock.requests_for("/a/v1/messages").len(), a_requests, "粘性把 B 排到首位");

    // 关闭会话粘性：同一会话回到按厂商优先级排序，先试已恢复的 A。
    let mut disabled = (*harness.config.snapshot()).clone();
    disabled.settings.session_affinity = false;
    harness.config.replace(disabled);
    mock.always("/a/v1/messages", Step::ok(messages_ok()));
    let outcome = harness
        .engine()
        .handle(Protocol::Messages, &headers, &messages_request("shared", false))
        .await;
    match outcome {
        Outcome::Json { headers, .. } => {
            assert_eq!(header(&headers, HEADER_UPSTREAM), Some("A/shared"));
        }
        other => panic!("期望关闭粘性后回到 A: {}", body_text(&other)),
    }
}
