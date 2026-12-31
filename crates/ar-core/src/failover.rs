//! 尝试循环与提交边界：在多个目标之间按顺序尝试，提交前失败就切换，提交后不切换。
//!
//! 流程（对应设计 D6）：
//! 1. 解析请求 → 解析模型为有序目标 → 会话粘性调整顺序；
//! 2. 用健康登记划分健康目标与冷却目标，取前 `max_attempts` 个健康目标；
//!    若一个健康目标都没有（全部冷却），选冷却最早到期的目标按探测规则放行
//!    （2 秒窗口内则直接回放它的最近一次失败）—— 只要目标列表非空，永不直接拒绝；
//! 3. 依次尝试：
//!    - 同协议透传（只做定点编辑），跨协议走统一表示；
//!    - 非流式：读完整响应体，期间任何失败都可以切换；
//!    - 流式：先把上游事件转成客户端帧缓冲起来，直到出现"有效内容"才提交并开始
//!      向客户端发送；超过 256 KiB 时立即提交；生命周期事件不算有效内容；
//!    - 2xx 里的错误在提交前识别为失败；错误体优先分类，状态码兜底；
//!    - 请求本身的问题不切换、不冷却；其中明确拒绝可选参数的，去掉该参数对同一
//!      目标重试一次并记进"被拒参数"缓存；
//!    - 提交后失败（空闲 / 总超时、断连）以客户端协议的错误事件结束流，不切换；
//!    - 客户端断开时整个处理被丢弃，不再发起后续尝试。
//! 4. 全部失败：返回首选目标的失败结果（按客户端协议），并在响应头
//!    `x-agents-router-attempts` 里列出每次尝试的厂商与类别。

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::header::{HeaderName, HeaderValue};
use http::HeaderMap;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use crate::classify::{self, Classification, ErrorSignal};
use crate::failure::FailureClass;
use crate::health::{Admission, Health, LastFailure};
use crate::ir::{Loss, Usage};
use crate::live::{LiveGuard, LiveHandle, LiveRegistry};
use crate::logs::{AttemptLog, LogSink, RequestLog, UpstreamIdCandidate};
use crate::model_catalog::CatalogState;
use crate::protocol::common::{now_secs, UpstreamContext, WriterSettings};
use crate::protocol::convert::{self, StreamDecoder, StreamEncoder};
use crate::protocol::passthrough::{PassThrough, PassThroughStream};
use crate::protocol::{Protocol, ReadError, SseEvent, SseParser};
use crate::redact::Redactor;
use crate::routing::{capabilities_for, resolve, RouteError, Target};
use crate::session::{extract_session_key, SessionAffinity};
use crate::snapshot::{ConfigSnapshot, ConfigState};
use crate::upstream::client::ClientRegistry;
use crate::upstream::models::apply_auth;
use crate::upstream::transport::{self, Timeouts, TransportError};
use crate::upstream_id::{UpstreamIdCapture, UpstreamIdResult};

/// 提交前缓冲的上限：超过它立即提交，不再等待"有效内容"。
pub const PRIME_BUFFER_LIMIT: usize = 256 * 1024;
/// 非流式响应体的读取上限。
pub const NON_STREAM_BODY_LIMIT: usize = 64 << 20;
/// 错误响应体的读取上限（提取错误消息用）。
pub const ERROR_BODY_LIMIT: usize = 1 << 20;
/// 提交后 SSE 注释心跳的默认间隔。
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// 响应头：实际服务的上游（`厂商/模型`）。
pub const HEADER_UPSTREAM: &str = "x-agents-router-upstream";
/// 响应头：是否发生了切换（`true` / `false`）。
pub const HEADER_FALLBACK: &str = "x-agents-router-fallback";
/// 响应头：全部失败时的尝试轨迹。
pub const HEADER_ATTEMPTS: &str = "x-agents-router-attempts";
/// 响应头：本机为这次请求生成的请求 ID（所有响应都带）。
pub const HEADER_REQUEST_ID: &str = "x-agents-router-request-id";

// ============================================================
// 被拒参数缓存
// ============================================================

/// 进程内的"被拒参数"缓存：`(厂商, 模型, 参数)`。
///
/// 上游明确拒绝某个可选参数后记在这里，本次运行期间不再向同一厂商同一模型发送
/// 该参数，避免每次多一个往返。
#[derive(Default)]
pub struct RejectedParams {
    inner: Mutex<HashSet<(String, String, String)>>,
}

impl RejectedParams {
    /// 新建空缓存。
    pub fn new() -> Self {
        Self::default()
    }

    /// 记住某厂商某模型拒绝的参数。
    pub fn mark(&self, vendor_id: &str, model: &str, param: &str) {
        self.lock().insert((vendor_id.to_owned(), model.to_owned(), param.to_owned()));
    }

    /// 某厂商某模型被拒绝过的全部参数。
    pub fn params_for(&self, vendor_id: &str, model: &str) -> Vec<String> {
        self.lock()
            .iter()
            .filter(|(vendor, target, _)| vendor == vendor_id && target == model)
            .map(|(_, _, param)| param.clone())
            .collect()
    }

    /// 清空。
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<(String, String, String)>> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 从上游请求体里去掉参数（顶层字段及 `thinking` 之类的对象字段整个去掉）。
pub fn strip_params(body: &mut Value, params: &[String]) {
    if params.is_empty() {
        return;
    }
    if let Some(map) = body.as_object_mut() {
        for param in params {
            map.remove(param.as_str());
        }
        // 去掉生成该参数的方言字段：去掉 `reasoning_effort` 同时清掉 `reasoning` 对象等。
        if params.iter().any(|param| param == "reasoning_effort" || param == "reasoning") {
            map.remove("reasoning");
            map.remove("reasoning_effort");
        }
        if params.iter().any(|param| param == "thinking" || param == "enable_thinking") {
            map.remove("thinking");
            map.remove("enable_thinking");
        }
        if params.iter().any(|param| param == "stream_options") {
            map.remove("stream_options");
        }
        if params.iter().any(|param| param == "response_format") {
            map.remove("response_format");
        }
        if params.iter().any(|param| param == "text") {
            map.remove("text");
        }
    }
}

// ============================================================
// 未知模型刷新钩子
// ============================================================

/// 未知模型时触发的同步刷新策略（由发现调度器实现；测试可为空）。
pub trait UnknownModelPolicy: Send + Sync {
    /// 刷新过期列表，返回模型现在是否已知。
    fn refresh<'a>(&'a self, model: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
}

// ============================================================
// 结果类型
// ============================================================

/// 一次尝试的轨迹（日志与 `x-agents-router-attempts` 用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptTrace {
    /// 厂商 id。
    pub vendor_id: String,
    /// 上游模型名。
    pub upstream_model: String,
    /// 端点协议。
    pub protocol: Protocol,
    /// 失败类别；`None` 表示这次尝试成功。
    pub class: Option<FailureClass>,
    /// 上游状态码（有的话）。
    pub status: Option<u16>,
    /// 错误说明（原始文本；写日志前由脱敏器清洗）。
    pub message: String,
    /// 本次尝试耗时（毫秒）。
    pub duration_ms: u64,
    /// 首字节耗时（毫秒）。
    pub first_byte_ms: Option<u64>,
    /// 是否来自探测窗口的回放（没有真实请求）。
    pub replayed: bool,
    /// 上游返回的请求 ID（已脱敏、截断）。
    pub upstream_request_id: Option<String>,
    /// 上游请求 ID 的来源。
    pub upstream_id_source: Option<String>,
    /// 未识别时的候选字段快照。
    pub upstream_id_candidates: Vec<UpstreamIdCandidate>,
}

/// 提交后的流：`initial` 是提交时立即发出的缓冲帧，之后从 `receiver` 取。
pub struct CommittedStream {
    /// 提交时已经生成的帧。
    pub initial: Vec<String>,
    /// 后续帧；通道关闭表示流结束。
    pub receiver: mpsc::Receiver<String>,
}

/// 一次请求的结果。
pub enum Outcome {
    /// 非流式成功。
    Json {
        /// 状态码（恒为 200）。
        status: u16,
        /// 按客户端协议写好的响应体。
        body: Value,
        /// 响应头（含上游披露）。
        headers: HeaderMap,
    },
    /// 流式成功（已提交）。
    Stream {
        /// 状态码（恒为 200）。
        status: u16,
        /// 提交后的流。
        committed: CommittedStream,
        /// 响应头。
        headers: HeaderMap,
    },
    /// 失败（按客户端协议给出的错误）。
    Error {
        /// 状态码。
        status: u16,
        /// 错误体原始字节。
        body: Vec<u8>,
        /// 错误体的内容类型。
        content_type: String,
        /// 响应头。
        headers: HeaderMap,
    },
    /// 客户端取消（调用方不需要写任何东西）。
    Cancelled,
}

/// 引擎里一次失败尝试的完整记录。
#[derive(Debug, Clone)]
struct FailureRecord {
    class: FailureClass,
    status: Option<u16>,
    retry_after: Option<Duration>,
    message: String,
    /// 上游原始的失败响应（同协议透传时原样返回给客户端）。
    raw: Option<(u16, String, Vec<u8>)>,
    /// 失败的协议。
    protocol: Protocol,
    /// 错误说明里提到的被拒参数。
    rejected_param: Option<String>,
    invalid_value: bool,
}

impl FailureRecord {
    fn from_classification(
        classification: Classification,
        protocol: Protocol,
        raw: Option<(u16, String, Vec<u8>)>,
    ) -> Self {
        Self {
            class: classification.class,
            status: classification.status,
            retry_after: classification.retry_after,
            message: classification.message,
            raw,
            protocol,
            rejected_param: classification.rejected_param,
            invalid_value: classification.invalid_value,
        }
    }

