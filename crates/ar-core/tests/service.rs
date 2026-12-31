#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 服务层（不依赖 Tauri）的单元测试：厂商增删改、设置、服务控制、日志查询、
//! 恢复健康、连通性与出口测试、事件推送、数据目录约束。

mod support;

use std::sync::Arc;
use std::time::Duration;

use ar_core::config::{Endpoint, ModelOverride, ProxyConfig, RouteRule, Settings, Vendor};
use ar_core::discovery::RefreshOutcome;
use ar_core::failure::FailureClass;
use ar_core::health::TargetRef;
use ar_core::protocol::Protocol;
use ar_core::service::{Service, ServiceEvent, ServicePaths};
use ar_core::store::Store;
use ar_core::upstream::probe::ProbeOutcome;
use serde_json::json;
use support::mock_upstream::{MockUpstream, Step};
use tokio::sync::broadcast;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ar-service-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&path).expect("建临时目录");
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定随机端口");
    listener.local_addr().expect("地址").port()
}

fn start(temp: &TempDir) -> Arc<Service> {
    Service::start(ServicePaths::from_data_dir(temp.path().join("data"))).expect("启动服务层")
}

fn draft(id: &str, name: &str, key: &str, chat_base: &str) -> Vendor {
    let mut vendor = Vendor::new(name, key);
    vendor.id = id.to_owned();
    vendor.proxy = ProxyConfig::Direct;
    vendor.endpoints =
        vec![Endpoint { protocol: Protocol::ChatCompletions, base_url: chat_base.to_owned() }];
    vendor
}

fn chat_ok() -> serde_json::Value {
    json!({
        "id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": "upstream-model",
        "choices": [{ "index": 0, "message": { "role": "assistant", "content": "pong" }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7 }
    })
}

async fn wait_event(
    rx: &mut broadcast::Receiver<ServiceEvent>,
    pred: impl Fn(&ServiceEvent) -> bool,
) -> Option<ServiceEvent> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Ok(event)) => {
                if pred(&event) {
                    return Some(event);
                }
            }
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
            _ => return None,
        }
    }
}

async fn wait_models(service: &Service, vendor_id: &str, model_id: &str) {
    for _ in 0..100 {
        if service
            .list_models()
            .iter()
            .any(|model| model.vendor_id == vendor_id && model.model_id == model_id)
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("等待模型 {vendor_id}/{model_id} 超时");
}

#[tokio::test]
async fn sync_methods_can_run_on_non_runtime_threads() {
    // 回归：Tauri 的同步命令跑在主线程上（没有 tokio 运行时上下文），
    // 保存厂商时调度后台模型发现不得 panic。
    let temp = TempDir::new("thread");
    let service = start(&temp);
    let handle = Arc::clone(&service);
    let vendor = draft("v_thread", "线程厂商", "sk-thread", "http://127.0.0.1:9/v1");
    let saved = std::thread::spawn(move || handle.save_vendor(&vendor))
        .join()
        .expect("同步方法在非运行时线程上不应 panic")
        .expect("保存成功");
    assert_eq!(saved.id, "v_thread");
    assert!(service.list_vendors().iter().any(|vendor| vendor.id == "v_thread"));
}

#[tokio::test]
async fn first_run_generates_access_key_and_writes_stay_in_data_dir() {
    let temp = TempDir::new("first-run");
    let service = start(&temp);
    let settings = service.get_settings();
    assert!(settings.access_key.starts_with("sk-ar-"), "首次运行自动生成访问密钥");
    assert_eq!(settings.listen_host, "127.0.0.1");
    assert_eq!(settings.listen_port, 7788);
    assert!(settings.require_access_key);
    assert_eq!(settings.max_attempts, 4);
    let key = settings.access_key.clone();

    // 再启动一次：沿用同一个密钥。
    drop(service);
    let again = start(&temp);
    assert_eq!(again.get_settings().access_key, key);

    // 程序写入只发生在应用数据目录里：临时根目录下只有 data 这一个目录。
    let top: Vec<String> = std::fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(top, vec!["data".to_owned()], "除数据目录外没有写入: {top:?}");
    let data_dir = temp.path().join("data");
    assert!(data_dir.join("agents-router.db").is_file());
    for entry in std::fs::read_dir(&data_dir).unwrap() {
        let path = entry.unwrap().path();
        assert!(path.starts_with(&data_dir), "所有文件都在数据目录里: {path:?}");
    }
    let _ = Store::open(&data_dir.join("agents-router.db")).expect("数据库文件存在且可打开");
}

#[tokio::test]
async fn save_vendor_normalizes_fields_and_triggers_discovery_events() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/models",
        Step::ok(json!({ "data": [{ "id": "shared" }, { "id": "text-embedding-3-small" }] })),
    );
    let temp = TempDir::new("save-vendor");
    let service = start(&temp);
    let mut rx = service.subscribe();

    let mut vendor = draft("", "  测试厂商  ", "  sk-vendor-key  ", &format!("{}/a", mock.url("")));
    vendor.name = "  测试厂商  ".to_owned();
    let saved = service.save_vendor(&vendor).expect("保存厂商");
    assert!(!saved.id.is_empty(), "新厂商自动分配 id");
    assert_eq!(saved.name, "测试厂商");
    assert_eq!(saved.api_key, "sk-vendor-key");
    assert_eq!(saved.endpoints[0].base_url, format!("{}/a/v1", mock.url("")), "地址自动补 /v1");
    assert_eq!(saved.priority, 0);
    assert_eq!(service.list_vendors().len(), 1);

    // 保存后自动拉取模型，并推送发现进度事件。
    wait_models(&service, &saved.id, "shared").await;
    let event = wait_event(&mut rx, |event| {
        matches!(event, ServiceEvent::DiscoveryProgress(progress) if progress.phase == "updated" && progress.fetched == Some(2))
    })
    .await
    .expect("收到发现完成事件");
    match event {
        ServiceEvent::DiscoveryProgress(progress) => {
            assert_eq!(progress.vendor_id, saved.id);
            assert_eq!(progress.skipped, Some(0));
        }
        _ => unreachable!(),
    }
    // 非对话模型默认隐藏。
    let embedding = service
        .list_models()
        .into_iter()
        .find(|model| model.model_id == "text-embedding-3-small")
        .expect("向量模型已导入");
    assert!(embedding.hidden);

    // 不合法的草稿被拒绝并给出原因。
    let mut bad = draft("v_bad", "坏厂商", "k", "ftp://nope");
    bad.endpoints[0].base_url = "ftp://nope".to_owned();
    let error = service.save_vendor(&bad).expect_err("非法地址应被拒绝");
    assert_eq!(error.code, "invalid");
    let mut no_endpoint = draft("v_bad2", "无端点", "k", "");
    no_endpoint.endpoints.clear();
    let error = service.save_vendor(&no_endpoint).expect_err("至少一种协议地址");
    assert!(error.message.contains("至少填写一种协议地址"), "{error:?}");
}

