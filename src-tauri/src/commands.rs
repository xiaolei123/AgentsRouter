//! Tauri 命令：把前端的调用转发给 `ar_core::service::Service`（服务层）。
//!
//! 这一层保持很薄：只做参数透传与错误序列化，所有业务逻辑都在服务层里，便于脱离
//! Tauri 做单元测试。

use std::sync::{Arc, Mutex, RwLock};

use ar_core::config::{ModelOverride, RouteRule, Settings, Vendor};
use ar_core::discovery::RefreshOutcome;
use ar_core::health::ScopeReport;
use ar_core::live::ModelSpeedView;
use ar_core::logs::{LogPage, RequestLog};
use ar_core::presets::Preset;
use ar_core::runlog::RunLogGuard;
use ar_core::service::{
    CatalogUpdate, ConnectInfo, ModelView, OutletTestResult, RouteOverview, ServerStatus, Service,
    ServiceError, ServiceEvent, UpstreamIdProbe,
};
use ar_core::stats::StatsSummary;
use ar_core::store::UsageSummary;
use ar_core::upstream::probe::ProbeOutcome;
use tauri::menu::MenuItem;
use tauri::State;

/// 外壳的共享状态。
pub struct AppState {
    /// 服务层；在后台初始化完成之前为 `None`。
    pub service: RwLock<Option<Arc<Service>>>,
    /// 运行日志守卫（持有它日志才会落盘）。
    pub run_log: Mutex<Option<RunLogGuard>>,
    /// 托盘菜单里的状态项。
    pub tray_status: Mutex<Option<MenuItem<tauri::Wry>>>,
    /// 服务层初始化失败的原因（如果有）。
    pub init_error: Mutex<Option<ServiceError>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            service: RwLock::new(None),
            run_log: Mutex::new(None),
            tray_status: Mutex::new(None),
            init_error: Mutex::new(None),
        }
    }
}

impl AppState {
    /// 取服务层；还没初始化好时返回明确错误。
    pub fn service(&self) -> Result<Arc<Service>, ServiceError> {
        if let Some(service) =
            self.service.read().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref()
        {
            return Ok(Arc::clone(service));
        }
        if let Some(error) =
            self.init_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
        {
            return Err(error);
        }
        Err(ServiceError::new("service_starting", "服务正在启动，请稍候"))
    }

    /// 初始化失败的原因。
    pub fn init_error(&self) -> Option<ServiceError> {
        self.init_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
}

type CmdResult<T> = Result<T, ServiceError>;

// ---------- 状态与服务控制 ----------

#[tauri::command]
pub fn service_status(state: State<'_, AppState>) -> CmdResult<ServerStatus> {
    Ok(state.service()?.status())
}

#[tauri::command]
pub fn service_init_error(state: State<'_, AppState>) -> Option<ServiceError> {
    state.init_error()
}

#[tauri::command]
pub async fn start_server(state: State<'_, AppState>) -> CmdResult<ServerStatus> {
    let service = state.service()?;
    service.start_server().await
}

#[tauri::command]
pub async fn stop_server(state: State<'_, AppState>) -> CmdResult<ServerStatus> {
    let service = state.service()?;
    Ok(service.stop_server().await)
}

#[tauri::command]
pub async fn restart_server(state: State<'_, AppState>) -> CmdResult<ServerStatus> {
    let service = state.service()?;
    service.restart_server().await
}

#[tauri::command]
pub fn connect_info(state: State<'_, AppState>) -> CmdResult<ConnectInfo> {
    Ok(state.service()?.connect_info())
}

// ---------- 设置 ----------

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> CmdResult<Settings> {
    Ok(state.service()?.get_settings())
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    settings: Settings,
) -> CmdResult<Settings> {
    let service = state.service()?;
    service.update_settings(settings).await
}

#[tauri::command]
pub fn regenerate_access_key(state: State<'_, AppState>) -> CmdResult<Settings> {
    state.service()?.regenerate_access_key()
}

#[tauri::command]
pub fn autostart_enabled(app: tauri::AppHandle) -> CmdResult<bool> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch()
        .is_enabled()
        .map_err(|error| ServiceError::new("autostart", format!("读取开机自启状态失败: {error}")))
}

#[tauri::command]
pub fn set_autostart(app: tauri::AppHandle, enabled: bool) -> CmdResult<()> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    let result = if enabled { launcher.enable() } else { launcher.disable() };
    result.map_err(|error| ServiceError::new("autostart", format!("设置开机自启失败: {error}")))
}

// ---------- 厂商 ----------

#[tauri::command]
pub fn list_vendors(state: State<'_, AppState>) -> CmdResult<Vec<Vendor>> {
    Ok(state.service()?.list_vendors())
}

#[tauri::command]
pub fn save_vendor(state: State<'_, AppState>, vendor: Vendor) -> CmdResult<Vendor> {
    state.service()?.save_vendor(&vendor)
}

#[tauri::command]
pub fn delete_vendor(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.service()?.delete_vendor(&id)
}

