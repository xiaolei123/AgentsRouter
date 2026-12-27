//! 失败分类：以错误体为主、状态码兜底的数据驱动规则表。
//!
//! 输入是上游的一次失败：HTTP 状态、响应头（`Retry-After`）、响应体文本（或流内
//! 错误事件、传输层错误）。求值按固定顺序进行，首个命中的规则生效：
//!
//! | 顺序 | 类别 | 主要依据 | 冷却范围 | 冷却时长 |
//! | --- | --- | --- | --- | --- |
//! | 1 | 额度耗尽 | 402、`insufficient_quota`、余额不足类文本 | 厂商 | 30 分钟 |
//! | 2 | 地区受限 | `unsupported_country_region_territory` 等 | 厂商端点 | 60 秒 |
//! | 3 | 凭据失效 | 401、`invalid_api_key`、`API key not valid` 等 | 厂商 | 30 分钟 |
//! | 4 | 模型不可用 | `model_not_found`、`DeploymentNotFound`、模型不存在 | 端点上的模型 | 10 分钟 |
//! | 5 | 限流 | 剩余的 429、`rate_limit_exceeded` 等 | 厂商端点 | `Retry-After`（≤10 分钟）或 60 秒 |
//! | 6 | 请求本身的问题 | 其余 400/413/415/422、上下文超长、内容策略 | 不冷却，不切换 | — |
//! | 7 | 瞬时故障 | 5xx、超时、连接失败、`overloaded_error` | 厂商端点 | 20 秒（另有熔断） |
//! | 8 | 未识别 | 以上都不命中的 4xx（例如 HTML 404） | 厂商端点 | 20 秒 |
//!
//! "错误体优先"的要点：同样的故障在不同厂商的状态码不同（400 既可能是密钥无效
//! 也可能是余额不足或上下文超长），所以携带明确错误码或文本的信号先于状态码判断。

use std::time::Duration;

use serde_json::Value;

use crate::failure::FailureClass;
use crate::protocol::Protocol;
use crate::upstream::transport::{TransportError, TransportErrorKind};

/// 错误信号：一次失败里可以拿到的全部信息。
#[derive(Debug, Clone, Default)]
pub struct ErrorSignal {
    /// HTTP 状态码；流内错误与传输错误没有。
    pub status: Option<u16>,
    /// `Retry-After` 头（秒）。
    pub retry_after: Option<Duration>,
    /// 响应体文本（JSON 或 HTML），已截断到合理长度。
    pub body: String,
    /// 流内错误事件的类型（如果有）。
    pub stream_kind: Option<String>,
    /// 流内错误事件的消息（如果有）。
    pub stream_message: Option<String>,
    /// 传输层错误（连接、超时、TLS 等）。
    pub transport: Option<TransportErrorKind>,
}

impl ErrorSignal {
    /// 由 HTTP 响应构造。
    pub fn from_http(status: u16, retry_after: Option<Duration>, body: impl Into<String>) -> Self {
        Self { status: Some(status), retry_after, body: body.into(), ..Self::default() }
    }

    /// 由流内错误事件构造。
    pub fn from_stream(kind: &str, message: &str, raw: &Value) -> Self {
        Self {
            status: None,
            retry_after: None,
            body: raw.to_string(),
            stream_kind: Some(kind.to_owned()),
            stream_message: Some(message.to_owned()),
            transport: None,
        }
    }

    /// 由传输层错误构造。
    pub fn from_transport(error: &TransportError) -> Self {
        Self { transport: Some(error.kind), body: error.detail.clone(), ..Self::default() }
    }
}

/// 分类结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    /// 类别。
    pub class: FailureClass,
    /// 上游状态码（有的话）。
    pub status: Option<u16>,
    /// 上游的 `Retry-After`（限流时用）。
    pub retry_after: Option<Duration>,
    /// 给用户看的错误说明（从错误体里提取，已截断）。
    pub message: String,
    /// 上游的错误码或类型（日志用）。
    pub error_code: Option<String>,
    /// 上游指出被拒绝的参数名（参数修正重试用）。
    pub rejected_param: Option<String>,
    /// 错误明确表示是取值不合法（这类不重试）。
    pub invalid_value: bool,
}

impl Classification {
    /// 是否应该切换到下一个目标。
    pub fn should_switch(&self) -> bool {
        self.class.should_switch()
    }