    fn from_transport(error: &TransportError, protocol: Protocol) -> Self {
        let classification = classify::classify(&ErrorSignal::from_transport(error));
        Self::from_classification(classification, protocol, None)
    }

    fn from_unknown(message: impl Into<String>, protocol: Protocol) -> Self {
        Self {
            class: FailureClass::Unknown,
            status: None,
            retry_after: None,
            message: message.into(),
            raw: None,
            protocol,
            rejected_param: None,
            invalid_value: false,
        }
    }
}

// ============================================================
// 引擎
// ============================================================

/// 故障转移引擎。
pub struct Engine {
    config: Arc<ConfigState>,
    health: Arc<Health>,
    sessions: Arc<SessionAffinity>,
    clients: Arc<ClientRegistry>,
    rejected: Arc<RejectedParams>,
    unknown_model: Option<Arc<dyn UnknownModelPolicy>>,
    heartbeat: Duration,
    catalog: Arc<CatalogState>,
    logs: Option<Arc<dyn LogSink>>,
    live: Option<Arc<LiveRegistry>>,
}

impl Engine {
    /// 新建引擎。
    pub fn new(
        config: Arc<ConfigState>,
        health: Arc<Health>,
        sessions: Arc<SessionAffinity>,
        clients: Arc<ClientRegistry>,
        rejected: Arc<RejectedParams>,
    ) -> Self {
        Self {
            config,
            health,
            sessions,
            clients,
            rejected,
            unknown_model: None,
            heartbeat: HEARTBEAT_INTERVAL,
            catalog: Arc::new(CatalogState::embedded()),
            logs: None,
            live: None,
        }
    }

    /// 设置未知模型刷新策略。
    pub fn with_unknown_model(mut self, policy: Arc<dyn UnknownModelPolicy>) -> Self {
        self.unknown_model = Some(policy);
        self
    }

    /// 调整心跳间隔（测试用）。
    pub fn with_heartbeat(mut self, heartbeat: Duration) -> Self {
        self.heartbeat = heartbeat;
        self
    }

    /// 设置共享的模型资料状态（界面更新资料后所有请求马上用新资料）。
    pub fn with_catalog(mut self, catalog: Arc<CatalogState>) -> Self {
        self.catalog = catalog;
        self
    }

    /// 设置请求日志的去处。
    pub fn with_logs(mut self, sink: Arc<dyn LogSink>) -> Self {
        self.logs = Some(sink);
        self
    }

    /// 设置模型实时速度登记表。
    pub fn with_live(mut self, live: Arc<LiveRegistry>) -> Self {
        self.live = Some(live);
        self
    }

    /// 记录一条"还没进入尝试循环就结束"的请求日志（未知模型、没有目标等）。
    #[allow(clippy::too_many_arguments)]
    fn log_early(
        &self,
        snapshot: &ConfigSnapshot,
        protocol: Protocol,
        model: &str,
        stream: bool,
        started: Instant,
        status: u16,
        error: &str,
        request_id: &str,
        session_key: &str,
    ) {
        let Some(sink) = &self.logs else {
            return;
        };
        let redactor = Arc::new(Redactor::from_snapshot(snapshot));
        let ctx = LogContext::new(
            Some(Arc::clone(sink)),
            redactor,
            started,
            protocol,
            model.to_owned(),
            stream,
            request_id.to_owned(),
            session_key.to_owned(),
        );
        ctx.record_final(status, false, false, None, None, None, &[], &[], Some(error));
    }

    /// 处理一次客户端请求（自动生成本机请求 ID）。
    pub async fn handle(
        &self,
        client_protocol: Protocol,
        headers: &HeaderMap,
        raw_body: &Value,
    ) -> Outcome {
        let request_id = crate::logs::generate_request_id();
        self.handle_with_request_id(client_protocol, headers, raw_body, &request_id).await
    }

