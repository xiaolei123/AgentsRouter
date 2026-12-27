#![allow(clippy::unwrap_used, clippy::expect_used)]

//! 跨协议矩阵（任务 2.15）：九种「客户端协议 × 上游协议」组合各跑一遍
//! 请求转换、非流式响应与流式响应，断言结果符合客户端协议的形状。

use ar_core::ir::{ChatRequest, StopReason, StreamEvent};
use ar_core::protocol::common::{UpstreamContext, WriterSettings};
use ar_core::protocol::passthrough::PassThrough;
use ar_core::protocol::{convert, Protocol, SseParser};
use serde_json::Value;

const TEXT: &str = "The capital of France is Paris.";

fn fixture(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::ChatCompletions => "chat_completions",
        Protocol::Responses => "responses",
        Protocol::Messages => "messages",
    }
}

fn load(protocol: Protocol, name: &str) -> Value {
    let text = match (protocol, name) {
        (Protocol::ChatCompletions, "request_text.json") => {
            include_str!("fixtures/chat_completions/request_text.json")
        }
        (Protocol::ChatCompletions, "response_text.json") => {
            include_str!("fixtures/chat_completions/response_text.json")
        }
        (Protocol::ChatCompletions, "stream_text.sse") => {
            include_str!("fixtures/chat_completions/stream_text.sse")
        }
        (Protocol::Responses, "request_text.json") => {
            include_str!("fixtures/responses/request_text.json")
        }
        (Protocol::Responses, "response_text.json") => {
            include_str!("fixtures/responses/response_text.json")
        }
        (Protocol::Responses, "stream_text.sse") => {
            include_str!("fixtures/responses/stream_text.sse")
        }
        (Protocol::Messages, "request_text.json") => {
            include_str!("fixtures/messages/request_text.json")
        }
        (Protocol::Messages, "response_text.json") => {
            include_str!("fixtures/messages/response_text.json")
        }
        (Protocol::Messages, "stream_text.sse") => {
            include_str!("fixtures/messages/stream_text.sse")
        }
        (protocol, name) => panic!("没有夹具 {}/{}", fixture(protocol), name),
    };
    if name.ends_with(".sse") {
        Value::String(text.to_owned())
    } else {
        serde_json::from_str(text).expect("合法 JSON")
    }
}

/// 客户端协议的请求夹具是否符合该协议的形状。
fn assert_request_shape(client: Protocol, body: &Value) {
    match client {
        Protocol::ChatCompletions => {
            assert!(body["messages"].is_array(), "Chat 请求要有 messages");
            if let Some(tools) = body.get("tools").and_then(Value::as_array) {
                assert!(
                    tools.iter().all(|tool| tool["type"] == "function"),
                    "Chat 工具定义是 tools[].function"
                );
            }
        }
        Protocol::Responses => {
            // 客户端夹具里 input 可以是字符串；转换后或透传编辑后都应是项数组。
            assert!(
                body["input"].is_array() || body["input"].is_string(),
                "Responses 请求要有 input"
            );
        }
        Protocol::Messages => {
            assert!(body["messages"].is_array(), "Messages 请求要有 messages");
            assert!(body["max_tokens"].is_number(), "Messages 请求要有 max_tokens");
            assert!(
                body["system"].is_array() || body["system"].is_string(),
                "Messages 的 system 是文本或分段数组"
            );
        }
    }
}

