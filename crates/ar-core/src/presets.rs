//! 内置厂商预置：编译进核心的一份数据，带好各协议地址与方言开关。
//!
//! 预置的源文件是 [`crates/ar-core/presets.toml`](../../presets.toml)，加载时把
//! 每个地址规范化（原样使用的地址保留 `#` 标记，其余补齐 `/v1`），核对记录见
//! `docs/presets.md`。

use std::sync::OnceLock;

use serde::Deserialize;

use crate::config::{normalize_base_url, Endpoint, Quirks, Vendor};
use crate::CoreError;

const PRESETS_TOML: &str = include_str!("../presets.toml");

#[derive(Debug, Deserialize)]
struct PresetFile {
    presets: Vec<PresetRaw>,
}

#[derive(Debug, Deserialize)]
struct PresetRaw {
    id: String,
    name: String,
    #[serde(default)]
    models_dev_provider: Option<String>,
    #[serde(default)]
    doc_url: Option<String>,
    #[serde(default)]
    verified: Option<String>,
    endpoints: Vec<EndpointRaw>,
    #[serde(default)]
    quirks: Quirks,
}

#[derive(Debug, Deserialize)]
struct EndpointRaw {
    protocol: String,
    base_url: String,
}

/// 一个厂商预置。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Preset {
    /// 预置标识，同时写入厂商的 `preset_id`。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 在 models.dev 中对应的 provider id。
    pub models_dev_provider: Option<String>,
    /// 地址核对所依据的官方文档。
    pub doc_url: Option<String>,
    /// 地址核对日期。
    pub verified: Option<String>,
    /// 各协议端点（地址已规范化）。
    pub endpoints: Vec<Endpoint>,
    /// 方言开关。
    pub quirks: Quirks,
}

impl Preset {
    /// 用这个预置创建一个新厂商。
    pub fn to_vendor(&self, api_key: impl Into<String>, priority: i64) -> Vendor {
        let mut vendor = Vendor::new(self.name.clone(), api_key);
        vendor.preset_id = Some(self.id.clone());
        vendor.priority = priority;
        vendor.endpoints = self.endpoints.clone();
        vendor.quirks = self.quirks.clone();
        vendor.models_dev_provider = self.models_dev_provider.clone();
        vendor
    }

    /// 预置里包含的协议。
    pub fn protocols(&self) -> impl Iterator<Item = crate::protocol::Protocol> + '_ {
        self.endpoints.iter().map(|endpoint| endpoint.protocol)
    }
}

fn parse() -> Result<Vec<Preset>, String> {
    let file: PresetFile =
        toml::from_str(PRESETS_TOML).map_err(|error| format!("预置文件解析失败: {error}"))?;
    let mut presets = Vec::with_capacity(file.presets.len());
    for raw in file.presets {
        let mut endpoints = Vec::with_capacity(raw.endpoints.len());
        for endpoint in &raw.endpoints {
            let protocol = crate::protocol::Protocol::parse(&endpoint.protocol)
                .ok_or_else(|| format!("预置 {} 的协议不认识: {}", raw.id, endpoint.protocol))?;
            let base_url = normalize_base_url(&endpoint.base_url)
                .map_err(|error| format!("预置 {} 的地址不合法: {error}", raw.id))?;
            endpoints.push(Endpoint { protocol, base_url });
        }
        presets.push(Preset {
            id: raw.id,
            name: raw.name,
            models_dev_provider: raw.models_dev_provider,
            doc_url: raw.doc_url,
            verified: raw.verified,
            endpoints,
            quirks: raw.quirks,
        });
    }
    Ok(presets)
}

fn cache() -> &'static Result<Vec<Preset>, String> {
    static CACHE: OnceLock<Result<Vec<Preset>, String>> = OnceLock::new();
    CACHE.get_or_init(parse)
}

/// 全部预置。内置数据已经过测试校验，解析失败属于程序缺陷。
pub fn all() -> &'static [Preset] {
    match cache() {
        Ok(presets) => presets,
        Err(error) => panic!("内置预置数据损坏: {error}"),
    }
}

/// 按 id 找预置。
pub fn get(id: &str) -> Option<&'static Preset> {
    all().iter().find(|preset| preset.id == id)
}

