//! 按协议拉取厂商的模型列表：OpenAI 风格（Chat Completions 与 Responses）与
//! Anthropic 分页风格。解析是宽松的：个别条目缺字段时跳过并计数，不影响其余条目。

use serde_json::Value;

use crate::config::{Endpoint, Vendor};
use crate::protocol::Protocol;
use crate::store::DiscoveredModel;
use crate::upstream::client::BuiltClient;
use crate::upstream::transport::{self, Timeouts, TransportError};

/// 拉取模型列表时单个响应体的上限。
const MAX_LIST_BODY: usize = 16 << 20;
/// Anthropic 风格分页的页数上限。
const MAX_PAGES: usize = 20;
/// Anthropic 风格每页大小。
const ANTHROPIC_PAGE_SIZE: u32 = 1000;
/// Anthropic 协议要求的版本头。
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// 拉取结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchOutcome {
    /// 解析出的模型。
    pub models: Vec<DiscoveredModel>,
    /// 跳过的坏条目数量。
    pub skipped: usize,
}

/// 拉取失败的原因。
#[derive(Debug, Clone, thiserror::Error)]
pub enum FetchError {
    /// 传输层失败。
    #[error("传输失败: {0}")]
    Transport(#[from] TransportError),
    /// 上游返回错误状态码。
    #[error("上游返回 HTTP {status}: {detail}")]
    Http {
        /// 状态码。
        status: u16,
        /// 响应体摘要。
        detail: String,
    },
    /// 响应体不是可识别的模型列表。
    #[error("模型列表格式无法识别: {0}")]
    BadFormat(String),
}

/// 给模型列表请求加上鉴权头。
pub fn apply_auth(
    mut builder: reqwest::RequestBuilder,
    vendor: &Vendor,
    protocol: Protocol,
) -> reqwest::RequestBuilder {
    let key = vendor.api_key.trim();
    match protocol {
        Protocol::ChatCompletions | Protocol::Responses => {
            if !key.is_empty() {
                builder = builder.header("authorization", format!("Bearer {key}"));
            }
        }
        Protocol::Messages => {
            if !key.is_empty() {
                if vendor.quirks.bearer_auth {
                    builder = builder.header("authorization", format!("Bearer {key}"));
                } else {
                    builder = builder.header("x-api-key", key);
                }
            }
            builder = builder.header("anthropic-version", ANTHROPIC_VERSION);
        }
    }
    builder
}

/// 模型列表地址：`{base}{models_path}`，`models_path` 默认 `/models`。
pub fn models_url(vendor: &Vendor, endpoint: &Endpoint) -> String {
    let path = vendor
        .quirks
        .models_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .unwrap_or("/models");
    let path = if path.starts_with('/') { path.to_owned() } else { format!("/{path}") };
    let base = endpoint.base_url.trim_end_matches('#').trim_end_matches('/');
    format!("{base}{path}")
}

/// 拉取某个端点上的模型列表。
pub async fn fetch_models(
    client: &BuiltClient,
    vendor: &Vendor,
    endpoint: &Endpoint,
    timeouts: &Timeouts,
) -> Result<FetchOutcome, FetchError> {
    match endpoint.protocol {
        Protocol::ChatCompletions | Protocol::Responses => {
            let url = models_url(vendor, endpoint);
            let request = apply_auth(client.client.get(url), vendor, endpoint.protocol);
            let body = send_and_check(request, client.has_proxy, timeouts).await?;
            let (models, skipped) = parse_openai_models(&body);
            Ok(FetchOutcome { models, skipped })
        }
        Protocol::Messages => fetch_anthropic_pages(client, vendor, endpoint, timeouts).await,
    }
}

/// 发送请求并检查状态码，返回解析好的 JSON。
async fn send_and_check(
    request: reqwest::RequestBuilder,
    via_proxy: bool,
    timeouts: &Timeouts,
) -> Result<Value, FetchError> {
    let response = transport::send(request, timeouts, via_proxy).await?;
    let status = response.status;
    let bytes = response.read_to_end(MAX_LIST_BODY).await?;
    if !(200..300).contains(&status) {
        let detail: String = String::from_utf8_lossy(&bytes).chars().take(300).collect();
        return Err(FetchError::Http { status, detail });
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| FetchError::BadFormat(format!("不是合法 JSON: {error}")))
}

async fn fetch_anthropic_pages(
    client: &BuiltClient,
    vendor: &Vendor,
    endpoint: &Endpoint,
    timeouts: &Timeouts,
) -> Result<FetchOutcome, FetchError> {
    let base = models_url(vendor, endpoint);
    let mut after_id: Option<String> = None;
    let mut models: Vec<DiscoveredModel> = Vec::new();
    let mut skipped = 0usize;
    for _ in 0..MAX_PAGES {
        let mut url = format!("{base}?limit={ANTHROPIC_PAGE_SIZE}");
        if let Some(after) = &after_id {
            url.push_str("&after_id=");
            url.push_str(after);
        }
        let request = apply_auth(client.client.get(url), vendor, endpoint.protocol);
        let body = send_and_check(request, client.has_proxy, timeouts).await?;
        let page = parse_anthropic_models(&body);
        for model in page.models {
            if !models.iter().any(|existing| existing.model_id == model.model_id) {
                models.push(model);
            }
        }
        skipped += page.skipped;
        match page.next_after {
            Some(cursor) if Some(&cursor) != after_id.as_ref() => after_id = Some(cursor),
            _ => break,
        }
    }
    Ok(FetchOutcome { models, skipped })
}

/// Anthropic 风格一页的解析结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnthropicPage {
    /// 这一页的模型。
    pub models: Vec<DiscoveredModel>,
    /// 跳过的坏条目。
    pub skipped: usize,
    /// 下一页游标。
    pub next_after: Option<String>,
}

