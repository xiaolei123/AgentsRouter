//! 用量与结束原因。

use serde::{Deserialize, Serialize};

/// token 用量。
///
/// `input_tokens` 是总输入，包含缓存命中与缓存写入的部分。Anthropic 的
/// `input_tokens` 不含缓存部分，适配器负责在两个口径之间换算。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// 总输入 token（含缓存）。
    pub input_tokens: u64,
    /// 输出 token。
    pub output_tokens: u64,
    /// 缓存命中的输入 token。
    pub cache_read_tokens: u64,
    /// 写入缓存的输入 token。
    pub cache_write_tokens: u64,
    /// 其中用于推理的输出 token。
    pub reasoning_tokens: u64,
}

impl Usage {
    /// 只有输入输出两项的用量。
    pub fn new(input_tokens: u64, output_tokens: u64) -> Self {
        Self { input_tokens, output_tokens, ..Self::default() }
    }

    /// 总 token 数。
    pub fn total(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    /// 不含缓存部分的输入 token（Anthropic 的口径）。
    pub fn uncached_input(&self) -> u64 {
        self.input_tokens
            .saturating_sub(self.cache_read_tokens)
            .saturating_sub(self.cache_write_tokens)
    }

    /// 累加另一份用量；零值字段不覆盖已有数值，便于合并流式里分批到达的用量。
    pub fn absorb(&mut self, other: &Self) {
        for (slot, value) in [
            (&mut self.input_tokens, other.input_tokens),
            (&mut self.output_tokens, other.output_tokens),
            (&mut self.cache_read_tokens, other.cache_read_tokens),
            (&mut self.cache_write_tokens, other.cache_write_tokens),
            (&mut self.reasoning_tokens, other.reasoning_tokens),
        ] {
            if value > 0 {
                *slot = value;
            }
        }
    }

    /// 全部为零。
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// 结束原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// 正常结束。
    Stop,
    /// 达到输出长度上限。
    Length,
    /// 以工具调用结束。
    ToolCalls,
    /// 内容被过滤。
    ContentFilter,
    /// 其他原因，保留原始字符串。
    Other(String),
}

impl StopReason {
    /// 适合写进日志的简短名称。
    pub fn label(&self) -> &str {
        match self {
            Self::Stop => "stop",
            Self::Length => "length",
            Self::ToolCalls => "tool_calls",
            Self::ContentFilter => "content_filter",
            Self::Other(reason) => reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncached_input_subtracts_cache() {
        let usage = Usage {
            input_tokens: 100,
            cache_read_tokens: 30,
            cache_write_tokens: 20,
            output_tokens: 7,
            reasoning_tokens: 0,
        };
        assert_eq!(usage.uncached_input(), 50);
        assert_eq!(usage.total(), 107);
    }

    #[test]
    fn absorb_keeps_nonzero_fields() {
        let mut usage = Usage::new(10, 0);
        usage.absorb(&Usage {
            input_tokens: 0,
            output_tokens: 5,
            cache_read_tokens: 3,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
        });
        assert_eq!(
            usage,
            Usage {
                input_tokens: 10,
                output_tokens: 5,
                cache_read_tokens: 3,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
            }
        );
    }

    #[test]
    fn stop_reason_labels() {
        assert_eq!(StopReason::ToolCalls.label(), "tool_calls");
        assert_eq!(StopReason::Other("end_turn".to_owned()).label(), "end_turn");
    }
}
