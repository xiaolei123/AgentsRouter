//! 服务层：桌面外壳（Tauri）背后的全部业务入口，不依赖 Tauri，便于单元测试。
//!
//! 负责装配存储、配置快照、健康登记、会话粘性、模型发现、故障转移引擎、本地出口
//! 与请求日志，并向界面提供厂商 / 模型 / 路由 / 日志 / 设置的操作与状态查询，以及
//! 状态变更事件（通过 broadcast 推给 Tauri 层再由 Tauri 事件发给前端）。

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::config::{
    generate_access_key, normalize_base_url, validate_vendor, Endpoint, ModelOverride, RouteRule,
    Settings, Vendor,
};
use crate::discovery::Discovery;
use crate::discovery::{HttpModelFetcher, RefreshOutcome, Trigger};
use crate::failover::{Engine, RejectedParams, UnknownModelPolicy};
use crate::gateway::{Gateway, StartError};
use crate::health::{Health, ScopeReport};
use crate::live::{LiveRegistry, ModelSpeedView};
use crate::logs::system_clock;
use crate::logs::{recent_logs, LogWriter, RequestLog};
use crate::model_catalog::{trim_models_dev, CatalogState, ModelCatalog, MODELS_DEV_URL};
use crate::presets::{self, Preset};
use crate::protocol::common::now_secs;
use crate::protocol::Protocol;
use crate::routing::{self, list_models};
use crate::session::SessionAffinity;
use crate::snapshot::{ConfigSnapshot, ConfigState};
use crate::stats::{self, StatsSummary};
use crate::store::{day_start, Store, StoreError, UsageSummary};
use crate::upstream::client::{build_client, ClientRegistry};
use crate::upstream::probe::{probe, ProbeOutcome};
use crate::upstream::transport::Timeouts;
use crate::CoreError;

pub const EVENT_CAPACITY: usize = 256;

/// 服务层的结构化错误（会原样序列化给前端）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceError {
    /// 机器可读的错误码。
    pub code: String,
    /// 面向用户的中文说明。
    pub message: String,
    /// 可选细节。
    pub detail: Option<String>,
}

impl ServiceError {
    /// 构造错误。
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_owned(), message: message.into(), detail: None }
    }

    /// 附带细节。
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ServiceError {}

impl Serialize for ServiceError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("ServiceError", 3)?;
        state.serialize_field("code", &self.code)?;
        state.serialize_field("message", &self.message)?;
        state.serialize_field("detail", &self.detail)?;
        state.end()
    }
}

impl From<CoreError> for ServiceError {
    fn from(error: CoreError) -> Self {
        Self::new("invalid", error.to_string())
    }
}

impl From<StoreError> for ServiceError {
    fn from(error: StoreError) -> Self {
        Self::new("store", format!("读取或写入数据失败: {error}"))
    }
}

impl From<StartError> for ServiceError {
    fn from(error: StartError) -> Self {
        let code = match error {
            StartError::PortInUse { .. } => "port_in_use",
            StartError::Bind { .. } => "bind_failed",
            StartError::InvalidSettings(_) => "invalid_settings",
        };
        Self::new(code, error.to_string())
    }
}

impl From<std::io::Error> for ServiceError {
    fn from(error: std::io::Error) -> Self {
        Self::new("io", format!("文件读写失败: {error}"))
    }
}

/// 服务数据文件的位置（全部位于应用数据目录下）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePaths {
    /// 应用数据目录。
    pub data_dir: PathBuf,
    /// SQLite 数据库文件。
    pub db_path: PathBuf,
    /// 运行日志目录。
    pub log_dir: PathBuf,
}

impl ServicePaths {
    /// 由应用数据目录推出各文件位置。
    pub fn from_data_dir(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            db_path: data_dir.join("agents-router.db"),
            log_dir: data_dir.join("logs"),
            data_dir,
        }
    }
}

/// 出口服务的运行状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStatus {
    /// 是否在运行。
    pub running: bool,
    /// 监听地址。
    pub host: String,
    /// 监听端口。
    pub port: u16,
    /// 运行时的基地址，例如 `http://127.0.0.1:7788`。
    pub base_url: Option<String>,
    /// 最近一次启动失败的原因。
    pub error: Option<String>,
}

/// 接入页需要的连接信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectInfo {
    /// 出口基地址。
    pub base_url: String,
    /// 出口访问密钥。
    pub access_key: String,
    /// 是否要求访问密钥。
    pub require_access_key: bool,
    /// 可用模型名（公开名与别名）。
    pub models: Vec<String>,
}

/// 模型发现的进度事件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscoveryProgress {
    /// 厂商 id。
    pub vendor_id: String,
    /// 阶段：`started`、`updated`、`failed`、`skipped`。
    pub phase: String,
    /// 拉到的模型数。
    pub fetched: Option<usize>,
    /// 跳过的坏条目数。
    pub skipped: Option<usize>,
    /// 失败原因。
    pub error: Option<String>,
}

/// 服务层推给界面的事件。
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ServiceEvent {
    /// 出口服务的运行状态变了。
    ServerStatusChanged(ServerStatus),
    /// 厂商健康状态可能变了。
    HealthChanged {
        /// 当前非正常状态的列表。
        issues: Vec<ScopeReport>,
    },
    /// 新的请求日志已落库。
    LogAppended(Box<RequestLog>),
    /// 模型发现进度。
    DiscoveryProgress(DiscoveryProgress),
}

/// 模型页的列表项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelView {
    /// 所属厂商。
    pub vendor_id: String,
    /// 厂商显示名。
    pub vendor_name: String,
    /// 上游模型名。
    pub model_id: String,
    /// 是否对话模型。
    pub is_chat: bool,
    /// 是否隐藏（含非对话模型默认隐藏、以及用户覆盖）。
    pub hidden: bool,
    /// 是否手动添加。
    pub manual: bool,
    /// 上下文窗口。
    pub context_window: Option<u32>,
    /// 最大输出长度。
    pub max_output_tokens: Option<u32>,
    /// 是否支持工具调用。
    pub tool_call: Option<bool>,
    /// 是否支持图片输入。
    pub vision: Option<bool>,
    /// 是否支持推理。
    pub reasoning: Option<bool>,
}

