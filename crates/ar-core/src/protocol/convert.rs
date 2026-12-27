//! 协议分发：按协议把请求、响应、流交给对应的适配器。
//!
//! 出口服务只面对这里的函数与两个 trait（[`StreamDecoder`]、[`StreamEncoder`]），
//! 不直接依赖具体协议。

use serde_json::Value;

use crate::ir::{ChatRequest, Loss, StreamEvent};
use crate::protocol::common::{UpstreamContext, WriterSettings};
use crate::protocol::{chat_completions, messages, responses, Protocol, ReadError, SseEvent};
use crate::CoreError;

/// 上游流的解码器：把一种协议的 SSE 事件解析成统一事件。
pub trait StreamDecoder: Send {
    /// 处理一个事件。
    fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError>;
    /// 流结束。
    fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError>;
}

/// 客户端流的编码器：把统一事件写成一种协议的 SSE 帧。
pub trait StreamEncoder: Send {
    /// 写出一个事件，返回要发送的帧。
    fn push(&mut self, event: &StreamEvent) -> Vec<String>;
    /// 流结束的收尾帧。
    fn finish(&mut self) -> Vec<String>;
}

/// 解析客户端请求。
pub fn parse_request(
    protocol: Protocol,
    body: &Value,
) -> Result<(ChatRequest, Vec<Loss>), CoreError> {
    match protocol {
        Protocol::ChatCompletions => chat_completions::parse_request(body),
        Protocol::Responses => responses::parse_request(body),
        Protocol::Messages => messages::parse_request(body),
    }
}

/// 构造发往上游的请求体。
pub fn build_request(
    protocol: Protocol,
    request: &ChatRequest,
    ctx: &UpstreamContext,
    losses: &mut Vec<Loss>,
) -> Result<Value, CoreError> {
    match protocol {
        Protocol::ChatCompletions => chat_completions::build_request(request, ctx, losses),
        Protocol::Responses => responses::build_request(request, ctx, losses),
        Protocol::Messages => messages::build_request(request, ctx, losses),
    }
}

/// 客户端声明为自由文本工具的名字。
pub fn custom_tools(request: &ChatRequest) -> Vec<String> {
    request
        .tools
        .iter()
        .filter_map(|tool| match tool {
            crate::ir::ToolDef::Custom { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// 解析上游的非流式响应。
pub fn read_response(
    protocol: Protocol,
    body: &Value,
    vendor_id: &str,
) -> Result<Vec<StreamEvent>, ReadError> {
    match protocol {
        Protocol::ChatCompletions => chat_completions::read_response(body),
        Protocol::Responses => responses::read_response(body, vendor_id),
        Protocol::Messages => messages::read_response(body, vendor_id),
    }
}

/// 上游流的解码器。
pub fn decoder(protocol: Protocol, vendor_id: &str) -> Box<dyn StreamDecoder> {
    match protocol {
        Protocol::ChatCompletions => Box::new(chat_completions::StreamReader::new()),
        Protocol::Responses => Box::new(responses::StreamReader::new(vendor_id)),
        Protocol::Messages => Box::new(messages::StreamReader::new(vendor_id)),
    }
}

/// 把事件写成一个非流式响应。
pub fn write_response(
    protocol: Protocol,
    events: &[StreamEvent],
    settings: &WriterSettings,
) -> Value {
    match protocol {
        Protocol::ChatCompletions => chat_completions::write_response(events, &settings.model),
        Protocol::Responses => responses::write_response(events, settings),
        Protocol::Messages => messages::write_response(events, &settings.model),
    }
}

/// 客户端流的编码器。
pub fn encoder(protocol: Protocol, settings: &WriterSettings) -> Box<dyn StreamEncoder> {
    match protocol {
        Protocol::ChatCompletions => Box::new(chat_completions::StreamWriter::new(&settings.model)),
        Protocol::Responses => Box::new(responses::StreamWriter::new(settings)),
        Protocol::Messages => Box::new(messages::StreamWriter::new(&settings.model)),
    }
}

/// 提交后的保活帧。
pub fn heartbeat(protocol: Protocol) -> String {
    match protocol {
        Protocol::Messages => messages::heartbeat(),
        Protocol::ChatCompletions | Protocol::Responses => ": keep-alive\n\n".to_owned(),
    }
}

/// 提交失败后发给客户端的错误帧。
pub fn error_frames(protocol: Protocol, code: &str, message: &str) -> Vec<String> {
    match protocol {
        Protocol::ChatCompletions => chat_completions::error_frames(code, message),
        Protocol::Responses => responses::error_frames(code, message),
        Protocol::Messages => messages::error_frames(code, message),
    }
}

impl StreamDecoder for chat_completions::StreamReader {
    fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError> {
        chat_completions::StreamReader::push(self, event)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError> {
        chat_completions::StreamReader::finish(self)
    }
}

impl StreamDecoder for responses::StreamReader {
    fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError> {
        responses::StreamReader::push(self, event)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError> {
        responses::StreamReader::finish(self)
    }
}

impl StreamDecoder for messages::StreamReader {
    fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError> {
        messages::StreamReader::push(self, event)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError> {
        messages::StreamReader::finish(self)
    }
}

impl StreamEncoder for chat_completions::StreamWriter {
    fn push(&mut self, event: &StreamEvent) -> Vec<String> {
        chat_completions::StreamWriter::push(self, event)
    }

    fn finish(&mut self) -> Vec<String> {
        chat_completions::StreamWriter::finish(self)
    }
}

impl StreamEncoder for responses::StreamWriter {
    fn push(&mut self, event: &StreamEvent) -> Vec<String> {
        responses::StreamWriter::push(self, event)
    }

    fn finish(&mut self) -> Vec<String> {
        responses::StreamWriter::finish(self)
    }
}

impl StreamEncoder for messages::StreamWriter {
    fn push(&mut self, event: &StreamEvent) -> Vec<String> {
        messages::StreamWriter::push(self, event)
    }

    fn finish(&mut self) -> Vec<String> {
        messages::StreamWriter::finish(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{StopReason, StreamEvent::TextDelta};

    #[test]
    fn dispatch_round_trip_for_every_protocol() {
        let events =
            vec![TextDelta("你好".to_owned()), StreamEvent::Finished { reason: StopReason::Stop }];
        let settings = WriterSettings { model: "alias".to_owned(), custom_tools: Vec::new() };
        for protocol in Protocol::ALL {
            let body = write_response(protocol, &events, &settings);
            let back = read_response(protocol, &body, "v").expect("能读回自己写出的响应");
            assert_eq!(
                back.last(),
                Some(&StreamEvent::Finished { reason: StopReason::Stop }),
                "{protocol}"
            );
            assert!(
                back.iter().any(|event| matches!(event, TextDelta(text) if text == "你好")),
                "{protocol}"
            );
            let mut encoder = encoder(protocol, &settings);
            assert!(!encoder.push(&events[0]).is_empty());
            assert!(!encoder.finish().is_empty());
            let mut decoder = decoder(protocol, "v");
            let _ = decoder.finish();
        }
        assert_eq!(heartbeat(Protocol::Messages), "event: ping\ndata: {\"type\":\"ping\"}\n\n");
        for protocol in Protocol::ALL {
            assert!(!error_frames(protocol, "x", "y").is_empty());
        }
    }
}