#[tauri::command]
pub fn set_vendor_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> CmdResult<Vendor> {
    state.service()?.set_vendor_enabled(&id, enabled)
}

#[tauri::command]
pub fn reorder_vendors(state: State<'_, AppState>, ids: Vec<String>) -> CmdResult<()> {
    state.service()?.reorder_vendors(&ids)
}

#[tauri::command]
pub fn create_vendor_from_preset(
    state: State<'_, AppState>,
    preset_id: String,
    api_key: String,
    name: Option<String>,
) -> CmdResult<Vendor> {
    state.service()?.create_vendor_from_preset(&preset_id, &api_key, name.as_deref())
}

#[tauri::command]
pub async fn test_vendor_connection(
    state: State<'_, AppState>,
    vendor: Vendor,
) -> CmdResult<ProbeOutcome> {
    let service = state.service()?;
    service.test_vendor_connection(&vendor).await
}

#[tauri::command]
pub fn recover_vendor_health(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Vec<ScopeReport>> {
    Ok(state.service()?.recover_vendor_health(&id))
}

#[tauri::command]
pub fn health_issues(state: State<'_, AppState>) -> CmdResult<Vec<ScopeReport>> {
    Ok(state.service()?.health_issues())
}

#[tauri::command]
pub fn list_presets(state: State<'_, AppState>) -> CmdResult<Vec<Preset>> {
    Ok(state.service()?.list_presets())
}

// ---------- 模型 ----------

#[tauri::command]
pub async fn refresh_vendor_models(
    state: State<'_, AppState>,
    vendor_id: String,
) -> CmdResult<RefreshOutcome> {
    let service = state.service()?;
    service.refresh_vendor_models(&vendor_id).await
}

#[tauri::command]
pub fn list_models(state: State<'_, AppState>) -> CmdResult<Vec<ModelView>> {
    Ok(state.service()?.list_models())
}

#[tauri::command]
pub fn set_model_override(
    state: State<'_, AppState>,
    vendor_id: String,
    model_id: String,
    value: ModelOverride,
) -> CmdResult<()> {
    state.service()?.set_model_override(&vendor_id, &model_id, &value)
}

#[tauri::command]
pub fn set_vendor_enabled_models(
    state: State<'_, AppState>,
    vendor_id: String,
    model_ids: Vec<String>,
) -> CmdResult<()> {
    state.service()?.set_vendor_enabled_models(&vendor_id, &model_ids)
}

#[tauri::command]
pub fn add_manual_model(
    state: State<'_, AppState>,
    vendor_id: String,
    model_id: String,
) -> CmdResult<()> {
    state.service()?.add_manual_model(&vendor_id, &model_id)
}

#[tauri::command]
pub fn remove_model(
    state: State<'_, AppState>,
    vendor_id: String,
    model_id: String,
) -> CmdResult<()> {
    state.service()?.remove_model(&vendor_id, &model_id)
}

// ---------- 路由 ----------

#[tauri::command]
pub fn route_overview(state: State<'_, AppState>) -> CmdResult<RouteOverview> {
    Ok(state.service()?.route_overview())
}

#[tauri::command]
pub fn save_route_rule(state: State<'_, AppState>, rule: RouteRule) -> CmdResult<()> {
    state.service()?.save_route_rule(&rule)
}

#[tauri::command]
pub fn delete_route_rule(state: State<'_, AppState>, name: String) -> CmdResult<()> {
    state.service()?.delete_route_rule(&name)
}

// ---------- 日志与用量 ----------

#[tauri::command]
pub fn recent_logs(state: State<'_, AppState>, limit: Option<usize>) -> CmdResult<Vec<RequestLog>> {
    Ok(state.service()?.recent_logs(limit.unwrap_or(200).min(5000)))
}

#[tauri::command]
pub fn recent_logs_page(
    state: State<'_, AppState>,
    limit: Option<usize>,
    offset: Option<usize>,
    ok: Option<bool>,
    vendor_id: Option<String>,
    session_key: Option<String>,
) -> CmdResult<LogPage> {
    let limit = limit.unwrap_or(200).clamp(1, 5000);
    let vendor = vendor_id.as_deref().filter(|value| !value.is_empty());
    let session = session_key.as_deref();
    state.service()?.recent_logs_page(limit, offset.unwrap_or(0), ok, vendor, session)
}

#[tauri::command]
pub fn log_sessions_page(
    state: State<'_, AppState>,
    limit: Option<usize>,
    offset: Option<usize>,
    ok: Option<bool>,
    vendor_id: Option<String>,
) -> CmdResult<ar_core::logs::LogSessionPage> {
    let limit = limit.unwrap_or(200).clamp(1, 5000);
    let vendor = vendor_id.as_deref().filter(|value| !value.is_empty());
    state.service()?.log_sessions_page(limit, offset.unwrap_or(0), ok, vendor)
}

#[tauri::command]
pub fn update_attempt_request_id(
    state: State<'_, AppState>,
    log_id: i64,
    attempt_index: usize,
    value: Option<String>,
    source: Option<String>,
) -> CmdResult<()> {
    state.service()?.update_attempt_request_id(
        log_id,
        attempt_index,
        value.as_deref(),
        source.as_deref(),
    )
}

#[tauri::command]
pub async fn probe_upstream_id(
    state: State<'_, AppState>,
    vendor_id: String,
    model_id: String,
    protocol: String,
) -> CmdResult<UpstreamIdProbe> {
    let protocol = ar_core::protocol::Protocol::parse(&protocol)
        .ok_or_else(|| ServiceError::new("invalid", format!("不认识的协议: {protocol}")))?;
    state.service()?.probe_upstream_id(&vendor_id, &model_id, protocol).await
}

#[tauri::command]
pub fn set_request_id_rule(
    state: State<'_, AppState>,
    vendor_id: String,
    protocol: String,
    rule: Vec<String>,
) -> CmdResult<Vendor> {
    let protocol = ar_core::protocol::Protocol::parse(&protocol)
        .ok_or_else(|| ServiceError::new("invalid", format!("不认识的协议: {protocol}")))?;
    state.service()?.set_request_id_rule(&vendor_id, protocol, &rule)
}

#[tauri::command]
pub async fn clear_logs(state: State<'_, AppState>) -> CmdResult<()> {
    let service = state.service()?;
    service.clear_logs().await
}

#[tauri::command]
pub fn today_usage(
    state: State<'_, AppState>,
    tz_offset_minutes: Option<i32>,
) -> CmdResult<UsageSummary> {
    // 前端传 `-new Date().getTimezoneOffset()`（分钟）；缺省 0 即 UTC。
    Ok(state.service()?.today_usage_with_tz(tz_offset_minutes.unwrap_or(0)))
}

#[tauri::command]
pub fn usage_stats(
    state: State<'_, AppState>,
    range: String,
    vendor_id: Option<String>,
    model_id: Option<String>,
    tz_offset_minutes: Option<i32>,
    since: Option<i64>,
    until: Option<i64>,
) -> CmdResult<StatsSummary> {
    if range == "custom" {
        let (Some(since), Some(until)) = (since, until) else {
            return Err(ServiceError::new("invalid", "自定义范围需要提供起止时间"));
        };
        state.service()?.usage_stats_custom(
            since,
            until,
            vendor_id.as_deref(),
            model_id.as_deref(),
            tz_offset_minutes.unwrap_or(0),
        )
    } else {
        state.service()?.usage_stats_filtered_with_tz(
            &range,
            vendor_id.as_deref(),
            model_id.as_deref(),
            tz_offset_minutes.unwrap_or(0),
        )
    }
}

#[tauri::command]
pub fn model_speeds(state: State<'_, AppState>) -> CmdResult<Vec<ModelSpeedView>> {
    Ok(state.service()?.model_speeds())
}

// ---------- 其他 ----------

/// 把文本写入系统剪贴板（接入页复制地址、密钥与模型名用）。
#[tauri::command]
pub fn copy_text(app: tauri::AppHandle, text: String) -> CmdResult<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .write_text(text)
        .map_err(|error| ServiceError::new("clipboard", format!("写入剪贴板失败: {error}")))
}

