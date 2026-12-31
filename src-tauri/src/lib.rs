//! AgentsRouter 桌面外壳。
//!
//! 这一层只负责窗口、托盘、单实例、开机自启与生命周期；所有业务逻辑都在
//! `ar_core::service::Service` 里，命令见 [`commands`]。服务层初始化完成后通过
//! Tauri 事件把状态、健康、日志与发现进度推给前端：
//!
//! - `server-status-changed`
//! - `vendor-health-changed`
//! - `request-log-appended`
//! - `model-discovery-progress`
//! - `service-init-failed`

mod commands;
mod window_state;

use std::sync::Arc;

use ar_core::runlog::init_run_logs;
use ar_core::service::{ServerStatus, Service, ServiceEvent, ServicePaths};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
// 左键唤窗逻辑仅非 macOS 平台使用（macOS 左键交给系统托盘菜单）。
use tauri::tray::TrayIconBuilder;
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

use commands::AppState;

pub const MAIN_WINDOW: &str = "main";
const TRAY_ID: &str = "main";
const MENU_STATUS: &str = "status";
const MENU_SHOW: &str = "show";
const MENU_COPY: &str = "copy-address";
const MENU_QUIT: &str = "quit";

/// 把主窗口带到前台；已隐藏或最小化时先恢复。
///
/// macOS 上隐藏窗口时应用会切到 Accessory（程序坞图标消失），
/// 因此所有显示路径必须先把激活策略恢复为 Regular。
pub fn focus_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    set_dock_visible(app, true);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// macOS：让程序坞图标随主窗口显示 / 隐藏。
///
/// 隐藏主窗口（关闭到托盘）时切到 `Accessory`，程序坞不再显示应用图标；
/// 显示窗口前恢复 `Regular`。切换失败只记日志，不影响窗口本身的显示逻辑。
#[cfg(target_os = "macos")]
fn set_dock_visible(app: &AppHandle, visible: bool) {
    let policy =
        if visible { tauri::ActivationPolicy::Regular } else { tauri::ActivationPolicy::Accessory };
    if let Err(error) = app.set_activation_policy(policy) {
        tracing::warn!(%error, "切换程序坞激活策略失败");
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, MENU_STATUS, "出口：启动中…", false, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let show = MenuItem::with_id(app, MENU_SHOW, "显示窗口", true, None::<&str>)?;
    let copy = MenuItem::with_id(app, MENU_COPY, "复制地址", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &separator, &show, &copy, &quit])?;
    // macOS 菜单栏用 18pt 专用小图标：Tauri 把图标的像素尺寸原样当点数绘制，
    // 默认窗口图标（128px+）会被画得过大；其余平台沿用默认窗口图标。
    #[cfg(target_os = "macos")]
    let icon = match tauri::image::Image::from_bytes(include_bytes!("../icons/tray-icon.png")) {
        Ok(icon) => icon.to_owned(),
        Err(_) => {
            return Err(tauri::Error::AssetNotFound("内置 18x18 托盘图标无效".into()));
        }
    };
    #[cfg(not(target_os = "macos"))]
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("default window icon".into()))?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("AgentsRouter · 出口未运行")
        .menu(&menu)
        // macOS：左键交给系统弹出托盘菜单——多显示器下锚定到被点击的那块屏
        // （右键事件在镜像状态栏上不做屏幕重定位，会弹到活跃屏，见 design.md D6）；
        // Windows：左键保持直接唤出主窗口。
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_SHOW => focus_main_window(app),
            MENU_COPY => copy_address(app),
            MENU_QUIT => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|_tray, event| {
            #[cfg(not(target_os = "macos"))]
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                focus_main_window(_tray.app_handle());
            }
            #[cfg(target_os = "macos")]
            {
                let _ = event;
            }
        })
        .build(app)?;
    let state = app.state::<AppState>();
    *state.tray_status.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(status);
    Ok(())
}

fn copy_address(app: &AppHandle) {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    let state = app.state::<AppState>();
    let address = match state.service() {
        Ok(service) => {
            let status = service.status();
            status.base_url.unwrap_or_else(|| {
                let settings = service.get_settings();
                format!("http://{}:{}", settings.listen_host, settings.listen_port)
            })
        }
        Err(_) => return,
    };
    if let Err(error) = app.clipboard().write_text(address) {
        tracing::warn!(%error, "复制地址失败");
    }
}

fn quit_app(app: &AppHandle) {
    let service = app.state::<AppState>().service().ok();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(service) = service {
            service.stop_server().await;
        }
        handle.exit(0);
    });
}

fn update_tray(app: &AppHandle, status: &ServerStatus) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let tooltip = match (&status.running, &status.base_url) {
            (true, Some(url)) => format!("AgentsRouter · 出口运行中 {url}"),
            _ => "AgentsRouter · 出口未运行".to_owned(),
        };
        let _ = tray.set_tooltip(Some(tooltip));
    }
    let state = app.state::<AppState>();
    let guard = state.tray_status.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(item) = guard.as_ref() {
        let text = match (&status.running, &status.base_url) {
            (true, Some(url)) => format!("出口：运行中 {url}"),
            _ => "出口：未运行".to_owned(),
        };
        let _ = item.set_text(text);
    }
}

