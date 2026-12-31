//! 本地出口服务：在本机回环地址上提供三种协议的端点。
//!
//! - 监听 `127.0.0.1:<端口>`（默认 7788）；端口被占用时启动失败并明确报错，不自动换端口。
//! - 路径归一化：`/<端点名>`、`/v1/<端点名>` 与以 `/v1/<端点名>` 结尾的任意前缀都归到
//!   同一个端点。
//! - 访问密钥默认开启（两种鉴权头）；Host 必须是本机地址；生成类端点只收 JSON；
//!   支持跨源（CORS）与预检；请求体上限 64 MiB。
//! - 启动、停止、重启；除监听地址与端口外的设置改动对新请求立即生效（热更新）。
//!
//! 业务逻辑都在 [`crate::failover::Engine`] 里，这里只做 HTTP 外壳。

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::response::Response;
use axum::routing::any;
use axum::Router;
use bytes::Bytes;
use futures::{stream, StreamExt};
use http::header::HeaderValue;
use http::{HeaderMap, Method, StatusCode};
use serde_json::{json, Value};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::config::{constant_time_eq, Settings};
use crate::failover::{Engine, Outcome};
use crate::model_catalog::{CatalogState, ModelCatalog};
use crate::protocol::Protocol;
use crate::redact::Redactor;
use crate::routing::list_models;
use crate::snapshot::ConfigState;

/// 请求体大小上限：64 MiB。
pub const MAX_BODY_BYTES: usize = 64 << 20;
/// 读取超限请求体时的排空上限：256 MiB（读完再拒绝，客户端能收到完整的 413）。
const BODY_DRAIN_LIMIT: usize = 256 << 20;
/// 跨源预检缓存时间（秒）。
const PREFLIGHT_MAX_AGE: &str = "600";
/// 跨源暴露给浏览器脚本的响应头。
const EXPOSE_HEADERS: &str =
    "x-agents-router-upstream, x-agents-router-fallback, x-agents-router-attempts, x-agents-router-request-id";

/// 启动服务失败的原因。
#[derive(Debug, Clone, thiserror::Error)]
pub enum StartError {
    /// 端口被其他程序占用。
    #[error("端口被占用：{host}:{port} 已被其他程序使用，请修改端口后重试")]
    PortInUse {
        /// 监听地址。
        host: String,
        /// 被占用的端口。
        port: u16,
    },
    /// 其他绑定错误。
    #[error("监听 {host}:{port} 失败: {detail}")]
    Bind {
        /// 监听地址。
        host: String,
        /// 端口。
        port: u16,
        /// 细节。
        detail: String,
    },
    /// 设置不合法。
    #[error("设置不合法: {0}")]
    InvalidSettings(String),
}

/// 热更新配置后的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// 监听地址与端口没变：无需重启（其余设置已对新请求生效）。
    Unchanged,
    /// 监听地址或端口变了：已重启到新地址。
    Restarted(SocketAddr),
}

/// 归一化后的本地路由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalRoute {
    /// 某个协议的生成端点（POST）。
    Generation(Protocol),
    /// token 估算端点（POST）。
    CountTokens,
    /// 模型列表（GET）。
    ListModels,
    /// 单个模型查询（GET）。
    GetModel(String),
}

/// 把请求路径归一成内部路由。
///
/// 接受 `/<端点名>`、`/v1/<端点名>` 和以 `/v1/<端点名>` 结尾的任意前缀路径；末尾的
/// 斜杠忽略。
pub fn match_route(path: &str) -> Option<LocalRoute> {
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        return None;
    }
    let ends = |suffix: &str| path == suffix || path.ends_with(&format!("/{suffix}"));
    if ends("messages/count_tokens") {
        return Some(LocalRoute::CountTokens);
    }
    if ends("chat/completions") {
        return Some(LocalRoute::Generation(Protocol::ChatCompletions));
    }
    if ends("responses") {
        return Some(LocalRoute::Generation(Protocol::Responses));
    }
    if ends("messages") {
        return Some(LocalRoute::Generation(Protocol::Messages));
    }
    if let Some(position) = path.rfind("/models/") {
        let id = &path[position + "/models/".len()..];
        if !id.is_empty() {
            return Some(LocalRoute::GetModel(percent_decode(id)));
        }
    }
    if ends("models") {
        return Some(LocalRoute::ListModels);
    }
    None
}