/// 上游请求 ID 探测的结果：展示实际发往上游的请求、收到的响应与识别结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpstreamIdProbe {
    /// 使用的协议端点。
    pub protocol: Protocol,
    /// 请求方法（固定 POST）。
    pub method: String,
    /// 上游地址。
    pub url: String,
    /// 发往上游的请求头（值已脱敏/截断）。
    pub request_headers: Vec<(String, String)>,
    /// 发往上游的请求体（格式化后的 JSON 文本）。
    pub request_body: String,
    /// 上游 HTTP 状态码；连接失败时为 0。
    pub status: u16,
    /// 收到的响应头（值已脱敏/截断）。
    pub response_headers: Vec<(String, String)>,
    /// 收到的响应体（格式化后的文本，可能被截断）。
    pub response_body: String,
    /// 响应体是否被截断。
    pub response_body_truncated: bool,
    /// 识别到的上游请求 ID。
    pub detected_upstream_request_id: Option<String>,
    /// 识别来源。
    pub upstream_id_source: Option<String>,
    /// 未识别时的候选字段快照。
    pub candidates: Vec<crate::logs::UpstreamIdCandidate>,
    /// 当前该厂商该协议已保存的规则路径。
    pub rule: Vec<String>,
    /// 连接/请求失败的说明（有的话）。
    pub error: Option<String>,
}

/// 路由总览里的厂商简表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VendorBrief {
    /// 厂商 id。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 优先级（越小越优先）。
    pub priority: i64,
    /// 是否启用。
    pub enabled: bool,
}

/// 路由总览里的一个目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteTargetView {
    /// 厂商 id。
    pub vendor_id: String,
    /// 厂商显示名。
    pub vendor_name: String,
    /// 上游模型名。
    pub upstream_model: String,
    /// 按 Messages 客户端计算的端点协议。
    pub protocol: Protocol,
    /// 该目标当前是否健康可用。
    pub healthy: bool,
}

/// 路由总览里的一条公开路由。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PublicRoute {
    /// 公开模型名（或别名）。
    pub name: String,
    /// 是否是别名。
    pub is_alias: bool,
    /// 被排除的厂商 id。
    pub excluded_vendors: Vec<String>,
    /// 按顺序的目标列表。
    pub targets: Vec<RouteTargetView>,
}

/// 路由总览。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteOverview {
    /// 厂商及优先级顺序。
    pub vendors: Vec<VendorBrief>,
    /// 公开路由。
    pub routes: Vec<PublicRoute>,
    /// 全部路由规则（别名与排除项）。
    pub rules: Vec<RouteRule>,
}

/// 模型资料更新结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogUpdate {
    /// 更新后的模型总数。
    pub models: usize,
    /// 资料日期（YYYY-MM-DD）。
    pub fetched_at: Option<String>,
}

/// 通过出口发送测试的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutletTestResult {
    /// 是否成功。
    pub ok: bool,
    /// HTTP 状态码（请求没发出去时为 0）。
    pub status: u16,
    /// 使用的模型。
    pub model: String,
    /// 模型回复的文本。
    pub reply: Option<String>,
    /// 失败时的错误说明。
    pub error: Option<String>,
    /// 实际服务的上游（响应头）。
    pub upstream: Option<String>,
    /// 耗时（毫秒）。
    pub elapsed_ms: u64,
    /// 每次尝试的摘要（来自响应头 `x-agents-router-attempts`，形如 `厂商:失败类别`）。
    pub attempts: Vec<String>,
}

/// 应用服务：把核心各组件装配在一起，向外提供业务操作。
pub struct Service {
    paths: ServicePaths,
    store: Arc<Store>,
    config: Arc<ConfigState>,
    health: Arc<Health>,
    clients: Arc<ClientRegistry>,
    discovery: Arc<Discovery>,
    gateway: Arc<Gateway>,
    logs: Arc<LogWriter>,
    catalog: Arc<CatalogState>,
    live: Arc<LiveRegistry>,
    events: broadcast::Sender<ServiceEvent>,
    server_error: Mutex<Option<String>>,
    /// 启动时捕获的 tokio 运行时句柄；让同步方法（如保存厂商）也能从任意线程
    /// 调度后台任务（Tauri 的同步命令跑在主线程上，不在运行时上下文里）。
    runtime: tokio::runtime::Handle,
}

impl Service {
    /// 启动服务层：打开存储、首次运行时生成访问密钥、装配各组件。
    ///
    /// 需要在 tokio 运行时上下文里调用（内部会启动后台任务）；句柄会被记住，
    /// 之后同步方法可以从任意线程调度后台任务。
    pub fn start(paths: ServicePaths) -> Result<Arc<Self>, ServiceError> {
        let runtime = tokio::runtime::Handle::current();
        std::fs::create_dir_all(&paths.data_dir)?;
        let store = Arc::new(Store::open(&paths.db_path)?);
        // 旧版本曾把预置里带 `#` 的原样地址二次规范化成多余的 `/v1`，启动时修复。
        repair_legacy_preset_endpoints(&store);
        // 首次运行：自动生成出口访问密钥并保存。
        let mut settings = store.load_settings()?;
        if settings.access_key.trim().is_empty() {
            settings.access_key = generate_access_key();
            store.save_settings(&settings)?;
        }
        // 模型资料：数据目录里有更新过的副本就用它，否则用内置。
        let catalog = match std::fs::read_to_string(paths.data_dir.join("models-dev.json")) {
            Ok(text) => {
                ModelCatalog::from_json(&text).unwrap_or_else(|_| ModelCatalog::embedded().clone())
            }
            Err(_) => ModelCatalog::embedded().clone(),
        };
        let catalog_state = Arc::new(CatalogState::new(catalog));
        let snapshot = ConfigSnapshot::load(&store)?;
        let config = Arc::new(ConfigState::new(snapshot));
        let health = Arc::new(Health::default());
        let sessions = Arc::new(SessionAffinity::default());
        let clients = Arc::new(ClientRegistry::new());
        let rejected = Arc::new(RejectedParams::new());
        let live = Arc::new(LiveRegistry::new());
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let writer = Arc::new(LogWriter::spawn(Arc::clone(&store), system_clock()));
        // 日志落库后转发给界面，并顺带推送健康状态。
        {
            let mut rx = writer.subscribe();
            let events = events.clone();
            let health = Arc::clone(&health);
            tokio::spawn(async move {
                while let Ok(log) = rx.recv().await {
                    let _ = events.send(ServiceEvent::LogAppended(Box::new(log)));
                    let issues = health.active_issues();
                    if !issues.is_empty() {
                        let _ = events.send(ServiceEvent::HealthChanged { issues });
                    }
                }
            });
        }
        let discovery = Arc::new(Discovery::new(
            Arc::clone(&store),
            Arc::clone(&config),
            Arc::new(HttpModelFetcher { clients: Arc::clone(&clients) }),
            Arc::new(|| now_secs() as i64),
        ));
        let policy: Arc<dyn UnknownModelPolicy> = discovery.clone();
        let engine = Arc::new(
            Engine::new(
                Arc::clone(&config),
                Arc::clone(&health),
                Arc::clone(&sessions),
                Arc::clone(&clients),
                Arc::clone(&rejected),
            )
            .with_unknown_model(policy)
            .with_logs(writer.clone())
            .with_catalog(Arc::clone(&catalog_state))
            .with_live(Arc::clone(&live)),
        );
        let gateway = Arc::new(
            Gateway::new(Arc::clone(&engine), Arc::clone(&config))
                .with_catalog(Arc::clone(&catalog_state)),
        );
        Ok(Arc::new(Self {
            paths,
            store,
            config,
            health,
            clients,
            discovery,
            gateway,
            logs: writer,
            catalog: catalog_state,
            live,
            events,
            server_error: Mutex::new(None),
            runtime,
        }))
    }

