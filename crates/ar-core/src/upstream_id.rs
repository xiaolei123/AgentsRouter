//! 上游请求 ID 的提取：按厂商规则、内置候选响应头、响应体与流首事件的顺序识别，
//! 未识别时保存候选字段快照供用户选择。
//!
//! 提取在协议转换之前旁路进行，只读取、不修改响应。候选只保留“像 ID 的字段”且
//! 经过脱敏与截断，不保存完整响应头或响应体。

use http::HeaderMap;
use serde_json::Value;

use crate::logs::UpstreamIdCandidate;
use crate::protocol::{Protocol, SseEvent};
use crate::redact::{truncate_chars, Redactor};

/// 内置候选响应头：按顺序探测（大小写不敏感）。
pub const BUILTIN_HEADERS: [&str; 5] =
    ["x-request-id", "request-id", "x-trace-id", "apim-request-id", "x-amzn-requestid"];
/// 内置候选响应体/流路径：按顺序探测。
pub const BUILTIN_BODY_PATHS: [&str; 2] = ["$.id", "$.request_id"];
/// 未识别时最多保留的候选条数。
pub const MAX_CANDIDATES: usize = 10;
/// 候选值保留的最大字符数。
pub const MAX_CANDIDATE_CHARS: usize = 128;
/// 最终采用的请求 ID 最大字符数。
pub const MAX_ID_CHARS: usize = 256;
/// 不进入候选的敏感响应头。
const SENSITIVE_HEADERS: [&str; 8] = [
    "set-cookie",
    "cookie",
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "x-auth-token",
    "x-goog-api-key",
    "api-key",
];

/// 一次尝试的上游请求 ID 结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpstreamIdResult {
    /// 识别到的值（已脱敏、截断）。
    pub id: Option<String>,
    /// 来源，如 `header:x-request-id`、`body:$.id`、`sse:$.message.id`、`manual`。
    pub source: Option<String>,
    /// 未识别时的候选快照（已识别时为空）。
    pub candidates: Vec<UpstreamIdCandidate>,
}

/// 一次尝试进行中的上游请求 ID 采集器。
#[derive(Debug, Clone)]
pub struct UpstreamIdCapture {
    /// 该厂商该协议保存的规则路径（按顺序）。
    rule_paths: Vec<String>,
    /// 尚未尝试的规则路径（响应体 / 流事件类）。
    pending_paths: Vec<String>,
    /// 已确定的结果（值, 来源）。
    resolved: Option<(String, String)>,
    /// 内置候选响应头的兜底值：规则里的体/流路径都没命中时才用。
    fallback: Option<(String, String)>,
    /// 候选快照（只有最终未识别时才会对外保留）。
    candidates: Vec<UpstreamIdCandidate>,
}

impl UpstreamIdCapture {
    /// 用某厂商某协议保存的规则路径创建（空表示自动识别）。
    pub fn new(rule_paths: &[String]) -> Self {
        let pending_paths = rule_paths
            .iter()
            .filter(|path| {
                let path = path.trim();
                path.starts_with("body:") || path.starts_with("sse:")
            })
            .cloned()
            .collect();
        Self {
            rule_paths: rule_paths.to_vec(),
            pending_paths,
            resolved: None,
            fallback: None,
            candidates: Vec::new(),
        }
    }

    /// 从响应头提取：先试规则里的 header 路径，再试内置候选头。
    pub fn capture_headers(&mut self, headers: &HeaderMap, redactor: &Redactor) {
        if self.resolved.is_some() {
            return;
        }
        for path in &self.rule_paths {
            let path = path.trim();
            let Some(name) = path.strip_prefix("header:") else {
                continue;
            };
            let name = name.trim();
            if let Some(value) = header_value(headers, name) {
                self.resolved = Some((clean_id(&value, redactor), format!("header:{name}")));
                return;
            }
        }
        for name in BUILTIN_HEADERS {
            if let Some(value) = header_value(headers, name) {
                self.fallback = Some((clean_id(&value, redactor), format!("header:{name}")));
                break;
            }
        }
        self.collect_header_candidates(headers, redactor);
    }