/// 把一个 URL 片段里的百分号编码解码成文本。
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &input[index + 1..index + 3];
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Host 头是否为本机地址：`127.0.0.1`、`localhost` 或 `[::1]`，可带端口。
pub fn host_allowed(host: Option<&str>) -> bool {
    let Some(host) = host else {
        return false;
    };
    let host = host.trim();
    let host = if let Some(rest) = host.strip_prefix('[') {
        // IPv6 字面量：[::1] 或 [::1]:7788
        match rest.split_once(']') {
            Some((inner, tail)) => {
                if !(tail.is_empty() || tail.starts_with(':')) {
                    return false;
                }
                return inner == "::1";
            }
            None => return false,
        }
    } else {
        match host.split_once(':') {
            Some((name, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return false;
                }
                name
            }
            None => host,
        }
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
}

/// 提取访问密钥：`Authorization: Bearer <密钥>` 或 `x-api-key: <密钥>`。
pub fn extract_access_key(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers.get("authorization").and_then(|value| value.to_str().ok()) {
        let value = value.trim();
        if value.len() >= 7 && value[..7].eq_ignore_ascii_case("bearer ") {
            let key = value[7..].trim();
            if !key.is_empty() {
                return Some(key.to_owned());
            }
        }
    }
    headers
        .get("x-api-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
}

/// 估算一段请求的输入 token 数（不访问上游）。
///
/// 粗估规则：CJK 字符按 1 个 token，其余字符按 4 个一 token，加上固定的消息开销。
/// 结果至少为 1。
pub fn estimate_input_tokens(body: &Value) -> u64 {
    fn text_tokens(text: &str) -> u64 {
        let mut cjk = 0u64;
        let mut other = 0u64;
        for ch in text.chars() {
            let code = ch as u32;
            let is_cjk = (0x4E00..=0x9FFF).contains(&code)
                || (0x3400..=0x4DBF).contains(&code)
                || (0x3040..=0x30FF).contains(&code)
                || (0xAC00..=0xD7AF).contains(&code)
                || (0xF900..=0xFAFF).contains(&code);
            if is_cjk {
                cjk += 1;
            } else {
                other += 1;
            }
        }
        cjk + other.div_ceil(4)
    }
    fn collect_text(value: &Value, out: &mut u64) {
        match value {
            Value::String(text) => *out += text_tokens(text),
            Value::Array(items) => {
                for item in items {
                    collect_text(item, out);
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    collect_text(item, out);
                }
            }
            _ => {}
        }
    }
    let mut tokens = 0u64;
    // 只看会进入提示词的字段：system、messages / input / instructions、tools。
    for key in ["system", "messages", "input", "instructions", "tools"] {
        if let Some(value) = body.get(key) {
            collect_text(value, &mut tokens);
        }
    }
    // 每条消息与图片的固定开销。
    fn count_items(value: &Value) -> u64 {
        match value {
            Value::Array(items) => items.len() as u64,
            Value::Object(_) => 1,
            _ => 0,
        }
    }
    tokens += count_items(body.get("messages").unwrap_or(&Value::Null)) * 4;
    tokens += count_items(body.get("input").unwrap_or(&Value::Null)) * 4;
    tokens += if body.get("system").is_some() { 4 } else { 0 };
    tokens.max(1)
}

// ============================================================
// 网关
// ============================================================

struct GatewayInner {
    engine: Arc<Engine>,
    config: Arc<ConfigState>,
    catalog: Arc<CatalogState>,
}

struct Running {
    host: String,
    port: u16,
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

/// 本地出口服务控制器。
pub struct Gateway {
    inner: Arc<GatewayInner>,
    running: Mutex<Option<Running>>,
}

impl Gateway {
    /// 新建网关（尚未启动）。
    pub fn new(engine: Arc<Engine>, config: Arc<ConfigState>) -> Self {
        Self {
            inner: Arc::new(GatewayInner {
                engine,
                config,
                catalog: Arc::new(CatalogState::embedded()),
            }),
            running: Mutex::new(None),
        }
    }

    /// 设置共享的模型资料状态（与引擎共用同一份，界面更新资料后两边同时生效）。
    pub fn with_catalog(mut self, catalog: Arc<CatalogState>) -> Self {
        let engine = Arc::clone(&self.inner.engine);
        let config = Arc::clone(&self.inner.config);
        self.inner = Arc::new(GatewayInner { engine, config, catalog });
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 当前是否在运行。
    pub fn is_running(&self) -> bool {
        self.lock().is_some()
    }

    /// 当前监听地址（未运行时为 `None`）。
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.lock().as_ref().map(|running| running.addr)
    }

    /// 按当前快照里的设置启动服务。
    pub async fn start(&self) -> Result<SocketAddr, StartError> {
        if let Some(addr) = self.local_addr() {
            return Ok(addr);
        }
        let settings = self.inner.config.snapshot().settings.clone();
        settings.validate().map_err(|error| StartError::InvalidSettings(error.to_string()))?;
        self.bind_and_serve(&settings).await
    }

    async fn bind_and_serve(&self, settings: &Settings) -> Result<SocketAddr, StartError> {
        let host = settings.listen_host.clone();
        let port = settings.listen_port;
        let listener = match tokio::net::TcpListener::bind((host.as_str(), port)).await {
            Ok(listener) => listener,
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                return Err(StartError::PortInUse { host, port })
            }
            Err(error) => return Err(StartError::Bind { host, port, detail: error.to_string() }),
        };
        let addr = listener.local_addr().map_err(|error| StartError::Bind {
            host: host.clone(),
            port,
            detail: error.to_string(),
        })?;
        let app = Router::new().fallback(any(dispatch)).with_state(Arc::clone(&self.inner));
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        {
            let mut guard = self.lock();
            *guard = Some(Running {
                host: settings.listen_host.clone(),
                port,
                addr,
                shutdown: Some(shutdown_tx),
                task,
            });
        }
        Ok(addr)
    }

    /// 停止服务。
    pub async fn stop(&self) {
        let running = self.lock().take();
        if let Some(mut running) = running {
            if let Some(shutdown) = running.shutdown.take() {
                let _ = shutdown.send(());
            }
            if tokio::time::timeout(std::time::Duration::from_secs(3), &mut running.task)
                .await
                .is_err()
            {
                running.task.abort();
            }
        }
    }

    /// 重启服务。
    pub async fn restart(&self) -> Result<SocketAddr, StartError> {
        self.stop().await;
        self.start().await
    }

    /// 应用最新的设置：只有监听地址或端口变化才需要重启。
    pub async fn apply_settings(&self) -> Result<ApplyOutcome, StartError> {
        let settings = self.inner.config.snapshot().settings.clone();
        let target = {
            let guard = self.lock();
            guard.as_ref().map(|running| {
                running.host == settings.listen_host && running.port == settings.listen_port
            })
        };
        match target {
            None => Ok(ApplyOutcome::Unchanged),
            Some(true) => Ok(ApplyOutcome::Unchanged),
            Some(false) => {
                self.stop().await;
                self.start().await.map(ApplyOutcome::Restarted)
            }
        }
    }

    /// 在后台监听配置变更并自动应用（监听地址 / 端口变化时重启）。
    pub fn spawn_config_watcher(self: &Arc<Self>) -> JoinHandle<()> {
        let gateway = Arc::clone(self);
        // 同步订阅，避免错过调用之后、任务首次运行之前的变更。
        let mut rx = gateway.inner.config.subscribe();
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                let _ = gateway.apply_settings().await;
            }
        })
    }
}

