//! 路由：把客户端请求的模型名解析成有序目标列表；生成模型列表端点的内容。
//!
//! 解析顺序（规格 `routing/model-routes`）：
//! 1. 用户定义的别名优先；
//! 2. `厂商/模型` 写法（首段是已配置厂商的 id 时只解析到该厂商；否则整串当普通模型名）；
//! 3. 同名自动聚合：所有已启用且提供该模型名的厂商，按厂商优先级排序，去掉按模型
//!    排除的厂商。
//!
//! 每个目标由厂商、该厂商的协议端点（同协议优先，否则 Messages、Responses、
//! Chat Completions）与上游模型名组成。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::ModelOverride;
use crate::health::TargetRef;
use crate::model_catalog::{ModelCapabilities, ModelCatalog};
use crate::protocol::Protocol;
use crate::snapshot::ConfigSnapshot;
use crate::store::ModelRecord;

/// 客户端协议没有同名端点时的回退顺序。
pub const FALLBACK_ORDER: [Protocol; 3] =
    [Protocol::Messages, Protocol::Responses, Protocol::ChatCompletions];

/// 一个尝试目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// 厂商 id。
    pub vendor_id: String,
    /// 该厂商上使用的协议端点。
    pub protocol: Protocol,
    /// 上游模型名。
    pub upstream_model: String,
}

impl Target {
    /// 「厂商/模型」形式的显示与响应头值。
    pub fn display(&self) -> String {
        format!("{}/{}", self.vendor_id, self.upstream_model)
    }

    /// 健康登记用的引用。
    pub fn health_ref(&self) -> TargetRef {
        TargetRef::new(self.vendor_id.clone(), self.protocol, self.upstream_model.clone())
    }
}

/// 解析失败（未知模型）。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("未知模型: {model}（{reason}）")]
pub struct RouteError {
    /// 客户端请求的模型名。
    pub model: String,
    /// 原因说明。
    pub reason: String,
}

impl RouteError {
    fn new(model: &str, reason: impl Into<String>) -> Self {
        Self { model: model.to_owned(), reason: reason.into() }
    }
}

/// 为厂商选端点：客户端协议相同优先；否则按 Messages、Responses、Chat Completions 顺序。
pub fn pick_protocol(vendor: &crate::config::Vendor, client: Protocol) -> Option<Protocol> {
    if vendor.base_url(client).is_some() {
        return Some(client);
    }
    FALLBACK_ORDER.into_iter().find(|protocol| vendor.base_url(*protocol).is_some())
}

/// 某个模型记录是否可见：`hidden` 覆盖优先；没覆盖时只有对话类模型可见。
pub fn record_visible(snapshot: &ConfigSnapshot, record: &ModelRecord) -> bool {
    match snapshot
        .overrides
        .get(&(record.vendor_id.clone(), record.model_id.clone()))
        .and_then(|value| value.hidden)
    {
        Some(hidden) => !hidden,
        None => record.is_chat,
    }
}

/// 某厂商的某个模型是否被隐藏（只看显式隐藏）。
pub fn model_hidden(snapshot: &ConfigSnapshot, vendor_id: &str, model_id: &str) -> bool {
    snapshot
        .overrides
        .get(&(vendor_id.to_owned(), model_id.to_owned()))
        .and_then(|value| value.hidden)
        .unwrap_or(false)
}

