//! 传输层：在 `reqwest` 之上补齐首字节、空闲与总超时，流式分块读取，
//! 并把连接、超时、TLS、断连等错误归一成 [`TransportError`]。

use std::pin::Pin;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures::StreamExt;

use crate::config::Timeouts as ConfigTimeouts;

/// 传输错误的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportErrorKind {
    /// 无法建立连接（包括代理连不上）。
    Connect,
    /// TLS 握手或证书错误。
    Tls,
    /// 首字节超时：从发出请求到收到响应头超出上限。
    FirstByteTimeout,
    /// 空闲超时：流式响应两段数据之间超出上限。
    IdleTimeout,
    /// 总超时：整个请求超出上限。
    TotalTimeout,
    /// 上游连接中途断开。
    Reset,
    /// 其他错误。
    Other,
}

/// 归一后的传输错误。
#[derive(Debug, Clone, thiserror::Error)]
#[error("{kind:?}{via}{detail}", via = if *.via_proxy { "（经代理）" } else { "" })]
pub struct TransportError {
    /// 种类。
    pub kind: TransportErrorKind,
    /// 是否经代理发出。
    pub via_proxy: bool,
    /// 细节（已脱敏的文本）。
    pub detail: String,
}

impl TransportError {
    /// 构造错误。
    pub fn new(kind: TransportErrorKind, via_proxy: bool, detail: impl Into<String>) -> Self {
        Self { kind, via_proxy, detail: detail.into() }
    }

    /// 是否是超时类错误。
    pub fn is_timeout(&self) -> bool {
        matches!(
            self.kind,
            TransportErrorKind::FirstByteTimeout
                | TransportErrorKind::IdleTimeout
                | TransportErrorKind::TotalTimeout
        )
    }

    /// 是否是连接失败。
    pub fn is_connect(&self) -> bool {
        self.kind == TransportErrorKind::Connect
    }
}

/// 一次请求的三层超时。
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    /// 首字节超时：发出请求到收到响应头。
    pub first_byte: Duration,
    /// 空闲超时：两段数据之间的最长等待，只对流式有意义。
    pub idle: Duration,
    /// 总超时；`None` 表示不限制。
    pub total: Option<Duration>,
}

impl Timeouts {
    /// 由配置里的毫秒值构造。
    pub fn from_config(config: &ConfigTimeouts) -> Self {
        Self {
            first_byte: Duration::from_millis(config.first_byte_ms),
            idle: Duration::from_millis(config.idle_ms),
            total: config.total_ms.map(Duration::from_millis),
        }
    }

    /// 短超时，测试用。
    pub fn for_test(first_byte_ms: u64, idle_ms: u64, total_ms: Option<u64>) -> Self {
        Self {
            first_byte: Duration::from_millis(first_byte_ms),
            idle: Duration::from_millis(idle_ms),
            total: total_ms.map(Duration::from_millis),
        }
    }
}

impl Default for Timeouts {
    fn default() -> Self {
        Self::from_config(&ConfigTimeouts::default())
    }
}

/// 上游响应：状态、头部与可按块读取的响应体。
pub struct TransportResponse {
    /// HTTP 状态码。
    pub status: u16,
    /// 响应头。
    pub headers: http::HeaderMap,
    /// 响应体。
    pub body: TransportBody,
    /// 是否经代理。
    pub via_proxy: bool,
}

impl TransportResponse {
    /// 读取整个响应体；超过 `limit` 字节时报错。
    pub async fn read_to_end(self, limit: usize) -> Result<Vec<u8>, TransportError> {
        self.body.read_to_end(limit).await
    }
}

/// 按块读取的响应体。
pub struct TransportBody {
    stream: Pin<Box<dyn futures::Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    idle: Duration,
    /// 最近一次收到数据的时刻；空闲超时按它计算，反复调用 `next` 也不会重置计时。
    last_activity: Instant,
    total_deadline: Option<Instant>,
    done: bool,
    via_proxy: bool,
}