// ============================================================
// HTTP 入口
// ============================================================

async fn dispatch(State(inner): State<Arc<GatewayInner>>, request: Request) -> Response {
    let request_id = crate::logs::generate_request_id();
    let response = dispatch_inner(inner, request, &request_id).await;
    with_request_id(response, &request_id)
}

async fn dispatch_inner(inner: Arc<GatewayInner>, request: Request, request_id: &str) -> Response {
    let (parts, body) = request.into_parts();
    let method = parts.method.clone();
    let path = parts.uri.path().to_owned();

    if method == Method::OPTIONS {
        return with_common_headers(preflight_response(&parts.headers));
    }

    // 1. Host 必须是本机地址（防 DNS 重绑定）。
    let host = parts.headers.get("host").and_then(|value| value.to_str().ok());
    if !host_allowed(host) {
        return with_common_headers(error_response(
            403,
            "只接受本机地址的请求（Host 校验失败）",
            "forbidden_host",
        ));
    }

    // 2. 路径归一化。
    let Some(route) = match_route(&path) else {
        return with_common_headers(error_response(
            404,
            &format!("没有这个端点: {path}"),
            "not_found",
        ));
    };

    // 3. 方法检查。
    let expects_post = matches!(route, LocalRoute::Generation(_) | LocalRoute::CountTokens);
    if expects_post && method != Method::POST {
        return with_common_headers(method_not_allowed("POST"));
    }
    if !expects_post && method != Method::GET {
        return with_common_headers(method_not_allowed("GET"));
    }

    // 4. 访问密钥。
    let snapshot = inner.config.snapshot();
    let settings = snapshot.settings.clone();
    if settings.require_access_key {
        match extract_access_key(&parts.headers) {
            None => {
                return with_common_headers(error_response(
                    401,
                    "需要出口访问密钥：请在 Authorization: Bearer 或 x-api-key 中携带",
                    "missing_access_key",
                ))
            }
            Some(key) => {
                if !constant_time_eq(&key, &settings.access_key) {
                    return with_common_headers(error_response(
                        401,
                        "出口访问密钥不正确",
                        "invalid_access_key",
                    ));
                }
            }
        }
    }

    // 5. 生成类端点只接受 JSON。
    if expects_post {
        let is_json = parts
            .headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .map(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("application/json")
            })
            .unwrap_or(false);
        if !is_json {
            return with_common_headers(error_response(
                415,
                "Content-Type 必须是 application/json",
                "unsupported_media_type",
            ));
        }
    }

    // 6. 读取请求体（64 MiB 上限）。超限时尽量把请求体读完再回 413，让客户端能
    //    完整收到响应而不是连接被中止；读入的上限放宽到 256 MiB 以覆盖常见超限请求。
    let bytes = match to_bytes(body, BODY_DRAIN_LIMIT).await {
        Ok(bytes) if bytes.len() <= MAX_BODY_BYTES => bytes,
        _ => {
            return with_common_headers(error_response(
                413,
                "请求体超过 64 MiB 上限",
                "payload_too_large",
            ))
        }
    };

    let response = match route {
        LocalRoute::Generation(protocol) => {
            let value: Value = match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(error) => {
                    return with_common_headers(error_response(
                        400,
                        &format!("请求体不是合法的 JSON: {error}"),
                        "invalid_json",
                    ));
                }
            };
            if !value.is_object() {
                return with_common_headers(error_response(
                    400,
                    "请求体必须是 JSON 对象",
                    "invalid_json",
                ));
            }
            let redactor = Redactor::from_snapshot(&snapshot);
            let outcome = inner
                .engine
                .handle_with_request_id(protocol, &parts.headers, &value, request_id)
                .await;
            outcome_response(outcome, &redactor)
        }
        LocalRoute::CountTokens => {
            let value: Value = match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(error) => {
                    return with_common_headers(error_response(
                        400,
                        &format!("请求体不是合法的 JSON: {error}"),
                        "invalid_json",
                    ));
                }
            };
            let tokens = estimate_input_tokens(&value);
            json_response(200, json!({ "input_tokens": tokens }), &HeaderMap::new())
        }
        LocalRoute::ListModels => {
            // 列表只公开公开模型名（含别名）；「厂商/模型」条目不列出，
            // 只能按 id 查询（GetModel）或直接请求。
            let entries: Vec<Value> = model_entries(&snapshot, &inner.catalog.snapshot())
                .into_iter()
                .filter(|entry| entry.get("vendor_id").is_none())
                .collect();
            let first_id =
                entries.first().and_then(|entry| entry["id"].as_str()).map(str::to_owned);
            let last_id = entries.last().and_then(|entry| entry["id"].as_str()).map(str::to_owned);
            json_response(
                200,
                json!({
                    "object": "list",
                    "data": entries,
                    "has_more": false,
                    "first_id": first_id,
                    "last_id": last_id,
                }),
                &HeaderMap::new(),
            )
        }
        LocalRoute::GetModel(id) => {
            let entries = model_entries(&snapshot, &inner.catalog.snapshot());
            match entries.into_iter().find(|entry| entry["id"].as_str() == Some(id.as_str())) {
                Some(entry) => json_response(200, entry, &HeaderMap::new()),
                None => with_common_headers(error_response(
                    404,
                    &format!("模型不存在: {id}"),
                    "model_not_found",
                )),
            }
        }
    };
    with_common_headers(response)
}