    /// 从非流式响应体（或上游忽略 stream 时返回的 JSON）提取。
    pub fn capture_body(&mut self, json: &Value, redactor: &Redactor) {
        if self.resolved.is_some() {
            return;
        }
        for path in self.pending_paths.clone() {
            let Some(json_path) = path.trim().strip_prefix("body:") else {
                continue;
            };
            if let Some(value) = lookup_path(json, json_path) {
                self.resolved = Some((clean_id(&value, redactor), format!("body:{json_path}")));
                return;
            }
        }
        if let Some((value, source)) = self.fallback.clone() {
            self.resolved = Some((value, source));
            return;
        }
        for path in BUILTIN_BODY_PATHS {
            if let Some(value) = lookup_path(json, path) {
                self.resolved = Some((clean_id(&value, redactor), format!("body:{path}")));
                return;
            }
        }
        self.collect_body_candidates(json, redactor);
    }

    /// 从流式 SSE 事件提取（只取前几个携带 id 的事件即可）。
    pub fn capture_sse(&mut self, protocol: Protocol, event: &SseEvent, redactor: &Redactor) {
        if self.resolved.is_some() {
            return;
        }
        let Some(value) = event.json() else {
            return;
        };
        for path in self.pending_paths.clone() {
            let Some(json_path) = path.trim().strip_prefix("sse:") else {
                continue;
            };
            if let Some(found) = lookup_path(&value, json_path) {
                self.resolved = Some((clean_id(&found, redactor), format!("sse:{json_path}")));
                return;
            }
        }
        if let Some((value, source)) = self.fallback.clone() {
            self.resolved = Some((value, source));
            return;
        }
        if let Some((found, path)) = builtin_sse_id(protocol, &value) {
            self.resolved = Some((clean_id(&found, redactor), format!("sse:{path}")));
        }
    }

    /// 产出最终结果：已识别时清空候选；未识别时保留候选快照（最多 10 条）。
    pub fn finalize(mut self) -> UpstreamIdResult {
        if let Some((id, source)) = self.resolved {
            return UpstreamIdResult { id: Some(id), source: Some(source), candidates: Vec::new() };
        }
        let fallback = self.fallback.take();
        if let Some((id, source)) = fallback {
            return UpstreamIdResult { id: Some(id), source: Some(source), candidates: Vec::new() };
        }
        self.candidates.truncate(MAX_CANDIDATES);
        UpstreamIdResult { id: None, source: None, candidates: self.candidates }
    }

    fn collect_header_candidates(&mut self, headers: &HeaderMap, redactor: &Redactor) {
        for (name, value) in headers {
            if self.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            let lower = name.as_str().to_ascii_lowercase();
            if SENSITIVE_HEADERS.contains(&lower.as_str()) {
                continue;
            }
            if !looks_like_id_name(&lower) {
                continue;
            }
            let Ok(text) = value.to_str() else { continue };
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            self.push_candidate(format!("header:{lower}"), &lower, text, redactor);
        }
    }

    fn collect_body_candidates(&mut self, json: &Value, redactor: &Redactor) {
        for (path, key) in [("$.id", "id"), ("$.request_id", "request_id")] {
            if self.candidates.len() >= MAX_CANDIDATES {
                return;
            }
            if let Some(value) = lookup_path(json, path) {
                self.push_candidate(format!("body:{path}"), key, &value, redactor);
            }
        }
        for (path, key) in [("$.message.id", "message.id"), ("$.response.id", "response.id")] {
            if self.candidates.len() >= MAX_CANDIDATES {
                return;
            }
            if let Some(value) = lookup_path(json, path) {
                self.push_candidate(format!("body:{path}"), key, &value, redactor);
            }
        }
    }

    fn push_candidate(&mut self, source: String, label: &str, value: &str, redactor: &Redactor) {
        if self.candidates.iter().any(|candidate| candidate.source == source) {
            return;
        }
        let value = truncate_chars(&redactor.redact(value), MAX_CANDIDATE_CHARS);
        self.candidates.push(UpstreamIdCandidate { source, label: label.to_owned(), value });
    }
}

