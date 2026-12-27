//! 统一表示（IR）：三种协议之间的中间形态。
//!
//! 入口适配器把客户端请求解析成 [`ChatRequest`]，出口适配器再把 [`ChatRequest`]
//! 写成厂商协议的请求体；上游的响应与流被解析成 [`StreamEvent`]，再由入口协议
//! 的流写出器转成客户端期望的事件。
//!
//! 设计约束：
//!
//! - 同协议不经过 IR，走透传加定点编辑；IR 只服务于跨协议转换，所以允许记录
//!   [`Loss`]（转换损失），不允许静默丢弃。
//! - 厂商签发的推理状态以 [`OpaqueState`] 携带，只在签发厂商处还原。
//! - 数值一律用协议里最宽的字段承载，缺省就是 `None`，不做隐式补默认值；
//!   需要补默认值的规则写在参数映射里（例如 Messages 的 `max_tokens`）。

mod loss;
mod opaque;
mod params;
mod request;
mod stream;
mod usage;

pub use loss::{push_loss, Loss, LossKind};
pub use opaque::{OpaquePayload, OpaqueState, ENVELOPE_PREFIX};
pub use params::{Effort, OutputParams, ReasoningParams, ReasoningSummary, ResponseFormat};
pub use request::{
    plain_text, ChatRequest, ContentBlock, DocumentSource, ImageSource, InputItem, Role,
    ToolChoice, ToolDef,
};
pub use stream::StreamEvent;
pub use usage::{StopReason, Usage};
