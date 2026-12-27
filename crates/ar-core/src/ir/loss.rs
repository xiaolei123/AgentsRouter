//! 转换损失：每丢弃或降级一项内容都要记一笔，供日志与响应头披露。

use std::fmt;

/// 一项转换损失。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loss {
    kind: LossKind,
    detail: Option<String>,
}

/// 损失的种类；显示名见 [`LossKind::label`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LossKind {
    /// 停止序列：目标协议没有 `stop`。
    StopSequence,
    /// 结构化输出：目标不支持，降级为提示词指示。
    StructuredOutput,
    /// 采样参数（温度、top_p、惩罚项等）目标协议不支持。
    SamplingParam,
    /// 图片出现在系统提示词里，目标协议的系统提示词只接受文本。
    SystemImage,
    /// 文件输入无法跨协议表达，或依赖厂商侧的文件 id。
    FileInput,
    /// 并行工具调用开关无法表达。
    ParallelToolCalls,
    /// 推理摘要模式（如 Responses 的 `reasoning.summary`）无法表达。
    ReasoningSummary,
    /// 历史中的推理状态因为换了厂商而被丢弃。
    ReasoningState,
    /// 工具调用历史不完整（缺少调用或结果），被裁剪。
    IncompleteToolTurn,
    /// 内置工具无法跨协议。
    BuiltinTool,
    /// 其他无法归类的字段。
    Other,
}

impl LossKind {
    /// 写进日志的中文显示名。
    pub fn label(self) -> &'static str {
        match self {
            Self::StopSequence => "停止序列",
            Self::StructuredOutput => "结构化输出",
            Self::SamplingParam => "采样参数",
            Self::SystemImage => "系统提示词中的图片",
            Self::FileInput => "文件输入",
            Self::ParallelToolCalls => "并行工具调用开关",
            Self::ReasoningSummary => "推理摘要模式",
            Self::ReasoningState => "推理状态",
            Self::IncompleteToolTurn => "不完整的工具回合",
            Self::BuiltinTool => "内置工具",
            Self::Other => "其他字段",
        }
    }
}

impl Loss {
    /// 只带种类的损失。
    pub fn new(kind: LossKind) -> Self {
        Self { kind, detail: None }
    }

    /// 带细节的损失，例如具体是哪个参数。
    pub fn with_detail(kind: LossKind, detail: impl Into<String>) -> Self {
        Self { kind, detail: Some(detail.into()) }
    }

    /// 损失种类。
    pub fn kind(&self) -> LossKind {
        self.kind
    }

    /// 细节（字段名、原因等）。
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// 写进日志的一行文字。
    pub fn label(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}（{}）", self.kind.label(), detail),
            None => self.kind.label().to_owned(),
        }
    }
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// 把损失追加进列表并去重（同种类同细节只记一次）。
pub fn push_loss(losses: &mut Vec<Loss>, loss: Loss) {
    if !losses.contains(&loss) {
        losses.push(loss);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_includes_detail_when_present() {
        assert_eq!(Loss::new(LossKind::StopSequence).label(), "停止序列");
        assert_eq!(
            Loss::with_detail(LossKind::SamplingParam, "temperature").label(),
            "采样参数（temperature）"
        );
    }

    #[test]
    fn push_loss_dedups() {
        let mut losses = Vec::new();
        push_loss(&mut losses, Loss::new(LossKind::StopSequence));
        push_loss(&mut losses, Loss::new(LossKind::StopSequence));
        push_loss(&mut losses, Loss::new(LossKind::StructuredOutput));
        assert_eq!(losses.len(), 2);
    }
}
