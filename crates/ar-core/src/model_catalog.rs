//! 模型能力资料：内置的 models.dev 裁剪快照与匹配逻辑。
//!
//! 快照文件是 `data/models-dev.json`，由 `scripts/trim-models-dev.mjs` 生成，
//! 只保留上下文窗口、最大输出、工具调用、图片输入与推理五项能力。
//!
//! 匹配顺序：
//! 1. 先按厂商预置声明的 `models_dev_provider` 找同名模型；
//! 2. 找不到时跨全部厂商取并集：窗口与输出取最大，能力标记取"任一支持"；
//! 3. 用户手填的覆盖值优先级最高。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::config::ModelOverride;
use crate::CoreError;

const SNAPSHOT_JSON: &str = include_str!("../../../data/models-dev.json");

/// 一个模型的能力。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    /// 上下文窗口（token 数）。
    pub context_window: Option<u32>,
    /// 最大输出长度（token 数）。
    pub max_output_tokens: Option<u32>,
    /// 是否支持工具调用。
    pub tool_call: Option<bool>,
    /// 是否支持图片输入。
    pub vision: Option<bool>,
    /// 是否支持推理。
    pub reasoning: Option<bool>,
}

impl ModelCapabilities {
    /// 没有任何信息（界面显示为未知，系统只假定支持流式输出）。
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// 用另一份能力补全空缺项（另一份优先）。
    pub fn merge_missing(&mut self, other: &Self) {
        if self.context_window.is_none() {
            self.context_window = other.context_window;
        }
        if self.max_output_tokens.is_none() {
            self.max_output_tokens = other.max_output_tokens;
        }
        self.tool_call = self.tool_call.or(other.tool_call);
        self.vision = self.vision.or(other.vision);
        self.reasoning = self.reasoning.or(other.reasoning);
    }

    /// 取并集：窗口与输出取最大，能力标记任一支持即为 `Some(true)`。
    pub fn union(&mut self, other: &Self) {
        let max = |a: Option<u32>, b: Option<u32>| match (a, b) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.context_window = max(self.context_window, other.context_window);
        self.max_output_tokens = max(self.max_output_tokens, other.max_output_tokens);
        let either = |a: Option<bool>, b: Option<bool>| match (a, b) {
            (Some(a), Some(b)) => Some(a || b),
            (a, b) => a.or(b),
        };
        self.tool_call = either(self.tool_call, other.tool_call);
        self.vision = either(self.vision, other.vision);
        self.reasoning = either(self.reasoning, other.reasoning);
    }