    /// 订阅服务事件。
    pub fn subscribe(&self) -> broadcast::Receiver<ServiceEvent> {
        self.events.subscribe()
    }

    fn emit(&self, event: ServiceEvent) {
        let _ = self.events.send(event);
    }

    /// 数据文件位置。
    pub fn paths(&self) -> &ServicePaths {
        &self.paths
    }

    // ============================================================
    // 出口服务控制
    // ============================================================

    /// 当前服务状态。
    pub fn status(&self) -> ServerStatus {
        let settings = self.config.snapshot().settings.clone();
        let addr = self.gateway.local_addr();
        let error =
            self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        ServerStatus {
            running: addr.is_some(),
            host: settings.listen_host.clone(),
            port: addr.map(|addr| addr.port()).unwrap_or(settings.listen_port),
            base_url: addr.map(|addr| format!("http://{addr}")),
            error: if addr.is_some() { None } else { error },
        }
    }

    fn emit_status(&self) {
        self.emit(ServiceEvent::ServerStatusChanged(self.status()));
    }

    /// 启动出口服务。
    pub async fn start_server(&self) -> Result<ServerStatus, ServiceError> {
        match self.gateway.start().await {
            Ok(_) => {
                *self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                self.emit_status();
                Ok(self.status())
            }
            Err(error) => {
                let message = error.to_string();
                *self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(message);
                self.emit_status();
                Err(error.into())
            }
        }
    }

    /// 停止出口服务。
    pub async fn stop_server(&self) -> ServerStatus {
        self.gateway.stop().await;
        self.emit_status();
        self.status()
    }

    /// 重启出口服务。
    pub async fn restart_server(&self) -> Result<ServerStatus, ServiceError> {
        match self.gateway.restart().await {
            Ok(_) => {
                *self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                self.emit_status();
                Ok(self.status())
            }
            Err(error) => {
                let message = error.to_string();
                *self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(message);
                self.emit_status();
                Err(error.into())
            }
        }
    }

    /// 桌面外壳启动时调用：起服务、拉起配置变更监听、后台刷新过期模型列表。
    pub async fn on_startup(self: &Arc<Self>) -> ServerStatus {
        let _watcher = self.gateway.spawn_config_watcher();
        let _ = self.start_server().await;
        let discovery = Arc::clone(&self.discovery);
        let events = self.events.clone();
        self.runtime.spawn(async move {
            let results = discovery.refresh_stale_on_startup().await;
            for (vendor_id, outcome) in results {
                let progress = match outcome {
                    RefreshOutcome::Updated { fetched, skipped } => DiscoveryProgress {
                        vendor_id,
                        phase: "updated".to_owned(),
                        fetched: Some(fetched),
                        skipped: Some(skipped),
                        error: None,
                    },
                    RefreshOutcome::Failed { error } => DiscoveryProgress {
                        vendor_id,
                        phase: "failed".to_owned(),
                        fetched: None,
                        skipped: None,
                        error: Some(error),
                    },
                    RefreshOutcome::SkippedBackoff | RefreshOutcome::SkippedFresh => continue,
                };
                let _ = events.send(ServiceEvent::DiscoveryProgress(progress));
            }
        });
        self.status()
    }

    /// 接入页需要的信息：基地址、访问密钥与可用模型名。
    pub fn connect_info(&self) -> ConnectInfo {
        let status = self.status();
        let snapshot = self.config.snapshot();
        let settings = &snapshot.settings;
        let base_url = status
            .base_url
            .unwrap_or_else(|| format!("http://{}:{}", settings.listen_host, settings.listen_port));
        let mut models: Vec<String> = list_models(&snapshot, &self.catalog.snapshot())
            .into_iter()
            .filter(|entry| entry.vendor_id.is_none())
            .map(|entry| entry.id)
            .collect();
        for rule in &snapshot.route_rules {
            if rule.is_alias() && !models.contains(&rule.name) {
                models.push(rule.name.clone());
            }
        }
        models.sort();
        ConnectInfo {
            base_url,
            access_key: settings.access_key.clone(),
            require_access_key: settings.require_access_key,
            models,
        }
    }

    // ============================================================
    // 厂商
    // ============================================================

    /// 全部厂商（按优先级排序）。
    pub fn list_vendors(&self) -> Vec<Vendor> {
        self.config.snapshot().vendors.clone()
    }

    /// 单个厂商。
    pub fn get_vendor(&self, id: &str) -> Option<Vendor> {
        self.config.snapshot().vendor(id).cloned()
    }

    /// 规范化并校验厂商草稿（不落库）。
    fn prepare_vendor(
        &self,
        draft: &Vendor,
        existing: Option<&Vendor>,
    ) -> Result<Vendor, ServiceError> {
        let mut vendor = draft.clone();
        vendor.name = vendor.name.trim().to_owned();
        vendor.api_key = vendor.api_key.trim().to_owned();
        vendor.endpoints = vendor
            .endpoints
            .iter()
            .filter(|endpoint| !endpoint.base_url.trim().is_empty())
            .map(|endpoint| {
                Ok(Endpoint {
                    protocol: endpoint.protocol,
                    base_url: normalize_base_url(&endpoint.base_url)?,
                })
            })
            .collect::<Result<Vec<_>, CoreError>>()?;
        if vendor.id.trim().is_empty() {
            vendor.id = crate::config::new_vendor_id();
        }
        if let Some(existing) = existing {
            vendor.priority = existing.priority;
        } else {
            let max = self.config.snapshot().vendors.iter().map(|vendor| vendor.priority).max();
            vendor.priority = max.unwrap_or(-1) + 1;
        }
        validate_vendor(&vendor)?;
        Ok(vendor)
    }