/// 从客户端协议的非流式响应里取出正文文本。
fn text_of_response(client: Protocol, body: &Value) -> String {
    match client {
        Protocol::ChatCompletions => {
            body["choices"][0]["message"]["content"].as_str().unwrap().to_owned()
        }
        Protocol::Responses => body["output"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["type"] == "message")
            .flat_map(|item| item["content"].as_array().unwrap().iter())
            .filter(|part| part["type"] == "output_text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        Protocol::Messages => body["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
    }
}

/// 客户端协议的响应形状是否正确。
fn assert_response_shape(client: Protocol, body: &Value, model: &str) {
    assert_eq!(text_of_response(client, body), TEXT, "{client} 响应正文");
    assert_eq!(body["model"], model, "{client} 响应的模型名写回客户端请求的名字");
    match client {
        Protocol::ChatCompletions => {
            assert_eq!(body["object"], "chat.completion");
            assert_eq!(body["choices"][0]["finish_reason"], "stop");
        }
        Protocol::Responses => {
            assert_eq!(body["object"], "response");
            assert_eq!(body["status"], "completed");
        }
        Protocol::Messages => {
            assert_eq!(body["type"], "message");
            assert_eq!(body["role"], "assistant");
            assert_eq!(body["stop_reason"], "end_turn");
        }
    }
}

/// 客户端协议的流式帧是否符合形状；返回流里的正文。
fn check_stream_shape(client: Protocol, frames: &[String]) -> String {
    match client {
        Protocol::ChatCompletions => {
            let mut text = String::new();
            let mut saw_done = false;
            for frame in frames {
                let line = frame.lines().next().unwrap_or_default();
                assert!(line.starts_with("data: "), "Chat 帧应以 data: 开头: {frame:?}");
                let data = &line["data: ".len()..];
                if data == "[DONE]" {
                    saw_done = true;
                    continue;
                }
                let chunk: Value = serde_json::from_str(data).unwrap();
                assert_eq!(chunk["object"], "chat.completion.chunk");
                if let Some(delta) = chunk["choices"][0]["delta"]["content"].as_str() {
                    text.push_str(delta);
                }
            }
            assert!(saw_done, "Chat 流以 [DONE] 结束");
            text
        }
        Protocol::Responses => {
            let mut parser = SseParser::new();
            let mut events = Vec::new();
            for frame in frames {
                assert!(frame.starts_with("event: "), "Responses 帧要带事件名: {frame:?}");
                events.extend(parser.push(frame.as_bytes()));
            }
            events.extend(parser.finish());
            let mut text = String::new();
            let mut kinds = Vec::new();
            for event in &events {
                let data = event.json().expect("事件数据是 JSON");
                assert_eq!(data["type"].as_str(), Some(event.event_name()), "event: 与 type 一致");
                kinds.push(event.event_name().to_owned());
                if event.event_name() == "response.output_text.delta" {
                    text.push_str(data["delta"].as_str().unwrap());
                }
                if event.event_name() == "response.completed" {
                    assert_eq!(data["response"]["status"], "completed");
                }
            }
            assert_eq!(kinds.first().map(String::as_str), Some("response.created"));
            assert_eq!(kinds.last().map(String::as_str), Some("response.completed"));
            text
        }
        Protocol::Messages => {
            let mut parser = SseParser::new();
            let mut events = Vec::new();
            for frame in frames {
                assert!(frame.starts_with("event: "), "Messages 帧要带事件名: {frame:?}");
                events.extend(parser.push(frame.as_bytes()));
            }
            events.extend(parser.finish());
            let mut text = String::new();
            let mut kinds = Vec::new();
            for event in &events {
                let data = event.json().expect("事件数据是 JSON");
                assert_eq!(data["type"].as_str(), Some(event.event_name()), "event: 与 type 一致");
                kinds.push(event.event_name().to_owned());
                if event.event_name() == "content_block_delta"
                    && data["delta"]["type"] == "text_delta"
                {
                    text.push_str(data["delta"]["text"].as_str().unwrap());
                }
            }
            assert_eq!(kinds.first().map(String::as_str), Some("message_start"));
            assert_eq!(kinds.last().map(String::as_str), Some("message_stop"));
            text
        }
    }
}

/// 把上游协议的响应夹具读成统一事件。
fn read_upstream(upstream: Protocol, body: &Value) -> Vec<StreamEvent> {
    convert::read_response(upstream, body, "vendor-a").expect("解析上游响应")
}

/// 解码上游协议的流夹具，得到统一事件。
fn decode_upstream_stream(upstream: Protocol) -> Vec<StreamEvent> {
    let text = load(upstream, "stream_text.sse");
    let text = text.as_str().unwrap();
    let mut parser = SseParser::new();
    let events = parser.push(text.as_bytes());
    let mut decoder = convert::decoder(upstream, "vendor-a");
    let mut out = Vec::new();
    for event in &events {
        out.extend(decoder.push(event).expect("解码上游事件"));
    }
    out.extend(decoder.finish().expect("收尾"));
    out
}

#[test]
fn nine_combinations_request_and_non_stream_response() {
    for client in Protocol::ALL {
        for upstream in Protocol::ALL {
            let label = format!("{client} 客户端 → {upstream} 上游");
            let client_body = load(client, "request_text.json");
            assert_request_shape(client, &client_body);

            // 请求：跨协议走统一表示，同协议走透传定点编辑。
            let upstream_body = if client == upstream {
                let mut edited = client_body.clone();
                PassThrough::new(
                    client,
                    "vendor-a",
                    "upstream-x",
                    client_body["model"].as_str().unwrap(),
                )
                .edit_request(&mut edited);
                assert_eq!(edited["model"], "upstream-x", "{label}：模型名被替换");
                edited
            } else {
                let (request, _) = convert::parse_request(client, &client_body)
                    .unwrap_or_else(|error| panic!("{label} 解析请求: {error}"));
                assert!(!request.items.is_empty(), "{label}：统一表示有对话项");
                let ctx = UpstreamContext::new("vendor-a", "upstream-x");
                let built = convert::build_request(upstream, &request, &ctx, &mut Vec::new())
                    .unwrap_or_else(|error| panic!("{label} 构造上游请求: {error}"));
                assert_eq!(built["model"], "upstream-x", "{label}：模型名替换为上游模型");
                assert_request_shape(upstream, &built);
                built
            };
            assert_eq!(upstream_body["model"], "upstream-x", "{label}：上游请求带的是上游模型名");
            if client == upstream {
                // 同协议的请求：除模型名外原样。
                let mut expected = client_body.clone();
                expected["model"] = upstream_body["model"].clone();
                assert_eq!(
                    serde_json::to_string(&expected).unwrap(),
                    serde_json::to_string(&upstream_body).unwrap(),
                    "{label}：同协议透传只改模型名"
                );
            } else {
                // 跨协议：目标协议的关键字段都在。
                match upstream {
                    Protocol::ChatCompletions => assert!(upstream_body["messages"].is_array()),
                    Protocol::Responses => assert!(upstream_body["input"].is_array()),
                    Protocol::Messages => assert!(
                        upstream_body["messages"].is_array()
                            && upstream_body["max_tokens"].is_number()
                    ),
                }
            }

            // 非流式响应。
            let upstream_response = load(upstream, "response_text.json");
            let events = read_upstream(upstream, &upstream_response);
            let settings =
                WriterSettings { model: "client-alias".to_owned(), custom_tools: Vec::new() };
            let client_response = if client == upstream {
                let mut edited = upstream_response.clone();
                PassThrough::new(client, "vendor-a", "upstream-x", "client-alias")
                    .edit_response(&mut edited);
                edited
            } else {
                convert::write_response(client, &events, &settings)
            };
            assert_response_shape(client, &client_response, "client-alias");
        }
    }
}

#[test]
fn nine_combinations_stream_response() {
    for client in Protocol::ALL {
        for upstream in Protocol::ALL {
            let label = format!("{client} 客户端 ← {upstream} 上游流");
            let events = decode_upstream_stream(upstream);
            assert_eq!(
                events.last(),
                Some(&StreamEvent::Finished { reason: StopReason::Stop }),
                "{label}：上游流正常结束（{events:?}）"
            );
            let settings =
                WriterSettings { model: "client-alias".to_owned(), custom_tools: Vec::new() };
            let frames: Vec<String> = if client == upstream {
                let pass = PassThrough::new(client, "vendor-a", "upstream-x", "client-alias");
                let mut editor = pass.stream();
                let text = load(upstream, "stream_text.sse");
                let text = text.as_str().unwrap();
                let mut parser = SseParser::new();
                let parsed = parser.push(text.as_bytes());
                parsed
                    .iter()
                    .flat_map(|event| editor.push(event))
                    .map(|event| event.render())
                    .collect()
            } else {
                let mut encoder = convert::encoder(client, &settings);
                let mut frames = Vec::new();
                for event in &events {
                    frames.extend(encoder.push(event));
                }
                frames.extend(encoder.finish());
                frames
            };
            assert!(!frames.is_empty(), "{label}：有输出帧");
            let text = check_stream_shape(client, &frames);
            assert_eq!(text, TEXT, "{label}：正文完整");
        }
    }
}

#[test]
fn cross_protocol_request_carries_conversation_content() {
    // 更丰富的内容：多轮对话、系统提示词，跨每一种协议都保留。
    let mut request = ChatRequest::new("alias");
    request.system = vec!["You are a terse assistant.".to_owned()];
    request.items = vec![
        ar_core::ir::InputItem::message(ar_core::ir::Role::User, "What is the capital of France?"),
        ar_core::ir::InputItem::message(ar_core::ir::Role::Assistant, "Paris."),
        ar_core::ir::InputItem::message(ar_core::ir::Role::User, "And of Germany?"),
    ];
    for upstream in Protocol::ALL {
        let ctx = UpstreamContext::new("vendor-a", "upstream-x");
        let mut losses = Vec::new();
        let built = convert::build_request(upstream, &request, &ctx, &mut losses).expect("构造");
        let serialized = built.to_string();
        assert!(
            serialized.contains("What is the capital of France?"),
            "{upstream}: 第一条用户消息"
        );
        assert!(serialized.contains("Paris."), "{upstream}: 助手回复");
        assert!(serialized.contains("And of Germany?"), "{upstream}: 最后一条用户消息");
        assert!(serialized.contains("You are a terse assistant."), "{upstream}: 系统提示词");
        assert!(
            serialized.find("What is the capital").unwrap() < serialized.find("Paris.").unwrap()
                && serialized.find("Paris.").unwrap() < serialized.find("And of Germany?").unwrap(),
            "{upstream}: 消息顺序保持"
        );
    }
}