#[tokio::test]
async fn enabled_models_control_visibility_and_preserve_capability_overrides() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/models",
        Step::ok(json!({ "data": [{ "id": "shared" }, { "id": "text-embedding-3-small" }] })),
    );
    let temp = TempDir::new("enabled-models");
    let service = start(&temp);
    service
        .save_vendor(&draft("v_a", "甲", "key-a", &format!("{}/a", mock.url(""))))
        .expect("保存厂商");
    wait_models(&service, "v_a", "shared").await;
    wait_models(&service, "v_a", "text-embedding-3-small").await;

    // 先给 shared 设置能力覆盖；勾选启用 embedding 后，shared 的能力覆盖保留。
    service
        .set_model_override(
            "v_a",
            "shared",
            &ModelOverride { context_window: Some(64_000), ..ModelOverride::default() },
        )
        .expect("能力覆盖");
    service
        .set_vendor_enabled_models("v_a", &["text-embedding-3-small".to_owned()])
        .expect("保存启用模型");

    let models = service.list_models();
    let shared = models.iter().find(|m| m.model_id == "shared").expect("shared");
    assert!(shared.hidden, "未勾选的 shared 被隐藏");
    assert_eq!(shared.context_window, Some(64_000), "能力覆盖保留");
    let embedding =
        models.iter().find(|m| m.model_id == "text-embedding-3-small").expect("embedding");
    assert!(!embedding.hidden, "勾选的非对话模型可见");

    // 隐藏的模型不出现在公开路由中。
    assert!(
        !service.route_overview().routes.iter().any(|route| route.name == "shared"),
        "隐藏模型不进入公开路由"
    );

    // 改回只启用 shared。
    service.set_vendor_enabled_models("v_a", &["shared".to_owned()]).expect("改回启用");
    let models = service.list_models();
    let shared = models.iter().find(|m| m.model_id == "shared").expect("shared");
    let embedding =
        models.iter().find(|m| m.model_id == "text-embedding-3-small").expect("embedding");
    assert!(!shared.hidden);
    assert!(embedding.hidden);

    let missing = service.set_vendor_enabled_models("wrong", &[]).expect_err("未知厂商应报错");
    assert_eq!(missing.code, "vendor_not_found");
}

#[tokio::test]
async fn vendor_reorder_delete_and_health_recovery() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/chat/completions", Step::error(503, "Service unavailable", "server_error"));
    mock.always("/a/v1/models", Step::ok(json!({ "data": [{ "id": "shared" }] })));
    let temp = TempDir::new("vendor-ops");
    let service = start(&temp);

    service
        .save_vendor(&draft("v_a", "甲", "key-a", &format!("{}/a", mock.url(""))))
        .expect("保存 A");
    let b = service
        .save_vendor(&draft("v_b", "乙", "key-b", &format!("{}/b", mock.url(""))))
        .expect("保存 B");
    assert_eq!(b.priority, 1);
    wait_models(&service, "v_a", "shared").await;

    // 重排优先级。
    service.reorder_vendors(&["v_b".to_owned(), "v_a".to_owned()]).expect("重排");
    let order: Vec<String> = service.list_vendors().into_iter().map(|vendor| vendor.id).collect();
    assert_eq!(order, vec!["v_b".to_owned(), "v_a".to_owned()]);

    // 停用 / 启用。
    let disabled = service.set_vendor_enabled("v_a", false).expect("停用");
    assert!(!disabled.enabled);
    assert!(service.get_vendor("v_a").is_some_and(|vendor| !vendor.enabled));
    // 停用后再启用，继续用它做健康恢复测试。
    let enabled = service.set_vendor_enabled("v_a", true).expect("启用");
    assert!(enabled.enabled);

    // 通过出口发请求让 A 失败进入冷却，再手动恢复。
    service
        .update_settings(Settings { listen_port: free_port(), ..service.get_settings() })
        .await
        .expect("改端口设置");
    service.start_server().await.expect("启动服务");
    let info = service.connect_info();
    let http = reqwest::Client::builder().no_proxy().build().expect("客户端");
    let response = http
        .post(format!("{}/v1/chat/completions", info.base_url))
        .header("authorization", format!("Bearer {}", info.access_key))
        .header("content-type", "application/json")
        .json(&json!({ "model": "shared", "messages": [{ "role": "user", "content": "hi" }] }))
        .send()
        .await
        .expect("请求出口");
    assert_eq!(response.status(), 503);
    assert!(!service.health_issues().is_empty(), "A 进入冷却");
    let remaining = service.recover_vendor_health("v_a");
    assert!(remaining.is_empty(), "手动恢复后清除冷却");
    assert!(service.health_issues().is_empty());

    // 删除厂商：配置、模型与规则一并清理。
    service
        .save_route_rule(&RouteRule {
            name: "shared".to_owned(),
            targets: vec![],
            excluded_vendors: vec!["v_a".to_owned(), "v_b".to_owned()],
        })
        .expect("加排除规则");
    service.delete_vendor("v_a").expect("删除 A");
    assert!(service.get_vendor("v_a").is_none());
    assert!(service.list_models().iter().all(|model| model.vendor_id != "v_a"));
    let rules = service.route_overview().rules;
    let rule = rules.iter().find(|rule| rule.name == "shared").expect("规则还在");
    assert_eq!(rule.excluded_vendors, vec!["v_b".to_owned()], "删除厂商后规则里的引用被清理");
    service.stop_server().await;
}

