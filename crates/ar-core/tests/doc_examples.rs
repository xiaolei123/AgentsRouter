#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 验证文档 `docs/local-api.md` 里的每一个 curl 示例都能执行：起一个真实网关
//! （后面接模拟上游），把示例里的变量替换成本次测试的值，逐条用 bash 运行并检查输出。

mod support;

use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use ar_core::config::{Endpoint, ProxyConfig, Settings, Vendor};
use ar_core::failover::{Engine, RejectedParams};
use ar_core::gateway::Gateway;
use ar_core::health::Health;
use ar_core::protocol::Protocol;
use ar_core::session::SessionAffinity;
use ar_core::snapshot::{ConfigSnapshot, ConfigState};
use ar_core::store::ModelRecord;
use ar_core::upstream::client::ClientRegistry;
use serde_json::{json, Value};
use support::mock_upstream::{MockUpstream, SseFrame, Step};

const DOC: &str = include_str!("../../../docs/local-api.md");
const KEY: &str = "sk-ar-doc-example-key";

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定随机端口");
    listener.local_addr().expect("地址").port()
}

fn vendor(id: &str, priority: i64, base: &str) -> Vendor {
    let mut vendor = Vendor::new(format!("厂商{id}"), format!("key-{id}"));
    vendor.id = id.to_owned();
    vendor.priority = priority;
    vendor.proxy = ProxyConfig::Direct;
    vendor.endpoints = Protocol::ALL
        .iter()
        .map(|protocol| Endpoint {
            protocol: *protocol,
            base_url: format!("{base}/{}/v1", id.to_ascii_lowercase()),
        })
        .collect();
    vendor
}

fn chat_ok() -> Value {
    json!({
        "id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": "upstream-model",
        "choices": [{ "index": 0, "message": { "role": "assistant", "content": "Hello from mock." }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7 }
    })
}

fn messages_ok() -> Value {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "upstream-model",
        "content": [{ "type": "text", "text": "Hello from mock." }], "stop_reason": "end_turn", "stop_sequence": null,
        "usage": { "input_tokens": 3, "output_tokens": 4 }
    })
}

fn responses_ok() -> Value {
    json!({
        "id": "resp_1", "object": "response", "created_at": 1, "status": "completed", "model": "upstream-model",
        "output": [{ "type": "message", "id": "msg_1", "status": "completed", "role": "assistant",
                     "content": [{ "type": "output_text", "text": "Hello from mock.", "annotations": [] }] }],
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

fn stream_for(protocol: Protocol) -> Vec<SseFrame> {
    let text = "Hello from mock.";
    match protocol {
        Protocol::ChatCompletions => vec![
            SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
                "choices": [{ "index": 0, "delta": { "role": "assistant", "content": text }, "finish_reason": null }] }).to_string()),
            SseFrame::data(json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "upstream-model",
                "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] }).to_string()),
            SseFrame::data("[DONE]"),
        ],
        Protocol::Responses => vec![
            SseFrame::event("response.created", json!({ "type": "response.created", "response": { "id": "resp_1", "object": "response", "status": "in_progress", "model": "upstream-model", "output": [] } }).to_string()),
            SseFrame::event("response.output_text.delta", json!({ "type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "delta": text }).to_string()),
            SseFrame::event("response.completed", json!({ "type": "response.completed", "response": { "id": "resp_1", "object": "response", "status": "completed", "model": "upstream-model", "output": [], "usage": { "input_tokens": 3, "output_tokens": 4, "total_tokens": 7 } } }).to_string()),
        ],
        Protocol::Messages => vec![
            SseFrame::event("message_start", json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant", "model": "upstream-model", "content": [], "usage": { "input_tokens": 3, "output_tokens": 1 } } }).to_string()),
            SseFrame::event("content_block_start", json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }).to_string()),
            SseFrame::event("content_block_delta", json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }).to_string()),
            SseFrame::event("content_block_stop", json!({ "type": "content_block_stop", "index": 0 }).to_string()),
            SseFrame::event("message_delta", json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null }, "usage": { "output_tokens": 4 } }).to_string()),
            SseFrame::event("message_stop", json!({ "type": "message_stop" }).to_string()),
        ],
    }
}