    /// 新建或更新厂商；保存后后台拉取模型列表。
    pub fn save_vendor(&self, draft: &Vendor) -> Result<Vendor, ServiceError> {
        let snapshot = self.config.snapshot();
        let existing = snapshot.vendor(&draft.id).cloned();
        let vendor = self.prepare_vendor(draft, existing.as_ref())?;
        self.store.save_vendor(&vendor, now_secs() as i64)?;
        self.config.reload(&self.store)?;
        self.clients.retain(&self.config.snapshot().vendors);
        self.spawn_refresh(vendor.id.clone(), Trigger::Save);
        Ok(vendor)
    }

    /// 用预置创建厂商并保存。
    pub fn create_vendor_from_preset(
        &self,
        preset_id: &str,
        api_key: &str,
        name: Option<&str>,
    ) -> Result<Vendor, ServiceError> {
        let preset = presets::get(preset_id).ok_or_else(|| {
            ServiceError::new("preset_not_found", format!("找不到预置: {preset_id}"))
        })?;
        let priority =
            self.config.snapshot().vendors.iter().map(|vendor| vendor.priority).max().unwrap_or(-1)
                + 1;
        let mut vendor = preset.to_vendor(api_key.trim(), priority);
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
            vendor.name = name.to_owned();
        }
        self.save_vendor(&vendor)
    }

    /// 启用或停用厂商。
    pub fn set_vendor_enabled(&self, id: &str, enabled: bool) -> Result<Vendor, ServiceError> {
        let mut vendor =
            self.config.snapshot().vendor(id).cloned().ok_or_else(|| {
                ServiceError::new("vendor_not_found", format!("找不到厂商: {id}"))
            })?;
        vendor.enabled = enabled;
        self.store.save_vendor(&vendor, now_secs() as i64)?;
        self.config.reload(&self.store)?;
        Ok(vendor)
    }

    /// 按给定顺序重排厂商优先级。
    pub fn reorder_vendors(&self, ids_in_order: &[String]) -> Result<(), ServiceError> {
        self.store.reorder_vendors(ids_in_order)?;
        self.config.reload(&self.store)?;
        Ok(())
    }

    /// 删除厂商（连同模型、覆盖、发现状态与引用它的路由规则）。
    pub fn delete_vendor(&self, id: &str) -> Result<(), ServiceError> {
        self.store.delete_vendor(id)?;
        self.health.clear_vendor(id);
        self.config.reload(&self.store)?;
        self.clients.retain(&self.config.snapshot().vendors);
        self.emit(ServiceEvent::HealthChanged { issues: self.health.active_issues() });
        Ok(())
    }

    /// 手动恢复：清除某厂商的冷却与熔断状态。
    pub fn recover_vendor_health(&self, id: &str) -> Vec<ScopeReport> {
        self.health.clear_vendor(id);
        let issues = self.health.active_issues();
        self.emit(ServiceEvent::HealthChanged { issues: issues.clone() });
        issues
    }

    /// 当前健康问题列表（冷却 / 熔断中的范围）。
    pub fn health_issues(&self) -> Vec<ScopeReport> {
        self.health.active_issues()
    }

    /// 对一份厂商配置（可以是未保存的草稿）做连通性测试。
    pub async fn test_vendor_connection(
        &self,
        draft: &Vendor,
    ) -> Result<ProbeOutcome, ServiceError> {
        let vendor = self.prepare_vendor(draft, None)?;
        let built = build_client(&vendor)?;
        let timeouts = Timeouts::from_config(&vendor.timeouts);
        Ok(probe(&built, &vendor, &timeouts).await)
    }

    // ============================================================
    // 模型发现
    // ============================================================

    fn spawn_refresh(&self, vendor_id: String, trigger: Trigger) {
        let discovery = Arc::clone(&self.discovery);
        let events = self.events.clone();
        self.runtime.spawn(async move {
            let _ = events.send(ServiceEvent::DiscoveryProgress(DiscoveryProgress {
                vendor_id: vendor_id.clone(),
                phase: "started".to_owned(),
                fetched: None,
                skipped: None,
                error: None,
            }));
            let outcome = discovery.refresh_by_id(&vendor_id, trigger).await;
            let progress = progress_of(vendor_id, &outcome);
            let _ = events.send(ServiceEvent::DiscoveryProgress(progress));
        });
    }

    /// 手动刷新某厂商的模型列表（等待结果）。
    pub async fn refresh_vendor_models(
        &self,
        vendor_id: &str,
    ) -> Result<RefreshOutcome, ServiceError> {
        if self.config.snapshot().vendor(vendor_id).is_none() {
            return Err(ServiceError::new("vendor_not_found", format!("找不到厂商: {vendor_id}")));
        }
        self.emit(ServiceEvent::DiscoveryProgress(DiscoveryProgress {
            vendor_id: vendor_id.to_owned(),
            phase: "started".to_owned(),
            fetched: None,
            skipped: None,
            error: None,
        }));
        let outcome = self.discovery.refresh_by_id(vendor_id, Trigger::Manual).await;
        self.emit(ServiceEvent::DiscoveryProgress(progress_of(vendor_id.to_owned(), &outcome)));
        Ok(outcome)
    }

    // ============================================================
    // 模型
    // ============================================================

    /// 全部模型（含解析后的能力与隐藏状态）。
    pub fn list_models(&self) -> Vec<ModelView> {
        let snapshot = self.config.snapshot();
        let catalog = self.catalog.snapshot();
        snapshot
            .models
            .iter()
            .map(|record| {
                let caps = routing::capabilities_for(
                    &snapshot,
                    &catalog,
                    &record.vendor_id,
                    &record.model_id,
                );
                let hidden = match snapshot
                    .overrides
                    .get(&(record.vendor_id.clone(), record.model_id.clone()))
                    .and_then(|value| value.hidden)
                {
                    Some(hidden) => hidden,
                    None => !record.is_chat,
                };
                ModelView {
                    vendor_id: record.vendor_id.clone(),
                    vendor_name: snapshot
                        .vendor(&record.vendor_id)
                        .map(|vendor| vendor.name.clone())
                        .unwrap_or_default(),
                    model_id: record.model_id.clone(),
                    is_chat: record.is_chat,
                    hidden,
                    manual: record.manual,
                    context_window: caps.context_window,
                    max_output_tokens: caps.max_output_tokens,
                    tool_call: caps.tool_call,
                    vision: caps.vision,
                    reasoning: caps.reasoning,
                }
            })
            .collect()
    }

    /// 设置模型覆盖（隐藏与能力）；空覆盖等于清除。
    pub fn set_model_override(
        &self,
        vendor_id: &str,
        model_id: &str,
        value: &ModelOverride,
    ) -> Result<(), ServiceError> {
        self.store.set_model_override(vendor_id, model_id, value)?;
        self.config.reload(&self.store)?;
        Ok(())
    }

    /// 配置厂商启用的模型：勾选的模型可见（显示在模型页与公开模型列表），
    /// 未勾选的模型设为隐藏；保留已有的能力覆盖。
    pub fn set_vendor_enabled_models(
        &self,
        vendor_id: &str,
        model_ids: &[String],
    ) -> Result<(), ServiceError> {
        let snapshot = self.config.snapshot();
        if snapshot.vendor(vendor_id).is_none() {
            return Err(ServiceError::new("vendor_not_found", format!("找不到厂商: {vendor_id}")));
        }
        let enabled: BTreeSet<&str> = model_ids.iter().map(String::as_str).collect();
        for model in snapshot.models_of(vendor_id) {
            let mut value =
                snapshot.override_of(vendor_id, &model.model_id).cloned().unwrap_or_default();
            value.hidden = Some(!enabled.contains(model.model_id.as_str()));
            self.store.set_model_override(vendor_id, &model.model_id, &value)?;
        }
        self.config.reload(&self.store)?;
        Ok(())
    }

    /// 手动添加一个模型。
    pub fn add_manual_model(&self, vendor_id: &str, model_id: &str) -> Result<(), ServiceError> {
        let model_id = model_id.trim();
        if model_id.is_empty() {
            return Err(ServiceError::new("invalid", "模型名不能为空"));
        }
        if self.config.snapshot().vendor(vendor_id).is_none() {
            return Err(ServiceError::new("vendor_not_found", format!("找不到厂商: {vendor_id}")));
        }
        self.store.add_manual_model(vendor_id, model_id, now_secs() as i64)?;
        self.config.reload(&self.store)?;
        Ok(())
    }

    /// 删除一个模型及其覆盖。
    pub fn remove_model(&self, vendor_id: &str, model_id: &str) -> Result<(), ServiceError> {
        self.store.remove_model(vendor_id, model_id)?;
        self.config.reload(&self.store)?;
        Ok(())
    }

    // ============================================================
    // 路由
    // ============================================================

    /// 路由总览：厂商优先级、公开路由（目标顺序与健康）与规则。
    pub fn route_overview(&self) -> RouteOverview {
        let snapshot = self.config.snapshot();
        let catalog = self.catalog.snapshot();
        let mut names: BTreeSet<String> = list_models(&snapshot, &catalog)
            .into_iter()
            .filter(|entry| entry.vendor_id.is_none())
            .map(|entry| entry.id)
            .collect();
        for rule in &snapshot.route_rules {
            if rule.is_alias() {
                names.insert(rule.name.clone());
            }
        }
        let routes = names
            .into_iter()
            .map(|name| {
                let rule = snapshot.route_rules.iter().find(|rule| rule.name == name);
                let targets = routing::resolve(&snapshot, Protocol::Messages, &name)
                    .map(|targets| {
                        targets
                            .into_iter()
                            .map(|target| RouteTargetView {
                                vendor_name: snapshot
                                    .vendor(&target.vendor_id)
                                    .map(|vendor| vendor.name.clone())
                                    .unwrap_or_default(),
                                healthy: self.health.is_available(&target.health_ref()),
                                vendor_id: target.vendor_id,
                                upstream_model: target.upstream_model,
                                protocol: target.protocol,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                PublicRoute {
                    name,
                    is_alias: rule.is_some_and(|rule| rule.is_alias()),
                    excluded_vendors: rule
                        .map(|rule| rule.excluded_vendors.clone())
                        .unwrap_or_default(),
                    targets,
                }
            })
            .collect();
        RouteOverview {
            vendors: snapshot
                .vendors
                .iter()
                .map(|vendor| VendorBrief {
                    id: vendor.id.clone(),
                    name: vendor.name.clone(),
                    priority: vendor.priority,
                    enabled: vendor.enabled,
                })
                .collect(),
            routes,
            rules: snapshot.route_rules.clone(),
        }
    }

    /// 保存一条路由规则（别名或排除厂商）；空规则等于删除。
    pub fn save_route_rule(&self, rule: &RouteRule) -> Result<(), ServiceError> {
        let mut rule = rule.clone();
        rule.name = rule.name.trim().to_owned();
        if rule.name.is_empty() {
            return Err(ServiceError::new("invalid", "模型名不能为空"));
        }
        self.store.save_route_rule(&rule, now_secs() as i64)?;
        self.config.reload(&self.store)?;
        Ok(())
    }

    /// 删除一条路由规则。
    pub fn delete_route_rule(&self, name: &str) -> Result<(), ServiceError> {
        let empty = RouteRule { name: name.to_owned(), ..RouteRule::default() };
        self.store.save_route_rule(&empty, now_secs() as i64)?;
        self.config.reload(&self.store)?;
        Ok(())
    }

    // ============================================================
    // 设置
    // ============================================================

    /// 当前设置。
    pub fn get_settings(&self) -> Settings {
        self.config.snapshot().settings.clone()
    }

    /// 保存设置；只有监听地址或端口变化才重启服务。
    pub async fn update_settings(&self, mut settings: Settings) -> Result<Settings, ServiceError> {
        let previous = self.config.snapshot().settings.clone();
        settings.listen_host = settings.listen_host.trim().to_owned();
        settings.access_key = settings.access_key.trim().to_owned();
        if settings.access_key.is_empty() {
            settings.access_key = generate_access_key();
        }
        settings.validate()?;
        self.store.save_settings(&settings)?;
        self.config.reload(&self.store)?;

        // 正在运行且监听地址/端口变了：重启到新地址。
        // 没有在运行但上次启动失败（例如端口被占用）：保存设置视为重试启动，
        // 这样改完端口保存就能从失败状态恢复。手动停掉的保持停止，等用户再启动。
        let address_changed = previous.listen_host != settings.listen_host
            || previous.listen_port != settings.listen_port;
        let was_running = self.gateway.is_running();
        let had_start_error =
            self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_some();
        if (was_running && address_changed) || (!was_running && had_start_error) {
            match self.gateway.restart().await {
                Ok(_) => {
                    *self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        None;
                    self.emit_status();
                }
                Err(error) => {
                    let message = error.to_string();
                    *self.server_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        Some(message);
                    self.emit_status();
                    return Err(error.into());
                }
            }
        }
        Ok(settings)
    }

    /// 重新生成出口访问密钥（立即生效，无需重启）。
    pub fn regenerate_access_key(&self) -> Result<Settings, ServiceError> {
        let mut settings = self.config.snapshot().settings.clone();
        settings.access_key = generate_access_key();
        self.store.save_settings(&settings)?;
        self.config.reload(&self.store)?;
        Ok(settings)
    }

    // ============================================================
    // 请求日志与用量
    // ============================================================

    /// 最近的请求日志（新的在前）。
    pub fn recent_logs(&self, limit: usize) -> Vec<RequestLog> {
        recent_logs(&self.store, limit).unwrap_or_default()
    }

    /// 分页读取请求日志（新的在前），可按结果与厂商筛选；`session_key` 为 `Some` 时只看该会话。
    pub fn recent_logs_page(
        &self,
        limit: usize,
        offset: usize,
        ok: Option<bool>,
        vendor_id: Option<&str>,
        session_key: Option<&str>,
    ) -> Result<crate::logs::LogPage, ServiceError> {
        crate::logs::recent_logs_page_in_session(
            &self.store,
            limit.max(1),
            offset,
            ok,
            vendor_id,
            session_key,
        )
        .map_err(|error| ServiceError::new("store", format!("读取请求日志失败: {error}")))
    }

    /// 按会话聚合分页读取日志：先按结果/厂商筛选，再按会话分组。
    pub fn log_sessions_page(
        &self,
        limit: usize,
        offset: usize,
        ok: Option<bool>,
        vendor_id: Option<&str>,
    ) -> Result<crate::logs::LogSessionPage, ServiceError> {
        crate::logs::log_sessions_page(&self.store, limit.max(1), offset, ok, vendor_id)
            .map_err(|error| ServiceError::new("store", format!("读取会话日志失败: {error}")))
    }

    /// 矫正某条日志某次尝试的上游请求 ID（只改当前这一条）。
    pub fn update_attempt_request_id(
        &self,
        log_id: i64,
        attempt_index: usize,
        value: Option<&str>,
        source: Option<&str>,
    ) -> Result<(), ServiceError> {
        self.store
            .update_attempt_request_id(log_id, attempt_index, value, source)
            .map_err(|error| ServiceError::new("store", error.to_string()))?;
        Ok(())
    }

    /// 向某厂商某模型发一次最小请求，返回发出去的请求、收到的响应与上游请求 ID 识别结果。
    ///
    /// 用于模型页的「上游请求 ID」面板：不影响路由、健康状态与请求日志。
    pub async fn probe_upstream_id(
        &self,
        vendor_id: &str,
        model_id: &str,
        protocol: Protocol,
    ) -> Result<UpstreamIdProbe, ServiceError> {
        let snapshot = self.config.snapshot();
        let vendor = snapshot.vendor(vendor_id).cloned().ok_or_else(|| {
            ServiceError::new("vendor_not_found", format!("找不到厂商: {vendor_id}"))
        })?;
        let model_id = model_id.trim();
        if model_id.is_empty() {
            return Err(ServiceError::new("invalid", "模型名不能为空"));
        }
        let url = vendor.endpoint_url(protocol).ok_or_else(|| {
            ServiceError::new(
                "endpoint_missing",
                format!("厂商「{}」没有配置 {} 端点", vendor.name, protocol.label()),
            )
        })?;
        let rule =
            vendor.quirks.request_id_rules.get(protocol.as_str()).cloned().unwrap_or_default();
        let redactor = crate::redact::Redactor::from_snapshot(&snapshot);

        // 构造最小的请求体（与它实际发出时一样，带厂商方言开关）。
        let mut ir = crate::ir::ChatRequest::new(model_id);
        ir.items.push(crate::ir::InputItem::message(crate::ir::Role::User, "ping"));
        ir.output.max_tokens = Some(16);
        ir.stream = false;
        let catalog = self.catalog.snapshot();
        let caps = routing::capabilities_for(&snapshot, &catalog, &vendor.id, model_id);
        let upstream_ctx = crate::protocol::common::UpstreamContext {
            vendor_id: &vendor.id,
            upstream_model: model_id,
            reasoning_style: vendor.quirks.reasoning_style,
            max_output_tokens: caps.max_output_tokens,
            developer_role: vendor.quirks.developer_role,
            stream_options: false,
            echo_reasoning_content: vendor.quirks.echo_reasoning_content,
        };
        let mut losses = Vec::new();
        let body =
            crate::protocol::convert::build_request(protocol, &ir, &upstream_ctx, &mut losses)
                .map_err(|error| ServiceError::new("invalid", error.to_string()))?;
        let request_body = serde_json::to_string_pretty(&body).unwrap_or_else(|_| body.to_string());

        // 展示用的请求头：与实际发出的认证头、anthropic-version 与附加头一致；密钥只显示掩码。
        let mut request_headers: Vec<(String, String)> =
            vec![("content-type".to_owned(), "application/json".to_owned())];
        match protocol {
            Protocol::Messages => {
                if vendor.quirks.bearer_auth {
                    request_headers.push((
                        "authorization".to_owned(),
                        format!("Bearer ***{}", vendor.masked_key()),
                    ));
                } else {
                    request_headers
                        .push(("x-api-key".to_owned(), format!("***{}", vendor.masked_key())));
                }
                request_headers.push((
                    "anthropic-version".to_owned(),
                    crate::upstream::models::ANTHROPIC_VERSION.to_owned(),
                ));
            }
            Protocol::ChatCompletions | Protocol::Responses => {
                if !vendor.api_key.trim().is_empty() {
                    request_headers.push((
                        "authorization".to_owned(),
                        format!("Bearer ***{}", vendor.masked_key()),
                    ));
                }
            }
        }
        for (name, value) in &vendor.quirks.extra_headers {
            request_headers.push((name.clone(), truncate(&redactor.redact(value), 200)));
        }
        request_headers.sort();

        let built = self
            .clients
            .client_for(&vendor)
            .map_err(|error| ServiceError::new("io", format!("构建厂商客户端失败: {error}")))?;
        let request = crate::upstream::models::apply_auth(
            built.client.post(&url).header("content-type", "application/json"),
            &vendor,
            protocol,
        );
        let request = request.json(&body);
        let mut capture = crate::upstream_id::UpstreamIdCapture::new(&rule);
        let timeouts = Timeouts::from_config(&vendor.timeouts);
        let response =
            match crate::upstream::transport::send(request, &timeouts, built.has_proxy).await {
                Ok(response) => response,
                Err(error) => {
                    return Ok(UpstreamIdProbe {
                        protocol,
                        method: "POST".to_owned(),
                        url,
                        request_headers,
                        request_body,
                        status: 0,
                        response_headers: Vec::new(),
                        response_body: String::new(),
                        response_body_truncated: false,
                        detected_upstream_request_id: None,
                        upstream_id_source: None,
                        candidates: Vec::new(),
                        rule,
                        error: Some(format!("{error}")),
                    });
                }
            };
        let status = response.status;
        let headers = response.headers.clone();
        let mut response_headers: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    truncate(&redactor.redact(value.to_str().unwrap_or("").trim()), 300),
                )
            })
            .collect();
        response_headers.sort();
        capture.capture_headers(&headers, &redactor);
        let bytes = response.read_to_end(256 * 1024).await.unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Ok(json) = serde_json::from_str::<Value>(&text) {
            capture.capture_body(&json, &redactor);
        }
        let (response_body, truncated) = pretty_response(&text, 32_000);
        let result = capture.finalize();
        Ok(UpstreamIdProbe {
            protocol,
            method: "POST".to_owned(),
            url,
            request_headers,
            request_body,
            status,
            response_headers,
            response_body,
            response_body_truncated: truncated,
            detected_upstream_request_id: result.id,
            upstream_id_source: result.source,
            candidates: result.candidates,
            rule,
            error: None,
        })
    }

    /// 保存某厂商某协议的上游请求 ID 提取规则；空规则恢复为自动识别。
    pub fn set_request_id_rule(
        &self,
        vendor_id: &str,
        protocol: Protocol,
        rule: &[String],
    ) -> Result<Vendor, ServiceError> {
        let mut vendor = self.config.snapshot().vendor(vendor_id).cloned().ok_or_else(|| {
            ServiceError::new("vendor_not_found", format!("找不到厂商: {vendor_id}"))
        })?;
        for path in rule {
            crate::config::validate_request_id_path(path)?;
        }
        let key = protocol.as_str().to_owned();
        if rule.is_empty() {
            vendor.quirks.request_id_rules.remove(&key);
        } else {
            vendor.quirks.request_id_rules.insert(key, rule.to_vec());
        }
        crate::config::validate_request_id_rules(&vendor.quirks.request_id_rules)?;
        self.store.save_vendor(&vendor, now_secs() as i64)?;
        self.config.reload(&self.store)?;
        Ok(vendor)
    }

    /// 清空请求日志。
    pub async fn clear_logs(&self) -> Result<(), ServiceError> {
        self.logs.clear().await?;
        Ok(())
    }

    /// 当日用量汇总（按 UTC 自然日）。
    pub fn today_usage(&self) -> UsageSummary {
        self.today_usage_with_tz(0)
    }

    /// 当日用量汇总，日边界按本地时区：`tz_offset_minutes` 是本地相对 UTC 的分钟偏移
    /// （UTC+8 传 480；0 即 UTC）。
    pub fn today_usage_with_tz(&self, tz_offset_minutes: i32) -> UsageSummary {
        let now = now_secs() as i64;
        let start = day_start(now, i64::from(tz_offset_minutes) * 60);
        self.store.aggregate_usage(start, start + 86_400).unwrap_or_default()
    }

    /// 统计数据（`today` 按小时、`7d` 按天；数据来自本机最近 5000 条请求日志）。
    pub fn usage_stats(&self, range: &str) -> Result<StatsSummary, ServiceError> {
        self.usage_stats_filtered(range, None, None)
    }

    /// 按厂商 / 上游模型筛选的统计数据；筛选为空表示全部。日边界按 UTC。
    pub fn usage_stats_filtered(
        &self,
        range: &str,
        vendor_id: Option<&str>,
        model_id: Option<&str>,
    ) -> Result<StatsSummary, ServiceError> {
        self.usage_stats_filtered_with_tz(range, vendor_id, model_id, 0)
    }

    /// 同 [`Self::usage_stats_filtered`]，日边界与时间标签按本地时区
    /// （`tz_offset_minutes` 含义见 [`Self::today_usage_with_tz`]）。
    pub fn usage_stats_filtered_with_tz(
        &self,
        range: &str,
        vendor_id: Option<&str>,
        model_id: Option<&str>,
        tz_offset_minutes: i32,
    ) -> Result<StatsSummary, ServiceError> {
        let now = now_secs() as i64;
        let logs = recent_logs(&self.store, crate::logs::MAX_ROWS as usize)
            .map_err(|error| ServiceError::new("store", format!("读取请求日志失败: {error}")))?;
        let filter = stats::StatsFilter {
            vendor_id: vendor_id.map(str::to_owned).filter(|value| !value.is_empty()),
            model_id: model_id.map(str::to_owned).filter(|value| !value.is_empty()),
        };
        stats::compute_filtered(&logs, range, now, &filter, i64::from(tz_offset_minutes) * 60)
            .map_err(|message| ServiceError::new("invalid", message))
    }

    /// 自定义时间窗口的统计：`since` / `until` 为 Unix 秒（含起点、不含终点）。
    pub fn usage_stats_custom(
        &self,
        since: i64,
        until: i64,
        vendor_id: Option<&str>,
        model_id: Option<&str>,
        tz_offset_minutes: i32,
    ) -> Result<StatsSummary, ServiceError> {
        let logs = recent_logs(&self.store, crate::logs::MAX_ROWS as usize)
            .map_err(|error| ServiceError::new("store", format!("读取请求日志失败: {error}")))?;
        let filter = stats::StatsFilter {
            vendor_id: vendor_id.map(str::to_owned).filter(|value| !value.is_empty()),
            model_id: model_id.map(str::to_owned).filter(|value| !value.is_empty()),
        };
        stats::compute_custom(&logs, since, until, &filter, i64::from(tz_offset_minutes) * 60)
            .map_err(|message| ServiceError::new("invalid", message))
    }

    /// 各模型当前的实时生成速度（活跃流按输出字符估算；完成后 3 秒内衰减到 0）。
    pub fn model_speeds(&self) -> Vec<ModelSpeedView> {
        self.live.model_speeds(Instant::now())
    }

    // ============================================================
    // 预置与模型资料
    // ============================================================

    /// 全部内置厂商预置。
    pub fn list_presets(&self) -> Vec<Preset> {
        presets::all().to_vec()
    }

    /// 应用一份 models.dev 原始数据：裁剪、替换运行时资料并保存到数据目录。
    pub fn apply_catalog_snapshot(&self, raw: &Value) -> Result<CatalogUpdate, ServiceError> {
        let text = trim_models_dev(raw)?;
        let catalog = ModelCatalog::from_json(&text)?;
        let update = CatalogUpdate {
            models: catalog.model_count(),
            fetched_at: catalog.provenance().1.map(str::to_owned),
        };
        std::fs::write(self.paths.data_dir.join("models-dev.json"), &text)?;
        self.catalog.replace(catalog);
        Ok(update)
    }

    /// 从 models.dev 下载最新资料并应用。
    pub async fn update_model_catalog(&self) -> Result<CatalogUpdate, ServiceError> {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(60)).build().map_err(
            |error| ServiceError::new("catalog_update", format!("构建下载客户端失败: {error}")),
        )?;
        let response = client.get(MODELS_DEV_URL).send().await.map_err(|error| {
            ServiceError::new("catalog_update", format!("下载模型资料失败: {error}"))
        })?;
        if !response.status().is_success() {
            return Err(ServiceError::new(
                "catalog_update",
                format!("下载模型资料失败: HTTP {}", response.status().as_u16()),
            ));
        }
        let raw: Value = response.json().await.map_err(|error| {
            ServiceError::new("catalog_update", format!("模型资料不是合法 JSON: {error}"))
        })?;
        self.apply_catalog_snapshot(&raw)
    }

    // ============================================================
    // 通过出口发送测试
    // ============================================================

    /// 通过本地出口发一条最小的 Chat Completions 请求，验证整条链路。
    pub async fn send_outlet_test(
        &self,
        model: &str,
        prompt: &str,
    ) -> Result<OutletTestResult, ServiceError> {
        let status = self.status();
        let Some(base) = status.base_url else {
            return Err(ServiceError::new("server_not_running", "出口服务未运行，请先启动服务"));
        };
        let settings = self.config.snapshot().settings.clone();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(90))
            .build()
            .map_err(|error| ServiceError::new("io", format!("构建请求客户端失败: {error}")))?;
        let body = json!({
            "model": model,
            "stream": false,
            "messages": [{ "role": "user", "content": prompt }]
        });
        let mut request = client
            .post(format!("{base}/v1/chat/completions"))
            .header("content-type", "application/json")
            .json(&body);
        if settings.require_access_key {
            request = request.header("authorization", format!("Bearer {}", settings.access_key));
        }
        let started = Instant::now();
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                return Ok(OutletTestResult {
                    ok: false,
                    status: 0,
                    model: model.to_owned(),
                    reply: None,
                    error: Some(format!("请求出口失败: {error}")),
                    upstream: None,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    attempts: Vec::new(),
                });
            }
        };
        let code = response.status().as_u16();
        let upstream = response
            .headers()
            .get("x-agents-router-upstream")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let attempts = response
            .headers()
            .get("x-agents-router-attempts")
            .and_then(|value| value.to_str().ok())
            .map(|value| {
                value
                    .split(';')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let text = response.text().await.unwrap_or_default();
        let parsed: Option<Value> = serde_json::from_str(&text).ok();
        let reply = parsed
            .as_ref()
            .and_then(|value| value.pointer("/choices/0/message/content").and_then(Value::as_str))
            .map(str::to_owned);
        let error = if (200..300).contains(&code) {
            None
        } else {
            parsed
                .as_ref()
                .and_then(|value| value.pointer("/error/message").and_then(Value::as_str))
                .map(str::to_owned)
                .or_else(|| Some(text.chars().take(500).collect()))
        };
        Ok(OutletTestResult {
            ok: (200..300).contains(&code),
            status: code,
            model: model.to_owned(),
            reply,
            error,
            upstream,
            elapsed_ms: started.elapsed().as_millis() as u64,
            attempts,
        })
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    crate::redact::truncate_chars(text, max_chars)
}

/// 响应体转成展示文本（JSON 格式化）；过长时截断并标记。
fn pretty_response(text: &str, max_chars: usize) -> (String, bool) {
    let display = match serde_json::from_str::<Value>(text) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_owned()),
        Err(_) => text.to_owned(),
    };
    if display.chars().count() <= max_chars {
        (display, false)
    } else {
        (crate::redact::truncate_chars(&display, max_chars), true)
    }
}