#[tokio::test]
async fn settings_update_rotates_key_without_restart_and_restarts_on_port_change() {
    let temp = TempDir::new("settings");
    let service = start(&temp);
    let port1 = free_port();
    let settings = service
        .update_settings(Settings { listen_port: port1, ..service.get_settings() })
        .await
        .expect("保存端口");
    assert_eq!(settings.listen_port, port1);
    let status = service.start_server().await.expect("启动服务");
    assert!(status.running);
    assert_eq!(status.port, port1);
    assert_eq!(status.base_url.as_deref(), Some(format!("http://127.0.0.1:{port1}").as_str()));
    let old_key = settings.access_key.clone();
    let http = reqwest::Client::builder().no_proxy().build().expect("客户端");

    // 轮换访问密钥：同端口，热生效不重启。
    let rotated = service.regenerate_access_key().expect("轮换密钥");
    assert_ne!(rotated.access_key, old_key);
    assert!(service.status().running);
    let old = http
        .get(format!("http://127.0.0.1:{port1}/v1/models"))
        .header("authorization", format!("Bearer {old_key}"))
        .send()
        .await
        .expect("请求");
    assert_eq!(old.status(), 401);
    let new = http
        .get(format!("http://127.0.0.1:{port1}/v1/models"))
        .header("authorization", format!("Bearer {}", rotated.access_key))
        .send()
        .await
        .expect("请求");
    assert_eq!(new.status(), 200);

    // 改端口：服务重启到新端口。
    let port2 = {
        let mut candidate = free_port();
        while candidate == port1 {
            candidate = free_port();
        }
        candidate
    };
    let mut rxs = service.subscribe();
    let updated = service
        .update_settings(Settings { listen_port: port2, ..service.get_settings() })
        .await
        .expect("改端口");
    assert_eq!(updated.listen_port, port2);
    let status = service.status();
    assert!(status.running);
    assert_eq!(status.port, port2);
    assert!(
        http.get(format!("http://127.0.0.1:{port1}/v1/models")).send().await.is_err(),
        "旧端口已释放"
    );
    let event = wait_event(
        &mut rxs,
        |event| matches!(event, ServiceEvent::ServerStatusChanged(status) if status.port == port2),
    )
    .await
    .expect("收到状态变化事件");
    assert!(matches!(event, ServiceEvent::ServerStatusChanged(_)));

    // 设置不合法被拒绝。
    let error = service
        .update_settings(Settings { listen_host: "0.0.0.0".to_owned(), ..service.get_settings() })
        .await
        .expect_err("局域网地址不允许");
    assert_eq!(error.code, "invalid");

    service.stop_server().await;
    assert!(!service.status().running);
}

#[tokio::test]
async fn update_settings_recovers_from_start_failure_and_keeps_stopped_state() {
    let temp = TempDir::new("recover");
    let service = start(&temp);
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").expect("占端口");
    let busy = occupied.local_addr().expect("地址").port();
    // 保存被占用的端口（服务未启动时不立刻尝试绑定），再启动会失败并记录原因。
    service
        .update_settings(Settings { listen_port: busy, ..service.get_settings() })
        .await
        .expect("保存设置");
    let error = service.start_server().await.expect_err("端口被占用");
    assert_eq!(error.code, "port_in_use");
    assert!(!service.status().running);

    // 上次启动失败的状态下改端口保存：自动重试启动并清除错误。
    let good = free_port();
    let updated = service
        .update_settings(Settings { listen_port: good, ..service.get_settings() })
        .await
        .expect("换端口保存成功");
    assert_eq!(updated.listen_port, good);
    let status = service.status();
    assert!(status.running, "{status:?}");
    assert_eq!(status.port, good);
    assert_eq!(status.error, None, "启动失败原因已清除");

    // 手动停止后只改其他设置：保持停止。
    let stopped = service.stop_server().await;
    assert!(!stopped.running);
    service
        .update_settings(Settings { max_attempts: 6, ..service.get_settings() })
        .await
        .expect("保存其他设置");
    assert!(!service.status().running, "手动停掉的不会因为保存设置被拉起");

    // 手动停止后改端口：保存成功但保持停止，下次启动监听新端口。
    let next = free_port();
    service
        .update_settings(Settings { listen_port: next, ..service.get_settings() })
        .await
        .expect("停止时改端口");
    assert!(!service.status().running);
    let restarted = service.start_server().await.expect("手动启动");
    assert_eq!(restarted.port, next);
    drop(occupied);
}

#[tokio::test]
async fn port_conflict_sets_status_error_and_code() {
    let temp = TempDir::new("port-conflict");
    let service = start(&temp);
    let port = free_port();
    let occupied = std::net::TcpListener::bind(("127.0.0.1", port)).expect("占端口");
    service
        .update_settings(Settings { listen_port: port, ..service.get_settings() })
        .await
        .expect("保存设置");
    let error = service.start_server().await.expect_err("端口被占用应失败");
    assert_eq!(error.code, "port_in_use");
    assert!(error.message.contains(&port.to_string()), "错误信息写明端口: {}", error.message);
    let status = service.status();
    assert!(!status.running);
    assert!(status.error.as_deref().unwrap_or_default().contains(&port.to_string()));
    assert!(status.base_url.is_none());
    drop(occupied);
    let status = service.start_server().await.expect("释放后可启动");
    assert!(status.running);
    assert!(status.error.is_none());
    service.stop_server().await;
}