/// 模型条目（公开名与「厂商/模型」都在）：同时带 OpenAI 与 Anthropic 两种列表格式要求的字段。
/// 列表端点只输出其中的公开条目；按 id 查询在完整集合里找。
fn model_entries(snapshot: &crate::snapshot::ConfigSnapshot, catalog: &ModelCatalog) -> Vec<Value> {
    list_models(snapshot, catalog)
        .into_iter()
        .map(|entry| {
            let display_name = entry.id.clone();
            let owned_by = entry.vendor_id.clone().unwrap_or_else(|| "agents-router".to_owned());
            let mut value = json!({
                "id": entry.id,
                "object": "model",
                "type": "model",
                "created": 0,
                "created_at": "2025-01-01T00:00:00Z",
                "display_name": display_name,
                "owned_by": owned_by,
            });
            if let Some(vendor_id) = entry.vendor_id {
                value["vendor_id"] = Value::String(vendor_id);
            }
            if let Some(upstream) = entry.upstream_model {
                value["upstream_model"] = Value::String(upstream);
            }
            if let Some(context_window) = entry.context_window {
                value["context_window"] = json!(context_window);
            }
            if let Some(max_output_tokens) = entry.max_output_tokens {
                value["max_output_tokens"] = json!(max_output_tokens);
            }
            for (key, flag) in [
                ("tool_call", entry.tool_call),
                ("vision", entry.vision),
                ("reasoning", entry.reasoning),
            ] {
                if let Some(flag) = flag {
                    value[key] = json!(flag);
                }
            }
            value
        })
        .collect()
}