    /// 是否值得做一次"去掉被拒参数"的重试。
    pub fn can_fix_param(&self) -> bool {
        self.class == FailureClass::RequestFault
            && self.rejected_param.is_some()
            && !self.invalid_value
    }
}

/// 可选参数白名单：只有这些参数被上游明确拒绝时才做去掉重试。
pub const FIXABLE_PARAMS: &[&str] = &[
    "temperature",
    "top_p",
    "top_k",
    "seed",
    "stop",
    "stop_sequences",
    "parallel_tool_calls",
    "stream_options",
    "reasoning_effort",
    "reasoning",
    "thinking",
    "enable_thinking",
    "response_format",
    "text",
    "metadata",
    "service_tier",
    "prediction",
    "logprobs",
    "top_logprobs",
    "frequency_penalty",
    "presence_penalty",
    "max_completion_tokens",
    "max_output_tokens",
    "output_config",
    "output_format",
    "effort",
    "user",
    "store",
    "include",
];

/// 从错误体里提取出的结构化信息。
#[derive(Debug, Default)]
struct ErrorFields {
    code: Option<String>,
    message: Option<String>,
    param: Option<String>,
    haystack: String,
}

/// 解析错误体（JSON 错误对象或纯文本 / HTML）。
fn extract_fields(signal: &ErrorSignal) -> ErrorFields {
    let mut fields = ErrorFields::default();
    let mut pieces: Vec<String> = Vec::new();
    if let Some(kind) = &signal.stream_kind {
        pieces.push(kind.clone());
    }
    if let Some(message) = &signal.stream_message {
        pieces.push(message.clone());
    }
    if !signal.body.trim().is_empty() {
        if let Ok(value) = serde_json::from_str::<Value>(signal.body.trim()) {
            collect_json(&value, &mut fields, &mut pieces, 0);
        } else {
            let text: String = signal.body.chars().take(4096).collect();
            pieces.push(text);
        }
        // 原始响应体里的标识性文本也放进搜索范围（HTML 里的错误码等）。
        let raw: String = signal.body.chars().take(4096).collect();
        pieces.push(raw);
    }
    if let Some(code) = &fields.code {
        pieces.push(code.clone());
    }
    fields.haystack = pieces.join("\n").to_ascii_lowercase();
    fields
}