impl TransportBody {
    /// 读下一段数据；流正常结束时返回 `None`。
    pub async fn next(&mut self) -> Option<Result<Bytes, TransportError>> {
        if self.done {
            return None;
        }
        let now = Instant::now();
        let idle_remaining =
            self.idle.saturating_sub(now.saturating_duration_since(self.last_activity));
        let total_remaining =
            self.total_deadline.map(|deadline| deadline.saturating_duration_since(now));
        if total_remaining.is_some_and(|remaining| remaining.is_zero()) {
            self.done = true;
            return Some(Err(TransportError::new(
                TransportErrorKind::TotalTimeout,
                self.via_proxy,
                "超过总超时",
            )));
        }
        if idle_remaining.is_zero() {
            self.done = true;
            return Some(Err(TransportError::new(
                TransportErrorKind::IdleTimeout,
                self.via_proxy,
                "等待上游数据超时",
            )));
        }
        let wait = match total_remaining {
            Some(remaining) => idle_remaining.min(remaining),
            None => idle_remaining,
        };
        match tokio::time::timeout(wait, self.stream.next()).await {
            Ok(Some(Ok(bytes))) => {
                self.last_activity = Instant::now();
                Some(Ok(bytes))
            }
            Ok(Some(Err(error))) => {
                self.done = true;
                Some(Err(normalize_error(&error, self.via_proxy)))
            }
            Ok(None) => {
                self.done = true;
                None
            }
            Err(_) => {
                self.done = true;
                let kind = if self.total_deadline.is_some_and(|deadline| Instant::now() >= deadline)
                {
                    TransportErrorKind::TotalTimeout
                } else {
                    TransportErrorKind::IdleTimeout
                };
                Some(Err(TransportError::new(kind, self.via_proxy, "等待上游数据超时")))
            }
        }
    }

    /// 读完整个响应体，超过 `limit` 字节报错。
    pub async fn read_to_end(mut self, limit: usize) -> Result<Vec<u8>, TransportError> {
        let mut out = Vec::new();
        while let Some(chunk) = self.next().await {
            let chunk = chunk?;
            if out.len() + chunk.len() > limit {
                return Err(TransportError::new(
                    TransportErrorKind::Other,
                    self.via_proxy,
                    "响应体超过大小上限",
                ));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }
}

/// 发出请求，等待响应头（首字节超时），返回可按块读取的响应。
pub async fn send(
    request: reqwest::RequestBuilder,
    timeouts: &Timeouts,
    via_proxy: bool,
) -> Result<TransportResponse, TransportError> {
    let started = Instant::now();
    let total_deadline = timeouts.total.map(|total| started + total);
    let first_wait = match total_deadline {
        Some(deadline) => timeouts.first_byte.min(deadline.saturating_duration_since(started)),
        None => timeouts.first_byte,
    };
    let response = match tokio::time::timeout(first_wait, request.send()).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => return Err(normalize_error(&error, via_proxy)),
        Err(_) => {
            let kind = if total_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                TransportErrorKind::TotalTimeout
            } else {
                TransportErrorKind::FirstByteTimeout
            };
            return Err(TransportError::new(
                kind,
                via_proxy,
                format!("等待上游响应头超过 {} 毫秒", timeouts.first_byte.as_millis()),
            ));
        }
    };
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let stream = response.bytes_stream();
    Ok(TransportResponse {
        status,
        headers,
        body: TransportBody {
            stream: Box::pin(stream),
            idle: timeouts.idle,
            last_activity: Instant::now(),
            total_deadline,
            done: false,
            via_proxy,
        },
        via_proxy,
    })
}

/// 把 `reqwest` 的错误归一成 [`TransportError`]。
pub fn normalize_error(error: &reqwest::Error, via_proxy: bool) -> TransportError {
    let mut detail = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        detail.push_str(": ");
        detail.push_str(&cause.to_string());
        source = cause.source();
    }
    let lower = detail.to_ascii_lowercase();
    let proxy_hint = via_proxy || lower.contains("proxy") || lower.contains("socks");
    let is_tls = lower.contains("certificate")
        || lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("handshake")
        || lower.contains("invalid peer")
        || lower.contains("corrupt message")
        || lower.contains("invalidcontenttype");
    let kind = if error.is_connect() {
        if is_tls {
            TransportErrorKind::Tls
        } else {
            TransportErrorKind::Connect
        }
    } else if error.is_timeout() {
        TransportErrorKind::Connect
    } else if is_tls {
        TransportErrorKind::Tls
    } else if error.is_body() || error.is_decode() {
        TransportErrorKind::Reset
    } else {
        TransportErrorKind::Other
    };
    TransportError::new(kind, proxy_hint, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeouts_convert_from_config_ms() {
        let config = ConfigTimeouts { first_byte_ms: 90_000, idle_ms: 300_000, total_ms: None };
        let timeouts = Timeouts::from_config(&config);
        assert_eq!(timeouts.first_byte, Duration::from_secs(90));
        assert_eq!(timeouts.idle, Duration::from_secs(300));
        assert_eq!(timeouts.total, None);
        let with_total = Timeouts::from_config(&ConfigTimeouts { total_ms: Some(1_000), ..config });
        assert_eq!(with_total.total, Some(Duration::from_secs(1)));
    }

    #[test]
    fn error_predicates() {
        let timeout = TransportError::new(TransportErrorKind::IdleTimeout, false, "x");
        assert!(timeout.is_timeout());
        assert!(!timeout.is_connect());
        let connect = TransportError::new(TransportErrorKind::Connect, true, "x");
        assert!(connect.is_connect());
        assert!(!connect.is_timeout());
        assert!(connect.to_string().contains("经代理"));
    }
}