/// 把引擎的结果变成 HTTP 响应。
fn outcome_response(outcome: Outcome, redactor: &Redactor) -> Response {
    match outcome {
        Outcome::Json { status, body, headers } => json_response(status, body, &headers),
        Outcome::Stream { status, committed, headers } => {
            let initial = stream::iter(
                committed
                    .initial
                    .into_iter()
                    .map(|frame| Ok::<Bytes, std::io::Error>(Bytes::from(frame))),
            );
            let rest = stream::unfold(committed.receiver, |mut receiver| async move {
                receiver
                    .recv()
                    .await
                    .map(|frame| (Ok::<Bytes, std::io::Error>(Bytes::from(frame)), receiver))
            });
            let mut response = Response::builder()
                .status(status)
                .header("content-type", "text/event-stream; charset=utf-8")
                .header("cache-control", "no-cache")
                .header("x-accel-buffering", "no")
                .body(Body::from_stream(initial.chain(rest)))
                .unwrap_or_else(|_| error_response(500, "构造流式响应失败", "internal_error"));
            merge_headers(response.headers_mut(), &headers);
            response
        }
        Outcome::Error { status, body, content_type, headers } => {
            let content_type =
                if content_type.is_empty() { "application/json".to_owned() } else { content_type };
            // 发往客户端的错误体同样经过脱敏与截断：上游回显的密钥不能泄露。
            let (body, content_type) = sanitize_error_body(&body, &content_type, redactor);
            let mut response = Response::builder()
                .status(status)
                .header("content-type", content_type)
                .body(Body::from(body))
                .unwrap_or_else(|_| error_response(500, "构造错误响应失败", "internal_error"));
            merge_headers(response.headers_mut(), &headers);
            response
        }
        Outcome::Cancelled => error_response(499, "客户端已断开", "cancelled"),
    }
}