fn header_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// 脱敏、截断后的上游请求 ID。
fn clean_id(value: &str, redactor: &Redactor) -> String {
    truncate_chars(&redactor.redact(value.trim()), MAX_ID_CHARS)
}

/// 响应头/字段名是否像 ID。
fn looks_like_id_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("request-id")
        || lower.contains("request_id")
        || lower.contains("trace-id")
        || lower.contains("traceid")
        || lower == "id"
        || lower.ends_with("-id")
}

/// 按协议从流事件中取内建的 id 路径。
fn builtin_sse_id(protocol: Protocol, value: &Value) -> Option<(String, String)> {
    let path = match protocol {
        Protocol::Messages => "$.message.id",
        Protocol::Responses => "$.response.id",
        Protocol::ChatCompletions => "$.id",
    };
    lookup_path(value, path).map(|id| (id, path.to_owned()))
}

/// 简易 JSON 路径取值：只支持 `$` 开头的点分键路径（如 `$.message.id`）。
/// 路径本身不合法或路径上不是标量时返回 `None`。
pub fn lookup_path(value: &Value, path: &str) -> Option<String> {
    let rest = path.trim().strip_prefix('$')?;
    let mut current = value;
    for segment in rest.split('.').filter(|segment| !segment.is_empty()) {
        current = current.get(segment)?;
    }
    match current {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::header::HeaderValue;
    use serde_json::json;

    fn redactor() -> Redactor {
        Redactor::new(["sk-secret-key-1234".to_owned()])
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(
                http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn builtin_header_is_recognized() {
        let redactor = redactor();
        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_headers(&headers(&[("X-Request-Id", "req-123")]), &redactor);
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("req-123"));
        assert_eq!(result.source.as_deref(), Some("header:x-request-id"));
        assert!(result.candidates.is_empty());
    }

    #[test]
    fn header_candidates_exclude_sensitive_and_truncate() {
        let redactor = redactor();
        let too_long = "x".repeat(300);
        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_headers(
            &headers(&[
                ("Set-Cookie", "session=abc"),
                ("Authorization", "Bearer secret"),
                ("X-Client-Trace-Id", "trace-1"),
                ("X-Long-Id", &too_long),
                ("X-Secret-Request-Id", "sk-secret-key-1234"),
            ]),
            &redactor,
        );
        let result = capture.finalize();
        assert!(result.id.is_none(), "没有内置候选头时不识别");
        let sources: Vec<&str> = result.candidates.iter().map(|c| c.source.as_str()).collect();
        assert!(!sources.iter().any(|source| source.contains("set-cookie")));
        assert!(!sources.iter().any(|source| source.contains("authorization")));
        assert!(sources.contains(&"header:x-client-trace-id"), "{sources:?}");
        let long = result.candidates.iter().find(|c| c.source == "header:x-long-id").unwrap();
        assert_eq!(long.value.chars().count(), MAX_CANDIDATE_CHARS, "超长值截断");
        let secret =
            result.candidates.iter().find(|c| c.source == "header:x-secret-request-id").unwrap();
        assert_eq!(secret.value, "sk-***", "候选值经脱敏");
        assert!(result.candidates.len() <= MAX_CANDIDATES);
    }

    #[test]
    fn candidates_are_capped_at_ten() {
        let redactor = redactor();
        let mut capture = UpstreamIdCapture::new(&[]);
        let pairs: Vec<(String, String)> =
            (0..20).map(|index| (format!("x-req-{index}-id"), format!("v{index}"))).collect();
        let refs: Vec<(&str, &str)> =
            pairs.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        capture.capture_headers(&headers(&refs), &redactor);
        let result = capture.finalize();
        assert_eq!(result.candidates.len(), MAX_CANDIDATES);
    }

    #[test]
    fn body_fallback_and_rule_priority() {
        let redactor = redactor();
        let body = json!({ "id": "chatcmpl-1", "request_id": "req-body" });

        // 内置：响应体 $.id。
        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_headers(&HeaderMap::new(), &redactor);
        capture.capture_body(&body, &redactor);
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("chatcmpl-1"));
        assert_eq!(result.source.as_deref(), Some("body:$.id"));

        // 规则 body 路径优先于内置候选头（即使头存在）。
        let mut capture = UpstreamIdCapture::new(&["body:$.request_id".to_owned()]);
        capture.capture_headers(&headers(&[("x-request-id", "header-id")]), &redactor);
        capture.capture_body(&body, &redactor);
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("req-body"));
        assert_eq!(result.source.as_deref(), Some("body:$.request_id"));
    }

    #[test]
    fn header_fallback_wins_over_builtin_body_but_loses_to_rule_body() {
        let redactor = redactor();
        let body = json!({ "id": "chatcmpl-1" });

        // 无规则：内置候选头优先于响应体 id。
        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_headers(&headers(&[("request-id", "hdr-1")]), &redactor);
        capture.capture_body(&body, &redactor);
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("hdr-1"));
        assert_eq!(result.source.as_deref(), Some("header:request-id"));

        // 有规则但规则的体路径没命中：回落到内置候选头。
        let mut capture = UpstreamIdCapture::new(&["body:$.missing".to_owned()]);
        capture.capture_headers(&headers(&[("request-id", "hdr-1")]), &redactor);
        capture.capture_body(&body, &redactor);
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("hdr-1"));
    }

    #[test]
    fn sse_first_event_ids_by_protocol() {
        let redactor = redactor();

        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_sse(
            Protocol::Messages,
            &SseEvent {
                event: Some("message_start".to_owned()),
                data: json!({ "type": "message_start", "message": { "id": "msg_1" } }).to_string(),
                id: None,
                retry: None,
            },
            &redactor,
        );
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("msg_1"));
        assert_eq!(result.source.as_deref(), Some("sse:$.message.id"));

        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_sse(
            Protocol::Responses,
            &SseEvent {
                event: Some("response.created".to_owned()),
                data: json!({ "type": "response.created", "response": { "id": "resp_1" } })
                    .to_string(),
                id: None,
                retry: None,
            },
            &redactor,
        );
        assert_eq!(capture.finalize().id.as_deref(), Some("resp_1"));

        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_sse(
            Protocol::ChatCompletions,
            &SseEvent {
                event: None,
                data: json!({ "id": "chatcmpl-9" }).to_string(),
                id: None,
                retry: None,
            },
            &redactor,
        );
        assert_eq!(capture.finalize().id.as_deref(), Some("chatcmpl-9"));
    }

    #[test]
    fn rule_sse_path_overrides_builtin_and_header() {
        let redactor = redactor();
        let mut capture = UpstreamIdCapture::new(&["sse:$.trace_id".to_owned()]);
        capture.capture_headers(&headers(&[("x-request-id", "hdr")]), &redactor);
        capture.capture_sse(
            Protocol::ChatCompletions,
            &SseEvent {
                event: None,
                data: json!({ "id": "chatcmpl-1", "trace_id": "trace-9" }).to_string(),
                id: None,
                retry: None,
            },
            &redactor,
        );
        let result = capture.finalize();
        assert_eq!(result.id.as_deref(), Some("trace-9"));
        assert_eq!(result.source.as_deref(), Some("sse:$.trace_id"));
    }

    #[test]
    fn lookup_path_supports_dotted_keys() {
        let value = json!({ "a": { "b": { "c": 42 } } });
        assert_eq!(lookup_path(&value, "$.a.b.c").as_deref(), Some("42"));
        assert_eq!(lookup_path(&value, "$.a.missing"), None);
        assert_eq!(lookup_path(&value, "a.b"), None);
    }

    #[test]
    fn unresolved_keeps_body_candidates() {
        let redactor = redactor();
        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_body(&json!({ "id": "x-1", "request_id": "r-2" }), &redactor);
        let result = capture.finalize();
        // 有 $.id 时会直接识别，不会落到候选。
        assert_eq!(result.id.as_deref(), Some("x-1"));

        // 没有任何像 id 的字段：既无识别也无候选。
        let mut capture = UpstreamIdCapture::new(&[]);
        capture.capture_body(&json!({ "error": { "message": "x" } }), &redactor);
        let result = capture.finalize();
        assert!(result.id.is_none());
        assert!(result.candidates.is_empty());
    }
}