fn forward_event(app: &AppHandle, event: &ServiceEvent) {
    match event {
        ServiceEvent::ServerStatusChanged(status) => {
            let _ = app.emit("server-status-changed", status);
            update_tray(app, status);
        }
        ServiceEvent::HealthChanged { issues } => {
            let _ = app.emit("vendor-health-changed", issues);
        }
        ServiceEvent::LogAppended(log) => {
            let _ = app.emit("request-log-appended", log.as_ref());
        }
        ServiceEvent::DiscoveryProgress(progress) => {
            let _ = app.emit("model-discovery-progress", progress);
        }
    }
}

fn spawn_service_init(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let data_dir = match handle.path().app_data_dir() {
            Ok(dir) => dir,
            Err(error) => {
                let error = ar_core::service::ServiceError::new(
                    "data_dir",
                    format!("无法确定应用数据目录: {error}"),
                );
                let state = handle.state::<AppState>();
                *state.init_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(error.clone());
                let _ = handle.emit("service-init-failed", &error);
                return;
            }
        };
        let paths = ServicePaths::from_data_dir(&data_dir);
        // 运行日志写到数据目录下的 logs。
        match init_run_logs(&paths.log_dir, "info") {
            Ok(guard) => {
                let state = handle.state::<AppState>();
                *state.run_log.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(guard);
            }
            Err(error) => tracing::warn!(%error, "初始化运行日志失败"),
        }
        match Service::start(paths) {
            Ok(service) => {
                let mut rx = service.subscribe();
                {
                    let state = handle.state::<AppState>();
                    *state.service.write().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        Some(Arc::clone(&service));
                }
                let emitter = handle.clone();
                tauri::async_runtime::spawn(async move {
                    while let Ok(event) = rx.recv().await {
                        forward_event(&emitter, &event);
                    }
                });
                tracing::info!("服务层已启动，正在启动出口");
                let _status = service.on_startup().await;
            }
            Err(error) => {
                tracing::error!(%error, "服务层初始化失败");
                {
                    let state = handle.state::<AppState>();
                    *state.init_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        Some(error.clone());
                }
                let _ = handle.emit("service-init-failed", &error);
            }
        }
    });
}

/// 启动外壳。调用后阻塞直到应用退出。
pub fn run() {
    let mut builder = tauri::Builder::default();
    // 单实例插件必须最先注册：第二个实例启动时只会回调这里。
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            focus_main_window(app);
        }));
    }

    builder
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::service_status,
            commands::service_init_error,
            commands::start_server,
            commands::stop_server,
            commands::restart_server,
            commands::connect_info,
            commands::get_settings,
            commands::update_settings,
            commands::regenerate_access_key,
            commands::autostart_enabled,
            commands::set_autostart,
            commands::list_vendors,
            commands::save_vendor,
            commands::delete_vendor,
            commands::set_vendor_enabled,
            commands::reorder_vendors,
            commands::create_vendor_from_preset,
            commands::test_vendor_connection,
            commands::recover_vendor_health,
            commands::health_issues,
            commands::list_presets,
            commands::refresh_vendor_models,
            commands::list_models,
            commands::set_model_override,
            commands::set_vendor_enabled_models,
            commands::add_manual_model,
            commands::remove_model,
            commands::route_overview,
            commands::save_route_rule,
            commands::delete_route_rule,
            commands::recent_logs,
            commands::recent_logs_page,
            commands::log_sessions_page,
            commands::update_attempt_request_id,
            commands::probe_upstream_id,
            commands::set_request_id_rule,
            commands::clear_logs,
            commands::today_usage,
            commands::usage_stats,
            commands::model_speeds,
            commands::update_model_catalog,
            commands::send_outlet_test,
            commands::data_dir,
            commands::open_data_dir,
            commands::copy_text,
            commands::read_text,
        ])
        .on_window_event(|window, event| {
            match event {
                // 关窗只是隐藏到托盘，退出请走托盘菜单。
                WindowEvent::CloseRequested { api, .. } if window.label() == MAIN_WINDOW => {
                    api.prevent_close();
                    window_state::save_current(window);
                    match window.hide() {
                        Ok(()) => {
                            // macOS 上隐藏窗口的同时把应用从程序坞移除。
                            #[cfg(target_os = "macos")]
                            set_dock_visible(window.app_handle(), false);
                        }
                        Err(err) => tracing::warn!(error = %err, "隐藏主窗口失败"),
                    }
                }
                // 记住主窗口大小，下次启动恢复。
                WindowEvent::Resized(size) if window.label() == MAIN_WINDOW => {
                    window_state::record_resize(window, *size);
                }
                _ => {}
            }
        })
        .setup(|app| {
            build_tray(app)?;
            window_state::start_saver(app.handle());
            if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
                window_state::restore(&window.as_ref().window());
            }
            spawn_service_init(app.handle());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("构建 Tauri 应用失败")
        .run(|app_handle, event| {
            if let RunEvent::Exit = event {
                if let Some(window) = app_handle.get_webview_window(MAIN_WINDOW) {
                    window_state::save_current(&window.as_ref().window());
                }
                // 退出时停服务（托盘"退出"已经异步停过一次，这里兜底）。
                if let Ok(service) = app_handle.state::<AppState>().service() {
                    let _ = tauri::async_runtime::block_on(service.stop_server());
                }
            }
        });
}