/// 从文档里抽出所有 ```bash 代码块。
fn bash_blocks() -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in DOC.lines() {
        let trimmed = line.trim();
        if current.is_none() && trimmed == "```bash" {
            current = Some(Vec::new());
            continue;
        }
        if let Some(lines) = current.as_mut() {
            if trimmed == "```" {
                blocks.push(lines.join("\n"));
                current = None;
            } else {
                lines.push(line);
            }
        }
    }
    blocks
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_curl_example_in_the_docs_executes() {
    let mock = MockUpstream::start().await;
    for protocol in Protocol::ALL {
        mock.always(&format!("/a/v1/{}", protocol.relative_path()), Step::ok(ok_for(protocol)));
        mock.always(
            &format!("/b/v1/{}", protocol.relative_path()),
            Step::sse(stream_for(protocol)),
        );
    }
    let port = free_port();
    let snapshot = ConfigSnapshot {
        vendors: vec![vendor("A", 1, &mock.url("")), vendor("B", 2, &mock.url(""))],
        models: vec![
            ModelRecord {
                vendor_id: "A".to_owned(),
                model_id: "shared".to_owned(),
                is_chat: true,
                manual: false,
            },
            ModelRecord {
                vendor_id: "B".to_owned(),
                model_id: "stream-model".to_owned(),
                is_chat: true,
                manual: false,
            },
        ],
        settings: Settings {
            listen_host: "127.0.0.1".to_owned(),
            listen_port: port,
            access_key: KEY.to_owned(),
            require_access_key: true,
            max_attempts: 4,
            session_affinity: true,
        },
        ..ConfigSnapshot::default()
    };
    let config = Arc::new(ConfigState::new(snapshot));
    let engine = Arc::new(Engine::new(
        Arc::clone(&config),
        Arc::new(Health::default()),
        Arc::new(SessionAffinity::default()),
        Arc::new(ClientRegistry::new()),
        Arc::new(RejectedParams::new()),
    ));
    let gateway = Gateway::new(engine, Arc::clone(&config));
    let addr = gateway.start().await.expect("启动网关");

    let examples: Vec<String> = bash_blocks()
        .into_iter()
        .filter(|block| block.lines().any(|line| line.trim_start().starts_with("curl ")))
        .collect();
    assert!(examples.len() >= 10, "文档里应有足够多的 curl 示例，实际 {}", examples.len());

    for block in &examples {
        let expects_401 = block.contains("# expect: 401");
        let script = block.clone();
        let base = format!("http://{addr}");
        // 阻塞式调用放到阻塞线程池里，避免占住运行时的工作线程（网关任务要靠它们运行）。
        let output = tokio::task::spawn_blocking(move || {
            Command::new("bash")
                .arg("-c")
                .arg(&script)
                .env("AR_URL", &base)
                .env("AR_KEY", KEY)
                .env("AR_MODEL", "shared")
                .env("AR_STREAM_MODEL", "stream-model")
                .output()
        })
        .await
        .expect("等待命令")
        .unwrap_or_else(|error| panic!("无法运行 bash: {error}\n{block}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "示例失败（退出码 {:?}）:\n{block}\nstdout: {stdout}\nstderr: {stderr}",
            output.status.code()
        );
        assert!(!stdout.trim().is_empty(), "示例没有任何输出:\n{block}\nstderr: {stderr}");
        if expects_401 {
            assert_eq!(stdout.trim(), "401", "示例:\n{block}");
            continue;
        }
        if block.contains("\"stream\":true") {
            assert!(
                stdout.contains("data:") || stdout.contains("event:"),
                "流式示例应输出 SSE 帧:\n{block}\nstdout: {stdout}"
            );
            assert!(stdout.contains("Hello from mock."), "流式示例应包含正文:\n{stdout}");
        } else if block.contains("/v1/models/") {
            assert!(stdout.contains("\"id\":\"shared\""), "单个模型示例:\n{stdout}");
        } else if block.contains("/v1/models") {
            assert!(
                stdout.contains("\"object\":\"list\"") && stdout.contains("\"has_more\":false"),
                "{stdout}"
            );
        } else if block.contains("count_tokens") {
            assert!(stdout.contains("\"input_tokens\""), "{stdout}");
        } else {
            assert!(
                stdout.contains("Hello from mock."),
                "示例应包含模型正文:\n{block}\nstdout: {stdout}"
            );
        }
    }

    gateway.stop().await;
    tokio::time::sleep(Duration::from_millis(10)).await;
}