/// 解析 OpenAI 风格的模型列表。
///
/// 接受 `{"data": [...]}`、`{"models": [...]}` 或顶层数组。每个条目要有非空字符串
/// `id`，否则记为坏条目跳过。
pub fn parse_openai_models(body: &Value) -> (Vec<DiscoveredModel>, usize) {
    let entries: Vec<&Value> = match body {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => {
            let array = map
                .get("data")
                .and_then(Value::as_array)
                .or_else(|| map.get("models").and_then(Value::as_array));
            match array {
                Some(items) => items.iter().collect(),
                None => return (Vec::new(), 0),
            }
        }
        _ => return (Vec::new(), 0),
    };
    let mut models: Vec<DiscoveredModel> = Vec::new();
    let mut skipped = 0;
    for entry in entries {
        let Some(id) =
            entry.get("id").and_then(Value::as_str).map(str::trim).filter(|id| !id.is_empty())
        else {
            skipped += 1;
            continue;
        };
        if models.iter().any(|model| model.model_id == id) {
            continue;
        }
        models.push(DiscoveredModel { model_id: id.to_owned(), is_chat: !is_non_chat_model(id) });
    }
    (models, skipped)
}

/// 解析 Anthropic 风格的一页。
pub fn parse_anthropic_models(body: &Value) -> AnthropicPage {
    let mut page = AnthropicPage::default();
    let entries: Vec<&Value> = match body {
        Value::Array(items) => items.iter().collect(),
        _ => body
            .get("data")
            .and_then(Value::as_array)
            .or_else(|| body.get("models").and_then(Value::as_array))
            .map(|items| items.iter().collect())
            .unwrap_or_default(),
    };
    for entry in entries {
        let Some(id) =
            entry.get("id").and_then(Value::as_str).map(str::trim).filter(|id| !id.is_empty())
        else {
            page.skipped += 1;
            continue;
        };
        page.models
            .push(DiscoveredModel { model_id: id.to_owned(), is_chat: !is_non_chat_model(id) });
    }
    let has_more = body.get("has_more").and_then(Value::as_bool).unwrap_or(false);
    if has_more {
        page.next_after = body
            .get("last_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
    }
    page
}

/// 按模型 id 的关键字判断是否是非对话类模型（向量、语音、图像生成、审核等）。
pub fn is_non_chat_model(model_id: &str) -> bool {
    let lower = model_id.to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "embed",
        "bge-",
        "gte-",
        "tts",
        "whisper",
        "transcribe",
        "speech",
        "audio",
        "realtime",
        "voice",
        "dall-e",
        "image",
        "flux",
        "stable-diffusion",
        "sdxl",
        "midjourney",
        "seedream",
        "cogview",
        "kolors",
        "video",
        "sora",
        "veo-",
        "seedance",
        "kling",
        "wanx",
        "moderation",
        "rerank",
        "text-similarity",
        "text-search",
        "code-search",
        "computer-use",
        "computer_use",
        "babbage",
        "davinci",
        "curie",
        "safety",
        "guard",
        "ocr",
    ];
    KEYWORDS.iter().any(|keyword| lower.contains(keyword))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Endpoint;
    use serde_json::json;

    fn vendor() -> Vendor {
        Vendor::new("测试", "sk-test-key")
    }

    fn endpoint(protocol: Protocol, base_url: &str) -> Endpoint {
        Endpoint { protocol, base_url: base_url.to_owned() }
    }

    #[test]
    fn non_chat_keywords() {
        for id in [
            "text-embedding-3-small",
            "bge-large-zh",
            "tts-1",
            "whisper-1",
            "gpt-4o-audio-preview",
            "gpt-4o-realtime-preview",
            "gpt-4o-transcribe",
            "dall-e-3",
            "gpt-image-1",
            "stable-diffusion-xl",
            "sora-2",
            "text-moderation-latest",
            "rerank-v1",
            "qwen3-embedding",
            "doubao-seedream-4",
            "gpt-4o-mini-tts",
            "omni-moderation-latest",
        ] {
            assert!(is_non_chat_model(id), "{id} 应识别为非对话模型");
        }
        for id in [
            "gpt-5",
            "gpt-4o",
            "claude-sonnet-4-5-20250929",
            "deepseek-chat",
            "glm-4.6",
            "qwen3-coder-plus",
            "moonshot-v1-128k",
            "o3-mini",
            "gemini-2.5-pro",
            "grok-4",
            "MiniMax-M4",
            "step-5",
        ] {
            assert!(!is_non_chat_model(id), "{id} 应是对话模型");
        }
    }

    #[test]
    fn openai_parser_accepts_multiple_shapes_and_skips_bad_entries() {
        let (models, skipped) = parse_openai_models(&json!({
            "object": "list",
            "data": [
                { "id": "gpt-5", "object": "model" },
                { "id": "text-embedding-3-small" },
                { "object": "model" },
                { "id": "" },
                { "id": 42 },
                { "id": "gpt-5" },
                "garbage",
                { "id": "deepseek-chat" }
            ]
        }));
        assert_eq!(
            models.iter().map(|m| m.model_id.as_str()).collect::<Vec<_>>(),
            vec!["gpt-5", "text-embedding-3-small", "deepseek-chat"],
            "重复条目去重，坏条目跳过"
        );
        assert_eq!(skipped, 4, "缺 id、空 id、非字符串 id、字符串条目都算坏条目");
        assert!(models[0].is_chat);
        assert!(!models[1].is_chat, "向量模型默认不当对话模型");
        assert!(models[2].is_chat);

        let (models, skipped) = parse_openai_models(&json!({ "models": [{ "id": "m1" }] }));
        assert_eq!(models.len(), 1);
        assert_eq!(skipped, 0);
        let (models, _) = parse_openai_models(&json!([{ "id": "m2" }]));
        assert_eq!(models.len(), 1);
        let (models, skipped) = parse_openai_models(&json!({ "unexpected": true }));
        assert!(models.is_empty());
        assert_eq!(skipped, 0);
        let (models, _) = parse_openai_models(&json!("nope"));
        assert!(models.is_empty());
    }

    #[test]
    fn anthropic_parser_paginates() {
        let page = parse_anthropic_models(&json!({
            "data": [
                { "id": "claude-sonnet-4-5-20250929", "type": "model", "display_name": "Claude Sonnet 4.5" },
                { "type": "model" },
                { "id": "claude-haiku-4-5" }
            ],
            "has_more": true,
            "last_id": "claude-haiku-4-5"
        }));
        assert_eq!(page.models.len(), 2);
        assert_eq!(page.skipped, 1);
        assert_eq!(page.next_after.as_deref(), Some("claude-haiku-4-5"));
        assert!(page.models.iter().all(|model| model.is_chat));

        let last = parse_anthropic_models(&json!({
            "data": [{ "id": "claude-opus-4-1" }],
            "has_more": false,
            "last_id": "claude-opus-4-1"
        }));
        assert!(last.next_after.is_none(), "没有更多时不再翻页");
    }

    #[test]
    fn urls_respect_models_path_override() {
        let v = vendor();
        let ep = endpoint(Protocol::ChatCompletions, "https://api.example.com/v1");
        assert_eq!(models_url(&v, &ep), "https://api.example.com/v1/models");
        let mut custom_path = vendor();
        custom_path.quirks.models_path = Some("model/list".to_owned());
        assert_eq!(models_url(&custom_path, &ep), "https://api.example.com/v1/model/list");
        let mut raw = vendor();
        raw.quirks.models_path = Some("/v1/models".to_owned());
        assert_eq!(models_url(&raw, &ep), "https://api.example.com/v1/v1/models");
        // 带 # 的原样地址：拼模型列表路径时去掉标记，不再追加 /v1。
        let raw_ep = endpoint(Protocol::ChatCompletions, "https://open.bigmodel.cn/api/paas/v4#");
        assert_eq!(models_url(&vendor(), &raw_ep), "https://open.bigmodel.cn/api/paas/v4/models");
    }
}
