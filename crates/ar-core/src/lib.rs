//! AgentsRouter 核心。
//!
//! 本 crate 不依赖 Tauri，可以脱离界面做端到端测试。模块按职责划分：
//!
//! - [`ir`]：三种协议共用的统一表示
//! - `protocol`：各协议的入口 / 出口适配器
//! - `routing`：模型名解析、会话粘性
//! - `health` / `classify`：失败分类与健康状态
//! - `failover`：多目标尝试与提交边界
//! - `upstream` / `discovery`：厂商客户端、代理、模型列表
//! - `gateway`：本地出口服务
//! - `config` / `store`：配置模型与持久化
//! - `service`：把以上组装成一个可启停的服务

pub mod classify;
pub mod config;
pub mod discovery;
pub mod failover;
pub mod failure;
pub mod gateway;
pub mod health;
pub mod ir;
pub mod live;
pub mod logs;
pub mod model_catalog;
pub mod presets;
pub mod protocol;
pub mod redact;
pub mod routing;
pub mod runlog;
pub mod service;
pub mod session;
pub mod snapshot;
pub mod stats;
pub mod store;
pub mod upstream;
pub mod upstream_id;

/// 核心 crate 的统一错误类型。
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// 输入不合法。
    #[error("{0}")]
    Invalid(String),
    /// 预期之外的状态。
    #[error("{0}")]
    State(String),
    /// 内部不变量被破坏，属于程序缺陷。
    #[error("内部错误: {0}")]
    Internal(String),
}

/// 核心 crate 的结果类型。
pub type CoreResult<T> = Result<T, CoreError>;