    /// 处理一次客户端请求，使用调用方生成的请求 ID（网关入口会提前生成并在响应头返回）。
    pub async fn handle_with_request_id(
        &self,
        client_protocol: Protocol,
        headers: &HeaderMap,
        raw_body: &Value,
        request_id: &str,
    ) -> Outcome {
        let request_id = request_id.to_owned();
        let request_started = Instant::now();
        // 1. 解析请求为统一表示（同协议透传时也会解析，用于会话哈希与校验）。
        let (ir, parse_losses) = match convert::parse_request(client_protocol, raw_body) {
            Ok(pair) => pair,
            Err(error) => {
                let message = error.to_string();
                return Outcome::Error {
                    status: 400,
                    body: error_body_json(client_protocol, &message, FailureClass::RequestFault),
                    content_type: "application/json".to_owned(),
                    headers: HeaderMap::new(),
                };
            }
        };

        // 会话标识：无论是否启用粘性都计算并记入日志，供按会话分组使用。
        let session_key = extract_session_key(headers, raw_body, &ir);

        // 2. 解析模型名；未知模型时按策略触发一次节流后的刷新再判定。
        let snapshot = self.config.snapshot();
        let mut targets = match resolve(&snapshot, client_protocol, &ir.model) {
            Ok(targets) => targets,
            Err(route_error) => {
                let refreshed = match &self.unknown_model {
                    Some(policy) => policy.refresh(&ir.model).await,
                    None => false,
                };
                if refreshed {
                    match resolve(&self.config.snapshot(), client_protocol, &ir.model) {
                        Ok(targets) => targets,
                        Err(again) => {
                            let outcome = self.unknown_model_error(client_protocol, &again);
                            self.log_early(
                                &self.config.snapshot(),
                                client_protocol,
                                &ir.model,
                                ir.stream,
                                request_started,
                                404,
                                &again.to_string(),
                                &request_id,
                                &session_key,
                            );
                            return outcome;
                        }
                    }
                } else {
                    let outcome = self.unknown_model_error(client_protocol, &route_error);
                    self.log_early(
                        &snapshot,
                        client_protocol,
                        &ir.model,
                        ir.stream,
                        request_started,
                        404,
                        &route_error.to_string(),
                        &request_id,
                        &session_key,
                    );
                    return outcome;
                }
            }
        };
        let snapshot = self.config.snapshot();
        let redactor = Arc::new(Redactor::from_snapshot(&snapshot));

        // 3. 会话粘性：只调整顺序。
        let settings = snapshot.settings.clone();
        let session = if settings.session_affinity {
            let key = session_key.as_str();
            targets = self
                .sessions
                .apply(Some(key), targets, |target| self.health.is_available(&target.health_ref()));
            Some(key.to_owned())
        } else {
            None
        };
        let primary_target = targets.first().cloned();
        let max_attempts = settings.max_attempts.max(1) as usize;

        // 4. 按健康状态划分目标：健康目标取前 N 个；全部冷却时选最早到期的做探测。
        let mut healthy: Vec<Target> = Vec::new();
        let mut cooled: Vec<Target> = Vec::new();
        for target in &targets {
            if self.health.is_available(&target.health_ref()) {
                healthy.push(target.clone());
            } else {
                cooled.push(target.clone());
            }
        }
        let mut attempts: Vec<Target> = healthy.into_iter().take(max_attempts).collect();
        let mut traces: Vec<AttemptTrace> = Vec::new();
        // 全冷却时选出的探测目标已经通过了 admit，进入循环后不再重复申请。
        let mut pre_admitted: Option<Target> = None;
        if attempts.is_empty() {
            // 全部冷却：按冷却最早到期挑一个目标。
            let Some(chosen) = cooled
                .iter()
                .min_by_key(|target| {
                    self.health.blocked_until(&target.health_ref()).unwrap_or(i64::MAX)
                })
                .cloned()
            else {
                let error = RouteError {
                    model: ir.model.clone(),
                    reason: "没有可用的目标".to_owned(),
                };
                let outcome = self.unknown_model_error(client_protocol, &error);
                self.log_early(
                    &snapshot,
                    client_protocol,
                    &ir.model,
                    ir.stream,
                    request_started,
                    404,
                    &error.to_string(),
                    &request_id,
                    &session_key,
                );
                return outcome;
            };
            match self.health.admit(&chosen.health_ref()) {
                Admission::Normal | Admission::Probe => {
                    pre_admitted = Some(chosen.clone());
                    attempts = vec![chosen];
                }
                Admission::Replay(last) => {
                    // 探测窗口内：不发往上游，直接回放该目标最近一次失败。
                    traces.push(replay_trace(&chosen, &last));
                    let outcome = self.replay_error(client_protocol, &chosen, &last, &traces);
                    let status = match &outcome {
                        Outcome::Error { status, .. } => *status,
                        _ => 502,
                    };
                    if let Some(sink) = &self.logs {
                        let ctx = LogContext::new(
                            Some(Arc::clone(sink)),
                            Arc::clone(&redactor),
                            request_started,
                            client_protocol,
                            ir.model.clone(),
                            ir.stream,
                            request_id.clone(),
                            session_key.clone(),
                        );
                        ctx.record_final(
                            status,
                            false,
                            false,
                            Some(&chosen),
                            None,
                            None,
                            &parse_losses,
                            &traces,
                            Some(&last.message),
                        );
                    }
                    return outcome;
                }
            }
        }

        // 5. 依次尝试。
        let mut losses: Vec<Loss> = parse_losses;
        let mut first_failure: Option<FailureRecord> = None;
        let mut all_traces: Vec<AttemptTrace> = traces;
        let mut guard = LogGuard::new(LogContext::new(
            self.logs.clone(),
            Arc::clone(&redactor),
            request_started,
            client_protocol,
            ir.model.clone(),
            ir.stream,
            request_id.clone(),
            session_key.clone(),
        ));
        let mut live_guard: Option<LiveGuard> = None;

        for target in &attempts {
            // 前面的失败可能已经把后面的目标（例如同一厂商）带进冷却：按探测规则处理。
            if pre_admitted.as_ref() != Some(target) {
                match self.health.admit(&target.health_ref()) {
                    Admission::Normal | Admission::Probe => {}
                    Admission::Replay(last) => {
                        all_traces.push(replay_trace(target, &last));
                        if first_failure.is_none() {
                            first_failure = Some(FailureRecord {
                                class: last.class,
                                status: last.status,
                                retry_after: None,
                                message: last.message.clone(),
                                raw: None,
                                protocol: target.protocol,
                                rejected_param: None,
                                invalid_value: false,
                            });
                        }
                        continue;
                    }
                }
            }

            let current = self.config.snapshot();
            let Some(vendor) = current.vendor(&target.vendor_id).cloned() else {
                continue;
            };

            // 流式请求：发往第一个目标前登记，切换目标时更新厂商与上游模型。
            let live_handle: Option<LiveHandle> = if ir.stream {
                if live_guard.is_none() {
                    if let Some(registry) = &self.live {
                        live_guard = Some(registry.register(
                            &target.vendor_id,
                            &target.upstream_model,
                            Instant::now(),
                        ));
                    }
                }
                live_guard.as_ref().map(|live| {
                    let handle = live.handle();
                    handle.update_target(&target.vendor_id, &target.upstream_model);
                    handle
                })
            } else {
                None
            };

            // 构造上游请求体；用过的被拒参数先去掉。
            let mut rejected_here: Vec<String> =
                self.rejected.params_for(&vendor.id, &target.upstream_model);
            let mut attempt_body = match self.build_upstream_body(
                client_protocol,
                target,
                &vendor,
                &ir,
                raw_body,
                &current,
                &mut losses,
                &rejected_here,
            ) {
                Ok(body) => body,
                Err(message) => {
                    let outcome = Outcome::Error {
                        status: 400,
                        body: error_body_json(
                            client_protocol,
                            &message,
                            FailureClass::RequestFault,
                        ),
                        content_type: "application/json".to_owned(),
                        headers: HeaderMap::new(),
                    };
                    guard.finish(
                        400,
                        false,
                        false,
                        None,
                        None,
                        None,
                        &losses,
                        &all_traces,
                        Some(&message),
                    );
                    return outcome;
                }
            };

            let mut param_fix_used = false;
            let mut attempt_index = 0usize;
            loop {
                attempt_index += 1;
                let started = Instant::now();
                // 流式提交后的完成报告走这条通道：后台泵送任务结束后把用量与结局送回来记日志。
                let (report_tx, report_rx) = oneshot::channel::<PumpReport>();
                let result = self
                    .attempt_once(
                        client_protocol,
                        &ir,
                        &vendor,
                        target,
                        &attempt_body,
                        &current,
                        request_started,
                        live_handle.clone(),
                        report_tx,
                    )
                    .await;
                let duration_ms = started.elapsed().as_millis() as u64;
                match result {
                    AttemptResult::Succeeded { outcome, first_byte_ms, usage, upstream_id } => {
                        self.health.record_success(&target.health_ref());
                        if let Some(session) = &session {
                            self.sessions.bind(session, &target.vendor_id);
                        }
                        all_traces.push(AttemptTrace {
                            vendor_id: target.vendor_id.clone(),
                            upstream_model: target.upstream_model.clone(),
                            protocol: target.protocol,
                            class: None,
                            status: Some(200),
                            message: String::new(),
                            duration_ms,
                            first_byte_ms: Some(first_byte_ms),
                            replayed: false,
                            upstream_request_id: upstream_id.id,
                            upstream_id_source: upstream_id.source,
                            upstream_id_candidates: upstream_id.candidates,
                        });
                        let fallback = primary_target.as_ref() != Some(target);
                        let headers = success_headers(target, fallback);
                        tracing::info!(
                            request_id = %request_id,
                            model = %ir.model,
                            vendor = %target.vendor_id,
                            upstream_model = %target.upstream_model,
                            protocol = %target.protocol,
                            fallback,
                            duration_ms,
                            "上游服务成功"
                        );
                        if matches!(outcome, Outcome::Stream { .. }) {
                            // 流式：日志与当前速度收尾都在流结束后由后台任务完成。
                            let ctx = guard.disarm();
                            let live = live_guard.take();
                            let target = target.clone();
                            let traces = all_traces.clone();
                            let labels: Vec<String> = losses.iter().map(Loss::label).collect();
                            tokio::spawn(async move {
                                if let Ok(report) = report_rx.await {
                                    let usage = if report.usage.is_empty() {
                                        None
                                    } else {
                                        Some(report.usage)
                                    };
                                    if report.ok && report.error.is_none() {
                                        if let Some(live) = &live {
                                            live.complete(
                                                report.usage.output_tokens,
                                                Instant::now(),
                                            );
                                        }
                                    }
                                    if let Some(ctx) = ctx {
                                        ctx.record_final_labels(
                                            200,
                                            report.ok,
                                            report.cancelled,
                                            Some(&target),
                                            Some(first_byte_ms),
                                            report.first_token_ms,
                                            usage,
                                            labels,
                                            &traces,
                                            report.error.as_deref(),
                                        );
                                    }
                                }
                            });
                        } else {
                            guard.finish(
                                200,
                                true,
                                false,
                                Some(target),
                                Some(first_byte_ms),
                                usage,
                                &losses,
                                &all_traces,
                                None,
                            );
                        }
                        return decorate(outcome, headers);
                    }
                    AttemptResult::Failed { failure, first_byte_ms, upstream_id } => {
                        if failure.class == FailureClass::RequestFault {
                            // 明确拒绝可选参数：去掉后对同一目标重试一次；这次失败不记健康度。
                            if let Some(param) = &failure.rejected_param {
                                if !failure.invalid_value && !param_fix_used && attempt_index == 1 {
                                    param_fix_used = true;
                                    self.rejected.mark(&vendor.id, &target.upstream_model, param);
                                    if !rejected_here.contains(param) {
                                        rejected_here.push(param.clone());
                                    }
                                    strip_params(&mut attempt_body, &rejected_here);
                                    continue;
                                }
                            }
                            // 其他"请求本身的问题"：不切换、不冷却，原样返回客户端。
                            tracing::warn!(
                                request_id = %request_id,
                                model = %ir.model,
                                vendor = %target.vendor_id,
                                class = failure.class.as_str(),
                                error = %redactor.sanitize(&failure.message),
                                "请求被上游拒绝（请求本身的问题，不切换）"
                            );
                            let outcome = client_fault_outcome(client_protocol, &failure);
                            let status = match &outcome {
                                Outcome::Error { status, .. } => *status,
                                _ => 400,
                            };
                            all_traces.push(AttemptTrace {
                                vendor_id: target.vendor_id.clone(),
                                upstream_model: target.upstream_model.clone(),
                                protocol: target.protocol,
                                class: Some(failure.class),
                                status: failure.status,
                                message: failure.message.clone(),
                                duration_ms,
                                first_byte_ms,
                                replayed: false,
                                upstream_request_id: upstream_id.id,
                                upstream_id_source: upstream_id.source,
                                upstream_id_candidates: upstream_id.candidates,
                            });
                            guard.finish(
                                status,
                                false,
                                false,
                                None,
                                None,
                                None,
                                &losses,
                                &all_traces,
                                Some(&failure.message),
                            );
                            return outcome;
                        }
                        // 其他类别：记入健康度，记下首选失败，继续下一个目标。
                        tracing::debug!(
                            request_id = %request_id,
                            model = %ir.model,
                            vendor = %target.vendor_id,
                            upstream_model = %target.upstream_model,
                            class = failure.class.as_str(),
                            status = ?failure.status,
                            error = %redactor.sanitize(&failure.message),
                            "上游尝试失败，准备切换"
                        );
                        self.health.record_failure(
                            &target.health_ref(),
                            failure.class,
                            failure.retry_after,
                            failure.status,
                            &failure.message,
                        );
                        all_traces.push(AttemptTrace {
                            vendor_id: target.vendor_id.clone(),
                            upstream_model: target.upstream_model.clone(),
                            protocol: target.protocol,
                            class: Some(failure.class),
                            status: failure.status,
                            message: failure.message.clone(),
                            duration_ms,
                            first_byte_ms,
                            replayed: false,
                            upstream_request_id: upstream_id.id,
                            upstream_id_source: upstream_id.source,
                            upstream_id_candidates: upstream_id.candidates,
                        });
                        if first_failure.is_none() {
                            first_failure = Some(failure);
                        }
                        break;
                    }
                }
            }
        }

        // 6. 全部失败：返回首选目标的失败结果与尝试轨迹。
        let error_message = first_failure.as_ref().map(|failure| failure.message.clone());
        tracing::warn!(
            request_id = %request_id,
            model = %ir.model,
            attempts = all_traces.len(),
            error = %error_message.as_deref().map(|text| redactor.sanitize(text)).unwrap_or_default(),
            "所有目标都失败"
        );
        let outcome = self.all_failed_outcome(client_protocol, first_failure, &all_traces);
        let status = match &outcome {
            Outcome::Error { status, .. } => *status,
            _ => 502,
        };
        guard.finish(
            status,
            false,
            false,
            None,
            None,
            None,
            &losses,
            &all_traces,
            error_message.as_deref(),
        );
        outcome
    }