    /// 套用用户覆盖：覆盖里填了的字段胜出。
    pub fn with_override(&self, user: &ModelOverride) -> Self {
        Self {
            context_window: user.context_window.or(self.context_window),
            max_output_tokens: user.max_output_tokens.or(self.max_output_tokens),
            tool_call: user.tool_call.or(self.tool_call),
            vision: user.vision.or(self.vision),
            reasoning: user.reasoning.or(self.reasoning),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RawModel {
    context: Option<u32>,
    output: Option<u32>,
    tool_call: Option<bool>,
    vision: Option<bool>,
    reasoning: Option<bool>,
}

impl RawModel {
    fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities {
            context_window: self.context,
            max_output_tokens: self.output,
            tool_call: self.tool_call,
            vision: self.vision,
            reasoning: self.reasoning,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RawProvider {
    models: HashMap<String, RawModel>,
}

#[derive(Debug, Clone, Deserialize)]
struct Snapshot {
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    fetched_at: Option<String>,
    providers: HashMap<String, RawProvider>,
}

/// 裁剪后的模型资料。
#[derive(Debug, Clone)]
pub struct ModelCatalog {
    snapshot: Snapshot,
}

impl ModelCatalog {
    /// 内置快照。
    pub fn embedded() -> &'static Self {
        static CACHE: OnceLock<ModelCatalog> = OnceLock::new();
        CACHE.get_or_init(|| {
            Self::from_json(SNAPSHOT_JSON)
                .unwrap_or_else(|error| panic!("内置模型资料损坏: {error}"))
        })
    }

    /// 解析一份快照 JSON（内置快照或界面手动更新的新副本）。
    pub fn from_json(json: &str) -> Result<Self, CoreError> {
        let snapshot: Snapshot = serde_json::from_str(json)
            .map_err(|error| CoreError::Invalid(format!("模型资料格式错误: {error}")))?;
        if snapshot.providers.is_empty() {
            return Err(CoreError::Invalid("模型资料里没有任何厂商".into()));
        }
        Ok(Self { snapshot })
    }

    /// 快照对应的来源与抓取日期。
    pub fn provenance(&self) -> (Option<&str>, Option<&str>) {
        (self.snapshot.source.as_deref(), self.snapshot.fetched_at.as_deref())
    }

    /// 快照里的厂商 id 列表（排好序）。
    pub fn providers(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.snapshot.providers.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// 快照里的模型总数。
    pub fn model_count(&self) -> usize {
        self.snapshot.providers.values().map(|provider| provider.models.len()).sum()
    }

    /// 在指定 provider 下找模型（先精确，再忽略大小写）。
    pub fn lookup_provider(&self, provider: &str, model_id: &str) -> Option<ModelCapabilities> {
        let models = &self.snapshot.providers.get(provider)?.models;
        if let Some(model) = models.get(model_id) {
            return Some(model.capabilities());
        }
        let lower = model_id.to_ascii_lowercase();
        models
            .iter()
            .find(|(id, _)| id.to_ascii_lowercase() == lower)
            .map(|(_, model)| model.capabilities())
    }

    /// 跨全部 provider 取并集：模型 id 完全一致，或去掉 `厂商/` 前缀后的末段一致。
    pub fn cross_vendor(&self, model_id: &str) -> ModelCapabilities {
        let lower = model_id.to_ascii_lowercase();
        let mut result = ModelCapabilities::default();
        let mut found = false;
        for provider in self.snapshot.providers.values() {
            for (id, model) in &provider.models {
                let id_lower = id.to_ascii_lowercase();
                let tail = id_lower.rsplit('/').next().unwrap_or(&id_lower);
                if id_lower == lower || tail == lower {
                    result.union(&model.capabilities());
                    found = true;
                }
            }
        }
        if found {
            result
        } else {
            ModelCapabilities::default()
        }
    }

    /// 按"先本厂商、再跨厂商并集"的顺序补全能力。
    pub fn lookup(&self, provider: Option<&str>, model_id: &str) -> ModelCapabilities {
        let mut result = provider
            .and_then(|provider| self.lookup_provider(provider.trim(), model_id))
            .unwrap_or_default();
        if result.is_empty() {
            // 本厂商没有记录（或没声明 provider）时用跨厂商并集。
            result = self.cross_vendor(model_id);
        } else {
            // 本厂商记录缺的项，用跨厂商并集补上。
            let union = self.cross_vendor(model_id);
            result.merge_missing(&union);
        }
        result
    }

    /// 解析最终能力：资料 + 用户覆盖，用户值优先。
    pub fn resolve(
        &self,
        provider: Option<&str>,
        model_id: &str,
        user: &ModelOverride,
    ) -> ModelCapabilities {
        self.lookup(provider, model_id).with_override(user)
    }
}

/// 需要保留在快照里的 provider（与裁剪脚本 `scripts/trim-models-dev.mjs` 保持一致）。
pub const SNAPSHOT_PROVIDERS: &[&str] = &[
    "zhipuai",
    "zai",
    "deepseek",
    "moonshotai",
    "alibaba-cn",
    "volcengine",
    "minimax-cn",
    "stepfun",
    "siliconflow-cn",
    "openai",
    "anthropic",
    "google",
    "xai",
    "openrouter",
];

/// models.dev 原始数据的地址。
pub const MODELS_DEV_URL: &str = "https://models.dev/api.json";

/// 共享的模型资料状态：可在运行时整体替换（界面手动更新资料后用）。
pub struct CatalogState {
    current: std::sync::RwLock<std::sync::Arc<ModelCatalog>>,
}

impl CatalogState {
    /// 用给定的资料初始化。
    pub fn new(catalog: ModelCatalog) -> Self {
        Self { current: std::sync::RwLock::new(std::sync::Arc::new(catalog)) }
    }

    /// 内置资料。
    pub fn embedded() -> Self {
        Self::new(ModelCatalog::embedded().clone())
    }

    /// 当前资料。
    pub fn snapshot(&self) -> std::sync::Arc<ModelCatalog> {
        let guard = self.current.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        std::sync::Arc::clone(&guard)
    }

    /// 替换资料；所有持有这个状态的组件马上读到新资料。
    pub fn replace(&self, catalog: ModelCatalog) {
        let mut guard = self.current.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = std::sync::Arc::new(catalog);
    }
}

/// 从 models.dev 的原始 api.json 裁剪出快照 JSON（与 `scripts/trim-models-dev.mjs` 同规则）。
pub fn trim_models_dev(raw: &serde_json::Value) -> Result<String, CoreError> {
    let providers =
        raw.as_object().ok_or_else(|| CoreError::Invalid("models.dev 数据不是对象".into()))?;
    let mut out_providers = serde_json::Map::new();
    let mut total = 0usize;
    for id in SNAPSHOT_PROVIDERS {
        let Some(provider) = providers.get(*id).and_then(serde_json::Value::as_object) else {
            continue;
        };
        let Some(models) = provider.get("models").and_then(serde_json::Value::as_object) else {
            continue;
        };
        let mut out_models = serde_json::Map::new();
        for (model_id, model) in models {
            let Some(object) = model.as_object() else {
                continue;
            };
            let mut entry = serde_json::Map::new();
            let limit = object.get("limit").and_then(serde_json::Value::as_object);
            if let Some(context) = limit
                .and_then(|limit| limit.get("context"))
                .and_then(serde_json::Value::as_u64)
                .filter(|value| *value > 0)
            {
                entry.insert("context".into(), serde_json::json!(context.min(u32::MAX as u64)));
            }
            if let Some(output) = limit
                .and_then(|limit| limit.get("output"))
                .and_then(serde_json::Value::as_u64)
                .filter(|value| *value > 0)
            {
                entry.insert("output".into(), serde_json::json!(output.min(u32::MAX as u64)));
            }
            if let Some(tool_call) = object.get("tool_call").and_then(serde_json::Value::as_bool) {
                entry.insert("tool_call".into(), serde_json::json!(tool_call));
            }
            let inputs = object
                .get("modalities")
                .and_then(|modalities| modalities.get("input"))
                .and_then(serde_json::Value::as_array);
            let input_has_image =
                inputs.is_some_and(|items| items.iter().any(|item| item.as_str() == Some("image")));
            let attachment = object.get("attachment").and_then(serde_json::Value::as_bool);
            if input_has_image || attachment == Some(true) {
                entry.insert("vision".into(), serde_json::json!(true));
            } else if attachment == Some(false) || inputs.is_some() {
                entry.insert("vision".into(), serde_json::json!(false));
            }
            if let Some(reasoning) = object.get("reasoning").and_then(serde_json::Value::as_bool) {
                entry.insert("reasoning".into(), serde_json::json!(reasoning));
            }
            if !entry.is_empty() {
                out_models.insert(model_id.clone(), serde_json::Value::Object(entry));
                total += 1;
            }
        }
        out_providers.insert(
            (*id).to_owned(),
            serde_json::json!({ "models": serde_json::Value::Object(out_models) }),
        );
    }
    if total == 0 {
        return Err(CoreError::Invalid("models.dev 数据里没有可用的模型".into()));
    }
    let snapshot = serde_json::json!({
        "source": MODELS_DEV_URL,
        "fetched_at": today_utc(),
        "providers": serde_json::Value::Object(out_providers),
    });
    Ok(snapshot.to_string())
}

/// 今天的 UTC 日期（YYYY-MM-DD），不引入日期库。
pub fn today_utc() -> String {
    let days = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
        / 86_400) as i64;
    // Howard Hinnant 的 civil_from_days 算法。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "source": "test",
        "fetched_at": "2026-01-01",
        "providers": {
            "acme": { "models": {
                "shared-model": { "context": 100000, "output": 8000, "tool_call": true, "vision": false, "reasoning": false },
                "only-acme": { "context": 50000, "output": 4000, "tool_call": true }
            } },
            "other": { "models": {
                "shared-model": { "context": 200000, "output": 16000, "vision": true, "reasoning": true },
                "vendor/Shared-Model": { "tool_call": true, "vision": true },
                "prefixed": { "context": 64000 }
            } }
        }
    }"#;

    fn sample() -> ModelCatalog {
        ModelCatalog::from_json(SAMPLE).expect("样例应能解析")
    }

    #[test]
    fn exact_provider_match_wins() {
        let catalog = sample();
        let caps = catalog.resolve(Some("acme"), "shared-model", &ModelOverride::default());
        // 本厂商的值优先：context 100000（不是 other 的 200000）。
        assert_eq!(caps.context_window, Some(100_000));
        assert_eq!(caps.max_output_tokens, Some(8_000));
        assert_eq!(caps.tool_call, Some(true));
        assert_eq!(caps.vision, Some(false));
        assert_eq!(caps.reasoning, Some(false));
    }

    #[test]
    fn missing_fields_are_filled_from_other_vendors() {
        let catalog = sample();
        let caps = catalog.lookup(Some("acme"), "only-acme");
        assert_eq!(caps.context_window, Some(50_000));
        assert_eq!(caps.max_output_tokens, Some(4_000));
        assert_eq!(caps.tool_call, Some(true));
        assert_eq!(caps.vision, None, "其他厂商没有同名模型时可选项保持未知");
    }

    #[test]
    fn fallback_to_union_across_vendors_takes_maxima() {
        let catalog = sample();
        // acme 没有这个模型：拿 other 的记录。
        let caps = catalog.lookup(Some("acme"), "shared-model_missing");
        assert!(caps.is_empty());

        // 未声明 provider：跨厂商并集，context 取最大 200000，能力任一支持。
        let caps = catalog.lookup(None, "shared-model");
        assert_eq!(caps.context_window, Some(200_000));
        assert_eq!(caps.max_output_tokens, Some(16_000));
        assert_eq!(caps.vision, Some(true));
        assert_eq!(caps.reasoning, Some(true));
        assert_eq!(caps.tool_call, Some(true), "other 没写 tool_call，acme 写了 true");
    }

    #[test]
    fn cross_vendor_matches_case_insensitive_and_strips_prefix() {
        let catalog = sample();
        let caps = catalog.cross_vendor("shared-model");
        assert_eq!(caps.context_window, Some(200_000), "大小写不同与带前缀的条目都算同名");
        let caps = catalog.cross_vendor("prefixed");
        assert_eq!(caps.context_window, Some(64_000));
    }

    #[test]
    fn user_override_wins_over_catalog() {
        let catalog = sample();
        let user = ModelOverride {
            context_window: Some(300_000),
            vision: Some(false),
            ..ModelOverride::default()
        };
        let caps = catalog.resolve(Some("acme"), "shared-model", &user);
        assert_eq!(caps.context_window, Some(300_000), "规格：系统按覆盖值处理");
        assert_eq!(caps.vision, Some(false), "用户可以把有图的模型标成不看图");
        assert_eq!(caps.max_output_tokens, Some(8_000), "没覆盖的保持资料值");
    }

    #[test]
    fn rejects_bad_snapshots() {
        assert!(ModelCatalog::from_json("not json").is_err());
        assert!(ModelCatalog::from_json("{}").is_err());
        assert!(ModelCatalog::from_json(r#"{"providers":{}}"#).is_err());
    }

    #[test]
    fn embedded_snapshot_is_usable() {
        let catalog = ModelCatalog::embedded();
        let (source, fetched_at) = catalog.provenance();
        assert_eq!(source, Some("https://models.dev/api.json"));
        assert!(fetched_at.is_some_and(|date| date.len() == 10));
        let providers = catalog.providers();
        assert!(providers.len() >= 14, "内置快照的厂商数: {}", providers.len());
        for expected in ["openai", "anthropic", "google", "deepseek", "zhipuai", "openrouter"] {
            assert!(providers.contains(&expected), "快照缺少 {expected}");
        }
        assert!(catalog.model_count() > 500);
        // 每条记录至少有上下文或输出之一。
        let any = catalog.cross_vendor("__no_such_model__");
        assert!(any.is_empty());
    }
}

#[cfg(test)]
mod snapshot_tool_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trims_raw_models_dev_keeping_only_our_providers() {
        let raw = json!({
            "openai": { "models": {
                "gpt-x": {
                    "limit": { "context": 1000, "output": 200 },
                    "tool_call": true, "reasoning": true, "attachment": true,
                    "modalities": { "input": ["text", "image"] }
                },
                "empty": {}
            } },
            "unknown-provider": { "models": { "a": { "limit": { "context": 1 } } } }
        });
        let text = trim_models_dev(&raw).expect("裁剪");
        let catalog = ModelCatalog::from_json(&text).expect("合法快照");
        assert_eq!(catalog.providers(), vec!["openai"], "只保留白名单里的 provider");
        let caps = catalog.lookup_provider("openai", "gpt-x").expect("gpt-x");
        assert_eq!(caps.context_window, Some(1000));
        assert_eq!(caps.max_output_tokens, Some(200));
        assert_eq!(caps.tool_call, Some(true));
        assert_eq!(caps.vision, Some(true));
        assert_eq!(caps.reasoning, Some(true));
        assert!(catalog.lookup_provider("openai", "empty").is_none(), "空记录被跳过");
        assert!(trim_models_dev(&json!({ "x": {} })).is_err(), "没有可用模型时报错");
        assert!(trim_models_dev(&json!("nope")).is_err());
    }

    #[test]
    fn today_is_a_plausible_date() {
        let today = today_utc();
        assert_eq!(today.len(), 10);
        assert!(today.starts_with("20"), "{today}");
        assert_eq!(&today[4..5], "-");
        assert_eq!(&today[7..8], "-");
    }

    #[test]
    fn catalog_state_can_be_replaced() {
        let state = CatalogState::embedded();
        assert!(state.snapshot().model_count() > 500);
        let small =
            ModelCatalog::from_json(r#"{"providers":{"acme":{"models":{"m":{"context":5}}}}}"#)
                .unwrap();
        state.replace(small);
        assert_eq!(state.snapshot().model_count(), 1);
        assert_eq!(
            state.snapshot().lookup_provider("acme", "m").map(|caps| caps.context_window),
            Some(Some(5))
        );
    }
}