/// 解析模型名为有序目标列表。
pub fn resolve(
    snapshot: &ConfigSnapshot,
    client: Protocol,
    model: &str,
) -> Result<Vec<Target>, RouteError> {
    let model = model.trim();
    if model.is_empty() {
        return Err(RouteError::new(model, "模型名为空"));
    }

    // 1. 别名（有目标的路由规则）优先于同名模型。
    if let Some(rule) =
        snapshot.route_rules.iter().find(|rule| rule.name == model && rule.is_alias())
    {
        let mut targets = Vec::new();
        for target in &rule.targets {
            let Some(vendor) = snapshot.vendor(&target.vendor_id) else {
                continue;
            };
            if !vendor.enabled {
                continue;
            }
            if model_hidden(snapshot, &vendor.id, &target.model) {
                continue;
            }
            let Some(protocol) = pick_protocol(vendor, client) else {
                continue;
            };
            targets.push(Target {
                vendor_id: vendor.id.clone(),
                protocol,
                upstream_model: target.model.clone(),
            });
        }
        if targets.is_empty() {
            return Err(RouteError::new(model, "别名的目标厂商均已停用、不可用或模型已隐藏"));
        }
        return Ok(targets);
    }

    // 2. 指定厂商的写法：首段是已配置厂商的 id。
    if let Some((prefix, rest)) = model.split_once('/') {
        if let Some(vendor) = snapshot.vendor(prefix) {
            if !vendor.enabled {
                return Err(RouteError::new(model, format!("厂商 {prefix} 已停用")));
            }
            let rest = rest.trim();
            if rest.is_empty() {
                return Err(RouteError::new(model, "缺少模型名"));
            }
            if model_hidden(snapshot, &vendor.id, rest) {
                return Err(RouteError::new(model, "模型已隐藏"));
            }
            let Some(protocol) = pick_protocol(vendor, client) else {
                return Err(RouteError::new(model, format!("厂商 {prefix} 没有配置任何协议地址")));
            };
            return Ok(vec![Target {
                vendor_id: vendor.id.clone(),
                protocol,
                upstream_model: rest.to_owned(),
            }]);
        }
        // 首段不是任何厂商的 id：整串当普通模型名，继续走自动聚合。
    }

    // 3. 同名自动聚合。
    let excluded: &[String] = snapshot
        .route_rules
        .iter()
        .find(|rule| rule.name == model)
        .map(|rule| rule.excluded_vendors.as_slice())
        .unwrap_or(&[]);
    let mut candidates: Vec<&crate::config::Vendor> = snapshot
        .enabled_vendors()
        .filter(|vendor| !excluded.iter().any(|id| id == &vendor.id))
        .collect();
    // 快照按优先级排好序；这里再排一次，手工构造的快照也按同样规则。
    candidates.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.name.cmp(&b.name)));
    let mut targets = Vec::new();
    for vendor in candidates {
        let provides = snapshot
            .models_of(&vendor.id)
            .any(|record| record.model_id == model && record_visible(snapshot, record));
        if !provides {
            continue;
        }
        let Some(protocol) = pick_protocol(vendor, client) else {
            continue;
        };
        targets.push(Target {
            vendor_id: vendor.id.clone(),
            protocol,
            upstream_model: model.to_owned(),
        });
    }
    if targets.is_empty() {
        return Err(RouteError::new(model, "没有已启用的厂商提供该模型"));
    }
    Ok(targets)
}

/// 模型列表端点里的一条。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedModel {
    /// 条目 id：公开名是模型名（或别名），厂商条目是 `厂商 id/模型名`。
    pub id: String,
    /// 厂商条目对应的厂商 id。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor_id: Option<String>,
    /// 厂商条目对应的上游模型名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream_model: Option<String>,
    /// 上下文窗口。
    pub context_window: Option<u32>,
    /// 最大输出长度。
    pub max_output_tokens: Option<u32>,
    /// 是否支持工具调用。
    pub tool_call: Option<bool>,
    /// 是否支持图片输入。
    pub vision: Option<bool>,
    /// 是否支持推理。
    pub reasoning: Option<bool>,
}

impl ListedModel {
    fn from_capabilities(
        id: String,
        vendor_id: Option<String>,
        upstream_model: Option<String>,
        caps: ModelCapabilities,
    ) -> Self {
        Self {
            id,
            vendor_id,
            upstream_model,
            context_window: caps.context_window,
            max_output_tokens: caps.max_output_tokens,
            tool_call: caps.tool_call,
            vision: caps.vision,
            reasoning: caps.reasoning,
        }
    }
}

/// 某厂商某模型的能力（资料 + 用户覆盖）。
pub fn capabilities_for(
    snapshot: &ConfigSnapshot,
    catalog: &ModelCatalog,
    vendor_id: &str,
    model_id: &str,
) -> ModelCapabilities {
    let provider =
        snapshot.vendor(vendor_id).and_then(|vendor| vendor.models_dev_provider.as_deref());
    let user: ModelOverride = snapshot
        .overrides
        .get(&(vendor_id.to_owned(), model_id.to_owned()))
        .cloned()
        .unwrap_or_default();
    let base = match snapshot.vendor(vendor_id) {
        Some(vendor) => {
            catalog.resolve(vendor.models_dev_provider.as_deref().or(provider), model_id, &user)
        }
        None => catalog.resolve(None, model_id, &user),
    };
    base
}

/// 公开模型名是否与厂商标识冲突（首段是某个已配置厂商的 id）。
fn conflicts_with_vendor_id(snapshot: &ConfigSnapshot, name: &str) -> bool {
    name.split_once('/').is_some_and(|(prefix, _)| snapshot.vendor(prefix).is_some())
}