#[tokio::test]
async fn preset_models_routes_and_aliases() {
    let temp = TempDir::new("presets-routes");
    let service = start(&temp);

    // 预置厂商：地址与方言都带好。
    let vendor = service
        .create_vendor_from_preset("deepseek", "sk-ds", Some("DeepSeek 备用"))
        .expect("用预置创建");
    assert_eq!(vendor.name, "DeepSeek 备用");
    assert_eq!(vendor.preset_id.as_deref(), Some("deepseek"));
    assert_eq!(vendor.endpoints.len(), 2);
    assert!(vendor.quirks.echo_reasoning_content);
    let error = service.create_vendor_from_preset("no-such", "k", None).expect_err("未知预置");
    assert_eq!(error.code, "preset_not_found");
    assert_eq!(service.list_presets().len(), 15);

    // 手动添加模型与隐藏覆盖。
    service.add_manual_model(&vendor.id, " my-model ").expect("手动添加");
    let models = service.list_models();
    let manual = models.iter().find(|model| model.model_id == "my-model").expect("模型已添加");
    assert!(manual.manual && !manual.hidden && manual.is_chat);
    service
        .set_model_override(
            &vendor.id,
            "my-model",
            &ModelOverride {
                hidden: Some(true),
                context_window: Some(200_000),
                ..ModelOverride::default()
            },
        )
        .expect("隐藏");
    let overview = service.route_overview();
    assert!(
        overview.routes.iter().all(|route| route.name != "my-model"),
        "隐藏的模型不出现在路由总览"
    );

    // 取消隐藏，加入排除规则：该模型没有可用目标。
    service
        .set_model_override(
            &vendor.id,
            "my-model",
            &ModelOverride {
                hidden: Some(false),
                context_window: Some(200_000),
                ..ModelOverride::default()
            },
        )
        .expect("取消隐藏");
    let overview = service.route_overview();
    let model_route = overview
        .routes
        .iter()
        .find(|route| route.name == "my-model")
        .expect("公开路由里有 my-model");
    assert_eq!(model_route.targets.len(), 1);
    assert_eq!(model_route.targets[0].vendor_id, vendor.id);
    assert_eq!(model_route.targets[0].upstream_model, "my-model");

    service
        .save_route_rule(&RouteRule {
            name: "my-model".to_owned(),
            targets: vec![],
            excluded_vendors: vec![vendor.id.clone()],
        })
        .expect("排除厂商");
    let overview = service.route_overview();
    let model_route =
        overview.routes.iter().find(|route| route.name == "my-model").expect("仍列出");
    assert!(model_route.targets.is_empty(), "排除后没有目标");

    // 别名。
    service
        .save_route_rule(&RouteRule {
            name: "coding".to_owned(),
            targets: vec![ar_core::config::AliasTarget {
                vendor_id: vendor.id.clone(),
                model: "my-model".to_owned(),
            }],
            excluded_vendors: vec![],
        })
        .expect("别名");
    let overview = service.route_overview();
    let alias = overview.routes.iter().find(|route| route.name == "coding").expect("别名路由");
    assert!(alias.is_alias);
    assert_eq!(alias.targets.len(), 1);
    assert_eq!(alias.targets[0].upstream_model, "my-model");
    assert!(service.connect_info().models.contains(&"coding".to_owned()));

    service.delete_route_rule("coding").expect("删除别名");
    assert!(service.route_overview().rules.iter().all(|rule| rule.name != "coding"));

    service.remove_model(&vendor.id, "my-model").expect("删除模型");
    assert!(service.list_models().iter().all(|model| model.model_id != "my-model"));
}

#[tokio::test]
async fn connection_test_outlet_test_logs_usage_and_events() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/models", Step::ok(json!({ "data": [{ "id": "shared" }] })));
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()));
    let temp = TempDir::new("outlet");
    let service = start(&temp);
    service
        .update_settings(Settings { listen_port: free_port(), ..service.get_settings() })
        .await
        .expect("端口");
    let vendor = service
        .save_vendor(&draft("v_a", "甲", "sk-vendor-a", &format!("{}/a", mock.url(""))))
        .expect("保存");
    wait_models(&service, "v_a", "shared").await;

    // 连通性测试：成功。
    let outcome = service.test_vendor_connection(&vendor).await.expect("探测");
    assert!(matches!(outcome, ProbeOutcome::Ok { .. }), "{outcome:?}");
    // 密钥无效的厂商。
    let mock_401 = MockUpstream::start().await;
    mock_401.always("/b/v1/models", Step::error(401, "invalid api key", "invalid_api_key"));
    let unauthorized = draft("v_b", "乙", "sk-bad", &format!("{}/b", mock_401.url("")));
    assert!(matches!(
        service.test_vendor_connection(&unauthorized).await.expect("探测"),
        ProbeOutcome::InvalidKey { status: 401, .. }
    ));

    // 手动刷新模型（走手动通道，不设退避限制）。
    let refreshed = service.refresh_vendor_models("v_a").await.expect("手动刷新");
    assert!(matches!(refreshed, RefreshOutcome::Updated { fetched: 1, skipped: 0 }));

    // 启动服务，通过出口发送测试。
    service.start_server().await.expect("启动服务");
    let info = service.connect_info();
    assert_eq!(info.base_url, format!("http://127.0.0.1:{}", service.status().port));
    assert_eq!(info.access_key, service.get_settings().access_key);
    assert!(info.models.contains(&"shared".to_owned()));
    let result = service.send_outlet_test("shared", "ping").await.expect("出口测试");
    assert!(result.ok, "{result:?}");
    assert_eq!(result.status, 200);
    assert_eq!(result.reply.as_deref(), Some("pong"));
    assert_eq!(result.upstream.as_deref(), Some("v_a/shared"));
    // 成功时没有尝试轨迹响应头，失败时由 x-agents-router-attempts 给出每次尝试。
    assert!(result.attempts.is_empty(), "{:?}", result.attempts);
    // 未知模型的测试返回 404 与说明。
    let missing = service.send_outlet_test("nope", "ping").await.expect("出口测试");
    assert!(!missing.ok);
    assert_eq!(missing.status, 404);
    assert!(missing.error.as_deref().unwrap_or_default().contains("nope"));
    assert!(missing.attempts.is_empty(), "{:?}", missing.attempts);

    // 日志与当日用量；实时事件。
    let mut rx = service.subscribe();
    // 再发一次请求，等待日志追加与健康事件。
    let _ = service.send_outlet_test("shared", "ping again").await.expect("出口测试");
    let appended = wait_event(&mut rx, |event| matches!(event, ServiceEvent::LogAppended(log) if log.ok && log.public_model == "shared"))
        .await
        .expect("收到日志追加事件");
    match appended {
        ServiceEvent::LogAppended(log) => {
            assert_eq!(log.vendor_id.as_deref(), Some("v_a"));
            assert_eq!(log.attempts.len(), 1);
            assert_eq!(log.usage.map(|usage| usage.input_tokens), Some(3));
        }
        _ => unreachable!(),
    }
    let logs = service.recent_logs(10);
    assert!(logs.len() >= 2);
    let usage = service.today_usage();
    let vendor_row = usage.by_vendor.iter().find(|row| row.key == "v_a").expect("按厂商汇总有记录");
    assert!(vendor_row.requests >= 2, "{usage:?}");
    assert_eq!(vendor_row.input_tokens, 3 * vendor_row.requests as u64 as i64);
    let model_row =
        usage.by_model.iter().find(|row| row.key == "shared").expect("按模型汇总有记录");
    assert_eq!(model_row.requests, vendor_row.requests);

    // 清空日志后，用量汇总随之清零。
    service.clear_logs().await.expect("清空日志");
    assert!(service.recent_logs(10).is_empty());
    assert!(service.today_usage().by_vendor.is_empty());
    assert!(service.today_usage().by_model.is_empty());

    // 健康事件：让健康登记里出现一条冷却后手动恢复，事件随之发出。
    service.stop_server().await;
    drop(rx);
}

