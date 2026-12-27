//! 记住主窗口上次的大小（逻辑像素），下次启动时恢复。

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalSize, Window};

const FILE_NAME: &str = "window-size.json";
const MIN_WIDTH: f64 = 920.0;
const MIN_HEIGHT: f64 = 620.0;
const MAX_WIDTH: f64 = 5000.0;
const MAX_HEIGHT: f64 = 4000.0;
const SCREEN_MARGIN: f64 = 24.0;
const DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct WindowSize {
    pub width: f64,
    pub height: f64,
}

type SizeSender = Sender<WindowSize>;

static SIZE_TX: OnceLock<Mutex<Option<SizeSender>>> = OnceLock::new();

fn state_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|dir| dir.join(FILE_NAME))
}

/// 限制到合理范围，并在有屏幕工作区信息时保证不超出工作区。
fn sanitize(size: WindowSize, work_area: Option<(f64, f64)>) -> WindowSize {
    let mut width = size.width.clamp(MIN_WIDTH, MAX_WIDTH);
    let mut height = size.height.clamp(MIN_HEIGHT, MAX_HEIGHT);
    if let Some((max_width, max_height)) = work_area {
        let max_width = max_width.clamp(MIN_WIDTH, MAX_WIDTH);
        let max_height = max_height.clamp(MIN_HEIGHT, MAX_HEIGHT);
        width = width.min(max_width);
        height = height.min(max_height);
    }
    WindowSize { width, height }
}

/// 当前显示器工作区的逻辑尺寸（已扣除边距），用于恢复时避免窗口超出屏幕。
fn monitor_work_area(window: &Window) -> Option<(f64, f64)> {
    let monitor = window.current_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    if scale <= 0.0 {
        return None;
    }
    let area = monitor.work_area();
    let width = (f64::from(area.size.width) / scale - SCREEN_MARGIN).max(MIN_WIDTH);
    let height = (f64::from(area.size.height) / scale - SCREEN_MARGIN).max(MIN_HEIGHT);
    Some((width, height))
}

fn save(app: &AppHandle, size: WindowSize) {
    let Some(path) = state_path(app) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string(&size) {
        let _ = fs::write(path, text);
    }
}

fn current_logical_size(window: &Window) -> Option<WindowSize> {
    let scale = window.scale_factor().ok()?;
    let physical = window.inner_size().ok()?;
    if scale <= 0.0 || physical.width == 0 || physical.height == 0 {
        return None;
    }
    Some(WindowSize {
        width: f64::from(physical.width) / scale,
        height: f64::from(physical.height) / scale,
    })
}

fn is_normal(window: &Window) -> bool {
    !window.is_maximized().unwrap_or(false)
        && !window.is_minimized().unwrap_or(false)
        && !window.is_fullscreen().unwrap_or(false)
}

/// 立即把当前窗口大小写入磁盘（用于隐藏到托盘 / 退出前）。
pub fn save_current(window: &Window) {
    if !is_normal(window) {
        return;
    }
    if let Some(size) = current_logical_size(window) {
        save(window.app_handle(), sanitize(size, monitor_work_area(window)));
    }
}

/// 启动时恢复上次保存的大小；文件不存在或损坏时保留配置里的默认大小。
pub fn restore(window: &Window) {
    let Some(path) = state_path(window.app_handle()) else {
        return;
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(saved) = serde_json::from_str::<WindowSize>(&text) else {
        tracing::warn!("窗口大小记录无法解析，使用默认大小");
        return;
    };
    let size = sanitize(saved, monitor_work_area(window));
    if window.set_size(tauri::LogicalSize::new(size.width, size.height)).is_ok() {
        let _ = window.center();
    }
}

/// 记录一次尺寸变化；延迟合并后写入磁盘，避免拖动缩放时频繁写文件。
pub fn record_resize(window: &Window, physical: PhysicalSize<u32>) {
    if !is_normal(window) {
        return;
    }
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    if scale <= 0.0 || physical.width == 0 || physical.height == 0 {
        return;
    }
    let size = sanitize(
        WindowSize {
            width: f64::from(physical.width) / scale,
            height: f64::from(physical.height) / scale,
        },
        monitor_work_area(window),
    );
    if let Some(cell) = SIZE_TX.get() {
        if let Ok(guard) = cell.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(size);
            }
        }
    }
}

/// 启动后台写入线程：连续收到尺寸时只保留最后一个，安静 300ms 后写盘。
pub fn start_saver(app: &AppHandle) {
    let (tx, rx) = mpsc::channel::<WindowSize>();
    let cell = SIZE_TX.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(tx);
    let app = app.clone();
    std::thread::spawn(move || {
        while let Ok(mut size) = rx.recv() {
            loop {
                match rx.recv_timeout(DEBOUNCE) {
                    Ok(next) => size = next,
                    Err(RecvTimeoutError::Timeout) => {
                        save(&app, size);
                        break;
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        save(&app, size);
                        return;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_clamps_to_minimum() {
        let size = sanitize(WindowSize { width: 400.0, height: 300.0 }, None);
        assert_eq!(size, WindowSize { width: 920.0, height: 620.0 });
    }

    #[test]
    fn sanitize_limits_to_monitor_work_area() {
        let size = sanitize(WindowSize { width: 2400.0, height: 1600.0 }, Some((1900.0, 1000.0)));
        assert_eq!(size, WindowSize { width: 1900.0, height: 1000.0 });
    }

    #[test]
    fn sanitize_never_exceeds_absolute_maximum() {
        let size = sanitize(WindowSize { width: 9000.0, height: 8000.0 }, None);
        assert_eq!(size, WindowSize { width: 5000.0, height: 4000.0 });
    }

    #[test]
    fn sanitize_keeps_valid_size() {
        let size = sanitize(WindowSize { width: 1280.0, height: 840.0 }, Some((1900.0, 1000.0)));
        assert_eq!(size, WindowSize { width: 1280.0, height: 840.0 });
    }
}