/// 对发往客户端的错误体做脱敏与截断：JSON 逐字段清洗，其他按文本处理。
fn sanitize_error_body(body: &[u8], content_type: &str, redactor: &Redactor) -> (Vec<u8>, String) {
    if content_type.to_ascii_lowercase().contains("json") {
        if let Ok(mut value) = serde_json::from_slice::<Value>(body) {
            redact_json(&mut value, redactor);
            if let Ok(text) = serde_json::to_string(&value) {
                return (text.into_bytes(), "application/json".to_owned());
            }
        }
    }
    let text = String::from_utf8_lossy(body);
    (redactor.sanitize(&text).into_bytes(), "text/plain; charset=utf-8".to_owned())
}

fn redact_json(value: &mut Value, redactor: &Redactor) {
    match value {
        Value::String(text) => *text = redactor.sanitize(text),
        Value::Array(items) => {
            for item in items {
                redact_json(item, redactor);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                redact_json(item, redactor);
            }
        }
        _ => {}
    }
}

fn merge_headers(target: &mut HeaderMap, source: &HeaderMap) {
    for (name, value) in source.iter() {
        target.insert(name.clone(), value.clone());
    }
}

fn json_response(status: u16, value: Value, headers: &HeaderMap) -> Response {
    let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
    let mut response = Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap_or_else(|_| error_response(500, "构造响应失败", "internal_error"));
    merge_headers(response.headers_mut(), headers);
    response
}

fn error_response(status: u16, message: &str, code: &str) -> Response {
    let body = json!({
        "error": { "message": message, "type": "invalid_request_error", "code": code }
    });
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn method_not_allowed(allow: &str) -> Response {
    let mut response = error_response(405, "请求方法不被该端点接受", "method_not_allowed");
    if let Ok(value) = HeaderValue::from_str(allow) {
        response.headers_mut().insert("allow", value);
    }
    response
}

fn preflight_response(request_headers: &HeaderMap) -> Response {
    let allow_headers = request_headers
        .get("access-control-request-headers")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            "authorization, x-api-key, content-type, anthropic-version, anthropic-beta, x-claude-code-session-id, x-session-id"
                .to_owned()
        });
    let mut response = Response::builder()
        .status(StatusCode::NO_CONTENT)
        .body(Body::empty())
        .unwrap_or_else(|_| Response::new(Body::empty()));
    let headers = response.headers_mut();
    headers.insert("access-control-allow-methods", HeaderValue::from_static("GET, POST, OPTIONS"));
    if let Ok(value) = HeaderValue::from_str(&allow_headers) {
        headers.insert("access-control-allow-headers", value);
    }
    headers.insert("access-control-max-age", HeaderValue::from_static(PREFLIGHT_MAX_AGE));
    response
}

/// 给所有响应加上跨源头。
fn with_common_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    headers.insert("access-control-expose-headers", HeaderValue::from_static(EXPOSE_HEADERS));
    headers.insert("vary", HeaderValue::from_static("Origin"));
    response
}

