//! 运行日志：`tracing` 写按天滚动的文件，按级别过滤。
//!
//! 只记录运行事件（请求成功、切换、上游失败原因等），不记录密钥、完整的请求体
//! 或响应体；错误信息在写日志前已由 [`crate::redact::Redactor`] 脱敏。

use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

/// 运行日志文件的前缀（按天滚动，实际文件名形如 `agents-router.log.2026-12-26`）。
pub const LOG_FILE_PREFIX: &str = "agents-router.log";

/// 运行日志的守卫：持有它期间日志正常落盘，丢弃时把缓冲刷完。
pub struct RunLogGuard {
    _guard: WorkerGuard,
    dir: PathBuf,
}

impl RunLogGuard {
    /// 日志所在目录。
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// 在 `dir` 下初始化运行日志。
///
/// `level` 是过滤级别（如 `info`、`debug` 或完整的 `tracing` 过滤表达式）。
/// 全局订阅者只能设置一次；重复调用时本次返回的守卫不接管已设置的订阅者。
pub fn init_run_logs(dir: &Path, level: &str) -> std::io::Result<RunLogGuard> {
    std::fs::create_dir_all(dir)?;
    let appender = tracing_appender::rolling::daily(dir, LOG_FILE_PREFIX);
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .try_init();
    Ok(RunLogGuard { _guard: guard, dir: dir.to_path_buf() })
}
