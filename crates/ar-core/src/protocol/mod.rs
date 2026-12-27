//! 协议层：三种协议的公共定义与 SSE 工具。
//!
//! 每种协议一个子模块，内部再分两侧：
//!
//! - **客户端侧**（入口）：把客户端请求解析成统一表示（[`crate::ir::ChatRequest`]），
//!   把统一事件写成客户端期望的响应或流。
//! - **上游侧**（出口）：把统一表示写成厂商请求，把厂商的响应或流解析成统一事件。
//!
//! 同协议不经过这里，走 `passthrough` 的定点编辑。

pub mod chat_completions;
pub mod common;
pub mod convert;
pub mod messages;
pub mod passthrough;
pub mod responses;
pub mod sse;

use std::fmt;

pub use sse::{SseEvent, SseParser};

/// 三种支持的协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// OpenAI Chat Completions。
    ChatCompletions,
    /// OpenAI Responses。
    Responses,
    /// Anthropic Messages。
    Messages,
}

impl Protocol {
    /// 全部协议，顺序固定。
    pub const ALL: [Protocol; 3] =
        [Protocol::ChatCompletions, Protocol::Responses, Protocol::Messages];

    /// 端点路径（含 `/v1`），本地出口服务的路由用。
    pub fn endpoint_path(self) -> &'static str {
        match self {
            self::Protocol::ChatCompletions => "/v1/chat/completions",
            self::Protocol::Responses => "/v1/responses",
            self::Protocol::Messages => "/v1/messages",
        }
    }

    /// 端点最后一段，用于路径匹配。
    pub fn endpoint_name(self) -> &'static str {
        match self {
            self::Protocol::ChatCompletions => "chat/completions",
            self::Protocol::Responses => "responses",
            self::Protocol::Messages => "messages",
        }
    }

    /// 相对地址（不含 `/v1`），拼到规范化后的厂商地址后面。
    pub fn relative_path(self) -> &'static str {
        self.endpoint_name()
    }

    /// 写进界面和日志的中文名。
    pub fn label(self) -> &'static str {
        match self {
            self::Protocol::ChatCompletions => "Chat Completions",
            self::Protocol::Responses => "Responses",
            self::Protocol::Messages => "Messages",
        }
    }

    /// 由端点路径识别协议；接受任意前缀，但必须以 `/v1/<端点>` 结尾。
    pub fn from_path(path: &str) -> Option<Self> {
        // 后缀自带开头的斜杠，所以 `/xv1/messages` 这类不会误匹配。
        Self::ALL
            .into_iter()
            .find(|protocol| path.ends_with(&format!("/v1/{}", protocol.endpoint_name())))
    }

    /// 稳定的标识符，用于序列化与配置。
    pub fn as_str(self) -> &'static str {
        match self {
            self::Protocol::ChatCompletions => "chat_completions",
            self::Protocol::Responses => "responses",
            self::Protocol::Messages => "messages",
        }
    }

    /// 由标识符解析。
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|protocol| protocol.as_str() == value)
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// 读取上游内容时的错误。
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// 内容不符合协议。
    #[error("{protocol} 响应不符合协议: {reason}")]
    Malformed {
        /// 哪种协议。
        protocol: Protocol,
        /// 原因。
        reason: String,
    },
    /// 上游在流里明确报错（例如 Anthropic 的 `error` 事件、Responses 的 `response.failed`）。
    #[error("上游在流中报错: {message}")]
    UpstreamStreamError {
        /// 上游给的错误类型（可能为空）。
        kind: String,
        /// 上游给的错误说明。
        message: String,
        /// 原始事件数据，供失败分类使用。
        raw: serde_json::Value,
    },
}

impl ReadError {
    /// 构造"不符合协议"错误。
    pub fn malformed(protocol: Protocol, reason: impl Into<String>) -> Self {
        Self::Malformed { protocol, reason: reason.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_roundtrip() {
        for protocol in Protocol::ALL {
            assert_eq!(Protocol::parse(protocol.as_str()), Some(protocol));
            assert_eq!(Protocol::from_path(protocol.endpoint_path()), Some(protocol));
        }
    }

    #[test]
    fn path_matching_accepts_prefixes_but_not_subpaths() {
        assert_eq!(Protocol::from_path("/v1/messages"), Some(Protocol::Messages));
        assert_eq!(Protocol::from_path("/api/v1/messages"), Some(Protocol::Messages));
        assert_eq!(Protocol::from_path("/openai/v1/responses"), Some(Protocol::Responses));
        assert_eq!(Protocol::from_path("/v1/messages/count_tokens"), None);
        assert_eq!(Protocol::from_path("/v1/messages2"), None);
        assert_eq!(Protocol::from_path("/xv1/messages"), None);
    }
}