    // ---------- 请求构造 ----------

    #[allow(clippy::too_many_arguments)]
    fn build_upstream_body(
        &self,
        client_protocol: Protocol,
        target: &Target,
        vendor: &crate::config::Vendor,
        ir: &crate::ir::ChatRequest,
        raw_body: &Value,
        snapshot: &ConfigSnapshot,
        losses: &mut Vec<crate::ir::Loss>,
        rejected: &[String],
    ) -> Result<Value, String> {
        let mut body = if client_protocol == target.protocol {
            // 同协议透传：只做定点编辑。
            let mut edited = raw_body.clone();
            PassThrough::new(client_protocol, &vendor.id, &target.upstream_model, &ir.model)
                .edit_request(&mut edited);
            edited
        } else {
            let catalog = self.catalog.snapshot();
            let caps = capabilities_for(snapshot, &catalog, &vendor.id, &target.upstream_model);
            let ctx = UpstreamContext {
                vendor_id: &vendor.id,
                upstream_model: &target.upstream_model,
                reasoning_style: vendor.quirks.reasoning_style,
                max_output_tokens: caps.max_output_tokens,
                developer_role: vendor.quirks.developer_role,
                stream_options: vendor.quirks.stream_options,
                echo_reasoning_content: vendor.quirks.echo_reasoning_content,
            };
            convert::build_request(target.protocol, ir, &ctx, losses)
                .map_err(|error| error.to_string())?
        };
        strip_params(&mut body, rejected);
        Ok(body)
    }

    #[allow(clippy::too_many_arguments)]
    async fn attempt_once(
        &self,
        client_protocol: Protocol,
        ir: &crate::ir::ChatRequest,
        vendor: &crate::config::Vendor,
        target: &Target,
        body: &Value,
        snapshot: &ConfigSnapshot,
        request_started: Instant,
        live: Option<LiveHandle>,
        report: oneshot::Sender<PumpReport>,
    ) -> AttemptResult {
        let started = Instant::now();
        let mut id_capture = UpstreamIdCapture::new(
            vendor
                .quirks
                .request_id_rules
                .get(target.protocol.as_str())
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        );
        let client = match self.clients.client_for(vendor) {
            Ok(client) => client,
            Err(error) => {
                return AttemptResult::Failed {
                    failure: FailureRecord::from_unknown(
                        format!("构建厂商客户端失败: {error}"),
                        target.protocol,
                    ),
                    first_byte_ms: None,
                    upstream_id: id_capture.finalize(),
                };
            }
        };
        let Some(url) = vendor.endpoint_url(target.protocol) else {
            return AttemptResult::Failed {
                failure: FailureRecord::from_unknown("厂商缺少该协议端点", target.protocol),
                first_byte_ms: None,
                upstream_id: id_capture.finalize(),
            };
        };
        let timeouts = Timeouts::from_config(&vendor.timeouts);
        let request = apply_auth(
            client.client.post(&url).header("content-type", "application/json"),
            vendor,
            target.protocol,
        );
        let request = request.json(body);
        let response = match transport::send(request, &timeouts, client.has_proxy).await {
            Ok(response) => response,
            Err(error) => {
                return AttemptResult::Failed {
                    failure: FailureRecord::from_transport(&error, target.protocol),
                    first_byte_ms: None,
                    upstream_id: id_capture.finalize(),
                };
            }
        };
        let headers_ms = started.elapsed().as_millis() as u64;
        let request_redactor = Redactor::from_snapshot(snapshot);
        id_capture.capture_headers(&response.headers, &request_redactor);
        let status = response.status;
        let content_type = response
            .headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();

        if !(200..300).contains(&status) {
            let retry_after = response
                .headers
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(classify::parse_retry_after);
            let bytes = response.read_to_end(ERROR_BODY_LIMIT).await.unwrap_or_default();
            let signal = ErrorSignal {
                status: Some(status),
                retry_after,
                body: String::from_utf8_lossy(&bytes).into_owned(),
                ..ErrorSignal::default()
            };
            let classification = classify::classify(&signal);
            let error_json: Option<Value> = serde_json::from_slice(&bytes).ok();
            if let Some(json) = &error_json {
                id_capture.capture_body(json, &request_redactor);
            }
            return AttemptResult::Failed {
                failure: FailureRecord::from_classification(
                    classification,
                    target.protocol,
                    Some((status, content_type, bytes)),
                ),
                first_byte_ms: Some(headers_ms),
                upstream_id: id_capture.finalize(),
            };
        }

        if ir.stream {
            self.prime_stream(
                client_protocol,
                ir,
                vendor,
                target,
                snapshot,
                response,
                headers_ms,
                request_started,
                live,
                report,
                id_capture,
            )
            .await
        } else {
            self.read_json_success(
                client_protocol,
                ir,
                vendor,
                target,
                snapshot,
                response,
                headers_ms,
                id_capture,
            )
            .await
        }
    }

    fn writer_settings(&self, ir: &crate::ir::ChatRequest) -> WriterSettings {
        WriterSettings { model: ir.model.clone(), custom_tools: convert::custom_tools(ir) }
    }

