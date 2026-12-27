//! 统一的流事件。
//!
//! 出口适配器把厂商的流解析成 [`StreamEvent`]，入口协议的流写出器再转成客户端
//! 的事件。事件序列的约定：
//!
//! - `Started` 与 `Ping` 是生命周期事件，不代表上游已经产出了内容。
//! - 内容事件按到达顺序给出；`ToolCallDelta` 的 `index` 与之前的 `ToolCallStarted` 对应。
//! - `Finished` 一定在最后出现一次；其后不再有内容事件。

use serde::{Deserialize, Serialize};

use super::{OpaqueState, StopReason, Usage};

/// 一个流事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamEvent {
    /// 上游已接受请求并开始响应。
    Started,
    /// 文本增量。
    TextDelta(String),
    /// 推理文本增量。
    ReasoningDelta(String),
    /// 拒绝说明增量。
    RefusalDelta(String),
    /// 厂商签发的推理状态（签名或加密内容）。
    OpaqueState(OpaqueState),
    /// 一个工具调用开始。
    ToolCallStarted {
        /// 工具调用在本轮输出里的序号。
        index: usize,
        /// 调用 id。
        call_id: String,
        /// 工具名。
        name: String,
    },
    /// 工具调用参数的增量。
    ToolCallDelta {
        /// 工具调用序号。
        index: usize,
        /// 参数 JSON 文本的一个分片。
        delta: String,
    },
    /// 一个工具调用的参数发完。
    ToolCallFinished {
        /// 工具调用序号。
        index: usize,
    },
    /// 用量。
    Usage(Usage),
    /// 流结束。
    Finished {
        /// 结束原因。
        reason: StopReason,
    },
    /// 保活。
    Ping,
}

impl StreamEvent {
    /// 是否为"实质内容"：提交边界只认这些事件。生命周期事件与推理状态不算，
    /// 因为它们对客户端还没有可用价值，上游此时失败仍然可以无损切换。
    pub fn is_substantive(&self) -> bool {
        match self {
            Self::TextDelta(_)
            | Self::ReasoningDelta(_)
            | Self::RefusalDelta(_)
            | Self::ToolCallStarted { .. }
            | Self::ToolCallDelta { .. }
            | Self::ToolCallFinished { .. }
            | Self::Finished { .. } => true,
            Self::Started | Self::OpaqueState(_) | Self::Usage(_) | Self::Ping => false,
        }
    }

    /// 这条事件产生的内容字符数（只统计文本、推理、拒绝与工具参数增量）。
    pub fn output_chars(&self) -> u64 {
        match self {
            Self::TextDelta(text) | Self::ReasoningDelta(text) | Self::RefusalDelta(text) => {
                text.chars().count() as u64
            }
            Self::ToolCallDelta { delta, .. } => delta.chars().count() as u64,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_events_do_not_count_as_substantive() {
        assert!(!StreamEvent::Started.is_substantive());
        assert!(!StreamEvent::Ping.is_substantive());
        assert!(!StreamEvent::Usage(Usage::new(1, 0)).is_substantive());
    }

    #[test]
    fn content_events_count_as_substantive() {
        assert!(StreamEvent::TextDelta("你".to_owned()).is_substantive());
        assert!(StreamEvent::ReasoningDelta("想".to_owned()).is_substantive());
        assert!(StreamEvent::RefusalDelta("不能".to_owned()).is_substantive());
        assert!(StreamEvent::ToolCallStarted {
            index: 0,
            call_id: "c".to_owned(),
            name: "f".to_owned(),
        }
        .is_substantive());
        assert!(StreamEvent::ToolCallDelta { index: 0, delta: "{".to_owned() }.is_substantive());
        assert!(StreamEvent::Finished { reason: StopReason::Stop }.is_substantive());
    }

    #[test]
    fn output_chars_counts_content_deltas_only() {
        assert_eq!(StreamEvent::TextDelta("你好a".to_owned()).output_chars(), 3);
        assert_eq!(StreamEvent::ReasoningDelta("想".to_owned()).output_chars(), 1);
        assert_eq!(StreamEvent::RefusalDelta("不".to_owned()).output_chars(), 1);
        assert_eq!(
            StreamEvent::ToolCallDelta { index: 0, delta: "{\"a\":1}".to_owned() }.output_chars(),
            7
        );
        assert_eq!(StreamEvent::Started.output_chars(), 0);
        assert_eq!(StreamEvent::Ping.output_chars(), 0);
        assert_eq!(StreamEvent::Usage(Usage::new(3, 4)).output_chars(), 0);
    }
}