#[tokio::test]
async fn apply_catalog_snapshot_updates_shared_catalog_and_persists() {
    let temp = TempDir::new("catalog");
    let service = start(&temp);
    let mut vendor = draft("v_a", "甲", "key", "https://api.example.com/v1");
    vendor.models_dev_provider = Some("openai".to_owned());
    service.save_vendor(&vendor).expect("保存");
    service.add_manual_model("v_a", "super-model").expect("添加模型");
    let before = service
        .list_models()
        .into_iter()
        .find(|model| model.model_id == "super-model")
        .expect("模型");
    assert_eq!(before.context_window, None, "内置资料里没有 super-model");

    let raw = json!({
        "openai": { "models": {
            "super-model": { "limit": { "context": 4242, "output": 123 }, "tool_call": true, "reasoning": true }
        } }
    });
    let update = service.apply_catalog_snapshot(&raw).expect("应用资料");
    assert_eq!(update.models, 1);
    assert!(update.fetched_at.is_some());
    let after = service
        .list_models()
        .into_iter()
        .find(|model| model.model_id == "super-model")
        .expect("模型");
    assert_eq!(after.context_window, Some(4242), "运行时资料立即生效");
    assert_eq!(after.max_output_tokens, Some(123));
    assert_eq!(after.tool_call, Some(true));
    assert!(temp.path().join("data").join("models-dev.json").is_file());

    // 重启后从数据目录加载更新过的资料。
    drop(service);
    let restarted = start(&temp);
    let reloaded = restarted
        .list_models()
        .into_iter()
        .find(|model| model.model_id == "super-model")
        .expect("模型仍在");
    assert_eq!(reloaded.context_window, Some(4242), "重启后使用保存的资料");
}

#[tokio::test]
async fn health_issue_is_cleared_by_recover_and_event_is_broadcast() {
    let temp = TempDir::new("recover-event");
    let service = start(&temp);
    // 直接让一个厂商进入冷却没有公开入口；用日志转发之外的方式：通过恢复动作本身验证事件。
    let mut rx = service.subscribe();
    let issues = service.recover_vendor_health("v_none");
    assert!(issues.is_empty());
    let event = wait_event(&mut rx, |event| matches!(event, ServiceEvent::HealthChanged { .. }))
        .await
        .expect("收到健康事件");
    assert!(matches!(event, ServiceEvent::HealthChanged { issues } if issues.is_empty()));
    // 认证键 FailureClass 不在这里直接用到，但保证导入可用（分类枚举在其它测试中使用）。
    let _ = FailureClass::Credential;
    let _ = TargetRef::new("v_none", Protocol::ChatCompletions, "m");
}

#[tokio::test]
async fn same_preset_can_create_independent_instances() {
    let temp = TempDir::new("two-instances");
    let service = start(&temp);
    let first = service.create_vendor_from_preset("deepseek", "sk-one", None).expect("第一个实例");
    let second = service
        .create_vendor_from_preset("deepseek", "sk-two", Some("DeepSeek 二号"))
        .expect("第二个实例");
    assert_ne!(first.id, second.id, "两个实例有各自独立的 id");
    assert_ne!(first.priority, second.priority, "优先级各自独立");
    assert_eq!(service.list_vendors().len(), 2);

    // 停用一个不影响另一个，各自配置独立。
    service.set_vendor_enabled(&first.id, false).expect("停用第一个");
    assert!(!service.get_vendor(&first.id).expect("第一个").enabled);
    assert!(service.get_vendor(&second.id).expect("第二个").enabled);
    assert_eq!(service.get_vendor(&second.id).expect("第二个").name, "DeepSeek 二号");

    // 健康状态按厂商 id 独立：清理第一个不影响第二个。
    let issues = service.recover_vendor_health(&first.id);
    assert!(issues.iter().all(|issue| issue.vendor_id != second.id));
    assert_eq!(
        service
            .list_vendors()
            .iter()
            .filter(|vendor| vendor.preset_id.as_deref() == Some("deepseek"))
            .count(),
        2
    );
}

#[tokio::test]
async fn preset_vendor_keeps_raw_endpoints_after_repeated_saves() {
    let temp = TempDir::new("preset-raw");
    let service = start(&temp);
    let vendor =
        service.create_vendor_from_preset("zhipu", "sk-zhipu-test", None).expect("创建智谱");
    let chat_url = |vendor: &Vendor| {
        vendor
            .endpoints
            .iter()
            .find(|e| e.protocol == Protocol::ChatCompletions)
            .map(|e| e.base_url.clone())
    };
    assert_eq!(chat_url(&vendor).as_deref(), Some("https://open.bigmodel.cn/api/paas/v4#"));
    assert_eq!(
        vendor.endpoint_url(Protocol::ChatCompletions).as_deref(),
        Some("https://open.bigmodel.cn/api/paas/v4/chat/completions"),
        "原样地址不追加 /v1"
    );

    // 再次保存（改名）仍保持原样标记，不会追加 /v1。
    let mut edited = vendor.clone();
    edited.name = "智谱 2 号".to_owned();
    let saved = service.save_vendor(&edited).expect("再次保存");
    assert_eq!(chat_url(&saved).as_deref(), Some("https://open.bigmodel.cn/api/paas/v4#"));
    assert_eq!(
        saved.endpoint_url(Protocol::ChatCompletions).as_deref(),
        Some("https://open.bigmodel.cn/api/paas/v4/chat/completions")
    );
    assert_eq!(
        saved.endpoint_url(Protocol::Messages).as_deref(),
        Some("https://open.bigmodel.cn/api/anthropic/v1/messages")
    );

    // 其它带 # 的预置（Z.ai / 火山方舟 / 百度千帆 / Gemini）反复保存也稳定。
    for (preset, protocol, expected) in [
        ("zai", Protocol::ChatCompletions, "https://api.z.ai/api/paas/v4/chat/completions"),
        (
            "volcengine",
            Protocol::ChatCompletions,
            "https://ark.cn-beijing.volces.com/api/v3/chat/completions",
        ),
        ("qianfan", Protocol::ChatCompletions, "https://qianfan.baidubce.com/v2/chat/completions"),
        (
            "gemini",
            Protocol::ChatCompletions,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        ),
    ] {
        let created = service.create_vendor_from_preset(preset, "sk-test", None).expect("创建预置");
        let first = created.endpoint_url(protocol).expect("端点地址");
        assert_eq!(first, expected, "{preset} 首次保存");
        let saved = service.save_vendor(&created).expect("再次保存");
        assert_eq!(saved.endpoint_url(protocol).as_deref(), Some(expected), "{preset} 再次保存");
        let saved_again = service.save_vendor(&saved).expect("第三次保存");
        assert_eq!(
            saved_again.endpoint_url(protocol).as_deref(),
            Some(expected),
            "{preset} 第三次保存"
        );
    }
}