    fn convert_json_response(
        &self,
        client_protocol: Protocol,
        ir: &crate::ir::ChatRequest,
        vendor: &crate::config::Vendor,
        target: &Target,
        json: &Value,
        raw_text: &str,
    ) -> Result<Value, Box<FailureRecord>> {
        if let Some(signal) = classify::detect_2xx_error(target.protocol, json, raw_text) {
            let classification = classify::classify(&signal);
            return Err(Box::new(FailureRecord::from_classification(
                classification,
                target.protocol,
                None,
            )));
        }
        if client_protocol == target.protocol {
            let mut out = json.clone();
            PassThrough::new(target.protocol, &vendor.id, &target.upstream_model, &ir.model)
                .edit_response(&mut out);
            Ok(out)
        } else {
            let events =
                convert::read_response(target.protocol, json, &vendor.id).map_err(|error| {
                    Box::new(FailureRecord::from_unknown(
                        format!("上游响应无法解析: {error}"),
                        target.protocol,
                    ))
                })?;
            Ok(convert::write_response(client_protocol, &events, &self.writer_settings(ir)))
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn read_json_success(
        &self,
        client_protocol: Protocol,
        ir: &crate::ir::ChatRequest,
        vendor: &crate::config::Vendor,
        target: &Target,
        snapshot: &ConfigSnapshot,
        response: transport::TransportResponse,
        headers_ms: u64,
        mut id_capture: UpstreamIdCapture,
    ) -> AttemptResult {
        let redactor = Redactor::from_snapshot(snapshot);
        let bytes = match response.read_to_end(NON_STREAM_BODY_LIMIT).await {
            Ok(bytes) => bytes,
            Err(error) => {
                return AttemptResult::Failed {
                    failure: FailureRecord::from_transport(&error, target.protocol),
                    first_byte_ms: Some(headers_ms),
                    upstream_id: id_capture.finalize(),
                };
            }
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            return AttemptResult::Failed {
                failure: FailureRecord::from_unknown("上游响应不是合法 JSON", target.protocol),
                first_byte_ms: Some(headers_ms),
                upstream_id: id_capture.finalize(),
            };
        };
        id_capture.capture_body(&json, &redactor);
        match self.convert_json_response(client_protocol, ir, vendor, target, &json, &text) {
            Ok(body) => {
                let usage =
                    usage_from_json(target.protocol, &json).filter(|usage| !usage.is_empty());
                AttemptResult::Succeeded {
                    outcome: Outcome::Json { status: 200, body, headers: HeaderMap::new() },
                    first_byte_ms: headers_ms,
                    usage,
                    upstream_id: id_capture.finalize(),
                }
            }
            Err(failure) => AttemptResult::Failed {
                failure: *failure,
                first_byte_ms: Some(headers_ms),
                upstream_id: id_capture.finalize(),
            },
        }
    }

    // ---------- 流式：提交边界 ----------

    #[allow(clippy::too_many_arguments)]
    async fn prime_stream(
        &self,
        client_protocol: Protocol,
        ir: &crate::ir::ChatRequest,
        vendor: &crate::config::Vendor,
        target: &Target,
        snapshot: &ConfigSnapshot,
        response: transport::TransportResponse,
        headers_ms: u64,
        request_started: Instant,
        live: Option<LiveHandle>,
        report: oneshot::Sender<PumpReport>,
        mut id_capture: UpstreamIdCapture,
    ) -> AttemptResult {
        let redactor = Redactor::from_snapshot(snapshot);
        let is_event_stream = content_type_of(&response.headers).contains("text/event-stream");
        if !is_event_stream {
            // 上游忽略了 stream（返回普通 JSON）：读完整个响应，按非流式成功处理，
            // 再把结果转成流帧一次性发出。
            let bytes = match response.read_to_end(NON_STREAM_BODY_LIMIT).await {
                Ok(bytes) => bytes,
                Err(error) => {
                    return AttemptResult::Failed {
                        failure: FailureRecord::from_transport(&error, target.protocol),
                        first_byte_ms: Some(headers_ms),
                        upstream_id: id_capture.finalize(),
                    };
                }
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let Ok(json) = serde_json::from_str::<Value>(&text) else {
                return AttemptResult::Failed {
                    failure: FailureRecord::from_unknown("上游响应不是合法 JSON", target.protocol),
                    first_byte_ms: Some(headers_ms),
                    upstream_id: id_capture.finalize(),
                };
            };
            id_capture.capture_body(&json, &redactor);
            if let Some(signal) = classify::detect_2xx_error(target.protocol, &json, &text) {
                let classification = classify::classify(&signal);
                return AttemptResult::Failed {
                    failure: FailureRecord::from_classification(
                        classification,
                        target.protocol,
                        None,
                    ),
                    first_byte_ms: Some(headers_ms),
                    upstream_id: id_capture.finalize(),
                };
            }
            let events = if client_protocol == target.protocol {
                // 同协议：把完整响应体当成流里的事件序列交给透传流编辑器，保证形状与流式一致。
                let mut out = json.clone();
                PassThrough::new(target.protocol, &vendor.id, &target.upstream_model, &ir.model)
                    .edit_response(&mut out);
                match convert::read_response(target.protocol, &out, &vendor.id) {
                    Ok(events) => events,
                    Err(_) => {
                        return AttemptResult::Failed {
                            failure: FailureRecord::from_unknown(
                                "上游响应无法解析",
                                target.protocol,
                            ),
                            first_byte_ms: Some(headers_ms),
                            upstream_id: id_capture.finalize(),
                        };
                    }
                }
            } else {
                match convert::read_response(target.protocol, &json, &vendor.id) {
                    Ok(events) => events,
                    Err(_) => {
                        return AttemptResult::Failed {
                            failure: FailureRecord::from_unknown(
                                "上游响应无法解析",
                                target.protocol,
                            ),
                            first_byte_ms: Some(headers_ms),
                            upstream_id: id_capture.finalize(),
                        };
                    }
                }
            };
            let settings = self.writer_settings(ir);
            let mut encoder = convert::encoder(client_protocol, &settings);
            let mut frames = Vec::new();
            let mut usage = Usage::default();
            for event in &events {
                if let crate::ir::StreamEvent::Usage(value) = event {
                    usage.absorb(value);
                }
                frames.extend(encoder.push(event));
            }
            frames.extend(encoder.finish());
            let (_tx, rx) = mpsc::channel(1);
            let now = Instant::now();
            let first_token_ms = request_started.elapsed().as_millis() as u64;
            let output_chars: u64 = events.iter().map(crate::ir::StreamEvent::output_chars).sum();
            if let Some(handle) = &live {
                handle.mark_first_token(now);
                handle.add_chars(output_chars, now);
            }
            let _ = report.send(PumpReport {
                usage,
                ok: true,
                cancelled: false,
                error: None,
                first_token_ms: Some(first_token_ms),
            });
            return AttemptResult::Succeeded {
                outcome: Outcome::Stream {
                    status: 200,
                    committed: CommittedStream { initial: frames, receiver: rx },
                    headers: HeaderMap::new(),
                },
                first_byte_ms: headers_ms,
                usage: None,
                upstream_id: id_capture.finalize(),
            };
        }

        let settings = self.writer_settings(ir);
        let mut tap = StreamTap::new(
            client_protocol,
            target.protocol,
            &vendor.id,
            &ir.model,
            &target.upstream_model,
            &settings,
        );
        let mut body = response.body;
        let mut parser = SseParser::new();
        let mut buffered: Vec<String> = Vec::new();
        let mut buffered_bytes = 0usize;
        let mut committed = false;
        // 提交之后、同一个数据块里产生的事件帧直接进这里。
        let mut after_commit: Vec<String> = Vec::new();
        let mut ended = false;
        // 提交之后才出现的失败（断连、错误事件）记在这里，交给日志任务。
        let mut post_error: Option<String> = None;
        // 首个实质内容帧到达的时间（相对请求开始），与日志 total_ms 同一起点。
        let mut first_token_ms: Option<u64> = None;
        let mut report = Some(report);

        'prime: loop {
            match body.next().await {
                None => {
                    ended = true;
                    match tap.finish() {
                        TapStep::Frames { frames, substantive, output_chars } => {
                            let now = Instant::now();
                            if substantive && first_token_ms.is_none() {
                                first_token_ms = Some(request_started.elapsed().as_millis() as u64);
                                if let Some(handle) = &live {
                                    handle.mark_first_token(now);
                                }
                            }
                            if output_chars > 0 {
                                if let Some(handle) = &live {
                                    handle.add_chars(output_chars, now);
                                }
                            }
                            let size = byte_len(&frames);
                            if committed {
                                after_commit.extend(frames);
                            } else {
                                buffered.extend(frames);
                                buffered_bytes += size;
                                if substantive || buffered_bytes > PRIME_BUFFER_LIMIT {
                                    committed = true;
                                }
                            }
                        }
                        TapStep::Error(signal) => {
                            let classification = classify::classify(&signal);
                            let failure = FailureRecord::from_classification(
                                classification,
                                target.protocol,
                                None,
                            );
                            if committed {
                                post_error = Some(failure.message.clone());
                                after_commit.extend(convert::error_frames(
                                    client_protocol,
                                    failure.class.as_str(),
                                    &failure.message,
                                ));
                            } else {
                                return AttemptResult::Failed {
                                    failure,
                                    first_byte_ms: Some(headers_ms),
                                    upstream_id: id_capture.finalize(),
                                };
                            }
                        }
                        TapStep::Empty => {}
                    }
                    break 'prime;
                }
                Some(Err(error)) => {
                    ended = true;
                    let failure = FailureRecord::from_transport(&error, target.protocol);
                    if !committed {
                        return AttemptResult::Failed {
                            failure,
                            first_byte_ms: Some(headers_ms),
                            upstream_id: id_capture.finalize(),
                        };
                    }
                    post_error = Some(failure.message.clone());
                    after_commit.extend(convert::error_frames(
                        client_protocol,
                        failure.class.as_str(),
                        &failure.message,
                    ));
                    break 'prime;
                }
                Some(Ok(bytes)) => {
                    let mut stop = false;
                    for event in parser.push(&bytes) {
                        id_capture.capture_sse(target.protocol, &event, &redactor);
                        match tap.push(&event) {
                            TapStep::Frames { frames, substantive, output_chars } => {
                                let now = Instant::now();
                                if substantive && first_token_ms.is_none() {
                                    first_token_ms =
                                        Some(request_started.elapsed().as_millis() as u64);
                                    if let Some(handle) = &live {
                                        handle.mark_first_token(now);
                                    }
                                }
                                if output_chars > 0 {
                                    if let Some(handle) = &live {
                                        handle.add_chars(output_chars, now);
                                    }
                                }
                                let size = byte_len(&frames);
                                if committed {
                                    after_commit.extend(frames);
                                } else {
                                    buffered.extend(frames);
                                    buffered_bytes += size;
                                    if substantive || buffered_bytes > PRIME_BUFFER_LIMIT {
                                        committed = true;
                                    }
                                }
                            }
                            TapStep::Error(signal) => {
                                let classification = classify::classify(&signal);
                                let failure = FailureRecord::from_classification(
                                    classification,
                                    target.protocol,
                                    None,
                                );
                                if committed {
                                    post_error = Some(failure.message.clone());
                                    after_commit.extend(convert::error_frames(
                                        client_protocol,
                                        failure.class.as_str(),
                                        &failure.message,
                                    ));
                                    stop = true;
                                    break;
                                }
                                return AttemptResult::Failed {
                                    failure,
                                    first_byte_ms: Some(headers_ms),
                                    upstream_id: id_capture.finalize(),
                                };
                            }
                            TapStep::Empty => {}
                        }
                    }
                    if stop {
                        ended = true;
                        break 'prime;
                    }
                    if committed {
                        // 已提交：后续读取交给后台泵送任务。
                        break 'prime;
                    }
                }
            }
        }

        if !committed {
            return AttemptResult::Failed {
                failure: FailureRecord::from_unknown("上游没有返回任何内容", target.protocol),
                first_byte_ms: Some(headers_ms),
                upstream_id: id_capture.finalize(),
            };
        }

        let upstream_id = id_capture.finalize();
        let (tx, rx) = mpsc::channel::<String>(64);
        let report = report.take();
        if !ended {
            // 提交后剩下的读取交给后台泵送任务；心跳、用量统计与日志都由它负责。
            let pump = Pump {
                body,
                parser,
                tap,
                client_protocol,
                tx,
                heartbeat: self.heartbeat,
                request_started,
                first_token_ms,
                live,
                report,
            };
            tokio::spawn(pump.run());
        } else {
            drop(tx);
            // 流在提交的同时已经结束：直接把结局报告给日志任务。
            if let Some(report) = report {
                let _ = report.send(PumpReport {
                    usage: tap.usage(),
                    ok: post_error.is_none(),
                    cancelled: false,
                    error: post_error,
                    first_token_ms,
                });
            }
        }
        let mut initial = buffered;
        initial.extend(after_commit);
        AttemptResult::Succeeded {
            outcome: Outcome::Stream {
                status: 200,
                committed: CommittedStream { initial, receiver: rx },
                headers: HeaderMap::new(),
            },
            first_byte_ms: headers_ms,
            usage: None,
            upstream_id,
        }
    }

    // ---------- 失败结果 ----------

    fn unknown_model_error(&self, client_protocol: Protocol, error: &RouteError) -> Outcome {
        Outcome::Error {
            status: 404,
            body: error_body_json(
                client_protocol,
                &error.to_string(),
                FailureClass::ModelUnavailable,
            ),
            content_type: "application/json".to_owned(),
            headers: HeaderMap::new(),
        }
    }

    fn replay_error(
        &self,
        client_protocol: Protocol,
        _target: &Target,
        last: &LastFailure,
        traces: &[AttemptTrace],
    ) -> Outcome {
        Outcome::Error {
            status: last.status.unwrap_or(502),
            body: error_body_json(client_protocol, &last.message, last.class),
            content_type: "application/json".to_owned(),
            headers: attempts_headers(traces),
        }
    }

    fn all_failed_outcome(
        &self,
        client_protocol: Protocol,
        first_failure: Option<FailureRecord>,
        traces: &[AttemptTrace],
    ) -> Outcome {
        let headers = attempts_headers(traces);
        match first_failure {
            Some(failure) => {
                let status = failure.status.unwrap_or(502);
                // 首选失败来自与客户端相同的协议且带原始响应体：原样返回。
                if failure.protocol == client_protocol {
                    if let Some((raw_status, content_type, bytes)) = failure.raw {
                        return Outcome::Error {
                            status: raw_status,
                            body: bytes,
                            content_type,
                            headers,
                        };
                    }
                }
                Outcome::Error {
                    status,
                    body: error_body_json(client_protocol, &failure.message, failure.class),
                    content_type: "application/json".to_owned(),
                    headers,
                }
            }
            None => Outcome::Error {
                status: 502,
                body: error_body_json(client_protocol, "没有可用的目标", FailureClass::Unknown),
                content_type: "application/json".to_owned(),
                headers,
            },
        }
    }
}

// ============================================================
// 内部辅助
// ============================================================

enum AttemptResult {
    /// 成功：交给客户端的响应（非流式已完整，或流式已提交）、首字节耗时、用量与上游 ID 结果。
    Succeeded {
        outcome: Outcome,
        first_byte_ms: u64,
        usage: Option<Usage>,
        upstream_id: UpstreamIdResult,
    },
    /// 失败：失败记录、首字节耗时（收到响应头之前失败时为 None）与上游 ID 结果。
    Failed { failure: FailureRecord, first_byte_ms: Option<u64>, upstream_id: UpstreamIdResult },
}

fn content_type_of(headers: &HeaderMap) -> String {
    headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn byte_len(frames: &[String]) -> usize {
    frames.iter().map(String::len).sum()
}

fn replay_trace(target: &Target, last: &LastFailure) -> AttemptTrace {
    AttemptTrace {
        vendor_id: target.vendor_id.clone(),
        upstream_model: target.upstream_model.clone(),
        protocol: target.protocol,
        class: Some(last.class),
        status: last.status,
        message: last.message.clone(),
        duration_ms: 0,
        first_byte_ms: None,
        replayed: true,
        upstream_request_id: None,
        upstream_id_source: None,
        upstream_id_candidates: Vec::new(),
    }
}

fn success_headers(target: &Target, fallback: bool) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&target.display()) {
        headers.insert(HeaderName::from_static(HEADER_UPSTREAM), value);
    }
    headers.insert(
        HeaderName::from_static(HEADER_FALLBACK),
        HeaderValue::from_static(if fallback { "true" } else { "false" }),
    );
    headers
}

fn attempts_headers(traces: &[AttemptTrace]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let summary = traces
        .iter()
        .map(|trace| {
            let class = trace.class.map(FailureClass::as_str).unwrap_or("ok");
            if trace.replayed {
                format!("{}:{}(replay)", trace.vendor_id, class)
            } else {
                format!("{}:{}", trace.vendor_id, class)
            }
        })
        .collect::<Vec<_>>()
        .join("; ");
    if let Ok(value) = HeaderValue::from_str(&summary) {
        headers.insert(HeaderName::from_static(HEADER_ATTEMPTS), value);
    }
    headers
}

fn decorate(outcome: Outcome, headers: HeaderMap) -> Outcome {
    match outcome {
        Outcome::Json { status, body, .. } => Outcome::Json { status, body, headers },
        Outcome::Stream { status, committed, .. } => Outcome::Stream { status, committed, headers },
        other => other,
    }
}

// ============================================================
// 请求日志辅助
// ============================================================

/// 流式请求在后台结束后送回给日志任务的结局。
struct PumpReport {
    usage: Usage,
    ok: bool,
    cancelled: bool,
    error: Option<String>,
    /// 首个实质内容帧到达的时间（相对请求开始）。
    first_token_ms: Option<u64>,
}

/// 一次请求写日志需要的上下文。
struct LogContext {
    sink: Option<Arc<dyn LogSink>>,
    redactor: Arc<Redactor>,
    started: Instant,
    ts: i64,
    protocol: Protocol,
    model: String,
    stream: bool,
    request_id: String,
    session_key: String,
}

impl LogContext {
    #[allow(clippy::too_many_arguments)]
    fn new(
        sink: Option<Arc<dyn LogSink>>,
        redactor: Arc<Redactor>,
        started: Instant,
        protocol: Protocol,
        model: String,
        stream: bool,
        request_id: String,
        session_key: String,
    ) -> Self {
        Self {
            sink,
            redactor,
            started,
            ts: now_secs() as i64,
            protocol,
            model,
            stream,
            request_id,
            session_key,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_log(
        &self,
        status: u16,
        ok: bool,
        cancelled: bool,
        target: Option<&Target>,
        first_byte_ms: Option<u64>,
        first_token_ms: Option<u64>,
        usage: Option<Usage>,
        loss_labels: Vec<String>,
        traces: &[AttemptTrace],
        error: Option<&str>,
    ) -> Option<RequestLog> {
        self.sink.as_ref()?;
        let attempts = traces
            .iter()
            .map(|trace| AttemptLog {
                vendor_id: trace.vendor_id.clone(),
                upstream_model: trace.upstream_model.clone(),
                protocol: trace.protocol,
                class: trace.class,
                status: trace.status,
                duration_ms: trace.duration_ms,
                first_byte_ms: trace.first_byte_ms,
                replayed: trace.replayed,
                message: if trace.message.is_empty() {
                    None
                } else {
                    Some(self.redactor.sanitize(&trace.message))
                },
                upstream_request_id: trace.upstream_request_id.clone(),
                upstream_id_source: trace.upstream_id_source.clone(),
                upstream_id_candidates: trace.upstream_id_candidates.clone(),
            })
            .collect();
        Some(RequestLog {
            id: None,
            ts: self.ts,
            protocol: self.protocol,
            public_model: self.model.clone(),
            stream: self.stream,
            ok,
            status,
            cancelled,
            vendor_id: target.map(|target| target.vendor_id.clone()),
            upstream_model: target.map(|target| target.upstream_model.clone()),
            first_byte_ms,
            first_token_ms,
            total_ms: self.started.elapsed().as_millis() as u64,
            usage: usage.filter(|usage| !usage.is_empty()),
            losses: loss_labels,
            attempts,
            error: error.map(|text| self.redactor.sanitize(text)),
            request_id: Some(self.request_id.clone()),
            session_key: Some(self.session_key.clone()),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn record_final_labels(
        &self,
        status: u16,
        ok: bool,
        cancelled: bool,
        target: Option<&Target>,
        first_byte_ms: Option<u64>,
        first_token_ms: Option<u64>,
        usage: Option<Usage>,
        loss_labels: Vec<String>,
        traces: &[AttemptTrace],
        error: Option<&str>,
    ) {
        let Some(sink) = &self.sink else {
            return;
        };
        if let Some(log) = self.build_log(
            status,
            ok,
            cancelled,
            target,
            first_byte_ms,
            first_token_ms,
            usage,
            loss_labels,
            traces,
            error,
        ) {
            sink.record(log);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_final(
        &self,
        status: u16,
        ok: bool,
        cancelled: bool,
        target: Option<&Target>,
        first_byte_ms: Option<u64>,
        usage: Option<Usage>,
        losses: &[Loss],
        traces: &[AttemptTrace],
        error: Option<&str>,
    ) {
        let labels: Vec<String> = losses.iter().map(Loss::label).collect();
        self.record_final_labels(
            status,
            ok,
            cancelled,
            target,
            first_byte_ms,
            None,
            usage,
            labels,
            traces,
            error,
        );
    }
}

/// 请求日志的守卫：正常结束时调用 `finish` 写日志；被丢弃（客户端断开）时在
/// Drop 里记为客户端取消，且不影响厂商健康状态。
struct LogGuard {
    ctx: Option<LogContext>,
}

impl LogGuard {
    fn new(ctx: LogContext) -> Self {
        Self { ctx: Some(ctx) }
    }

    /// 交出上下文（流式的日志由后台任务记录）。
    fn disarm(&mut self) -> Option<LogContext> {
        self.ctx.take()
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        mut self,
        status: u16,
        ok: bool,
        cancelled: bool,
        target: Option<&Target>,
        first_byte_ms: Option<u64>,
        usage: Option<Usage>,
        losses: &[Loss],
        traces: &[AttemptTrace],
        error: Option<&str>,
    ) {
        if let Some(ctx) = self.ctx.take() {
            ctx.record_final(
                status,
                ok,
                cancelled,
                target,
                first_byte_ms,
                usage,
                losses,
                traces,
                error,
            );
        }
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        if let Some(ctx) = self.ctx.take() {
            ctx.record_final(499, false, true, None, None, None, &[], &[], None);
        }
    }
}

// ============================================================
// 用量提取
// ============================================================

fn chat_usage(usage: &Value) -> Option<Usage> {
    let input = usage.get("prompt_tokens").and_then(Value::as_u64)?;
    Some(Usage {
        input_tokens: input,
        output_tokens: usage.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0),
        cache_read_tokens: usage
            .pointer("/prompt_tokens_details/cached_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_write_tokens: 0,
        reasoning_tokens: usage
            .pointer("/completion_tokens_details/reasoning_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    })
}

fn responses_usage(usage: &Value) -> Option<Usage> {
    let input = usage.get("input_tokens").and_then(Value::as_u64)?;
    Some(Usage {
        input_tokens: input,
        output_tokens: usage.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        cache_read_tokens: usage
            .pointer("/input_tokens_details/cached_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_write_tokens: 0,
        reasoning_tokens: usage
            .pointer("/output_tokens_details/reasoning_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    })
}

fn messages_usage(usage: &Value) -> Option<Usage> {
    let uncached = usage.get("input_tokens").and_then(Value::as_u64)?;
    let cache_read = usage.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_write = usage.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0);
    Some(Usage {
        input_tokens: uncached + cache_read + cache_write,
        output_tokens: usage.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        reasoning_tokens: 0,
    })
}

/// 从上游的非流式响应 JSON 里提取用量。
fn usage_from_json(protocol: Protocol, json: &Value) -> Option<Usage> {
    let usage = json.get("usage").filter(|usage| usage.is_object())?;
    match protocol {
        Protocol::ChatCompletions => chat_usage(usage),
        Protocol::Responses => responses_usage(usage),
        Protocol::Messages => messages_usage(usage),
    }
}

/// 从透传流的一个事件里提取用量（累计由调用方做）。
fn usage_from_passthrough(protocol: Protocol, value: &Value) -> Option<Usage> {
    match protocol {
        Protocol::ChatCompletions => {
            value.get("usage").filter(|usage| usage.is_object()).and_then(chat_usage)
        }
        Protocol::Responses => {
            let kind = value.get("type").and_then(Value::as_str)?;
            if matches!(kind, "response.completed" | "response.incomplete") {
                value
                    .pointer("/response/usage")
                    .filter(|usage| usage.is_object())
                    .and_then(responses_usage)
            } else {
                None
            }
        }
        Protocol::Messages => {
            let kind = value.get("type").and_then(Value::as_str)?;
            match kind {
                "message_start" => value
                    .pointer("/message/usage")
                    .filter(|usage| usage.is_object())
                    .and_then(messages_usage),
                "message_delta" => {
                    let usage = value.get("usage")?;
                    if usage.get("input_tokens").is_some() {
                        messages_usage(usage)
                    } else {
                        Some(Usage {
                            output_tokens: usage
                                .get("output_tokens")
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                            ..Usage::default()
                        })
                    }
                }
                _ => None,
            }
        }
    }
}

fn client_fault_outcome(client_protocol: Protocol, failure: &FailureRecord) -> Outcome {
    let status = failure.status.unwrap_or(400);
    if failure.protocol == client_protocol {
        if let Some((raw_status, content_type, bytes)) = &failure.raw {
            return Outcome::Error {
                status: *raw_status,
                body: bytes.clone(),
                content_type: content_type.clone(),
                headers: HeaderMap::new(),
            };
        }
    }
    Outcome::Error {
        status,
        body: error_body_json(client_protocol, &failure.message, failure.class),
        content_type: "application/json".to_owned(),
        headers: HeaderMap::new(),
    }
}

/// 按客户端协议构造错误体。
fn error_body_json(protocol: Protocol, message: &str, class: FailureClass) -> Vec<u8> {
    let value = match protocol {
        Protocol::ChatCompletions => json!({
            "error": { "message": message, "type": "upstream_error", "code": class.as_str() }
        }),
        Protocol::Responses => json!({
            "error": { "type": "upstream_error", "code": class.as_str(), "message": message }
        }),
        Protocol::Messages => json!({
            "type": "error",
            "error": { "type": "api_error", "code": class.as_str(), "message": message }
        }),
    };
    value.to_string().into_bytes()
}

/// 模型列表里没有的模型 / 路由失败时的错误体（网关也会用它处理 404）。
pub fn model_not_found_body(protocol: Protocol, model: &str) -> Vec<u8> {
    let message = format!("未知模型: {model}");
    error_body_json(protocol, &message, FailureClass::ModelUnavailable)
}

// ============================================================
// 流式：统一的上游事件 → 客户端帧 转换器
// ============================================================

enum TapStep {
    Frames { frames: Vec<String>, substantive: bool, output_chars: u64 },
    Error(ErrorSignal),
    Empty,
}

/// 把上游 SSE 事件变成客户端帧：同协议走透传编辑，跨协议走解码 + 编码。
struct StreamTap {
    passthrough: Option<(Protocol, PassThroughStream)>,
    convert: Option<(Box<dyn StreamDecoder>, Box<dyn StreamEncoder>)>,
    usage: Usage,
}

impl StreamTap {
    fn new(
        client: Protocol,
        upstream: Protocol,
        vendor_id: &str,
        requested_model: &str,
        upstream_model: &str,
        settings: &WriterSettings,
    ) -> Self {
        if client == upstream {
            Self {
                passthrough: Some((
                    client,
                    PassThrough::new(client, vendor_id, upstream_model, requested_model).stream(),
                )),
                convert: None,
                usage: Usage::default(),
            }
        } else {
            Self {
                passthrough: None,
                convert: Some((
                    convert::decoder(upstream, vendor_id),
                    convert::encoder(client, settings),
                )),
                usage: Usage::default(),
            }
        }
    }

    /// 到目前为止累计的用量。
    fn usage(&self) -> Usage {
        self.usage
    }

    fn push(&mut self, event: &SseEvent) -> TapStep {
        if let Some((protocol, editor)) = &mut self.passthrough {
            if let Some(signal) = passthrough_error(*protocol, event) {
                return TapStep::Error(signal);
            }
            let mut output_chars = 0u64;
            if let Some(value) = event.json() {
                if let Some(usage) = usage_from_passthrough(*protocol, &value) {
                    self.usage.absorb(&usage);
                }
                output_chars = passthrough_output_chars(*protocol, &value);
            }
            let edited = editor.push(event);
            if edited.is_empty() {
                return TapStep::Empty;
            }
            let substantive = edited.iter().any(|event| passthrough_substantive(*protocol, event));
            let frames = edited.iter().map(SseEvent::render).collect();
            return TapStep::Frames { frames, substantive, output_chars };
        }
        let Some((decoder, encoder)) = &mut self.convert else {
            return TapStep::Empty;
        };
        match decoder.push(event) {
            Ok(events) => {
                if events.is_empty() {
                    return TapStep::Empty;
                }
                let substantive = events.iter().any(crate::ir::StreamEvent::is_substantive);
                let output_chars =
                    events.iter().map(crate::ir::StreamEvent::output_chars).sum::<u64>();
                let mut frames = Vec::new();
                for event in &events {
                    if let crate::ir::StreamEvent::Usage(usage) = event {
                        self.usage.absorb(usage);
                    }
                    frames.extend(encoder.push(event));
                }
                TapStep::Frames { frames, substantive, output_chars }
            }
            Err(ReadError::UpstreamStreamError { kind, message, raw }) => {
                TapStep::Error(ErrorSignal::from_stream(&kind, &message, &raw))
            }
            Err(ReadError::Malformed { protocol, reason }) => TapStep::Error(ErrorSignal {
                status: None,
                retry_after: None,
                body: format!("上游 {protocol} 流不符合协议: {reason}"),
                stream_kind: Some("malformed".to_owned()),
                stream_message: Some(reason),
                transport: None,
            }),
        }
    }

    fn finish(&mut self) -> TapStep {
        if self.passthrough.is_some() {
            return TapStep::Empty;
        }
        let Some((decoder, encoder)) = &mut self.convert else {
            return TapStep::Empty;
        };
        let Ok(events) = decoder.finish() else {
            return TapStep::Empty;
        };
        let substantive = events.iter().any(|event| event.is_substantive());
        let output_chars = events.iter().map(crate::ir::StreamEvent::output_chars).sum::<u64>();
        let mut frames = Vec::new();
        for event in &events {
            if let crate::ir::StreamEvent::Usage(usage) = event {
                self.usage.absorb(usage);
            }
            frames.extend(encoder.push(event));
        }
        frames.extend(encoder.finish());
        if frames.is_empty() && !substantive {
            TapStep::Empty
        } else {
            TapStep::Frames { frames, substantive, output_chars }
        }
    }
}

/// 透传事件里输出的增量文本字符数；只统计内容增量，不计协议控制事件与 JSON 结构。
fn passthrough_output_chars(protocol: Protocol, value: &Value) -> u64 {
    let text_chars = |value: Option<&Value>| -> u64 {
        value.and_then(Value::as_str).map(|text| text.chars().count() as u64).unwrap_or(0)
    };
    match protocol {
        Protocol::ChatCompletions => {
            let Some(choices) = value.get("choices").and_then(Value::as_array) else {
                return 0;
            };
            let mut total = 0u64;
            for choice in choices {
                let Some(delta) = choice.get("delta") else {
                    continue;
                };
                for key in ["content", "reasoning_content", "reasoning", "refusal"] {
                    total += text_chars(delta.get(key));
                }
                if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        total += text_chars(call.pointer("/function/arguments"));
                    }
                }
            }
            total
        }
        Protocol::Responses => {
            let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
            match kind {
                "response.output_text.delta"
                | "response.reasoning_summary_text.delta"
                | "response.reasoning_text.delta"
                | "response.refusal.delta"
                | "response.function_call_arguments.delta"
                | "response.custom_tool_call_input.delta" => text_chars(value.get("delta")),
                _ => 0,
            }
        }
        Protocol::Messages => {
            let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
            if kind != "content_block_delta" {
                return 0;
            }
            let Some(delta) = value.get("delta") else {
                return 0;
            };
            match delta.get("type").and_then(Value::as_str).unwrap_or_default() {
                "text_delta" => text_chars(delta.get("text")),
                "thinking_delta" => text_chars(delta.get("thinking")),
                "input_json_delta" => text_chars(delta.get("partial_json")),
                _ => 0,
            }
        }
    }
}

/// 检测透传流里包着的错误事件。
fn passthrough_error(protocol: Protocol, event: &SseEvent) -> Option<ErrorSignal> {
    let value = event.json()?;
    match protocol {
        Protocol::ChatCompletions => {
            let error = value.get("error")?;
            if error.is_null() {
                return None;
            }
            let has_choices = value.get("choices").is_some();
            if has_choices {
                return None;
            }
            Some(ErrorSignal {
                status: None,
                retry_after: None,
                body: event.data.clone(),
                stream_kind: Some("error".to_owned()),
                stream_message: error.get("message").and_then(Value::as_str).map(str::to_owned),
                transport: None,
            })
        }
        Protocol::Responses => {
            let kind = event.event_name();
            let data_type = value.get("type").and_then(Value::as_str).unwrap_or_default();
            let is_error = kind == "error"
                || data_type == "error"
                || kind == "response.failed"
                || data_type == "response.failed";
            if !is_error {
                return None;
            }
            let error = value
                .get("response")
                .and_then(|response| response.get("error"))
                .or_else(|| value.get("error"));
            let (code, message) = error
                .map(|error| {
                    (
                        error
                            .get("code")
                            .or_else(|| error.get("type"))
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        error.get("message").and_then(Value::as_str).map(str::to_owned),
                    )
                })
                .unwrap_or_default();
            Some(ErrorSignal {
                status: None,
                retry_after: None,
                body: event.data.clone(),
                stream_kind: code,
                stream_message: message
                    .or_else(|| value.get("message").and_then(Value::as_str).map(str::to_owned)),
                transport: None,
            })
        }
        Protocol::Messages => {
            if value.get("type").and_then(Value::as_str) != Some("error") {
                return None;
            }
            let error = value.get("error");
            Some(ErrorSignal {
                status: None,
                retry_after: None,
                body: event.data.clone(),
                stream_kind: error
                    .and_then(|error| error.get("type"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                stream_message: error
                    .and_then(|error| error.get("message"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                transport: None,
            })
        }
    }
}

/// 透传流事件是否构成"有效内容"（提交边界的判断）。
fn passthrough_substantive(protocol: Protocol, event: &SseEvent) -> bool {
    match protocol {
        Protocol::ChatCompletions => {
            if event.data.trim() == "[DONE]" {
                return true;
            }
            let Some(value) = event.json() else {
                return false;
            };
            let Some(choice) =
                value.get("choices").and_then(Value::as_array).and_then(|choices| choices.first())
            else {
                return false;
            };
            if choice.get("finish_reason").is_some_and(|reason| !reason.is_null()) {
                return true;
            }
            let Some(delta) = choice.get("delta") else {
                return false;
            };
            let non_empty = |key: &str| {
                delta.get(key).and_then(Value::as_str).is_some_and(|text| !text.is_empty())
            };
            non_empty("content")
                || non_empty("reasoning_content")
                || non_empty("reasoning")
                || non_empty("refusal")
                || delta
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .is_some_and(|calls| !calls.is_empty())
        }
        Protocol::Responses => {
            let Some(value) = event.json() else {
                return false;
            };
            let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
            match kind {
                "response.output_text.delta"
                | "response.reasoning_summary_text.delta"
                | "response.reasoning_text.delta"
                | "response.refusal.delta"
                | "response.function_call_arguments.delta"
                | "response.function_call_arguments.done"
                | "response.custom_tool_call_input.delta"
                | "response.custom_tool_call_input.done" => value
                    .get("delta")
                    .or_else(|| value.get("arguments"))
                    .or_else(|| value.get("input"))
                    .is_some(),
                "response.output_item.added" => matches!(
                    value.get("item").and_then(|item| item.get("type")).and_then(Value::as_str),
                    Some("function_call") | Some("custom_tool_call")
                ),
                "response.output_item.done" => matches!(
                    value.get("item").and_then(|item| item.get("type")).and_then(Value::as_str),
                    Some("function_call") | Some("custom_tool_call") | Some("message")
                ),
                "response.completed" | "response.incomplete" => true,
                _ => false,
            }
        }
        Protocol::Messages => {
            let Some(value) = event.json() else {
                return false;
            };
            match value.get("type").and_then(Value::as_str).unwrap_or_default() {
                "content_block_delta" => matches!(
                    value.get("delta").and_then(|delta| delta.get("type")).and_then(Value::as_str),
                    Some("text_delta") | Some("thinking_delta") | Some("input_json_delta")
                ),
                "content_block_start" => {
                    value
                        .get("content_block")
                        .and_then(|block| block.get("type"))
                        .and_then(Value::as_str)
                        == Some("tool_use")
                }
                "message_delta" => value
                    .get("delta")
                    .and_then(|delta| delta.get("stop_reason"))
                    .is_some_and(|reason| !reason.is_null()),
                "message_stop" => true,
                _ => false,
            }
        }
    }
}

// ============================================================
// 提交后的泵送任务
// ============================================================

struct Pump {
    body: transport::TransportBody,
    parser: SseParser,
    tap: StreamTap,
    client_protocol: Protocol,
    tx: mpsc::Sender<String>,
    heartbeat: Duration,
    request_started: Instant,
    first_token_ms: Option<u64>,
    live: Option<LiveHandle>,
    report: Option<oneshot::Sender<PumpReport>>,
}

/// 流结束时的结局，用于写日志。
struct PumpFinish {
    ok: bool,
    cancelled: bool,
    error: Option<String>,
}

impl Pump {
    async fn run(mut self) {
        let mut heartbeat = tokio::time::interval(self.heartbeat);
        // 跳过第一次立即触发的 tick。
        heartbeat.tick().await;
        let mut finish = PumpFinish { ok: true, cancelled: false, error: None };
        'outer: loop {
            tokio::select! {
                chunk = self.body.next() => {
                    match chunk {
                        None => {
                            let step = self.tap.finish();
                            if let TapStep::Frames { substantive, output_chars, .. } = &step {
                                let now = Instant::now();
                                if *substantive && self.first_token_ms.is_none() {
                                    self.first_token_ms =
                                        Some(self.request_started.elapsed().as_millis() as u64);
                                    if let Some(handle) = &self.live {
                                        handle.mark_first_token(now);
                                    }
                                }
                                if *output_chars > 0 {
                                    if let Some(handle) = &self.live {
                                        handle.add_chars(*output_chars, now);
                                    }
                                }
                            }
                            if !Self::forward(&self.tx, step).await {
                                finish = PumpFinish { ok: false, cancelled: true, error: None };
                            }
                            break 'outer;
                        }
                        Some(Err(error)) => {
                            let classification = classify::classify(&ErrorSignal::from_transport(&error));
                            finish = PumpFinish { ok: false, cancelled: false, error: Some(classification.message.clone()) };
                            for frame in convert::error_frames(self.client_protocol, classification.class.as_str(), &classification.message) {
                                if self.tx.send(frame).await.is_err() {
                                    finish.cancelled = true;
                                    break;
                                }
                            }
                            break 'outer;
                        }
                        Some(Ok(bytes)) => {
                            for event in self.parser.push(&bytes) {
                                match self.tap.push(&event) {
                                    TapStep::Frames { frames, substantive, output_chars } => {
                                        let now = Instant::now();
                                        if substantive && self.first_token_ms.is_none() {
                                            self.first_token_ms =
                                                Some(self.request_started.elapsed().as_millis() as u64);
                                            if let Some(handle) = &self.live {
                                                handle.mark_first_token(now);
                                            }
                                        }
                                        if output_chars > 0 {
                                            if let Some(handle) = &self.live {
                                                handle.add_chars(output_chars, now);
                                            }
                                        }
                                        for frame in frames {
                                            if self.tx.send(frame).await.is_err() {
                                                // 接收端（客户端）已断开：记为客户端取消。
                                                finish = PumpFinish { ok: false, cancelled: true, error: None };
                                                break 'outer;
                                            }
                                        }
                                    }
                                    TapStep::Error(signal) => {
                                        let classification = classify::classify(&signal);
                                        finish = PumpFinish { ok: false, cancelled: false, error: Some(classification.message.clone()) };
                                        for frame in convert::error_frames(self.client_protocol, classification.class.as_str(), &classification.message) {
                                            if self.tx.send(frame).await.is_err() {
                                                finish.cancelled = true;
                                                break;
                                            }
                                        }
                                        break 'outer;
                                    }
                                    TapStep::Empty => {}
                                }
                            }
                        }
                    }
                }
                _ = heartbeat.tick() => {
                    if self.tx.send(convert::heartbeat(self.client_protocol)).await.is_err() {
                        finish = PumpFinish { ok: false, cancelled: true, error: None };
                        break 'outer;
                    }
                }
            }
        }
        if let Some(report) = self.report.take() {
            let _ = report.send(PumpReport {
                usage: self.tap.usage(),
                ok: finish.ok,
                cancelled: finish.cancelled,
                error: finish.error,
                first_token_ms: self.first_token_ms,
            });
        }
    }

    async fn forward(tx: &mpsc::Sender<String>, step: TapStep) -> bool {
        if let TapStep::Frames { frames, .. } = step {
            for frame in frames {
                if tx.send(frame).await.is_err() {
                    return false;
                }
            }
        }
        true
    }
}