/// 修复旧版本遗留的预置端点地址。
///
/// 旧版本在保存预置厂商时，会把加载预置时已经规范化过、带 `#` 原样标记的地址
/// 再规范化一次，导致 `https://open.bigmodel.cn/api/paas/v4#` 被存成
/// `https://open.bigmodel.cn/api/paas/v4/v1`（请求路径多出 `/v1` 而 404）。
/// 现在地址的规范形式保留 `#`；启动时对照当前预置，把可确定的旧值改回预置地址。
fn repair_legacy_preset_endpoints(store: &Store) {
    let Ok(vendors) = store.list_vendors() else { return };
    let now = now_secs() as i64;
    for mut vendor in vendors {
        let Some(preset_id) = vendor.preset_id.clone() else { continue };
        let Some(preset) = presets::get(&preset_id) else { continue };
        let mut changed = false;
        for endpoint in &mut vendor.endpoints {
            let Some(preset_endpoint) =
                preset.endpoints.iter().find(|item| item.protocol == endpoint.protocol)
            else {
                continue;
            };
            let canonical = &preset_endpoint.base_url;
            if !canonical.ends_with('#') || endpoint.base_url == *canonical {
                continue;
            }
            // 旧版本的二次规范化：去掉 `#` 后再走一遍普通规范化（通常会补 `/v1`）。
            let legacy = normalize_base_url(canonical.trim_end_matches('#')).ok();
            if legacy.as_deref() == Some(endpoint.base_url.as_str()) {
                endpoint.base_url = canonical.clone();
                changed = true;
            }
        }
        if changed {
            match store.save_vendor(&vendor, now) {
                Ok(()) => tracing::info!(vendor = %vendor.id, "已修复旧版本保存的预置端点地址"),
                Err(error) => tracing::warn!(%error, vendor = %vendor.id, "修复旧预置端点地址失败"),
            }
        }
    }
}

fn progress_of(vendor_id: String, outcome: &RefreshOutcome) -> DiscoveryProgress {
    match outcome {
        RefreshOutcome::Updated { fetched, skipped } => DiscoveryProgress {
            vendor_id,
            phase: "updated".to_owned(),
            fetched: Some(*fetched),
            skipped: Some(*skipped),
            error: None,
        },
        RefreshOutcome::Failed { error } => DiscoveryProgress {
            vendor_id,
            phase: "failed".to_owned(),
            fetched: None,
            skipped: None,
            error: Some(error.clone()),
        },
        RefreshOutcome::SkippedBackoff | RefreshOutcome::SkippedFresh => DiscoveryProgress {
            vendor_id,
            phase: "skipped".to_owned(),
            fetched: None,
            skipped: None,
            error: None,
        },
    }
}
