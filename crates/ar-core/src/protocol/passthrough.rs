//! 同协议透传的定点编辑。
//!
//! 客户端与上游讲同一种协议时，请求体不经过统一表示：系统不认识的字段原样
//! 到达上游，响应也不会因解析和重新序列化而变形。系统只在少数几个点上动手：
//!
//! - **模型名**：请求里的 `model` 换成上游模型名；响应与流里的 `model` 写回客户
//!   端请求的名字。
//! - **推理状态**：请求里的思考签名、加密思考块、`encrypted_content` 若是本系统
//!   签发的信封且签发厂商就是当前目标，就换回原始值；否则整块丢弃。响应里上游
//!   给出的原始状态则封进信封再交给客户端。
//! - **续接规则**（Messages）：要续接的工具回合没有有效签名的思考块时，去掉
//!   请求里的 `thinking`。
//!
//! 除此之外一个字节都不改：数字保持原始写法（serde_json 只会给指数补上正号，
//! 例如 `1e3` 写成 `1e+3`，数值不变），字段顺序保持不变。

use std::collections::HashMap;

use serde_json::Value;

use super::{common::str_field, Protocol, SseEvent};
use crate::ir::{OpaquePayload, OpaqueState};

/// 一次透传所需的上下文。
#[derive(Debug, Clone)]
pub struct PassThrough {
    protocol: Protocol,
    vendor_id: String,
    upstream_model: String,
    requested_model: String,
}

impl PassThrough {
    /// 新建。`vendor_id` 是当前目标厂商；`upstream_model` 是发往上游的模型名；
    /// `requested_model` 是客户端请求的模型名。
    pub fn new(
        protocol: Protocol,
        vendor_id: &str,
        upstream_model: &str,
        requested_model: &str,
    ) -> Self {
        Self {
            protocol,
            vendor_id: vendor_id.to_owned(),
            upstream_model: upstream_model.to_owned(),
            requested_model: requested_model.to_owned(),
        }
    }

    fn seal(&self, payload: OpaquePayload) -> String {
        OpaqueState::new(&self.vendor_id, payload).encode()
    }

    /// 信封属于当前目标厂商时换回原始状态，否则 `None`。
    fn open(&self, token: &str) -> Option<OpaqueState> {
        OpaqueState::decode_for(token, &self.vendor_id)
    }

    // ---------- 请求 ----------

    /// 编辑请求体：模型名替换、推理状态还原或丢弃、续接规则。
    pub fn edit_request(&self, body: &mut Value) {
        set(body, "model", Value::String(self.upstream_model.clone()));
        match self.protocol {
            Protocol::Messages => self.edit_messages_request(body),
            Protocol::Responses => self.edit_responses_request(body),
            Protocol::ChatCompletions => {}
        }
    }

