//! 三种协议共用的转换上下文与工具。

use serde_json::Value;
use uuid::Uuid;

use crate::ir::{
    push_loss, ContentBlock, InputItem, Loss, LossKind, OpaqueState, StopReason, StreamEvent, Usage,
};

/// 推理参数的风格：不同厂商即使讲同一种协议，推理控制的写法也不同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningStyle {
    /// 不支持任何推理控制参数。
    None,
    /// Chat：顶层 `reasoning_effort`。
    ChatEffort,
    /// Chat：`thinking: {"type":"enabled","budget_tokens":N}`（智谱等）。
    ChatThinkingObject,
    /// Chat：`enable_thinking: true/false`（通义等）。
    ChatEnableThinking,
    /// Chat：`reasoning: {"effort":...,"max_tokens":...}`（OpenRouter 等）。
    ChatReasoningObject,
    /// Messages：`thinking: {"type":"enabled","budget_tokens":N}`。
    MessagesThinking,
    /// Responses：`reasoning: {"effort":...,"summary":...}`。
    ResponsesReasoning,
}

impl ReasoningStyle {
    /// 某种协议没有指定风格时使用的默认风格。
    pub fn default_for(protocol: crate::protocol::Protocol) -> Self {
        use crate::protocol::Protocol;
        match protocol {
            Protocol::ChatCompletions => Self::ChatEffort,
            Protocol::Messages => Self::MessagesThinking,
            Protocol::Responses => Self::ResponsesReasoning,
        }
    }

    /// 是否为 Chat Completions 协议的风格。
    pub fn is_chat(self) -> bool {
        matches!(
            self,
            Self::None
                | Self::ChatEffort
                | Self::ChatThinkingObject
                | Self::ChatEnableThinking
                | Self::ChatReasoningObject
        )
    }
}

/// 构造上游请求时的上下文。
#[derive(Debug, Clone)]
pub struct UpstreamContext<'a> {
    /// 目标厂商的内部 id，决定推理状态能否还原。
    pub vendor_id: &'a str,
    /// 上游模型名。
    pub upstream_model: &'a str,
    /// 厂商的推理参数风格；`None` 表示使用协议默认风格。
    pub reasoning_style: Option<ReasoningStyle>,
    /// 模型已知的最大输出长度，用于补默认值。
    pub max_output_tokens: Option<u32>,
    /// Chat：系统提示词使用 `developer` 角色。
    pub developer_role: bool,
    /// Chat：流式时附带 `stream_options.include_usage`。
    pub stream_options: bool,
    /// Chat：回放没有签名的推理文本（`reasoning_content`，DeepSeek 风格）。
    pub echo_reasoning_content: bool,
}

impl<'a> UpstreamContext<'a> {
    /// 只有厂商与模型名的最小上下文，其余取保守默认值。
    pub fn new(vendor_id: &'a str, upstream_model: &'a str) -> Self {
        Self {
            vendor_id,
            upstream_model,
            reasoning_style: None,
            max_output_tokens: None,
            developer_role: false,
            stream_options: true,
            echo_reasoning_content: false,
        }
    }

    /// 实际生效的推理风格。
    pub fn effective_style(&self, protocol: crate::protocol::Protocol) -> ReasoningStyle {
        self.reasoning_style
            .filter(|style| match protocol {
                crate::protocol::Protocol::ChatCompletions => style.is_chat(),
                _ => true,
            })
            .unwrap_or_else(|| ReasoningStyle::default_for(protocol))
    }
}

/// 客户端侧响应的写出设置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WriterSettings {
    /// 写回给客户端的模型名。
    pub model: String,
    /// 客户端声明为自由文本工具的名字；这些工具的调用写成 `custom_tool_call`。
    pub custom_tools: Vec<String>,
}

/// 生成一个带前缀的随机 id（`resp_…`、`msg_…` 等）。
pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

// ---------- 读 JSON 的小工具 ----------