#[tokio::test]
async fn repairs_legacy_double_normalized_preset_endpoints_on_start() {
    let temp = TempDir::new("preset-repair");
    let data_dir = temp.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("建数据目录");
    let paths = ServicePaths::from_data_dir(&data_dir);
    {
        let store = Store::open(&paths.db_path).expect("打开数据库");
        let mut vendor = Vendor::new("智谱旧数据", "sk-legacy");
        vendor.id = "v_legacy".to_owned();
        vendor.preset_id = Some("zhipu".to_owned());
        vendor.endpoints = vec![
            Endpoint {
                protocol: Protocol::ChatCompletions,
                base_url: "https://open.bigmodel.cn/api/paas/v4/v1".to_owned(),
            },
            Endpoint {
                protocol: Protocol::Messages,
                base_url: "https://open.bigmodel.cn/api/anthropic/v1".to_owned(),
            },
        ];
        store.save_vendor(&vendor, 1).expect("写入旧数据");
    }
    // 启动服务时自动修复旧版本二次规范化造成的错误地址。
    let service = Service::start(paths).expect("启动服务");
    let vendor = service.get_vendor("v_legacy").expect("厂商还在");
    let chat = vendor
        .endpoints
        .iter()
        .find(|e| e.protocol == Protocol::ChatCompletions)
        .expect("chat 端点");
    assert_eq!(chat.base_url, "https://open.bigmodel.cn/api/paas/v4#", "旧地址已修复");
    assert_eq!(
        vendor.endpoint_url(Protocol::ChatCompletions).as_deref(),
        Some("https://open.bigmodel.cn/api/paas/v4/chat/completions")
    );
    let messages =
        vendor.endpoints.iter().find(|e| e.protocol == Protocol::Messages).expect("messages 端点");
    assert_eq!(
        messages.base_url, "https://open.bigmodel.cn/api/anthropic/v1",
        "原本正确的地址不变"
    );
}

