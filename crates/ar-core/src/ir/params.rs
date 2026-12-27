//! 输出参数与推理控制。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 输出相关参数：长度上限、采样、停止序列、结构化输出。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputParams {
    /// 输出长度上限。
    pub max_tokens: Option<u32>,
    /// 采样温度。
    pub temperature: Option<f64>,
    /// 核采样。
    pub top_p: Option<f64>,
    /// 停止序列。
    pub stop: Vec<String>,
    /// 存在惩罚。
    pub presence_penalty: Option<f64>,
    /// 频率惩罚。
    pub frequency_penalty: Option<f64>,
    /// 是否允许并行工具调用。
    pub parallel_tool_calls: Option<bool>,
    /// 结构化输出。
    pub response_format: Option<ResponseFormat>,
    /// 随机种子。
    pub seed: Option<u64>,
}

/// 结构化输出的三种形态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseFormat {
    /// 普通文本。
    Text,
    /// 任意 JSON 对象。
    JsonObject,
    /// 按 JSON Schema 输出。
    JsonSchema {
        name: Option<String>,
        description: Option<String>,
        schema: Value,
        strict: Option<bool>,
    },
}

/// 推理强度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// 关闭。
    None,
    /// 最低。
    Minimal,
    /// 低。
    Low,
    /// 中。
    Medium,
    /// 高。
    High,
    /// 最高（部分模型支持）。
    XHigh,
}

impl Effort {
    /// 从协议里的字符串解析；大小写不敏感。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "minimal" => Some(Self::Minimal),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "xhigh" | "x-high" => Some(Self::XHigh),
            _ => None,
        }
    }

    /// 协议里的字符串写法。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
        }
    }

    /// 推理强度对应的思考 token 预算，用于把强度换算成预算型协议（Messages）的取值。
    pub fn default_budget_tokens(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Minimal => 1_024,
            Self::Low => 2_048,
            Self::Medium => 8_192,
            Self::High => 16_384,
            Self::XHigh => 32_768,
        }
    }

    /// 从思考 token 预算反推强度。
    pub fn from_budget_tokens(budget: u32) -> Self {
        match budget {
            0 => Self::None,
            1..=1_024 => Self::Minimal,
            1_025..=4_096 => Self::Low,
            4_097..=12_288 => Self::Medium,
            12_289..=24_576 => Self::High,
            _ => Self::XHigh,
        }
    }
}

/// 推理摘要的详细程度（Responses 的 `reasoning.summary`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningSummary {
    /// 由模型决定。
    Auto,
    /// 简短。
    Concise,
    /// 详细。
    Detailed,
}

/// 推理控制。
///
/// 三个字段彼此独立：`enabled` 是显式开关，`effort` 是强度，`budget_tokens`
/// 是预算。出口适配器按目标厂商的推理风格取用能表达的那一个。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningParams {
    /// 显式开关；`None` 表示客户端没有指定。
    pub enabled: Option<bool>,
    /// 推理强度。
    pub effort: Option<Effort>,
    /// 思考 token 预算。
    pub budget_tokens: Option<u32>,
    /// 推理摘要的详细程度。
    pub summary: Option<ReasoningSummary>,
}

impl ReasoningParams {
    /// 客户端是否明确要求开启思考。
    pub fn is_enabled(&self) -> bool {
        match self.enabled {
            Some(enabled) => enabled,
            None => {
                self.effort.is_some_and(|effort| effort != Effort::None)
                    || self.budget_tokens.is_some_and(|budget| budget > 0)
            }
        }
    }

    /// 客户端是否明确关闭了思考。
    pub fn is_disabled(&self) -> bool {
        self.enabled == Some(false) || self.effort == Some(Effort::None)
    }

    /// 取强度；没有强度时由预算反推。
    pub fn effective_effort(&self) -> Option<Effort> {
        self.effort.or_else(|| self.budget_tokens.map(Effort::from_budget_tokens))
    }

    /// 取预算；没有预算时由强度换算。
    pub fn effective_budget(&self) -> Option<u32> {
        self.budget_tokens.or_else(|| self.effort.map(Effort::default_budget_tokens))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effort_parse_and_render() {
        for effort in [
            Effort::None,
            Effort::Minimal,
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::XHigh,
        ] {
            assert_eq!(Effort::parse(effort.as_str()), Some(effort));
        }
        assert_eq!(Effort::parse("HIGH"), Some(Effort::High));
        assert_eq!(Effort::parse("sideways"), None);
    }

    #[test]
    fn budget_and_effort_are_consistent() {
        // 强度 → 预算 → 强度 应当回到原值。
        for effort in [Effort::Minimal, Effort::Low, Effort::Medium, Effort::High, Effort::XHigh] {
            assert_eq!(Effort::from_budget_tokens(effort.default_budget_tokens()), effort);
        }
        assert_eq!(Effort::from_budget_tokens(0), Effort::None);
    }

    #[test]
    fn enabled_detection() {
        let mut params = ReasoningParams::default();
        assert!(!params.is_enabled());
        assert!(!params.is_disabled());

        params.effort = Some(Effort::High);
        assert!(params.is_enabled());
        assert_eq!(params.effective_budget(), Some(16_384));

        params = ReasoningParams { budget_tokens: Some(3_000), ..ReasoningParams::default() };
        assert!(params.is_enabled());
        assert_eq!(params.effective_effort(), Some(Effort::Low));

        params.enabled = Some(false);
        assert!(params.is_disabled());
    }
}