/// 取字符串字段。
pub fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// 取整数（非负）字段。
pub fn uint_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

/// 取浮点字段（整数也算）。
pub fn float_field(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

/// 取布尔字段。
pub fn bool_field(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

/// 取数组字段。
pub fn array_field<'a>(value: &'a Value, key: &str) -> Option<&'a [Value]> {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice)
}

/// 把顶层里系统不认识的字段记成一条转换损失。
pub fn note_unknown_keys(body: &Value, known: &[&str], losses: &mut Vec<Loss>) {
    let unknown: Vec<String> = body
        .as_object()
        .map(|map| {
            map.keys().filter(|key| !known.contains(&key.as_str())).map(String::from).collect()
        })
        .unwrap_or_default();
    if !unknown.is_empty() {
        push_loss(losses, Loss::with_detail(LossKind::Other, unknown.join(", ")));
    }
}

// ---------- 工具回合的裁剪 ----------

/// 是否为工具回合的组成部分。
fn is_turn_item(item: &InputItem) -> bool {
    matches!(
        item,
        InputItem::Message { role: crate::ir::Role::Assistant, .. }
            | InputItem::FunctionCall { .. }
            | InputItem::CustomToolCall { .. }
            | InputItem::FunctionCallResult { .. }
            | InputItem::Reasoning { .. }
    )
}

fn is_call(item: &InputItem) -> Option<&str> {
    match item {
        InputItem::FunctionCall { call_id, .. } | InputItem::CustomToolCall { call_id, .. } => {
            Some(call_id.as_str())
        }
        _ => None,
    }
}

fn is_result(item: &InputItem) -> Option<&str> {
    match item {
        InputItem::FunctionCallResult { call_id, .. } => Some(call_id.as_str()),
        _ => None,
    }
}

/// 裁剪不完整的工具回合：没有结果的调用、没有对应调用的结果都去掉，
/// 顺带去掉因此变空的助手消息。返回是否发生了裁剪。
pub fn sanitize_tool_turns(items: &mut Vec<InputItem>, losses: &mut Vec<Loss>) -> bool {
    let mut changed = false;
    let mut out: Vec<InputItem> = Vec::with_capacity(items.len());
    let mut start = 0;
    while start < items.len() {
        if !is_turn_item(&items[start]) {
            out.push(items[start].clone());
            start += 1;
            continue;
        }
        let mut end = start;
        while end < items.len() && is_turn_item(&items[end]) {
            end += 1;
        }
        let turn = &items[start..end];
        start = end;

        let calls: Vec<String> = turn.iter().filter_map(is_call).map(str::to_owned).collect();
        let results: Vec<String> = turn.iter().filter_map(is_result).map(str::to_owned).collect();
        let unmatched_calls: Vec<String> =
            calls.iter().filter(|call| !results.contains(call)).cloned().collect();
        let orphan_results: Vec<String> =
            results.iter().filter(|result| !calls.contains(result)).cloned().collect();

        let mut kept: Vec<InputItem> = Vec::new();
        for item in turn {
            match item {
                InputItem::FunctionCallResult { call_id, .. }
                    if orphan_results.contains(call_id) =>
                {
                    changed = true;
                }
                InputItem::FunctionCall { call_id, .. }
                | InputItem::CustomToolCall { call_id, .. }
                    if unmatched_calls.contains(call_id) =>
                {
                    changed = true;
                }
                other => kept.push(other.clone()),
            }
        }
        // 去掉没有内容、后面也没有调用的助手消息。
        let followed_by_call = |index: usize| {
            kept[index + 1..]
                .iter()
                .find(|next| !matches!(next, InputItem::Reasoning { .. }))
                .is_some_and(|next| is_call(next).is_some())
        };
        let pruned: Vec<InputItem> = kept
            .iter()
            .enumerate()
            .filter(|(index, item)| match item {
                InputItem::Message { role, content }
                    if *role == crate::ir::Role::Assistant && content.is_empty() =>
                {
                    followed_by_call(*index)
                }
                _ => true,
            })
            .map(|(_, item)| item.clone())
            .collect();
        if pruned.len() != kept.len() {
            changed = true;
        }
        if changed {
            push_loss(losses, Loss::new(LossKind::IncompleteToolTurn));
        }
        out.extend(pruned);
    }
    if changed {
        *items = out;
    }
    changed
}

