#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 运行日志的测试：初始化后日志文件存在，且不含明文密钥。

mod support;

use std::sync::Arc;
use std::time::Duration;

use ar_core::config::{Endpoint, ProxyConfig, Settings, Vendor};
use ar_core::failover::{Engine, Outcome, RejectedParams};
use ar_core::health::Health;
use ar_core::protocol::Protocol;
use ar_core::runlog::{init_run_logs, LOG_FILE_PREFIX};
use ar_core::session::SessionAffinity;
use ar_core::snapshot::{ConfigSnapshot, ConfigState};
use ar_core::store::ModelRecord;
use ar_core::upstream::client::ClientRegistry;
use http::HeaderMap;
use serde_json::json;
use support::mock_upstream::{MockUpstream, Step};

const VENDOR_SECRET: &str = "sk-runlog-secret-key-AAAA";

fn vendor(id: &str, priority: i64, base: &str) -> Vendor {
    let mut vendor = Vendor::new(format!("厂商{id}"), VENDOR_SECRET);
    vendor.id = id.to_owned();
    vendor.priority = priority;
    vendor.proxy = ProxyConfig::Direct;
    vendor.endpoints = vec![Endpoint {
        protocol: Protocol::Messages,
        base_url: format!("{base}/{}/v1", id.to_ascii_lowercase()),
    }];
    vendor
}

#[tokio::test]
async fn run_log_file_is_created_and_never_contains_plaintext_keys() {
    let dir = std::env::temp_dir().join(format!(
        "ar-runlog-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    ));
    let guard = init_run_logs(&dir, "debug").expect("初始化运行日志");

    let mock = MockUpstream::start().await;
    // A 的错误信息回显了厂商密钥；B 也不可用。
    mock.always(
        "/a/v1/messages",
        Step::json(
            503,
            json!({ "error": { "message": format!("upstream failed with key {VENDOR_SECRET}"), "code": "server_error" } }),
        ),
    );
    mock.always(
        "/b/v1/messages",
        Step::json(503, json!({ "error": { "message": "still down", "code": "server_error" } })),
    );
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
                model_id: "shared".to_owned(),
                is_chat: true,
                manual: false,
            },
        ],
        settings: Settings {
            access_key: "sk-ar-runlog-access-key".to_owned(),
            ..Settings::default()
        },
        ..ConfigSnapshot::default()
    };
    let config = Arc::new(ConfigState::new(snapshot));
    let engine = Engine::new(
        Arc::clone(&config),
        Arc::new(Health::default()),
        Arc::new(SessionAffinity::default()),
        Arc::new(ClientRegistry::new()),
        Arc::new(RejectedParams::new()),
    );
    let body = json!({ "model": "shared", "max_tokens": 16, "messages": [{ "role": "user", "content": "hi" }] });
    let outcome = engine.handle(Protocol::Messages, &HeaderMap::new(), &body).await;
    assert!(matches!(outcome, Outcome::Error { status: 503, .. }));

    // 丢弃守卫把缓冲刷入文件。
    drop(guard);
    tokio::time::sleep(Duration::from_millis(150)).await;

    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("读取日志目录") {
        let path = entry.expect("目录项").path();
        if path.is_file() {
            files.push(path);
        }
    }
    assert!(
        files.iter().any(|path| path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(LOG_FILE_PREFIX))),
        "日志文件应存在且以 {LOG_FILE_PREFIX} 开头: {files:?}"
    );
    let mut content = String::new();
    for path in &files {
        content.push_str(&std::fs::read_to_string(path).expect("读取日志文件"));
    }
    assert!(!content.is_empty(), "日志文件非空");
    assert!(content.contains("上游尝试失败"), "记录每次失败尝试: {content}");
    assert!(content.contains("所有目标都失败"), "记录最终结果: {content}");
    assert!(!content.contains(VENDOR_SECRET), "运行日志不能含明文密钥: {content}");
    assert!(content.contains("sk-***"), "密钥应为脱敏形式: {content}");

    let _ = std::fs::remove_dir_all(&dir);
}