    fn edit_messages_request(&self, body: &mut Value) {
        if let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) {
            for message in messages {
                let Some(blocks) = message.get_mut("content").and_then(Value::as_array_mut) else {
                    continue;
                };
                blocks.retain_mut(|block| {
                    let token = match block.get("type").and_then(Value::as_str) {
                        Some("thinking") => block.get("signature").and_then(Value::as_str),
                        Some("redacted_thinking") => block.get("data").and_then(Value::as_str),
                        _ => return true,
                    };
                    let Some(token) = token.map(str::to_owned) else {
                        // 没有签名的思考块对任何厂商都无效。
                        return false;
                    };
                    match self.open(&token) {
                        Some(state) => {
                            restore_block(block, &state);
                            true
                        }
                        None => false,
                    }
                });
            }
        }
        if thinking_enabled(body) && continued_turn_lacks_thinking(body) {
            if let Some(map) = body.as_object_mut() {
                map.remove("thinking");
            }
        }
    }

    fn edit_responses_request(&self, body: &mut Value) {
        let Some(input) = body.get_mut("input").and_then(Value::as_array_mut) else {
            return;
        };
        input.retain_mut(|item| {
            if item.get("type").and_then(Value::as_str) != Some("reasoning") {
                return true;
            }
            let Some(token) =
                item.get("encrypted_content").and_then(Value::as_str).map(str::to_owned)
            else {
                // 没有加密内容的推理项只在原厂商的服务端状态下有意义。
                return false;
            };
            match self.open(&token) {
                Some(state) => {
                    if let OpaquePayload::EncryptedReasoning {
                        item_id: Some(id),
                        encrypted_content,
                        ..
                    } = &state.payload
                    {
                        set(item, "id", Value::String(id.clone()));
                        set(item, "encrypted_content", Value::String(encrypted_content.clone()));
                    }
                    true
                }
                None => false,
            }
        });
    }

    // ---------- 响应 ----------

    /// 编辑非流式响应：模型名回写、推理状态封进信封。
    pub fn edit_response(&self, body: &mut Value) {
        set(body, "model", Value::String(self.requested_model.clone()));
        match self.protocol {
            Protocol::Messages => {
                if let Some(blocks) = body.get_mut("content").and_then(Value::as_array_mut) {
                    self.seal_blocks(blocks);
                }
            }
            Protocol::Responses => {
                if let Some(output) = body.get_mut("output").and_then(Value::as_array_mut) {
                    self.seal_reasoning_items(output);
                }
            }
            Protocol::ChatCompletions => {}
        }
    }

    /// 流式响应的逐事件编辑器。
    pub fn stream(&self) -> PassThroughStream {
        PassThroughStream {
            pass_through: self.clone(),
            thinking: HashMap::new(),
            signatures: HashMap::new(),
        }
    }

    /// 把消息内容块里的思考签名、加密思考块换成信封。
    fn seal_blocks(&self, blocks: &mut [Value]) {
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("thinking") => {
                    let signature = str_field(block, "signature").unwrap_or_default().to_owned();
                    if signature.is_empty() {
                        continue;
                    }
                    let token = self.seal(OpaquePayload::Thinking {
                        text: str_field(block, "thinking").unwrap_or_default().to_owned(),
                        signature,
                    });
                    set(block, "signature", Value::String(token));
                }
                Some("redacted_thinking") => {
                    let data = str_field(block, "data").unwrap_or_default().to_owned();
                    let token = self.seal(OpaquePayload::RedactedThinking { data });
                    set(block, "data", Value::String(token));
                }
                _ => {}
            }
        }
    }

    /// 把输出里推理项的加密内容换成信封。
    fn seal_reasoning_items(&self, output: &mut [Value]) {
        for item in output
            .iter_mut()
            .filter(|item| item.get("type").and_then(Value::as_str) == Some("reasoning"))
        {
            let encrypted = str_field(item, "encrypted_content").unwrap_or_default().to_owned();
            if encrypted.is_empty() {
                continue;
            }
            let token = self.seal(OpaquePayload::EncryptedReasoning {
                item_id: str_field(item, "id").map(str::to_owned),
                encrypted_content: encrypted,
                summary: summary_of(item),
            });
            set(item, "encrypted_content", Value::String(token));
        }
    }

    /// 流里携带的响应对象：模型名与推理状态。
    fn edit_stream_response(&self, response: &mut Value) {
        set(response, "model", Value::String(self.requested_model.clone()));
        if let Some(output) = response.get_mut("output").and_then(Value::as_array_mut) {
            self.seal_reasoning_items(output);
        }
    }
}

fn set(value: &mut Value, key: &str, replacement: Value) {
    if let Some(map) = value.as_object_mut() {
        map.insert(key.to_owned(), replacement);
    }
}

fn thinking_enabled(body: &Value) -> bool {
    body.get("thinking").and_then(|thinking| thinking.get("type")).and_then(Value::as_str)
        == Some("enabled")
}

/// 要续接的工具回合（最后一条带 `tool_use` 的助手消息）是否带签名的思考块。
fn continued_turn_lacks_thinking(body: &Value) -> bool {
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return false;
    };
    let Some(assistant) = messages.iter().rev().find(|message| {
        message.get("role").and_then(Value::as_str) == Some("assistant")
            && message
                .get("content")
                .and_then(Value::as_array)
                .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_use"))
    }) else {
        return false;
    };
    !assistant["content"].as_array().is_some_and(|blocks| {
        blocks.iter().any(|block| {
            (block["type"] == "thinking"
                && str_field(block, "signature").is_some_and(|s| !s.is_empty()))
                || block["type"] == "redacted_thinking"
        })
    })
}