/// 校验内置预置数据；加载器测试与界面诊断用。
pub fn validate() -> Result<(), CoreError> {
    cache().as_ref().map(|_| ()).map_err(|error| CoreError::Internal(error.clone()))?;
    for preset in all() {
        if preset.name.trim().is_empty() {
            return Err(CoreError::Invalid(format!("预置 {} 缺少名称", preset.id)));
        }
        if preset.endpoints.is_empty() {
            return Err(CoreError::Invalid(format!("预置 {} 没有端点", preset.id)));
        }
        for (index, endpoint) in preset.endpoints.iter().enumerate() {
            if preset.endpoints[..index].iter().any(|other| other.protocol == endpoint.protocol) {
                return Err(CoreError::Invalid(format!("预置 {} 的协议重复", preset.id)));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::upstream_url;
    use crate::protocol::Protocol;

    #[test]
    fn loads_all_presets_with_unique_ids() {
        validate().unwrap();
        let presets = all();
        assert_eq!(presets.len(), 15, "第一版 15 个厂商预置");
        let mut ids: Vec<&str> = presets.iter().map(|preset| preset.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), presets.len(), "预置 id 不能重复");
        let names: Vec<&str> = presets.iter().map(|preset| preset.name.as_str()).collect();
        for expected in [
            "智谱",
            "Z.ai",
            "DeepSeek",
            "Moonshot",
            "阿里云百炼",
            "火山方舟",
            "MiniMax",
            "阶跃星辰",
            "百度千帆",
            "硅基流动",
            "OpenAI",
            "Anthropic",
            "Google Gemini",
            "xAI",
            "OpenRouter",
        ] {
            assert!(names.contains(&expected), "缺少预置: {expected}");
        }
    }

    #[test]
    fn endpoints_are_normalized_and_resolve_to_expected_urls() {
        let url = |id: &str, protocol: Protocol| -> String {
            let preset = get(id).unwrap_or_else(|| panic!("缺少预置 {id}"));
            let endpoint = preset
                .endpoints
                .iter()
                .find(|endpoint| endpoint.protocol == protocol)
                .unwrap_or_else(|| panic!("{id} 缺少协议 {protocol}"));
            upstream_url(&endpoint.base_url, protocol)
        };

        // 智谱：OpenAI 兼容按原样使用（保留 # 标记），Anthropic 兼容补 /v1。
        let zhipu_chat = get("zhipu")
            .unwrap()
            .endpoints
            .iter()
            .find(|endpoint| endpoint.protocol == Protocol::ChatCompletions)
            .unwrap();
        assert_eq!(zhipu_chat.base_url, "https://open.bigmodel.cn/api/paas/v4#");
        assert_eq!(
            url("zhipu", Protocol::ChatCompletions),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            url("zhipu", Protocol::Messages),
            "https://open.bigmodel.cn/api/anthropic/v1/messages"
        );
        // Z.ai
        assert_eq!(
            url("zai", Protocol::ChatCompletions),
            "https://api.z.ai/api/paas/v4/chat/completions"
        );
        assert_eq!(url("zai", Protocol::Responses), "https://api.z.ai/api/v1/responses");
        assert_eq!(url("zai", Protocol::Messages), "https://api.z.ai/api/anthropic/v1/messages");
        // DeepSeek
        assert_eq!(
            url("deepseek", Protocol::ChatCompletions),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            url("deepseek", Protocol::Messages),
            "https://api.deepseek.com/anthropic/v1/messages"
        );
        // Moonshot：三种协议都有。
        assert_eq!(
            url("moonshot", Protocol::ChatCompletions),
            "https://api.moonshot.cn/v1/chat/completions"
        );
        assert_eq!(url("moonshot", Protocol::Responses), "https://api.moonshot.cn/v1/responses");
        assert_eq!(
            url("moonshot", Protocol::Messages),
            "https://api.moonshot.cn/anthropic/v1/messages"
        );
        // 阿里云百炼
        assert_eq!(
            url("bailian", Protocol::ChatCompletions),
            "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions"
        );
        assert_eq!(
            url("bailian", Protocol::Messages),
            "https://dashscope.aliyuncs.com/apps/anthropic/v1/messages"
        );
        // 火山方舟：/api/v3 原样使用；Anthropic 兼容路径不同。
        assert_eq!(
            url("volcengine", Protocol::ChatCompletions),
            "https://ark.cn-beijing.volces.com/api/v3/chat/completions"
        );
        assert_eq!(
            url("volcengine", Protocol::Responses),
            "https://ark.cn-beijing.volces.com/api/v3/responses"
        );
        assert_eq!(
            url("volcengine", Protocol::Messages),
            "https://ark.cn-beijing.volces.com/api/compatible/v1/messages"
        );
        // MiniMax
        assert_eq!(
            url("minimax", Protocol::ChatCompletions),
            "https://api.minimax.cn/v1/chat/completions"
        );
        assert_eq!(
            url("minimax", Protocol::Messages),
            "https://api.minimax.cn/anthropic/v1/messages"
        );
        // 阶跃星辰
        assert_eq!(
            url("stepfun", Protocol::ChatCompletions),
            "https://api.stepfun.com/v1/chat/completions"
        );
        assert_eq!(
            url("stepfun", Protocol::Messages),
            "https://api.stepfun.com/step_plan/v1/messages"
        );
        // 百度千帆：/v2 原样使用。
        assert_eq!(
            url("qianfan", Protocol::ChatCompletions),
            "https://qianfan.baidubce.com/v2/chat/completions"
        );
        assert_eq!(
            url("qianfan", Protocol::Responses),
            "https://qianfan.baidubce.com/v2/responses"
        );
        assert_eq!(
            url("qianfan", Protocol::Messages),
            "https://qianfan.baidubce.com/anthropic/v1/messages"
        );
        // 硅基流动：Anthropic 兼容在根路径加 /v1；OpenAI 兼容 /v1。
        assert_eq!(
            url("siliconflow", Protocol::ChatCompletions),
            "https://api.siliconflow.cn/v1/chat/completions"
        );
        assert_eq!(
            url("siliconflow", Protocol::Messages),
            "https://api.siliconflow.cn/v1/messages"
        );
        // OpenAI
        assert_eq!(
            url("openai", Protocol::ChatCompletions),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(url("openai", Protocol::Responses), "https://api.openai.com/v1/responses");
        // Anthropic
        assert_eq!(url("anthropic", Protocol::Messages), "https://api.anthropic.com/v1/messages");
        // Google Gemini：OpenAI 兼容按原样使用。
        assert_eq!(
            url("gemini", Protocol::ChatCompletions),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        // xAI
        assert_eq!(url("xai", Protocol::ChatCompletions), "https://api.x.ai/v1/chat/completions");
        assert_eq!(url("xai", Protocol::Responses), "https://api.x.ai/v1/responses");
        // OpenRouter：Anthropic 兼容的基地址是 /api，加 /v1 后接 /messages。
        assert_eq!(
            url("openrouter", Protocol::ChatCompletions),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(url("openrouter", Protocol::Messages), "https://openrouter.ai/api/v1/messages");
    }

    #[test]
    fn every_preset_has_doc_reference_and_verified_date() {
        for preset in all() {
            assert!(
                preset.doc_url.as_deref().is_some_and(|url| url.starts_with("http")),
                "{} 缺少文档链接",
                preset.id
            );
            assert_eq!(
                preset.verified.as_deref(),
                Some("2026-12-26"),
                "{} 缺少核对日期",
                preset.id
            );
        }
    }

    #[test]
    fn preset_creates_usable_vendor() {
        let preset = get("deepseek").unwrap();
        let vendor = preset.to_vendor("sk-test", 3);
        assert_eq!(vendor.name, "DeepSeek");
        assert_eq!(vendor.preset_id.as_deref(), Some("deepseek"));
        assert_eq!(vendor.priority, 3);
        assert_eq!(vendor.api_key, "sk-test");
        assert!(vendor.enabled);
        assert_eq!(vendor.endpoints, preset.endpoints);
        assert_eq!(vendor.quirks, preset.quirks);
        assert_eq!(vendor.models_dev_provider.as_deref(), Some("deepseek"));
        assert_eq!(
            vendor.endpoint_url(Protocol::Messages).as_deref(),
            Some("https://api.deepseek.com/anthropic/v1/messages")
        );
        // 两个实例互相独立：改一个不影响另一个。
        let mut second = preset.to_vendor("sk-other", 4);
        second.name = "DeepSeek 备用".to_owned();
        assert_ne!(vendor.id, second.id);
        assert_eq!(vendor.name, "DeepSeek");
    }

    #[test]
    fn quirks_match_protocols() {
        // 推理风格只配给支持 Chat 的厂商。
        for preset in all() {
            if let Some(style) = preset.quirks.reasoning_style {
                assert!(
                    preset.protocols().any(|protocol| protocol == Protocol::ChatCompletions),
                    "{} 配了 Chat 推理风格却没有 Chat 端点",
                    preset.id
                );
                assert!(style.is_chat(), "{} 的推理风格应是 Chat 风格", preset.id);
            }
            if preset.quirks.bearer_auth {
                assert!(
                    preset.protocols().any(|protocol| protocol == Protocol::Messages),
                    "{} 配了 bearer_auth 却没有 Messages 端点",
                    preset.id
                );
            }
        }
    }
}