/// 生成出口模型端点的完整条目集：公开模型名（含别名）与每个「厂商/模型」条目。
/// 列表端点只输出其中的公开条目；按 id 查询（`GET /v1/models/{id}`）在这个完整集合里找。
pub fn list_models(snapshot: &ConfigSnapshot, catalog: &ModelCatalog) -> Vec<ListedModel> {
    let mut public: BTreeMap<String, ModelCapabilities> = BTreeMap::new();
    let mut vendor_entries: Vec<ListedModel> = Vec::new();

    for vendor in snapshot.enabled_vendors() {
        for record in snapshot.models_of(&vendor.id) {
            if !record_visible(snapshot, record) {
                continue;
            }
            let caps = capabilities_for(snapshot, catalog, &vendor.id, &record.model_id);
            // 「厂商/模型」条目。
            vendor_entries.push(ListedModel::from_capabilities(
                format!("{}/{}", vendor.id, record.model_id),
                Some(vendor.id.clone()),
                Some(record.model_id.clone()),
                caps,
            ));
            // 公开名：与厂商标识冲突的模型名不进入公开列表。
            if conflicts_with_vendor_id(snapshot, &record.model_id) {
                continue;
            }
            let entry = public.entry(record.model_id.clone()).or_default();
            entry.union(&caps);
        }
    }

    // 别名也是可用的公开模型名；与同名模型同时存在时以别名指向的目标为准。
    for rule in snapshot.route_rules.iter().filter(|rule| rule.is_alias()) {
        if conflicts_with_vendor_id(snapshot, &rule.name) {
            continue;
        }
        let mut caps = ModelCapabilities::default();
        for target in &rule.targets {
            if let Some(vendor) = snapshot.vendor(&target.vendor_id).filter(|vendor| vendor.enabled)
            {
                caps.union(&capabilities_for(snapshot, catalog, &vendor.id, &target.model));
            }
        }
        public.insert(rule.name.clone(), caps);
    }

    let mut out: Vec<ListedModel> = public
        .into_iter()
        .map(|(name, caps)| ListedModel::from_capabilities(name, None, None, caps))
        .collect();
    vendor_entries.sort_by(|a, b| {
        let priority = |vendor_id: Option<&str>| {
            snapshot
                .vendor(vendor_id.unwrap_or_default())
                .map(|vendor| vendor.priority)
                .unwrap_or(i64::MAX)
        };
        priority(a.vendor_id.as_deref())
            .cmp(&priority(b.vendor_id.as_deref()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out.extend(vendor_entries);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AliasTarget, Endpoint, RouteRule, Vendor};

    fn vendor(id: &str, priority: i64, protocols: &[Protocol]) -> Vendor {
        let mut vendor = Vendor::new(format!("厂商{id}"), format!("key-{id}"));
        vendor.id = id.to_owned();
        vendor.priority = priority;
        vendor.endpoints = protocols
            .iter()
            .map(|protocol| Endpoint {
                protocol: *protocol,
                base_url: "https://api.example.com/v1".to_owned(),
            })
            .collect();
        vendor
    }

    fn model(vendor_id: &str, model_id: &str) -> ModelRecord {
        ModelRecord {
            vendor_id: vendor_id.to_owned(),
            model_id: model_id.to_owned(),
            is_chat: true,
            manual: false,
        }
    }

    fn snapshot() -> ConfigSnapshot {
        ConfigSnapshot {
            vendors: vec![
                vendor("A", 1, &[Protocol::ChatCompletions, Protocol::Messages]),
                vendor("B", 2, &[Protocol::Messages, Protocol::Responses]),
                vendor("C", 3, &[Protocol::ChatCompletions]),
            ],
            models: vec![
                model("A", "m"),
                model("A", "only-a"),
                model("B", "m"),
                model("B", "b-model"),
                model("A", "a-model"),
                model("C", "c-model"),
            ],
            ..ConfigSnapshot::default()
        }
    }

    fn ids(targets: &[Target]) -> Vec<String> {
        targets.iter().map(|target| target.display()).collect()
    }

    #[test]
    fn same_name_aggregates_by_priority() {
        let snapshot = snapshot();
        let targets = resolve(&snapshot, Protocol::Messages, "m").expect("解析");
        assert_eq!(
            targets,
            vec![
                Target {
                    vendor_id: "A".to_owned(),
                    protocol: Protocol::Messages,
                    upstream_model: "m".to_owned()
                },
                Target {
                    vendor_id: "B".to_owned(),
                    protocol: Protocol::Messages,
                    upstream_model: "m".to_owned()
                },
            ],
            "A（优先级高）在前；同名缺省端点按客户端协议选"
        );
        // 只有一家提供。
        let only = resolve(&snapshot, Protocol::ChatCompletions, "only-a").expect("解析");
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].vendor_id, "A");

        // 调整优先级：B 移到 A 之前。
        let mut reordered = snapshot.clone();
        reordered.vendors[0].priority = 5;
        let targets = resolve(&reordered, Protocol::Messages, "m").expect("解析");
        assert_eq!(
            targets.iter().map(|t| t.vendor_id.as_str()).collect::<Vec<_>>(),
            vec!["B", "A"]
        );
    }

    #[test]
    fn per_model_exclusion_only_affects_that_model() {
        let mut snapshot = snapshot();
        snapshot.route_rules.push(RouteRule {
            name: "m".to_owned(),
            targets: vec![],
            excluded_vendors: vec!["A".to_owned()],
        });
        let targets = resolve(&snapshot, Protocol::Messages, "m").expect("解析");
        assert_eq!(targets.iter().map(|t| t.vendor_id.as_str()).collect::<Vec<_>>(), vec!["B"]);
        // 其他模型仍含 A。
        let other = resolve(&snapshot, Protocol::Messages, "only-a").expect("解析");
        assert_eq!(other[0].vendor_id, "A");
        assert_eq!(ids(&other), vec!["A/only-a"]);
    }

    #[test]
    fn vendor_pinned_syntax() {
        let snapshot = snapshot();
        let targets = resolve(&snapshot, Protocol::Messages, "C/c-model").expect("解析");
        assert_eq!(
            targets,
            vec![Target {
                vendor_id: "C".to_owned(),
                protocol: Protocol::ChatCompletions,
                upstream_model: "c-model".to_owned(),
            }],
            "C 只有 Chat 端点：回退到 Chat Completions"
        );

        // 首段不是任何厂商：整串当普通模型名。
        let mut with_slash_model = snapshot.clone();
        with_slash_model.models.push(model("A", "someorg/somemodel"));
        let targets = resolve(&with_slash_model, Protocol::ChatCompletions, "someorg/somemodel")
            .expect("解析");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].vendor_id, "A");
        assert_eq!(targets[0].upstream_model, "someorg/somemodel");

        // 没有厂商叫 someorg，也没有这样的模型 → 未知。
        let err =
            resolve(&snapshot, Protocol::ChatCompletions, "someorg/somemodel").expect_err("应未知");
        assert_eq!(err.model, "someorg/somemodel");
    }

    #[test]
    fn model_named_like_vendor_prefix_is_pinned_only() {
        let mut snapshot = snapshot();
        // 厂商 A 的一个模型名本身以 "A/" 开头。
        snapshot.models.push(model("A", "A/weird"));
        // 公开列表里不出现（与厂商标识同名），但「厂商/模型」条目在。
        let listed = list_models(&snapshot, ModelCatalog::embedded());
        assert!(listed.iter().all(|entry| entry.id != "A/weird"), "冲突的模型名不进公开列表");
        assert!(listed.iter().any(|entry| entry.id == "A/A/weird"), "通过所属厂商写法列出");
        // 请求 "A/weird" 被解析为厂商标识 A + 模型 weird。
        let targets = resolve(&snapshot, Protocol::Messages, "A/weird").expect("解析");
        assert_eq!(targets[0].upstream_model, "weird");
        // 要访问那个名字里带斜杠的模型，写 A/A/weird。
        let targets = resolve(&snapshot, Protocol::Messages, "A/A/weird").expect("解析");
        assert_eq!(targets[0].vendor_id, "A");
        assert_eq!(targets[0].upstream_model, "A/weird");
    }

    #[test]
    fn alias_takes_priority_over_model_with_same_name() {
        let mut snapshot = snapshot();
        snapshot.route_rules.push(RouteRule {
            name: "coding".to_owned(),
            targets: vec![
                AliasTarget { vendor_id: "B".to_owned(), model: "b-model".to_owned() },
                AliasTarget { vendor_id: "A".to_owned(), model: "a-model".to_owned() },
            ],
            excluded_vendors: vec![],
        });
        let targets = resolve(&snapshot, Protocol::Messages, "coding").expect("解析");
        assert_eq!(ids(&targets), vec!["B/b-model", "A/a-model"]);

        // 别名与同名模型同时存在：按别名解析。
        snapshot.route_rules.push(RouteRule {
            name: "m".to_owned(),
            targets: vec![AliasTarget { vendor_id: "C".to_owned(), model: "c-model".to_owned() }],
            excluded_vendors: vec![],
        });
        let targets = resolve(&snapshot, Protocol::Messages, "m").expect("解析");
        assert_eq!(ids(&targets), vec!["C/c-model"]);
    }

    #[test]
    fn endpoint_selection_order() {
        let snapshot = snapshot();
        // Messages 客户端，A 同时有 Messages 与 Chat：选 Messages。
        let targets = resolve(&snapshot, Protocol::Messages, "only-a").expect("解析");
        assert_eq!(targets[0].protocol, Protocol::Messages);
        // Chat 客户端请求只有 Messages 与 Responses 的 B：选 Messages。
        let targets = resolve(&snapshot, Protocol::ChatCompletions, "b-model").expect("解析");
        assert_eq!(targets[0].protocol, Protocol::Messages);
        // Chat 客户端请求只有 Chat 的 C：Chat。
        let targets = resolve(&snapshot, Protocol::ChatCompletions, "c-model").expect("解析");
        assert_eq!(targets[0].protocol, Protocol::ChatCompletions);
        // Responses 客户端请求只有 Chat 的 C：回退到 Chat。
        let targets = resolve(&snapshot, Protocol::Responses, "c-model").expect("解析");
        assert_eq!(targets[0].protocol, Protocol::ChatCompletions);
        // 只有 Responses 可用时选 Responses。
        let mut only_responses = snapshot.clone();
        only_responses.vendors.push(vendor("D", 4, &[Protocol::Responses]));
        only_responses.models.push(model("D", "d-model"));
        let targets = resolve(&only_responses, Protocol::Messages, "d-model").expect("解析");
        assert_eq!(targets[0].protocol, Protocol::Responses);
    }

    #[test]
    fn unknown_and_disabled_vendors() {
        let snapshot = snapshot();
        let err = resolve(&snapshot, Protocol::Messages, "nope").expect_err("应未知");
        assert!(err.to_string().contains("nope"), "{err}");

        let mut disabled = snapshot.clone();
        disabled.vendors[0].enabled = false;
        // 自动聚合不再含 A。
        let targets = resolve(&disabled, Protocol::Messages, "m").expect("解析");
        assert_eq!(targets.iter().map(|t| t.vendor_id.as_str()).collect::<Vec<_>>(), vec!["B"]);
        // 指定 A 的写法返回未知（404）。
        let err = resolve(&disabled, Protocol::Messages, "A/only-a").expect_err("应 404");
        assert!(err.to_string().contains("A/only-a"));
        // 仅由 A 提供的模型变未知。
        assert!(resolve(&disabled, Protocol::Messages, "only-a").is_err());
    }

    #[test]
    fn hidden_models_are_not_routable() {
        let mut snapshot = snapshot();
        for vendor_id in ["A", "B"] {
            snapshot.overrides.insert(
                (vendor_id.to_owned(), "m".to_owned()),
                ModelOverride { hidden: Some(true), ..ModelOverride::default() },
            );
        }
        assert!(resolve(&snapshot, Protocol::Messages, "m").is_err(), "全部隐藏 → 404");
        assert!(resolve(&snapshot, Protocol::Messages, "A/m").is_err(), "指定厂商写法也被隐藏");

        // 只隐藏 A 的 m：自动聚合仍可用 B，排除 A。
        let mut only_a = self::snapshot();
        only_a.overrides.insert(
            ("A".to_owned(), "m".to_owned()),
            ModelOverride { hidden: Some(true), ..ModelOverride::default() },
        );
        let targets = resolve(&only_a, Protocol::Messages, "m").expect("解析");
        assert_eq!(targets.iter().map(|t| t.vendor_id.as_str()).collect::<Vec<_>>(), vec!["B"]);
        assert!(resolve(&only_a, Protocol::Messages, "A/m").is_err());
    }

    #[test]
    fn model_list_contains_public_names_and_vendor_entries() {
        let snapshot = snapshot();
        let listed = list_models(&snapshot, ModelCatalog::embedded());
        let all_ids: Vec<&str> = listed.iter().map(|entry| entry.id.as_str()).collect();
        for expected in ["m", "A/m", "B/m", "only-a", "A/only-a", "B/b-model", "coding-not-there"] {
            if expected == "coding-not-there" {
                assert!(!all_ids.contains(&expected));
                continue;
            }
            assert!(all_ids.contains(&expected), "缺少 {expected}: {all_ids:?}");
        }
        let public = listed.iter().find(|entry| entry.id == "m").expect("公开 m");
        assert!(public.vendor_id.is_none());
        let vendor_a = listed.iter().find(|entry| entry.id == "A/m").expect("A/m");
        assert_eq!(vendor_a.vendor_id.as_deref(), Some("A"));
        assert_eq!(vendor_a.upstream_model.as_deref(), Some("m"));
        // 顺序：公开名在前（按字母），再按厂商优先级排列厂商条目。
        let first_vendor_entry = listed.iter().position(|entry| entry.vendor_id.is_some()).unwrap();
        assert!(listed[..first_vendor_entry].iter().all(|entry| entry.vendor_id.is_none()));
        assert_eq!(listed[first_vendor_entry].id, "A/a-model");
    }

    #[test]
    fn model_list_hides_hidden_and_non_chat_models() {
        let mut snapshot = snapshot();
        for vendor_id in ["A", "B"] {
            snapshot.overrides.insert(
                (vendor_id.to_owned(), "m".to_owned()),
                ModelOverride { hidden: Some(true), ..ModelOverride::default() },
            );
        }
        // 非对话模型默认隐藏，取消隐藏后显示。
        snapshot.models.push(ModelRecord {
            vendor_id: "A".to_owned(),
            model_id: "text-embedding-3-small".to_owned(),
            is_chat: false,
            manual: false,
        });
        let listed = list_models(&snapshot, ModelCatalog::embedded());
        let ids: Vec<&str> = listed.iter().map(|entry| entry.id.as_str()).collect();
        for hidden in ["m", "A/m", "B/m", "text-embedding-3-small", "A/text-embedding-3-small"] {
            assert!(!ids.contains(&hidden), "{hidden} 不应出现: {ids:?}");
        }
        snapshot.overrides.insert(
            ("A".to_owned(), "text-embedding-3-small".to_owned()),
            ModelOverride { hidden: Some(false), ..ModelOverride::default() },
        );
        let listed = list_models(&snapshot, ModelCatalog::embedded());
        let ids: Vec<&str> = listed.iter().map(|entry| entry.id.as_str()).collect();
        assert!(ids.contains(&"text-embedding-3-small"));
        assert!(ids.contains(&"A/text-embedding-3-small"));
    }

    #[test]
    fn model_list_includes_aliases_and_union_capabilities() {
        let mut snapshot = snapshot();
        snapshot.vendors[0].models_dev_provider = Some("openai".to_owned());
        snapshot.vendors[1].models_dev_provider = Some("openai".to_owned());
        snapshot.route_rules.push(RouteRule {
            name: "coding".to_owned(),
            targets: vec![AliasTarget { vendor_id: "A".to_owned(), model: "only-a".to_owned() }],
            excluded_vendors: vec![],
        });
        // 用户覆盖：把 m 的上下文窗口改成 200000。
        snapshot.overrides.insert(
            ("A".to_owned(), "m".to_owned()),
            ModelOverride { context_window: Some(200_000), ..ModelOverride::default() },
        );
        let listed = list_models(&snapshot, ModelCatalog::embedded());
        let coding = listed.iter().find(|entry| entry.id == "coding").expect("别名出现在公开列表");
        assert!(coding.vendor_id.is_none());
        let public_m = listed.iter().find(|entry| entry.id == "m").expect("公开 m");
        assert_eq!(public_m.context_window, Some(200_000));
        let a_m = listed.iter().find(|entry| entry.id == "A/m").expect("A/m");
        assert_eq!(a_m.context_window, Some(200_000), "用户覆盖值优先");
    }

    #[test]
    fn alias_with_disabled_vendor_is_skipped() {
        let mut snapshot = snapshot();
        snapshot.route_rules.push(RouteRule {
            name: "coding".to_owned(),
            targets: vec![
                AliasTarget { vendor_id: "A".to_owned(), model: "a-model".to_owned() },
                AliasTarget { vendor_id: "B".to_owned(), model: "b-model".to_owned() },
            ],
            excluded_vendors: vec![],
        });
        snapshot.vendors[0].enabled = false;
        let targets = resolve(&snapshot, Protocol::Messages, "coding").expect("解析");
        assert_eq!(ids(&targets), vec!["B/b-model"]);
    }
}