/// 从系统剪贴板读取文本（输入框右键「粘贴」用）。
#[tauri::command]
pub fn read_text(app: tauri::AppHandle) -> CmdResult<String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard()
        .read_text()
        .map_err(|error| ServiceError::new("clipboard", format!("读取剪贴板失败: {error}")))
}

#[tauri::command]
pub async fn update_model_catalog(state: State<'_, AppState>) -> CmdResult<CatalogUpdate> {
    let service = state.service()?;
    service.update_model_catalog().await
}

#[tauri::command]
pub async fn send_outlet_test(
    state: State<'_, AppState>,
    model: String,
    prompt: String,
) -> CmdResult<OutletTestResult> {
    let service = state.service()?;
    service.send_outlet_test(&model, &prompt).await
}

#[tauri::command]
pub fn data_dir(state: State<'_, AppState>) -> CmdResult<String> {
    Ok(state.service()?.paths().data_dir.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn open_data_dir(state: State<'_, AppState>) -> CmdResult<()> {
    let dir = state.service()?.paths().data_dir.clone();
    open_in_explorer(&dir)
}

fn open_in_explorer(dir: &std::path::Path) -> CmdResult<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(dir)
            .spawn()
            .map_err(|error| ServiceError::new("io", format!("打开数据目录失败: {error}")))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(dir)
            .spawn()
            .map_err(|error| ServiceError::new("io", format!("打开数据目录失败: {error}")))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map_err(|error| ServiceError::new("io", format!("打开数据目录失败: {error}")))?;
        Ok(())
    }
}

// 让 `ServiceEvent` 在本模块可见（转发逻辑在 lib.rs 用到同一类型）。
#[allow(dead_code)]
fn _event_type_anchor(_: &ServiceEvent) {}