/// 给响应加上本机请求 ID。
fn with_request_id(mut response: Response, request_id: &str) -> Response {
    if let Ok(value) = HeaderValue::from_str(request_id) {
        response.headers_mut().insert(
            http::header::HeaderName::from_static(crate::failover::HEADER_REQUEST_ID),
            value,
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_normalization_accepts_three_path_forms() {
        // 带 /v1 前缀。
        assert_eq!(
            match_route("/v1/chat/completions"),
            Some(LocalRoute::Generation(Protocol::ChatCompletions))
        );
        // 不带 /v1 前缀。
        assert_eq!(
            match_route("/chat/completions"),
            Some(LocalRoute::Generation(Protocol::ChatCompletions))
        );
        assert_eq!(match_route("/messages"), Some(LocalRoute::Generation(Protocol::Messages)));
        assert_eq!(match_route("/responses"), Some(LocalRoute::Generation(Protocol::Responses)));
        // 带任意前缀并以 /v1/<端点名> 结尾。
        assert_eq!(
            match_route("/anything/v1/responses"),
            Some(LocalRoute::Generation(Protocol::Responses))
        );
        assert_eq!(
            match_route("/proxy/deep/v1/messages"),
            Some(LocalRoute::Generation(Protocol::Messages))
        );
        // 末尾斜杠忽略。
        assert_eq!(match_route("/v1/messages/"), Some(LocalRoute::Generation(Protocol::Messages)));
        // token 估算端点优先于 messages。
        assert_eq!(match_route("/v1/messages/count_tokens"), Some(LocalRoute::CountTokens));
        assert_eq!(match_route("/messages/count_tokens"), Some(LocalRoute::CountTokens));
        // 模型端点。
        assert_eq!(match_route("/v1/models"), Some(LocalRoute::ListModels));
        assert_eq!(match_route("/models"), Some(LocalRoute::ListModels));
        assert_eq!(match_route("/v1/models/gpt-5"), Some(LocalRoute::GetModel("gpt-5".to_owned())));
        assert_eq!(
            match_route("/v1/models/V_abc/gpt-5"),
            Some(LocalRoute::GetModel("V_abc/gpt-5".to_owned()))
        );
        assert_eq!(
            match_route("/v1/models/V_abc%2Fgpt-5"),
            Some(LocalRoute::GetModel("V_abc/gpt-5".to_owned()))
        );
        // 不认识的路径。
        assert_eq!(match_route("/"), None);
        assert_eq!(match_route("/v1/unknown"), None);
        assert_eq!(match_route("/v1/modelsx"), None);
    }

    #[test]
    fn host_check_accepts_loopback_only() {
        assert!(host_allowed(Some("127.0.0.1:7788")));
        assert!(host_allowed(Some("127.0.0.1")));
        assert!(host_allowed(Some("localhost:7788")));
        assert!(host_allowed(Some("LOCALHOST")));
        assert!(host_allowed(Some("[::1]:7788")));
        assert!(host_allowed(Some("[::1]")));
        assert!(!host_allowed(Some("evil.example.com")));
        assert!(!host_allowed(Some("127.0.0.1.evil.com")));
        assert!(!host_allowed(Some("localhost.evil.com:7788")));
        assert!(!host_allowed(Some("192.168.1.5:7788")));
        assert!(!host_allowed(Some("[::1]x:7788")));
        assert!(!host_allowed(Some("localhost:abc")));
        assert!(!host_allowed(None));
    }

    #[test]
    fn access_key_extraction() {
        let mut headers = HeaderMap::new();
        headers.insert("authorization", HeaderValue::from_static("Bearer sk-ar-abc"));
        assert_eq!(extract_access_key(&headers).as_deref(), Some("sk-ar-abc"));
        let mut headers = HeaderMap::new();
        headers.insert("authorization", HeaderValue::from_static("bearer sk-ar-lower"));
        assert_eq!(extract_access_key(&headers).as_deref(), Some("sk-ar-lower"));
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", HeaderValue::from_static("sk-ar-xyz"));
        assert_eq!(extract_access_key(&headers).as_deref(), Some("sk-ar-xyz"));
        let mut headers = HeaderMap::new();
        headers.insert("authorization", HeaderValue::from_static("Basic dXNlcjpwYXNz"));
        assert_eq!(extract_access_key(&headers), None);
        assert_eq!(extract_access_key(&HeaderMap::new()), None);
    }

    #[test]
    fn token_estimation_is_positive_and_grows_with_input() {
        let small = json!({ "model": "m", "messages": [{ "role": "user", "content": "hi" }] });
        let large =
            json!({ "model": "m", "messages": [{ "role": "user", "content": "hi ".repeat(400) }] });
        let small_tokens = estimate_input_tokens(&small);
        let large_tokens = estimate_input_tokens(&large);
        assert!(small_tokens >= 1);
        assert!(large_tokens > small_tokens * 10, "{small_tokens} vs {large_tokens}");
        // 中文按 1 字 1 token 粗估。
        let chinese = json!({ "messages": [{ "role": "user", "content": "这是一个中文句子" }] });
        assert!(estimate_input_tokens(&chinese) >= 9);
        assert!(estimate_input_tokens(&json!({})) >= 1);
    }
}