fn restore_block(block: &mut Value, state: &OpaqueState) {
    match &state.payload {
        OpaquePayload::Thinking { signature, .. } => {
            set(block, "signature", Value::String(signature.clone()))
        }
        OpaquePayload::RedactedThinking { data } => set(block, "data", Value::String(data.clone())),
        OpaquePayload::EncryptedReasoning { .. } => {}
    }
}

fn summary_of(item: &Value) -> Vec<String> {
    item.get("summary")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|part| str_field(part, "text"))
        .map(str::to_owned)
        .collect()
}

/// 重新渲染一个事件，保留事件名。
fn render(event: &SseEvent, data: Value) -> SseEvent {
    SseEvent {
        event: event.event.clone(),
        data: data.to_string(),
        id: event.id.clone(),
        retry: event.retry,
    }
}

/// 透传的流编辑器：喂入上游事件，得到要发给客户端的事件。
#[derive(Debug)]
pub struct PassThroughStream {
    pass_through: PassThrough,
    /// Messages：思考块里攒下的文本，块结束时随签名一起封进信封。
    thinking: HashMap<usize, String>,
    /// Messages：思考块里攒下的签名增量。
    signatures: HashMap<usize, String>,
}

impl PassThroughStream {
    /// 编辑一个事件；返回为空表示这个事件不发给客户端。
    pub fn push(&mut self, event: &SseEvent) -> Vec<SseEvent> {
        let Some(mut data) = event.json() else {
            return vec![event.clone()];
        };
        match self.pass_through.protocol {
            Protocol::ChatCompletions => {
                if data.get("model").is_some_and(Value::is_string) {
                    set(
                        &mut data,
                        "model",
                        Value::String(self.pass_through.requested_model.clone()),
                    );
                }
                vec![render(event, data)]
            }
            Protocol::Responses => {
                if let Some(response) = data.get_mut("response").filter(|value| value.is_object()) {
                    self.pass_through.edit_stream_response(response);
                }
                if let Some(item) =
                    data.get_mut("item").filter(|value| value["type"] == "reasoning")
                {
                    self.pass_through.seal_reasoning_items(std::slice::from_mut(item));
                }
                vec![render(event, data)]
            }
            Protocol::Messages => self.push_messages(event, data),
        }
    }

    fn push_messages(&mut self, event: &SseEvent, mut data: Value) -> Vec<SseEvent> {
        let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        match data.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                if let Some(message) = data.get_mut("message").filter(|value| value.is_object()) {
                    set(message, "model", Value::String(self.pass_through.requested_model.clone()));
                }
            }
            Some("content_block_start") => {
                if let Some(block) = data
                    .get_mut("content_block")
                    .filter(|value| value["type"] == "redacted_thinking")
                {
                    self.pass_through.seal_blocks(std::slice::from_mut(block));
                }
            }
            Some("content_block_delta") => match data["delta"]["type"].as_str() {
                Some("thinking_delta") => {
                    let text = str_field(&data["delta"], "thinking").unwrap_or_default();
                    self.thinking.entry(index).or_default().push_str(text);
                }
                // 原始签名的增量先攒着，块结束时换成信封一次发出。
                Some("signature_delta") => {
                    let signature = str_field(&data["delta"], "signature").unwrap_or_default();
                    self.signatures.entry(index).or_default().push_str(signature);
                    return Vec::new();
                }
                _ => {}
            },
            Some("content_block_stop") => {
                let text = self.thinking.remove(&index).unwrap_or_default();
                let signature = self.signatures.remove(&index).unwrap_or_default();
                if !signature.is_empty() {
                    let token = self.pass_through.seal(OpaquePayload::Thinking { text, signature });
                    let synthetic = SseEvent {
                        event: Some("content_block_delta".to_owned()),
                        data: serde_json::json!({
                            "type": "content_block_delta",
                            "index": index,
                            "delta": { "type": "signature_delta", "signature": token },
                        })
                        .to_string(),
                        id: None,
                        retry: None,
                    };
                    return vec![synthetic, render(event, data)];
                }
            }
            _ => {}
        }
        vec![render(event, data)]
    }
}

#[cfg(test)]
#[path = "passthrough_tests.rs"]
mod tests;