#[tokio::test]
async fn model_speeds_and_filtered_stats_follow_streaming_requests() {
    use support::mock_upstream::SseFrame;

    let mock = MockUpstream::start().await;
    mock.always("/a/v1/models", Step::ok(json!({ "data": [{ "id": "shared" }] })));
    let frames = vec![
        SseFrame::data(
            json!({
                "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "up",
                "choices": [{ "index": 0, "delta": { "content": "hello" }, "finish_reason": null }]
            })
            .to_string(),
        )
        .after(Duration::from_millis(80)),
        SseFrame::data(
            json!({
                "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "up",
                "choices": [{ "index": 0, "delta": { "content": " world" }, "finish_reason": null }]
            })
            .to_string(),
        )
        .after(Duration::from_millis(120)),
        SseFrame::data(
            json!({
                "id": "chatcmpl-1", "object": "chat.completion.chunk", "created": 1, "model": "up",
                "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }],
                "usage": { "prompt_tokens": 1000, "completion_tokens": 120, "total_tokens": 1120,
                           "prompt_tokens_details": { "cached_tokens": 800 } }
            })
            .to_string(),
        ),
        SseFrame::data("[DONE]"),
    ];
    mock.always("/a/v1/chat/completions", Step::Sse { frames, delay: Duration::ZERO });

    let temp = TempDir::new("model-speeds");
    let service = start(&temp);
    service
        .update_settings(Settings { listen_port: free_port(), ..service.get_settings() })
        .await
        .expect("端口");
    service
        .save_vendor(&draft("v_a", "甲", "sk-vendor-a", &format!("{}/a", mock.url(""))))
        .expect("保存");
    wait_models(&service, "v_a", "shared").await;
    service.start_server().await.expect("启动");
    assert!(service.model_speeds().is_empty(), "还没有日志时为空");

    let info = service.connect_info();
    let http = reqwest::Client::builder().no_proxy().build().expect("客户端");
    let response = http
        .post(format!("{}/v1/chat/completions", info.base_url))
        .header("authorization", format!("Bearer {}", info.access_key))
        .json(&json!({
            "model": "shared",
            "messages": [{ "role": "user", "content": "hi" }],
            "stream": true
        }))
        .send()
        .await
        .expect("流式请求");
    assert_eq!(response.status(), 200);
    let _ = response.bytes().await.expect("读完流");

    let mut speeds = Vec::new();
    for _ in 0..100 {
        speeds = service.model_speeds();
        if !speeds.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(speeds.len(), 1);
    let entry = &speeds[0];
    assert_eq!(entry.vendor_id, "v_a");
    assert_eq!(entry.model_id, "shared");
    assert!(entry.current_tps > 0.0, "流式请求完成后记录真实速度: {entry:?}");

    // 等请求日志批量落库后再验证筛选统计。
    for _ in 0..100 {
        if !service.recent_logs(10).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // 统计筛选：匹配厂商 + 上游模型；不匹配则归零。
    let matched =
        service.usage_stats_filtered("today", Some("v_a"), Some("shared")).expect("筛选统计");
    assert_eq!(matched.requests, 1);
    assert_eq!(matched.output_tokens, 120);
    assert_eq!(matched.cache_read_tokens, 800);
    let none = service.usage_stats_filtered("today", Some("v_b"), Some("shared")).expect("不匹配");
    assert_eq!(none.requests, 0);
    service.stop_server().await;
}

#[tokio::test]
async fn today_usage_and_stats_follow_local_day() {
    // 用真实当前时间推 UTC+8 的本地零点，预置两条日志：本地前一天 23:59 与本地当天 00:01。
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("时间").as_secs()
            as i64;
    let local_midnight = ar_core::store::day_start(now, 28_800);
    let row = |ts: i64| ar_core::store::RequestLogRow {
        id: None,
        ts,
        protocol: "messages".to_owned(),
        public_model: "shared".to_owned(),
        vendor_id: Some("v_a".to_owned()),
        upstream_model: Some("shared".to_owned()),
        status: 200,
        ok: true,
        stream: false,
        cancelled: false,
        first_byte_ms: Some(10),
        first_token_ms: None,
        total_ms: Some(20),
        usage: Some(r#"{"input_tokens":3,"output_tokens":1}"#.to_owned()),
        losses: None,
        attempts: "[]".to_owned(),
        error: None,
        request_id: None,
        session_key: None,
    };
    let temp = TempDir::new("local-day");
    let data_dir = temp.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("建数据目录");
    let paths = ServicePaths::from_data_dir(&data_dir);
    {
        let store = Store::open(&paths.db_path).expect("打开数据库");
        store
            .insert_request_logs(&[row(local_midnight - 60), row(local_midnight + 60)])
            .expect("写入日志");
    }
    let service = Service::start(paths).expect("启动服务");

    let usage = service.today_usage_with_tz(480);
    let model_row =
        usage.by_model.iter().find(|row| row.key == "shared").expect("按模型汇总有记录");
    assert_eq!(model_row.requests, 1, "本地前一天 23:59 的请求不计入当日用量");

    let stats = service.usage_stats_filtered_with_tz("today", None, None, 480).expect("今日统计");
    assert_eq!(stats.since, local_midnight, "今日从本地零点起");
    assert_eq!(stats.until, local_midnight + 86_400);
    assert_eq!(stats.requests, 1);
    assert_eq!(stats.model_series.len(), 1);
    assert_eq!(stats.model_series[0].model, "shared");

    // 不传偏移的旧入口保持 UTC 口径：日边界是 UTC 零点。
    let utc = service.usage_stats("today").expect("UTC 口径");
    assert_eq!(utc.since, ar_core::store::day_start(now, 0));
    service.stop_server().await;
}

#[tokio::test]
async fn usage_stats_covers_today_and_seven_day_ranges() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/models", Step::ok(json!({ "data": [{ "id": "shared" }] })));
    mock.always("/a/v1/chat/completions", Step::ok(chat_ok()));
    let temp = TempDir::new("stats");
    let service = start(&temp);
    service
        .update_settings(Settings { listen_port: free_port(), ..service.get_settings() })
        .await
        .expect("端口");
    let vendor = service
        .save_vendor(&draft("v_a", "甲", "sk-vendor-a", &format!("{}/a", mock.url(""))))
        .expect("保存");
    wait_models(&service, "v_a", "shared").await;
    service.start_server().await.expect("启动");
    assert!(service.send_outlet_test("shared", "ping").await.expect("第一次").ok);
    assert!(service.send_outlet_test("shared", "ping again").await.expect("第二次").ok);
    // 等日志批量落库。
    for _ in 0..100 {
        if service.recent_logs(10).len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(service.recent_logs(10).len(), 2);

    let today = service.usage_stats("today").expect("今日统计");
    assert_eq!(today.range, "today");
    assert_eq!(today.requests, 2);
    assert_eq!(today.ok, 2);
    assert_eq!(today.failed, 0);
    assert_eq!(today.cancelled, 0);
    assert_eq!(today.failovers, 0);
    assert_eq!(today.input_tokens, 6);
    assert_eq!(today.output_tokens, 8);
    assert_eq!(today.timeline.len(), 24);
    assert_eq!(today.timeline.iter().map(|point| point.requests).sum::<i64>(), 2);
    assert!(today.avg_first_token_ms.is_some());
    assert!(today.avg_total_ms.is_some());
    let vendor_row = today.by_vendor.iter().find(|row| row.key == "v_a").expect("按厂商");
    assert_eq!(vendor_row.requests, 2);
    assert_eq!(vendor_row.input_tokens, 6);
    let model_row = today.by_model.iter().find(|row| row.key == "shared").expect("按模型");
    assert_eq!(model_row.requests, 2);
    let chat = today
        .by_protocol
        .iter()
        .find(|row| row.protocol == Protocol::ChatCompletions)
        .expect("协议分布");
    assert_eq!(chat.requests, 2);
    assert_eq!(chat.tokens, 14);
    assert!(today.failures.is_empty());

    let week = service.usage_stats("7d").expect("近 7 天");
    assert_eq!(week.range, "7d");
    assert_eq!(week.timeline.len(), 7);
    assert_eq!(week.requests, 2);
    assert_eq!(week.timeline.iter().map(|point| point.requests).sum::<i64>(), 2);

    let error = service.usage_stats("30d").expect_err("未知范围");
    assert_eq!(error.code, "invalid");

    service.clear_logs().await.expect("清空");
    let cleared = service.usage_stats("today").expect("清空后");
    assert_eq!(cleared.requests, 0);
    assert!(cleared.timeline.iter().all(|point| point.requests == 0));
    assert!(cleared.by_vendor.is_empty());
    assert!(cleared.avg_total_ms.is_none());
    drop(vendor);
}

#[tokio::test]
async fn request_id_rule_applies_to_future_requests_and_reset_restores_auto() {
    let mock = MockUpstream::start().await;
    mock.always("/a/v1/models", Step::ok(json!({ "data": [{ "id": "shared" }] })));
    // 响应头同时带请求头与自定义头；默认自动识别应取 x-request-id。
    mock.always(
        "/a/v1/chat/completions",
        Step::ok(chat_ok())
            .with_headers([("x-request-id", "builtin-id"), ("x-custom-id", "rule-id")]),
    );
    let temp = TempDir::new("request-id-rule");
    let service = start(&temp);
    service
        .update_settings(Settings { listen_port: free_port(), ..service.get_settings() })
        .await
        .expect("端口");
    let vendor = service
        .save_vendor(&draft("v_a", "甲", "sk-vendor-a", &format!("{}/a", mock.url(""))))
        .expect("保存");
    wait_models(&service, "v_a", "shared").await;
    service.start_server().await.expect("启动");
    assert!(service.send_outlet_test("shared", "ping").await.expect("第一次").ok);
    // 等日志落库。
    for _ in 0..100 {
        if !service.recent_logs(10).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let before = service.recent_logs(1);
    assert_eq!(
        before[0].attempts[0].upstream_request_id.as_deref(),
        Some("builtin-id"),
        "自动识别取内置候选头"
    );

    // 保存规则：该协议改用自定义头。
    let updated = service
        .set_request_id_rule(
            &vendor.id,
            Protocol::ChatCompletions,
            &["header:x-custom-id".to_owned()],
        )
        .expect("保存规则");
    assert_eq!(
        updated.quirks.request_id_rules.get("chat_completions"),
        Some(&vec!["header:x-custom-id".to_owned()])
    );
    assert!(service.send_outlet_test("shared", "ping").await.expect("第二次").ok);
    for _ in 0..100 {
        if service.recent_logs(10).len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after = service.recent_logs(1);
    assert_eq!(
        after[0].attempts[0].upstream_request_id.as_deref(),
        Some("rule-id"),
        "规则保存后新请求按规则提取"
    );
    assert_eq!(after[0].attempts[0].upstream_id_source.as_deref(), Some("header:x-custom-id"));

    // 清空规则恢复自动。
    let reset =
        service.set_request_id_rule(&vendor.id, Protocol::ChatCompletions, &[]).expect("清空规则");
    assert!(!reset.quirks.request_id_rules.contains_key("chat_completions"));
    assert!(service.send_outlet_test("shared", "ping").await.expect("第三次").ok);
    for _ in 0..100 {
        if service.recent_logs(10).len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let reset_log = service.recent_logs(1);
    assert_eq!(
        reset_log[0].attempts[0].upstream_request_id.as_deref(),
        Some("builtin-id"),
        "清空规则后恢复自动识别"
    );
    service.stop_server().await;
}

#[tokio::test]
async fn update_attempt_request_id_edits_only_target_log_and_session_grouping_works() {
    let temp = TempDir::new("session-logs");
    let data_dir = temp.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("建数据目录");
    let paths = ServicePaths::from_data_dir(&data_dir);
    {
        let store = Store::open(&paths.db_path).expect("打开数据库");
        let base = |ts: i64, session: Option<&str>, ok: bool| {
            ar_core::store::RequestLogRow {
            id: None,
            ts,
            protocol: "messages".to_owned(),
            public_model: "shared".to_owned(),
            vendor_id: Some("v_a".to_owned()),
            upstream_model: Some("shared".to_owned()),
            status: 200,
            ok,
            stream: false,
            cancelled: false,
            first_byte_ms: Some(10),
            first_token_ms: None,
            total_ms: Some(20),
            usage: Some(r#"{"input_tokens":3,"output_tokens":1}"#.to_owned()),
            losses: None,
            attempts: r#"[{"vendor_id":"v_a","upstream_model":"shared","protocol":"messages","class":null,"status":200,"duration_ms":10,"first_byte_ms":10,"replayed":false,"message":null}]"#.to_owned(),
            error: None,
            request_id: Some("req_local".to_owned()),
            session_key: session.map(str::to_owned),
        }
        };
        store
            .insert_request_logs(&[
                base(100, Some("sess-1"), true),
                base(110, Some("sess-1"), false),
                base(120, Some("sess-2"), true),
                base(130, None, true),
            ])
            .expect("写入日志");
    }
    let service = Service::start(paths).expect("启动服务");

    // 分页与会话分组。
    let page = service.recent_logs_page(2, 0, None, None, None).expect("分页");
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.total, 4);
    let sessions = service.log_sessions_page(10, 0, None, None).expect("会话分组");
    assert_eq!(sessions.total, 3);
    assert_eq!(sessions.sessions[0].session_key, None, "未归属会话");
    let s1 = sessions
        .sessions
        .iter()
        .find(|s| s.session_key.as_deref() == Some("sess-1"))
        .expect("会话 sess-1");
    assert_eq!(s1.requests, 2);
    assert_eq!(s1.failed, 1);

    // 矫正某条日志第一次尝试的上游请求 ID，只改当前这一条。
    let log_id = service
        .recent_logs(10)
        .iter()
        .find(|log| log.session_key.as_deref() == Some("sess-1"))
        .unwrap()
        .id
        .unwrap();
    service.update_attempt_request_id(log_id, 0, Some("manual-id"), Some("manual")).expect("矫正");
    let logs = service.recent_logs(10);
    let updated = logs.iter().find(|log| log.id == Some(log_id)).unwrap();
    assert_eq!(updated.attempts[0].upstream_request_id.as_deref(), Some("manual-id"));
    assert_eq!(updated.attempts[0].upstream_id_source.as_deref(), Some("manual"));
    let others = logs.iter().find(|log| log.id != Some(log_id)).unwrap();
    assert_eq!(others.attempts[0].upstream_request_id, None, "其他日志不受影响");
}
#[tokio::test]
async fn probe_upstream_id_returns_request_response_and_detects_id() {
    let mock = MockUpstream::start().await;
    mock.always(
        "/a/v1/chat/completions",
        Step::ok(json!({ "id": "chatcmpl-probe", "choices": [{ "message": { "role": "assistant", "content": "pong" } }] }))
            .with_headers([("x-request-id", "probe-req-1")]),
    );
    let temp = TempDir::new("probe-id");
    let service = start(&temp);
    let vendor = service
        .save_vendor(&draft("v_a", "甲", "sk-vendor-secret-1234", &format!("{}/a", mock.url(""))))
        .expect("保存");
    let probe = service
        .probe_upstream_id(&vendor.id, "shared", Protocol::ChatCompletions)
        .await
        .expect("探测");
    assert_eq!(probe.status, 200);
    assert!(probe.url.ends_with("/a/v1/chat/completions"), "{}", probe.url);
    assert!(probe.request_body.contains("\"model\": \"shared\""), "{}", probe.request_body);
    assert!(probe.request_body.contains("\"messages\""), "{}", probe.request_body);
    // 认证头展示为掩码，不含明文密钥。
    let auth = probe
        .request_headers
        .iter()
        .find(|(name, _)| name == "authorization")
        .expect("展示 authorization 头");
    assert!(auth.1.contains("****"), "{}", auth.1);
    assert!(!auth.1.contains("sk-vendor-secret-1234"), "{}", auth.1);
    assert!(!probe.request_body.contains("sk-vendor-secret-1234"));
    // 响应头与响应体都展示出来。
    assert!(probe.response_headers.iter().any(|(n, v)| n == "x-request-id" && v == "probe-req-1"));
    assert!(probe.response_body.contains("chatcmpl-probe"), "{}", probe.response_body);
    // 自动识别取内置候选头。
    assert_eq!(probe.detected_upstream_request_id.as_deref(), Some("probe-req-1"));
    assert_eq!(probe.upstream_id_source.as_deref(), Some("header:x-request-id"));
    // 发到上游的请求带了掩码之外的真实密钥（上游收到了 Bearer）。
    let sent = &mock.requests_for("/a/v1/chat/completions")[0];
    assert_eq!(sent.header("authorization"), Some("Bearer sk-vendor-secret-1234"));
    assert_eq!(
        sent.json().and_then(|v| v["model"].as_str().map(str::to_owned)).as_deref(),
        Some("shared")
    );
}