// ---------- 事件汇总 ----------

/// 汇总后的一个工具调用。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CollectedCall {
    /// 调用 id。
    pub call_id: String,
    /// 工具名。
    pub name: String,
    /// 完整的参数 JSON 文本。
    pub arguments: String,
}

/// 把一串事件折叠成的完整回复，供写出非流式响应。
#[derive(Debug, Clone, Default)]
pub struct Collected {
    /// 正文文本。
    pub text: String,
    /// 推理文本。
    pub reasoning: String,
    /// 拒绝说明。
    pub refusal: String,
    /// 工具调用，按出现顺序。
    pub tool_calls: Vec<CollectedCall>,
    /// 厂商签发的推理状态，按出现顺序。
    pub opaque: Vec<OpaqueState>,
    /// 用量。
    pub usage: Usage,
    /// 结束原因；流还没结束时为 `None`。
    pub stop_reason: Option<StopReason>,
}

impl Collected {
    /// 折叠一串事件。
    pub fn from_events(events: &[StreamEvent]) -> Self {
        let mut collected = Self::default();
        collected.absorb(events);
        collected
    }

    /// 继续折叠更多事件。
    pub fn absorb(&mut self, events: &[StreamEvent]) {
        for event in events {
            match event {
                StreamEvent::TextDelta(text) => self.text.push_str(text),
                StreamEvent::ReasoningDelta(text) => self.reasoning.push_str(text),
                StreamEvent::RefusalDelta(text) => self.refusal.push_str(text),
                StreamEvent::OpaqueState(state) => self.opaque.push(state.clone()),
                StreamEvent::ToolCallStarted { index, call_id, name } => {
                    self.ensure_call(*index);
                    let call = &mut self.tool_calls[*index];
                    call.call_id = call_id.clone();
                    call.name = name.clone();
                }
                StreamEvent::ToolCallDelta { index, delta } => {
                    self.ensure_call(*index);
                    self.tool_calls[*index].arguments.push_str(delta);
                }
                StreamEvent::Usage(usage) => self.usage.absorb(usage),
                StreamEvent::Finished { reason } => self.stop_reason = Some(reason.clone()),
                StreamEvent::ToolCallFinished { .. } | StreamEvent::Started | StreamEvent::Ping => {
                }
            }
        }
    }

    fn ensure_call(&mut self, index: usize) {
        while self.tool_calls.len() <= index {
            self.tool_calls.push(CollectedCall::default());
        }
    }

    /// 是否以工具调用结束。
    pub fn has_tool_calls(&self) -> bool {
        !self.tool_calls.is_empty()
    }
}

/// 取出内容块里的文本；遇到图片或文件时记一条损失。
pub fn plain_text_or_loss(blocks: &[ContentBlock], losses: &mut Vec<Loss>) -> String {
    if blocks
        .iter()
        .any(|block| matches!(block, ContentBlock::Image { .. } | ContentBlock::Document { .. }))
    {
        push_loss(losses, Loss::with_detail(LossKind::FileInput, "工具结果中的图片或文件"));
    }
    blocks.iter().filter_map(ContentBlock::as_text).collect()
}