/// 递归收集 JSON 里的 code / type / message / param。
fn collect_json(value: &Value, fields: &mut ErrorFields, pieces: &mut Vec<String>, depth: usize) {
    if depth > 4 {
        return;
    }
    match value {
        Value::Object(map) => {
            for key in ["message", "error_message", "msg", "detail"] {
                if let Some(text) = map.get(key).and_then(Value::as_str) {
                    if fields.message.is_none() {
                        fields.message = Some(text.to_owned());
                    }
                    pieces.push(text.to_owned());
                }
            }
            // 同一层里 code 比 type 具体；更深层的错误对象比根层具体。
            let mut local_code: Option<&str> = None;
            let mut local_type: Option<&str> = None;
            for key in ["code", "error_code", "type", "error_type", "status", "reason"] {
                if let Some(text) = map.get(key).and_then(Value::as_str) {
                    match key {
                        "code" | "error_code" => {
                            if local_code.is_none() {
                                local_code = Some(text);
                            }
                        }
                        "status" => {}
                        _ => {
                            if local_type.is_none() {
                                local_type = Some(text);
                            }
                        }
                    }
                    pieces.push(text.to_owned());
                }
            }
            if let Some(code) = local_code.or(local_type) {
                if fields.code.is_none() || depth > 0 {
                    fields.code = Some(code.to_owned());
                }
            }
            if fields.param.is_none() {
                if let Some(param) = map.get("param").and_then(Value::as_str) {
                    fields.param = Some(param.to_owned());
                }
            }
            for key in ["error", "errors", "details", "detail", "data", "response"] {
                if let Some(child) = map.get(key) {
                    collect_json(child, fields, pieces, depth + 1);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_json(item, fields, pieces, depth + 1);
            }
        }
        Value::String(text) => {
            pieces.push(text.clone());
            if fields.message.is_none() && depth > 0 && text.len() <= 500 {
                // 例如 {"error": "message text"}
                fields.message = Some(text.clone());
            }
        }
        _ => {}
    }
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// 以词边界判断  是否出现在文本里（前后不是字母数字下划线）。
fn contains_token(haystack: &str, token: &str) -> bool {
    let boundary = |c: Option<char>| c.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(token) {
        let abs = start + pos;
        let before = haystack[..abs].chars().next_back();
        let after = haystack[abs + token.len()..].chars().next();
        if boundary(before) && boundary(after) {
            return true;
        }
        start = abs + token.len();
    }
    false
}

/// 各类别的文本 / 错误码特征（小写）。
const QUOTA_SIGNS: &[&str] = &[
    "insufficient_quota",
    "insufficient_balance",
    "insufficient balance",
    "insufficient_funds",
    "credit balance is too low",
    "balance too low",
    "exceeded your current quota",
    "quota exceeded",
    "quota_exceeded",
    "billing_hard_limit_reached",
    "billing_not_active",
    "余额不足",
    "欠费",
    "账户余额",
    "quota exhausted",
];

const REGION_SIGNS: &[&str] = &[
    "unsupported_country_region_territory",
    "unsupported_country",
    "user location is not supported",
    "not available in your region",
    "not available in your country",
    "region not supported",
    "country, region, or territory not supported",
    "unsupported region",
    "地区不支持",
    "地区受限",
];

const CREDENTIAL_CODES: &[&str] = &[
    "invalid_api_key",
    "invalid_api_key_expired",
    "authentication_error",
    "invalid_token",
    "api_key_invalid",
    "invalid_x_api_key",
    "unauthorized",
    "invalid_authentication",
    "invalid_credentials",
    "authentication_failed",
];

const CREDENTIAL_PHRASES: &[&str] = &[
    "api key not valid",
    "api key expired",
    "api key is invalid",
    "api key is not valid",
    "api key invalid",
    "invalid api key",
    "incorrect api key",
    "invalid x-api-key",
    "invalid authentication",
    "wrong api key",
    "api key 无效",
    "密钥无效",
    "令牌无效",
    "令牌已过期",
];

const MODEL_CODES: &[&str] = &[
    "model_not_found",
    "deploymentnotfound",
    "unknown_model",
    "model_not_exist",
    "model_not_available",
    "modelnotfound",
    "unsupported_model",
    "invalid_model",
];

const MODEL_PHRASES: &[&str] = &[
    "model not found",
    "does not exist",
    "no such model",
    "unknown model",
    "model does not exist",
    "model is not available",
    "model not available",
    "模型不存在",
    "不支持该模型",
];

const RATE_LIMIT_SIGNS: &[&str] = &[
    "rate_limit_exceeded",
    "rate_limit_error",
    "rate limit",
    "ratelimit",
    "too many requests",
    "throttled",
    "throttling",
    "requests per minute",
    "tokens per minute",
    "tpm limit",
    "rpm limit",
];

const TRANSIENT_SIGNS: &[&str] = &[
    "overloaded_error",
    "overloaded",
    "server_error",
    "api_error",
    "internal error",
    "internal_error",
    "service unavailable",
    "temporarily unavailable",
    "try again later",
    "bad gateway",
    "gateway timeout",
];

const CONTEXT_FAULT_SIGNS: &[&str] = &[
    "context_length_exceeded",
    "context length",
    "maximum context length",
    "context window",
    "prompt is too long",
    "input is too long",
    "too many tokens",
    "reduce the length of the messages",
    "exceeds the maximum",
    "上下文长度",
    "超出上下文",
];

const CONTENT_POLICY_SIGNS: &[&str] = &[
    "content_policy_violation",
    "content_policy",
    "content policy",
    "content_filter",
    "content management policy",
    "safety",
    "policy violation",
    "blocked by",
    "内容审核",
    "违规",
];

const PARAM_REJECT_PHRASES: &[&str] = &[
    "unsupported parameter",
    "unknown parameter",
    "unrecognized request argument",
    "unexpected keyword argument",
    "extra inputs are not permitted",
    "extra_forbidden",
    "not supported",
    "is not supported",
    "is unsupported",
    "does not support",
    "unsupported value",
    "invalid parameter",
    "unrecognized field",
    "unknown field",
    "unexpected field",
];

const INVALID_VALUE_PHRASES: &[&str] = &[
    "invalid value",
    "invalid_value",
    "must be",
    "must not be",
    "should be",
    "out of range",
    "not in range",
    "expected one of",
    "greater than",
    "less than",
    "at least",
    "at most",
    "取值范围",
    "不合法",
];

/// 读 `Retry-After` 头的值：秒数或 HTTP 日期都接受；解析不了返回 `None`。
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    if let Ok(seconds) = value.parse::<f64>() {
        if seconds.is_finite() && seconds >= 0.0 {
            return Some(Duration::from_secs_f64(seconds));
        }
    }
    // HTTP 日期：几天内都按 60 秒处理，避免引入日历解析依赖。
    if value.to_ascii_lowercase().contains("gmt") {
        return Some(Duration::from_secs(60));
    }
    None
}

/// 从错误体里找被明确拒绝的可选参数名。
fn detect_rejected_param(param: Option<&str>, haystack: &str) -> Option<String> {
    // 明确指出是取值不合法的不算参数拒绝。
    if contains_any(haystack, INVALID_VALUE_PHRASES) {
        return None;
    }
    let normalize = |name: &str| -> Option<String> {
        let lower = name.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        // 嵌套参数（例如 `temperature[0]`、`stream_options.include_usage`）取顶层名。
        let root = lower.split(['.', '[', '/']).next().unwrap_or(&lower).to_owned();
        FIXABLE_PARAMS.contains(&root.as_str()).then_some(root)
    };
    if let Some(param) = param.and_then(normalize) {
        return Some(param);
    }
    // 从文本里找白名单里的参数名，要求同时出现拒绝类短语。
    if contains_any(haystack, PARAM_REJECT_PHRASES) || haystack.contains("unknown") {
        for candidate in FIXABLE_PARAMS {
            if contains_token(haystack, candidate) {
                return Some((*candidate).to_owned());
            }
        }
    }
    None
}

/// 对一次失败求值。
pub fn classify(signal: &ErrorSignal) -> Classification {
    let fields = extract_fields(signal);
    let haystack = fields.haystack.as_str();
    let message = fields
        .message
        .clone()
        .unwrap_or_else(|| signal.body.chars().take(300).collect::<String>().trim().to_owned());
    let message = if message.is_empty() {
        default_message(signal)
    } else {
        message.chars().take(500).collect()
    };
    let status = signal.status;

    let make = |class: FailureClass, retry_after: Option<Duration>| Classification {
        class,
        status,
        retry_after,
        message: message.clone(),
        error_code: fields.code.clone(),
        rejected_param: None,
        invalid_value: false,
    };

    // 传输层错误：全部算瞬时故障。
    if let Some(kind) = signal.transport {
        let class = match kind {
            TransportErrorKind::FirstByteTimeout
            | TransportErrorKind::IdleTimeout
            | TransportErrorKind::TotalTimeout
            | TransportErrorKind::Connect
            | TransportErrorKind::Reset
            | TransportErrorKind::Tls
            | TransportErrorKind::Other => FailureClass::Transient,
        };
        let mut result = make(class, None);
        if result.message.is_empty() {
            result.message = "上游连接失败".to_owned();
        }
        return result;
    }

    // ---- 错误体里的明确信号（与状态码无关）----
    if contains_any(haystack, QUOTA_SIGNS) {
        return make(FailureClass::Quota, None);
    }
    if contains_any(haystack, REGION_SIGNS) {
        return make(FailureClass::RegionBlocked, None);
    }
    let code_lower = fields.code.as_deref().unwrap_or_default().to_ascii_lowercase();
    if CREDENTIAL_CODES.contains(&code_lower.as_str()) || contains_any(haystack, CREDENTIAL_PHRASES)
    {
        return make(FailureClass::Credential, None);
    }
    if MODEL_CODES.contains(&code_lower.as_str())
        || contains_any(haystack, MODEL_PHRASES)
        || (haystack.contains("not_found_error") && haystack.contains("model"))
    {
        return make(FailureClass::ModelUnavailable, None);
    }
    // 上下文超长、内容策略明确属于请求本身的问题，优先于限流 / 瞬时判断。
    if contains_any(haystack, CONTEXT_FAULT_SIGNS) || contains_any(haystack, CONTENT_POLICY_SIGNS) {
        return request_fault(make, &fields, haystack);
    }
    if contains_any(haystack, RATE_LIMIT_SIGNS) {
        return make(FailureClass::RateLimit, signal.retry_after);
    }
    if contains_any(haystack, TRANSIENT_SIGNS) {
        return make(FailureClass::Transient, None);
    }

    // ---- 状态码兜底 ----
    match status {
        Some(401) => make(FailureClass::Credential, None),
        Some(402) => make(FailureClass::Quota, None),
        // 没有任何其他特征的 403 视为凭据失效（地区、权限等已由上面的信号分流）。
        Some(403) => make(FailureClass::Credential, None),
        Some(429) => make(FailureClass::RateLimit, signal.retry_after),
        Some(400) | Some(413) | Some(415) | Some(422) => request_fault(make, &fields, haystack),
        Some(408) => make(FailureClass::Transient, None),
        Some(500..=599) => make(FailureClass::Transient, None),
        // 404 及其他 4xx 且无可识别信号（常见于地址写错返回的 HTML）→ 未识别。
        _ => make(FailureClass::Unknown, None),
    }
}

fn request_fault(
    make: impl Fn(FailureClass, Option<Duration>) -> Classification,
    fields: &ErrorFields,
    haystack: &str,
) -> Classification {
    let mut result = make(FailureClass::RequestFault, None);
    result.rejected_param = detect_rejected_param(fields.param.as_deref(), haystack);
    result.invalid_value =
        contains_any(haystack, INVALID_VALUE_PHRASES) && result.rejected_param.is_none();
    result
}

fn default_message(signal: &ErrorSignal) -> String {
    if let Some(kind) = signal.transport {
        return match kind {
            TransportErrorKind::FirstByteTimeout
            | TransportErrorKind::IdleTimeout
            | TransportErrorKind::TotalTimeout => "上游超时".to_owned(),
            TransportErrorKind::Connect => "无法连接上游".to_owned(),
            TransportErrorKind::Tls => "上游 TLS 握手失败".to_owned(),
            TransportErrorKind::Reset => "上游连接中断".to_owned(),
            TransportErrorKind::Other => "上游请求失败".to_owned(),
        };
    }
    match signal.status {
        Some(status) => format!("上游返回 HTTP {status}"),
        None => "上游失败".to_owned(),
    }
}

/// 检测 2xx 响应里的错误内容（三种协议各自的"包在成功状态里的错误"）。
///
/// 返回 `Some(ErrorSignal)` 表示这其实是一次失败，需要进入分类；`None` 表示正常。
pub fn detect_2xx_error(protocol: Protocol, body: &Value, raw_text: &str) -> Option<ErrorSignal> {
    match protocol {
        Protocol::ChatCompletions => {
            // Chat：200 且顶层带 error 对象。
            if body.get("error").is_some_and(|error| !error.is_null())
                && body.get("choices").is_none()
            {
                return Some(ErrorSignal {
                    status: Some(200),
                    body: raw_text.to_owned(),
                    ..ErrorSignal::default()
                });
            }
        }
        Protocol::Responses => {
            // Responses：type 为 error，或 status 为 failed / cancelled 且带 error。
            let kind = body.get("type").and_then(Value::as_str);
            let status = body.get("status").and_then(Value::as_str);
            if kind == Some("error")
                || matches!(status, Some("failed") | Some("cancelled"))
                || body.get("error").is_some_and(|error| !error.is_null() && status.is_none())
            {
                return Some(ErrorSignal {
                    status: Some(200),
                    body: raw_text.to_owned(),
                    ..ErrorSignal::default()
                });
            }
        }
        Protocol::Messages => {
            // Messages：非流式的错误响应是 {"type":"error","error":{...}}，通常配 4xx/5xx，
            // 但个别兼容端点会用 200 返回。
            if body.get("type").and_then(Value::as_str) == Some("error") {
                return Some(ErrorSignal {
                    status: Some(200),
                    body: raw_text.to_owned(),
                    ..ErrorSignal::default()
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn http(status: u16, body: Value) -> Classification {
        classify(&ErrorSignal::from_http(status, None, body.to_string()))
    }

    #[test]
    fn credential_from_401_and_400_key_errors() {
        // 规格场景：400 表示密钥无效。
        let result = classify(&ErrorSignal::from_http(
            400,
            None,
            json!({ "error": { "message": "API key not valid. Please pass a valid API key.", "type": "invalid_request_error", "status": "INVALID_ARGUMENT" } }).to_string(),
        ));
        assert_eq!(result.class, FailureClass::Credential);
        assert_eq!(result.status, Some(400));

        let result = http(
            401,
            json!({ "error": { "message": "Incorrect API key provided: sk-***", "type": "invalid_request_error", "code": "invalid_api_key" } }),
        );
        assert_eq!(result.class, FailureClass::Credential);
        assert_eq!(result.error_code.as_deref(), Some("invalid_api_key"));

        let result = http(401, json!({ "error": { "message": "Authentication Error" } }));
        assert_eq!(result.class, FailureClass::Credential);

        // Anthropic：authentication_error。
        let result = http(
            401,
            json!({ "type": "error", "error": { "type": "authentication_error", "message": "invalid x-api-key" } }),
        );
        assert_eq!(result.class, FailureClass::Credential);

        // 裸 403（没有地区 / 模型 / 额度特征）。
        let result = http(403, json!({ "error": { "message": "Forbidden" } }));
        assert_eq!(result.class, FailureClass::Credential);

        // 401 但错误体说余额不足：错误体优先。
        let result = http(401, json!({ "error": { "message": "your credit balance is too low" } }));
        assert_eq!(result.class, FailureClass::Quota);
    }

    #[test]
    fn quota_beats_rate_limit_on_429_and_400() {
        // 规格场景：429 且错误码为 insufficient_quota。
        let result = http(
            429,
            json!({ "error": { "message": "You exceeded your current quota", "type": "insufficient_quota", "code": "insufficient_quota" } }),
        );
        assert_eq!(result.class, FailureClass::Quota);

        // 规格场景：400 表示余额不足（Anthropic 风格）。
        let result = http(
            400,
            json!({ "type": "error", "error": { "type": "invalid_request_error", "message": "Your credit balance is too low to access the Anthropic API." } }),
        );
        assert_eq!(result.class, FailureClass::Quota);

        // 国内厂商：中文"余额不足"、"欠费"。
        assert_eq!(
            http(400, json!({ "error": { "message": "您的账户余额不足，请充值" } })).class,
            FailureClass::Quota
        );
        assert_eq!(
            http(400, json!({ "error": { "message": "账号已欠费" } })).class,
            FailureClass::Quota
        );
        assert_eq!(
            http(403, json!({ "error": { "code": "INSUFFICIENT_BALANCE", "message": "balance" } }))
                .class,
            FailureClass::Quota
        );
    }

    #[test]
    fn plain_rate_limit() {
        // 规格场景：429 且没有欠费或额度相关的错误码与文本。
        let result = classify(&ErrorSignal::from_http(
            429,
            Some(Duration::from_secs(120)),
            json!({ "error": { "message": "Rate limit reached for requests", "type": "requests", "code": "rate_limit_exceeded" } }).to_string(),
        ));
        assert_eq!(result.class, FailureClass::RateLimit);
        assert_eq!(result.retry_after, Some(Duration::from_secs(120)));
        let result = classify(&ErrorSignal::from_http(
            429,
            None,
            json!({ "error": { "message": "Too Many Requests" } }).to_string(),
        ));
        assert_eq!(result.class, FailureClass::RateLimit);
        assert_eq!(result.retry_after, None, "没有等待提示时由健康登记用默认 60 秒");
    }

    #[test]
    fn model_unavailable() {
        let result = http(
            404,
            json!({ "error": { "message": "The model `gpt-9` does not exist", "code": "model_not_found" } }),
        );
        assert_eq!(result.class, FailureClass::ModelUnavailable);
        let result = http(
            404,
            json!({ "error": { "code": "DeploymentNotFound", "message": "The API deployment for this resource does not exist." } }),
        );
        assert_eq!(result.class, FailureClass::ModelUnavailable);
        let result = http(
            400,
            json!({ "type": "error", "error": { "type": "not_found_error", "message": "model: claude-x" } }),
        );
        assert_eq!(result.class, FailureClass::ModelUnavailable);
        let result = http(400, json!({ "error": { "message": "模型不存在" } }));
        assert_eq!(result.class, FailureClass::ModelUnavailable);
    }

    #[test]
    fn region_blocked() {
        let result = http(
            403,
            json!({ "error": { "code": "unsupported_country_region_territory", "message": "Country, region, or territory not supported" } }),
        );
        assert_eq!(result.class, FailureClass::RegionBlocked);
        let result = http(
            400,
            json!({ "error": { "message": "User location is not supported for the API use." } }),
        );
        assert_eq!(result.class, FailureClass::RegionBlocked);
    }

    #[test]
    fn transient_from_5xx_and_overloaded() {
        assert_eq!(
            http(503, json!({ "error": { "message": "Service unavailable" } })).class,
            FailureClass::Transient
        );
        assert_eq!(
            http(500, json!({ "error": { "message": "internal error" } })).class,
            FailureClass::Transient
        );
        assert_eq!(http(529, json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } })).class, FailureClass::Transient);
        assert_eq!(http(502, json!({})).class, FailureClass::Transient);
        // 即使状态码是 400，overloaded 文本也按瞬时故障。
        assert_eq!(
            http(400, json!({ "error": { "type": "overloaded_error", "message": "Overloaded" } }))
                .class,
            FailureClass::Transient
        );
    }

    #[test]
    fn html_404_is_unknown_and_other_4xx_unknown() {
        // 规格场景：上游返回 404 且响应体为 HTML。
        let result = classify(&ErrorSignal::from_http(
            404,
            None,
            "<html><head><title>404 Not Found</title></head><body>nginx</body></html>",
        ));
        assert_eq!(result.class, FailureClass::Unknown);
        assert!(result.message.contains("404 Not Found"), "{}", result.message);
        let result = http(418, json!({ "error": { "message": "I'm a teapot" } }));
        assert_eq!(result.class, FailureClass::Unknown);
        assert_eq!(
            http(405, json!({ "error": { "message": "Method Not Allowed" } })).class,
            FailureClass::Unknown
        );
    }

    #[test]
    fn request_faults_do_not_switch() {
        // 上下文超长。
        let result = http(
            400,
            json!({ "error": { "message": "This model's maximum context length is 128000 tokens. However, your messages resulted in 150000 tokens.", "code": "context_length_exceeded" } }),
        );
        assert_eq!(result.class, FailureClass::RequestFault);
        assert!(!result.should_switch());
        assert!(!result.can_fix_param());

        // 内容被拒绝。
        let result = http(
            400,
            json!({ "error": { "message": "Your request was rejected as a result of our safety system.", "type": "content_policy_violation" } }),
        );
        assert_eq!(result.class, FailureClass::RequestFault);

        // JSON 非法。
        let result = http(
            400,
            json!({ "error": { "message": "We could not parse the JSON body of your request.", "type": "invalid_request_error" } }),
        );
        assert_eq!(result.class, FailureClass::RequestFault);
        assert_eq!(
            http(413, json!({ "error": { "message": "Request too large" } })).class,
            FailureClass::RequestFault
        );
        assert_eq!(
            http(422, json!({ "error": { "message": "Unprocessable entity" } })).class,
            FailureClass::RequestFault
        );
    }

    #[test]
    fn rejected_optional_param_is_detected_but_invalid_value_is_not() {
        // 规格场景：上游返回 400 且错误明确指出 temperature 不被支持。
        let result = http(
            400,
            json!({ "error": { "message": "Unsupported parameter: 'temperature' is not supported with this model.", "type": "invalid_request_error", "param": "temperature", "code": "unsupported_parameter" } }),
        );
        assert_eq!(result.class, FailureClass::RequestFault);
        assert_eq!(result.rejected_param.as_deref(), Some("temperature"));
        assert!(result.can_fix_param());
        assert!(!result.invalid_value);

        // 没有 param 字段，从文本也能识别。
        let result = http(
            400,
            json!({ "error": { "message": "Unrecognized request argument supplied: stream_options" } }),
        );
        assert_eq!(result.rejected_param.as_deref(), Some("stream_options"));

        // 推理参数。
        let result = http(
            400,
            json!({ "error": { "message": "thinking: Extra inputs are not permitted", "param": "thinking" } }),
        );
        assert_eq!(result.rejected_param.as_deref(), Some("thinking"));

        // 规格场景：取值不合法不属于此类，不重试。
        let result = http(
            400,
            json!({ "error": { "message": "Invalid value for 'temperature': must be between 0 and 2", "param": "temperature", "code": "invalid_value" } }),
        );
        assert_eq!(result.class, FailureClass::RequestFault);
        assert!(!result.can_fix_param(), "取值不合法不重试: {result:?}");

        // 不在白名单里的参数不重试。
        let result = http(
            400,
            json!({ "error": { "message": "Unsupported parameter: 'messages' is not supported" } }),
        );
        assert_eq!(result.rejected_param, None);
        assert!(!result.can_fix_param());

        // 嵌套参数取顶层名。
        let result = http(
            400,
            json!({ "error": { "message": "unknown field stream_options.include_usage", "param": "stream_options.include_usage" } }),
        );
        assert_eq!(result.rejected_param.as_deref(), Some("stream_options"));
    }

    #[test]
    fn stream_errors_are_classified() {
        let signal = ErrorSignal::from_stream(
            "overloaded_error",
            "Overloaded",
            &json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } }),
        );
        let result = classify(&signal);
        assert_eq!(result.class, FailureClass::Transient);
        assert_eq!(result.status, None);
        assert_eq!(result.message, "Overloaded");

        let signal =
            ErrorSignal::from_stream("rate_limit_error", "Rate limit exceeded", &json!({}));
        assert_eq!(classify(&signal).class, FailureClass::RateLimit);

        let signal = ErrorSignal::from_stream("insufficient_quota", "quota", &json!({}));
        assert_eq!(classify(&signal).class, FailureClass::Quota);

        let signal = ErrorSignal::from_stream(
            "error",
            "slow down",
            &json!({ "error": { "type": "rate_limit_error", "message": "slow down" } }),
        );
        assert_eq!(classify(&signal).class, FailureClass::RateLimit);

        let signal = ErrorSignal::from_stream("server_error", "boom", &json!({}));
        assert_eq!(classify(&signal).class, FailureClass::Transient);

        let signal = ErrorSignal::from_stream(
            "invalid_request_error",
            "context length exceeded",
            &json!({}),
        );
        assert_eq!(classify(&signal).class, FailureClass::RequestFault);
    }

    #[test]
    fn transport_errors_are_transient() {
        for kind in [
            TransportErrorKind::Connect,
            TransportErrorKind::Tls,
            TransportErrorKind::FirstByteTimeout,
            TransportErrorKind::IdleTimeout,
            TransportErrorKind::TotalTimeout,
            TransportErrorKind::Reset,
            TransportErrorKind::Other,
        ] {
            let error = TransportError::new(kind, false, "detail");
            let result = classify(&ErrorSignal::from_transport(&error));
            assert_eq!(result.class, FailureClass::Transient, "{kind:?}");
            assert!(!result.message.is_empty());
        }
    }

    #[test]
    fn detects_errors_wrapped_in_2xx_bodies() {
        let chat = json!({ "error": { "message": "余额不足", "code": "insufficient_balance" } });
        let signal =
            detect_2xx_error(Protocol::ChatCompletions, &chat, &chat.to_string()).expect("应识别");
        assert_eq!(classify(&signal).class, FailureClass::Quota);
        assert!(
            detect_2xx_error(Protocol::ChatCompletions, &json!({ "choices": [] }), "{}").is_none()
        );

        let responses = json!({ "type": "response", "status": "failed", "error": { "code": "server_error", "message": "boom" } });
        let signal = detect_2xx_error(Protocol::Responses, &responses, &responses.to_string())
            .expect("应识别");
        assert_eq!(classify(&signal).class, FailureClass::Transient);
        let ok = json!({ "type": "response", "status": "completed", "output": [] });
        assert!(detect_2xx_error(Protocol::Responses, &ok, "{}").is_none());

        let messages = json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } });
        let signal =
            detect_2xx_error(Protocol::Messages, &messages, &messages.to_string()).expect("应识别");
        assert_eq!(classify(&signal).class, FailureClass::Transient);
        let ok = json!({ "type": "message", "content": [] });
        assert!(detect_2xx_error(Protocol::Messages, &ok, "{}").is_none());
    }

    #[test]
    fn retry_after_parsing() {
        assert_eq!(parse_retry_after("120"), Some(Duration::from_secs(120)));
        assert_eq!(parse_retry_after(" 1.5 "), Some(Duration::from_secs_f64(1.5)));
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(Duration::from_secs(60))
        );
        assert_eq!(parse_retry_after(""), None);
        assert_eq!(parse_retry_after("soon"), None);
    }

    #[test]
    fn message_is_truncated_and_extracted() {
        let long = "x".repeat(2000);
        let result = http(500, json!({ "error": { "message": long } }));
        assert_eq!(result.message.len(), 500);
        // 非 JSON 文本直接作为消息。
        let result = classify(&ErrorSignal::from_http(502, None, "Bad Gateway from nginx"));
        assert_eq!(result.class, FailureClass::Transient);
        assert_eq!(result.message, "Bad Gateway from nginx");
    }
}