/// 当前 Unix 时间（秒），用于响应里的 `created`。
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Role, ToolChoice};

    fn message(role: Role, text: &str) -> InputItem {
        InputItem::message(role, text)
    }

    fn call(id: &str) -> InputItem {
        InputItem::FunctionCall {
            call_id: id.to_owned(),
            name: "f".to_owned(),
            arguments: "{}".to_owned(),
        }
    }

    #[test]
    fn complete_turn_is_untouched() {
        let mut items = vec![
            message(Role::User, "q"),
            call("a"),
            InputItem::tool_result("a", "r", false),
            message(Role::User, "thanks"),
        ];
        let mut losses = Vec::new();
        assert!(!sanitize_tool_turns(&mut items, &mut losses));
        assert_eq!(items.len(), 4);
        assert!(losses.is_empty());
    }

    #[test]
    fn unmatched_call_and_orphan_result_are_removed() {
        let mut items = vec![
            message(Role::User, "q"),
            message(Role::Assistant, "calling"),
            call("a"),
            call("b"),
            InputItem::tool_result("a", "r", false),
            InputItem::tool_result("ghost", "x", false),
            message(Role::User, "next"),
        ];
        let mut losses = Vec::new();
        assert!(sanitize_tool_turns(&mut items, &mut losses));
        assert_eq!(
            items,
            vec![
                message(Role::User, "q"),
                message(Role::Assistant, "calling"),
                call("a"),
                InputItem::tool_result("a", "r", false),
                message(Role::User, "next"),
            ]
        );
        assert_eq!(losses, vec![Loss::new(LossKind::IncompleteToolTurn)]);
    }

    #[test]
    fn empty_assistant_message_is_kept_only_when_followed_by_call() {
        // 空助手消息后面跟着（有结果的）调用：保留，它承载这轮助手发言。
        let mut items = vec![
            message(Role::User, "q"),
            InputItem::Message { role: Role::Assistant, content: vec![] },
            call("a"),
            InputItem::tool_result("a", "r", false),
            message(Role::User, "next"),
        ];
        let mut losses = Vec::new();
        assert!(!sanitize_tool_turns(&mut items, &mut losses));
        assert_eq!(items.len(), 5);
        assert!(
            matches!(&items[1], InputItem::Message { role: Role::Assistant, content } if content.is_empty())
        );

        // 没有调用的空助手消息：移除。
        let mut items2 = vec![
            message(Role::User, "q"),
            InputItem::Message { role: Role::Assistant, content: vec![] },
            message(Role::User, "next"),
        ];
        let mut losses2 = Vec::new();
        assert!(sanitize_tool_turns(&mut items2, &mut losses2));
        assert_eq!(items2.len(), 2, "没有调用的空助手消息被移除");

        // 调用没有结果：调用被剪掉后，空助手消息也一并移除。
        let mut items3 = vec![
            message(Role::User, "q"),
            InputItem::Message { role: Role::Assistant, content: vec![] },
            call("a"),
            message(Role::User, "next"),
        ];
        assert!(sanitize_tool_turns(&mut items3, &mut Vec::new()));
        assert_eq!(items3.len(), 2);
    }

    #[test]
    fn collect_folds_events() {
        let events = vec![
            StreamEvent::Started,
            StreamEvent::ReasoningDelta("想".to_owned()),
            StreamEvent::TextDelta("答".to_owned()),
            StreamEvent::ToolCallStarted {
                index: 0,
                call_id: "c1".to_owned(),
                name: "f".to_owned(),
            },
            StreamEvent::ToolCallDelta { index: 0, delta: "{\"x\":".to_owned() },
            StreamEvent::ToolCallDelta { index: 0, delta: "1}".to_owned() },
            StreamEvent::Usage(Usage::new(10, 5)),
            StreamEvent::Finished { reason: StopReason::ToolCalls },
        ];
        let collected = Collected::from_events(&events);
        assert_eq!(collected.text, "答");
        assert_eq!(collected.reasoning, "想");
        assert_eq!(collected.tool_calls.len(), 1);
        assert_eq!(collected.tool_calls[0].arguments, "{\"x\":1}");
        assert_eq!(collected.usage.total(), 15);
        assert_eq!(collected.stop_reason, Some(StopReason::ToolCalls));
        assert!(collected.has_tool_calls());
        let _ = ToolChoice::Auto;
    }
}
