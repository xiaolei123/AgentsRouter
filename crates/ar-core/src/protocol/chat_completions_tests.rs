//! Chat Completions 适配器的夹具测试。

use serde_json::{json, Value};

use super::*;

macro_rules! fixture {
    ($name:literal) => {
        serde_json::from_str(include_str!(concat!("../../tests/fixtures/chat_completions/", $name)))
            .unwrap_or_else(|error| panic!("夹具 {} 解析失败: {error}", $name))
    };
}

macro_rules! fixture_sse {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/chat_completions/", $name))
    };
}

/// 用读取器把一段 SSE 文本解析成事件。
fn read_stream(text: &str) -> Result<Vec<StreamEvent>, ReadError> {
    let mut parser = crate::protocol::SseParser::new();
    let events = parser.push(text.as_bytes());
    let mut reader = StreamReader::new();
    let mut out = Vec::new();
    for event in &events {
        out.extend(reader.push(event)?);
    }
    out.extend(reader.finish()?);
    Ok(out)
}

/// 解析写出器产生的一帧：`data: <json>` 或 `data: [DONE]`。
fn chunk_of(frame: &str) -> Value {
    let line = frame.lines().next().unwrap_or_default();
    let data =
        line.strip_prefix("data: ").unwrap_or_else(|| panic!("帧应以 data: 开头: {frame:?}"));
    assert!(frame.ends_with("\n\n"), "帧应以空行结尾: {frame:?}");
    serde_json::from_str(data).unwrap_or_else(|error| panic!("帧不是 JSON: {data} ({error})"))
}

fn ctx<'a>(vendor: &'a str, model: &'a str) -> UpstreamContext<'a> {
    UpstreamContext::new(vendor, model)
}

fn usage_of(events: &[StreamEvent]) -> Usage {
    events
        .iter()
        .find_map(|event| match event {
            StreamEvent::Usage(usage) => Some(*usage),
            _ => None,
        })
        .expect("流里有用量")
}

// ---------- 入口：请求 → 统一表示 ----------

#[test]
fn parses_text_request() {
    let (request, losses) = parse_request(&fixture!("request_text.json")).expect("解析");
    assert_eq!(request.model, "gpt-4o");
    assert_eq!(request.system, vec!["You are a terse assistant."]);
    assert_eq!(
        request.items,
        vec![InputItem::message(Role::User, "What is the capital of France?")]
    );
    assert_eq!(request.output.max_tokens, Some(256));
    assert_eq!(request.output.temperature, Some(0.2));
    assert!(!request.stream);
    assert!(losses.is_empty(), "系统认识的字段不应记损失: {losses:?}");
}

#[test]
fn parses_images_including_data_url() {
    let (request, _) = parse_request(&fixture!("request_image.json")).expect("解析");
    let InputItem::Message { role, content } = &request.items[0] else {
        panic!("第一项应是用户消息");
    };
    assert_eq!(*role, Role::User);
    assert_eq!(content.len(), 3);
    let ContentBlock::Image { source } = &content[1] else {
        panic!("第二块应是图片");
    };
    assert_eq!(source.media_type(), "image/png");
    assert_eq!(source.inline().map(|(_, data)| data.len() > 40), Some(true));
    assert!(matches!(
        &content[2],
        ContentBlock::Image { source: ImageSource::Url(url) } if url == "https://example.com/cat.jpg"
    ));
}

#[test]
fn parses_tool_history() {
    let (request, _) = parse_request(&fixture!("request_tools.json")).expect("解析");
    assert_eq!(request.system, vec!["You can look up weather."]);
    let mut items = request.items.iter();
    assert!(matches!(items.next(), Some(InputItem::Message { role: Role::User, .. })));
    assert_eq!(
        items.next(),
        Some(&InputItem::FunctionCall {
            call_id: "call_abc123".to_owned(),
            name: "get_weather".to_owned(),
            arguments: "{\"city\":\"Paris\",\"unit\":\"c\"}".to_owned(),
        })
    );
    assert_eq!(
        items.next(),
        Some(&InputItem::FunctionCallResult {
            call_id: "call_abc123".to_owned(),
            name: None,
            output: vec![ContentBlock::text("{\"temp_c\": 18, \"sky\": \"cloudy\"}")],
            is_error: false,
            custom: false,
        })
    );
    assert_eq!(items.next(), None);
    assert_eq!(request.tools.len(), 1);
    assert!(matches!(
        &request.tools[0],
        ToolDef::Function { name, strict: Some(true), .. } if name == "get_weather"
    ));
    assert_eq!(request.tool_choice, ToolChoice::Auto);
    assert!(request.stream);
}

#[test]
fn parses_structured_output_and_penalties() {
    let (request, losses) = parse_request(&fixture!("request_structured.json")).expect("解析");
    let Some(ResponseFormat::JsonSchema { name, description, schema, strict }) =
        request.output.response_format.clone()
    else {
        panic!("应是 JSON Schema 结构化输出: {:?}", request.output.response_format);
    };
    assert_eq!(name.as_deref(), Some("person"));
    assert_eq!(description.as_deref(), Some("A person extracted from text"));
    assert_eq!(schema["properties"]["age"]["type"], "integer");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(strict, Some(true));
    assert_eq!(request.output.stop, vec!["\n\n", "###"]);
    assert_eq!(request.output.top_p, Some(0.9));
    assert_eq!(request.output.presence_penalty, Some(0.1));
    assert_eq!(request.output.frequency_penalty, Some(0.2));
    assert_eq!(request.output.seed, Some(42));
    assert_eq!(request.output.parallel_tool_calls, Some(false));
    assert_eq!(
        request.reasoning,
        Some(ReasoningParams { effort: Some(Effort::Medium), ..ReasoningParams::default() })
    );
    assert!(
        losses.iter().any(|loss| loss.kind() == LossKind::Other
            && loss.detail().is_some_and(|d| d.starts_with('n'))),
        "n=2 被丢弃应记损失: {losses:?}"
    );
}

#[test]
fn parses_thinking_budget() {
    let (request, _) = parse_request(&fixture!("request_thinking_budget.json")).expect("解析");
    let reasoning = request.reasoning.expect("应有推理参数");
    assert!(reasoning.is_enabled());
    assert_eq!(reasoning.budget_tokens, Some(4096));
    assert_eq!(reasoning.effective_effort(), Some(Effort::Low));
}

#[test]
fn parses_tool_choice_variants() {
    for (choice, expected) in [
        (json!("auto"), ToolChoice::Auto),
        (json!("none"), ToolChoice::None),
        (json!("required"), ToolChoice::Required),
        (
            json!({ "type": "function", "function": { "name": "f" } }),
            ToolChoice::Named("f".to_owned()),
        ),
    ] {
        let body = json!({ "model": "m", "messages": [], "tool_choice": choice });
        let (request, _) = parse_request(&body).expect("解析");
        assert_eq!(request.tool_choice, expected, "{choice}");
    }
}

#[test]
fn rejects_request_without_model_or_messages() {
    let err = parse_request(&json!({ "messages": [] })).expect_err("缺少 model");
    assert!(err.to_string().contains("model"));
    let err = parse_request(&json!({ "model": "m" })).expect_err("缺少 messages");
    assert!(err.to_string().contains("messages"));
}

// ---------- 出口：统一表示 → 请求 ----------

#[test]
fn builds_request_from_tool_history() {
    let (request, _) = parse_request(&fixture!("request_tools.json")).expect("解析");
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("vendor-a", "upstream-x"), &mut losses).expect("构造");
    assert_eq!(out["model"], "upstream-x", "模型名替换为上游模型名");
    assert_eq!(out["stream"], true);
    assert_eq!(out["stream_options"], json!({ "include_usage": true }));
    let messages = out["messages"].as_array().expect("messages 是数组");
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[1]["content"], "Weather in Paris?");
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["tool_calls"][0]["id"], "call_abc123");
    assert_eq!(messages[2]["tool_calls"][0]["function"]["name"], "get_weather");
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], "call_abc123");
    assert_eq!(out["tools"][0]["function"]["strict"], true);
    assert_eq!(out["tool_choice"], "auto");
    assert!(losses.is_empty(), "{losses:?}");
}

#[test]
fn named_tool_choice_maps_to_function_object() {
    let mut request = ChatRequest::new("alias");
    request.tools.push(ToolDef::Function {
        name: "lookup".to_owned(),
        description: None,
        parameters: None,
        strict: None,
    });
    request.tool_choice = ToolChoice::Named("lookup".to_owned());
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect("构造");
    assert_eq!(out["tool_choice"], json!({ "type": "function", "function": { "name": "lookup" } }));
    assert_eq!(out["tools"][0]["function"]["parameters"], json!({ "type": "object" }));
}

#[test]
fn base64_image_becomes_data_url() {
    let mut request = ChatRequest::new("alias");
    request.items.push(InputItem::Message {
        role: Role::User,
        content: vec![
            ContentBlock::text("看图"),
            ContentBlock::Image {
                source: ImageSource::Base64 {
                    media_type: "image/webp".to_owned(),
                    data: "AAAA".to_owned(),
                },
            },
        ],
    });
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect("构造");
    let content = out["messages"][0]["content"].as_array().expect("部件数组");
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["image_url"]["url"], "data:image/webp;base64,AAAA");
}

#[test]
fn incomplete_tool_turn_is_trimmed() {
    let mut request = ChatRequest::new("alias");
    request.items = vec![
        InputItem::message(Role::User, "q"),
        InputItem::FunctionCall {
            call_id: "a".to_owned(),
            name: "f".to_owned(),
            arguments: "{}".to_owned(),
        },
        InputItem::FunctionCall {
            call_id: "b".to_owned(),
            name: "g".to_owned(),
            arguments: "{}".to_owned(),
        },
        InputItem::tool_result("a", "ok", false),
    ];
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("v", "m"), &mut losses).expect("构造");
    let messages = out["messages"].as_array().expect("数组");
    assert_eq!(messages[1]["tool_calls"].as_array().map(Vec::len), Some(1));
    assert_eq!(messages[2]["tool_call_id"], "a");
    assert!(losses.iter().any(|loss| loss.kind() == LossKind::IncompleteToolTurn));
}

#[test]
fn custom_tool_is_downgraded_to_single_string_function() {
    let mut request = ChatRequest::new("alias");
    request.tools.push(ToolDef::Custom {
        name: "apply_patch".to_owned(),
        description: Some("Use the `apply_patch` tool to edit files.".to_owned()),
        format: None,
    });
    request.items = vec![
        InputItem::message(Role::User, "fix it"),
        InputItem::CustomToolCall {
            call_id: "call_p".to_owned(),
            name: "apply_patch".to_owned(),
            input: "*** Begin Patch\n*** End Patch".to_owned(),
        },
        InputItem::FunctionCallResult {
            call_id: "call_p".to_owned(),
            name: None,
            output: vec![ContentBlock::text("Success.")],
            is_error: false,
            custom: true,
        },
    ];
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect("构造");
    let function = &out["tools"][0]["function"];
    assert_eq!(function["name"], "apply_patch");
    assert_eq!(
        function["parameters"],
        json!({
            "type": "object",
            "properties": { "input": { "type": "string", "description": "工具的原始文本输入" } },
            "required": ["input"],
        })
    );
    let call = &out["messages"][1]["tool_calls"][0];
    assert_eq!(call["function"]["name"], "apply_patch");
    let arguments: Value =
        serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(arguments, json!({ "input": "*** Begin Patch\n*** End Patch" }));
    assert_eq!(
        out["messages"][2]["tool_call_id"], "call_p",
        "自由文本工具的结果按普通工具结果回传"
    );
}

#[test]
fn builtin_tool_is_rejected() {
    let mut request = ChatRequest::new("alias");
    request.tools.push(ToolDef::Builtin {
        kind: "web_search".to_owned(),
        raw: json!({ "type": "web_search" }),
    });
    let err = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect_err("内置工具应拒绝");
    assert!(err.to_string().contains("web_search"));
}

#[test]
fn reasoning_styles() {
    let mut request = ChatRequest::new("alias");
    request.reasoning =
        Some(ReasoningParams { effort: Some(Effort::High), ..ReasoningParams::default() });
    let mut losses = Vec::new();

    let effort = build_request(&request, &ctx("v", "m"), &mut losses).unwrap();
    assert_eq!(effort["reasoning_effort"], "high");

    let thinking_ctx = UpstreamContext {
        reasoning_style: Some(ReasoningStyle::ChatThinkingObject),
        ..ctx("v", "m")
    };
    let thinking = build_request(&request, &thinking_ctx, &mut losses).unwrap();
    assert_eq!(thinking["thinking"], json!({ "type": "enabled", "budget_tokens": 16384 }));

    let flag_ctx = UpstreamContext {
        reasoning_style: Some(ReasoningStyle::ChatEnableThinking),
        ..ctx("v", "m")
    };
    let flag = build_request(&request, &flag_ctx, &mut losses).unwrap();
    assert_eq!(flag["enable_thinking"], true);

    let openrouter_ctx = UpstreamContext {
        reasoning_style: Some(ReasoningStyle::ChatReasoningObject),
        ..ctx("v", "m")
    };
    let openrouter = build_request(&request, &openrouter_ctx, &mut losses).unwrap();
    assert_eq!(openrouter["reasoning"]["effort"], "high");

    let none_ctx = UpstreamContext { reasoning_style: Some(ReasoningStyle::None), ..ctx("v", "m") };
    losses.clear();
    let none = build_request(&request, &none_ctx, &mut losses).unwrap();
    assert!(none.get("reasoning_effort").is_none());
    assert!(losses.iter().any(|loss| loss.detail() == Some("推理控制")));

    request.reasoning.as_mut().unwrap().enabled = Some(false);
    let disabled = build_request(&request, &thinking_ctx, &mut Vec::new()).unwrap();
    assert_eq!(disabled["thinking"], json!({ "type": "disabled" }));
    let disabled_effort = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert!(disabled_effort.get("reasoning_effort").is_none());
}

#[test]
fn structured_output_and_stop_are_written() {
    let (request, _) = parse_request(&fixture!("request_structured.json")).expect("解析");
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect("构造");
    assert_eq!(out["response_format"]["type"], "json_schema");
    assert_eq!(out["response_format"]["json_schema"]["name"], "person");
    assert_eq!(out["response_format"]["json_schema"]["strict"], true);
    assert_eq!(
        out["response_format"]["json_schema"]["schema"]["properties"]["age"]["type"],
        "integer"
    );
    assert_eq!(out["stop"], json!(["\n\n", "###"]));
    assert_eq!(out["seed"], 42);
    assert_eq!(out["parallel_tool_calls"], false);
    assert!(out.get("max_tokens").is_none(), "客户端没给上限就不补");
}

#[test]
fn developer_role_quirk() {
    let mut request = ChatRequest::new("alias");
    request.system.push("be terse".to_owned());
    let developer_ctx = UpstreamContext { developer_role: true, ..ctx("v", "m") };
    let out = build_request(&request, &developer_ctx, &mut Vec::new()).unwrap();
    assert_eq!(out["messages"][0]["role"], "developer");
}

#[test]
fn stream_options_quirk() {
    let mut request = ChatRequest::new("alias");
    request.stream = true;
    request.items.push(InputItem::message(Role::User, "hi"));
    let plain_ctx = UpstreamContext { stream_options: false, ..ctx("v", "m") };
    let out = build_request(&request, &plain_ctx, &mut Vec::new()).unwrap();
    assert!(out.get("stream_options").is_none());
}

// ---------- 上游：响应 → 事件 ----------

#[test]
fn reads_text_response() {
    let events = read_response(&fixture!("response_text.json")).expect("解析");
    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("The capital of France is Paris.".to_owned()),
            StreamEvent::Usage(Usage {
                input_tokens: 21,
                output_tokens: 9,
                cache_read_tokens: 12,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
            }),
            StreamEvent::Finished { reason: StopReason::Stop },
        ]
    );
}

#[test]
fn reads_tool_response() {
    let events = read_response(&fixture!("response_tools.json")).expect("解析");
    assert_eq!(
        events,
        vec![
            StreamEvent::ReasoningDelta(
                "The user wants weather; I should call the tool.".to_owned()
            ),
            StreamEvent::ToolCallStarted {
                index: 0,
                call_id: "call_xyz789".to_owned(),
                name: "get_weather".to_owned(),
            },
            StreamEvent::ToolCallDelta {
                index: 0,
                delta: "{\"city\":\"Paris\",\"unit\":\"c\"}".to_owned(),
            },
            StreamEvent::ToolCallFinished { index: 0 },
            StreamEvent::Usage(Usage::new(58, 24)),
            StreamEvent::Finished { reason: StopReason::ToolCalls },
        ]
    );
}

#[test]
fn reads_text_stream() {
    let events = read_stream(fixture_sse!("stream_text.sse")).expect("解析");
    let texts: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::TextDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, vec!["The capital", " of France is Paris."]);
    assert!(matches!(events.last(), Some(StreamEvent::Finished { reason: StopReason::Stop })));
    assert_eq!(usage_of(&events).cache_read_tokens, 12);
}

#[test]
fn reads_tool_stream() {
    let events = read_stream(fixture_sse!("stream_tools.sse")).expect("解析");
    assert_eq!(
        events.iter().filter(|event| matches!(event, StreamEvent::ReasoningDelta(_))).count(),
        2
    );
    assert!(events.contains(&StreamEvent::ToolCallStarted {
        index: 0,
        call_id: "call_xyz789".to_owned(),
        name: "get_weather".to_owned(),
    }));
    let args: String = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::ToolCallDelta { delta, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(args, "{\"city\":\"Paris\",\"unit\":\"c\"}");
    assert!(events.contains(&StreamEvent::ToolCallFinished { index: 0 }));
    assert!(matches!(events.last(), Some(StreamEvent::Finished { reason: StopReason::ToolCalls })));
    assert_eq!(usage_of(&events), Usage::new(58, 24));
}

#[test]
fn reads_reasoning_stream_with_comment() {
    let events = read_stream(fixture_sse!("stream_reasoning.sse")).expect("解析");
    assert_eq!(
        events[0],
        StreamEvent::ReasoningDelta("9.11 vs 9.9: compare as decimals.".to_owned())
    );
    assert_eq!(events[1], StreamEvent::TextDelta("9.9 is larger.".to_owned()));
    assert_eq!(usage_of(&events).reasoning_tokens, 31);
}

#[test]
fn error_in_stream_is_reported() {
    let err = read_stream("data: {\"error\":{\"message\":\"boom\",\"type\":\"server_error\"}}\n\n")
        .expect_err("应报错");
    match err {
        ReadError::UpstreamStreamError { kind, message, raw } => {
            assert_eq!(kind, "server_error");
            assert_eq!(message, "boom");
            assert_eq!(raw["error"]["type"], "server_error");
        }
        other => panic!("unexpected: {other}"),
    }
}

// ---------- 客户端：事件 → 响应 ----------

#[test]
fn writes_non_stream_response_with_tool_calls() {
    let events = read_response(&fixture!("response_tools.json")).unwrap();
    let out = write_response(&events, "my-alias");
    assert_eq!(out["object"], "chat.completion");
    assert_eq!(out["model"], "my-alias", "模型名写回客户端请求的名字");
    let message = &out["choices"][0]["message"];
    assert!(message["content"].is_null());
    assert_eq!(message["reasoning_content"], "The user wants weather; I should call the tool.");
    assert_eq!(
        message["tool_calls"][0]["function"]["arguments"],
        "{\"city\":\"Paris\",\"unit\":\"c\"}"
    );
    assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(out["usage"]["prompt_tokens"], 58);
    assert_eq!(out["usage"]["completion_tokens"], 24);
    assert_eq!(out["usage"]["total_tokens"], 82);
}

#[test]
fn writes_usage_with_cache_details() {
    let events = vec![
        StreamEvent::TextDelta("hi".to_owned()),
        StreamEvent::Usage(Usage {
            input_tokens: 100,
            output_tokens: 7,
            cache_read_tokens: 30,
            cache_write_tokens: 20,
            reasoning_tokens: 0,
        }),
        StreamEvent::Finished { reason: StopReason::Stop },
    ];
    let out = write_response(&events, "alias");
    assert_eq!(out["usage"]["prompt_tokens"], 100, "Chat 的 prompt_tokens 含缓存部分");
    assert_eq!(out["usage"]["prompt_tokens_details"]["cached_tokens"], 30);
    assert_eq!(out["choices"][0]["message"]["content"], "hi");
    assert_eq!(out["choices"][0]["finish_reason"], "stop");
}

#[test]
fn finish_reason_mapping() {
    for (reason, expected) in [
        (StopReason::Stop, "stop"),
        (StopReason::Length, "length"),
        (StopReason::ToolCalls, "tool_calls"),
        (StopReason::ContentFilter, "content_filter"),
    ] {
        let out = write_response(&[StreamEvent::Finished { reason: reason.clone() }], "alias");
        assert_eq!(out["choices"][0]["finish_reason"], expected);
    }
}

#[test]
fn writes_stream_frames_in_chat_shape() {
    let mut writer = StreamWriter::new("alias");
    let mut frames = Vec::new();
    frames.extend(writer.push(&StreamEvent::Started));
    frames.extend(writer.push(&StreamEvent::ReasoningDelta("think".to_owned())));
    frames.extend(writer.push(&StreamEvent::TextDelta("Hello".to_owned())));
    frames.extend(writer.push(&StreamEvent::ToolCallStarted {
        index: 0,
        call_id: "call_1".to_owned(),
        name: "f".to_owned(),
    }));
    frames
        .extend(writer.push(&StreamEvent::ToolCallDelta { index: 0, delta: "{\"a\":".to_owned() }));
    frames.extend(writer.push(&StreamEvent::ToolCallFinished { index: 0 }));
    frames.extend(writer.push(&StreamEvent::Usage(Usage::new(3, 2))));
    frames.extend(writer.push(&StreamEvent::Finished { reason: StopReason::ToolCalls }));
    assert_eq!(frames.len(), 5, "生命周期、结束、用量事件不单独出帧");

    let first = chunk_of(&frames[0]);
    assert_eq!(first["object"], "chat.completion.chunk");
    assert_eq!(first["model"], "alias");
    assert_eq!(first["choices"][0]["delta"], json!({ "role": "assistant", "content": "" }));
    assert_eq!(
        chunk_of(&frames[1])["choices"][0]["delta"],
        json!({ "reasoning_content": "think" })
    );
    assert_eq!(chunk_of(&frames[2])["choices"][0]["delta"], json!({ "content": "Hello" }));
    assert_eq!(
        chunk_of(&frames[3])["choices"][0]["delta"],
        json!({ "tool_calls": [{ "index": 0, "id": "call_1", "type": "function", "function": { "name": "f", "arguments": "" } }] })
    );
    assert_eq!(
        chunk_of(&frames[4])["choices"][0]["delta"],
        json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "{\"a\":" } }] })
    );

    let tail = writer.finish();
    assert_eq!(tail.len(), 3, "结束 chunk、用量 chunk、[DONE]");
    let finish = chunk_of(&tail[0]);
    assert_eq!(finish["choices"][0]["finish_reason"], "tool_calls");
    assert!(finish["choices"][0]["delta"].as_object().expect("delta 是对象").is_empty());
    let usage = chunk_of(&tail[1]);
    assert_eq!(usage["choices"], json!([]));
    assert_eq!(usage["usage"]["prompt_tokens"], 3);
    assert_eq!(tail[2], "data: [DONE]\n\n");
    let id = first["id"].as_str().unwrap();
    assert!(id.starts_with("chatcmpl-"));
    assert_eq!(finish["id"], id, "同一个流的 id 保持不变");
}

#[test]
fn empty_stream_still_produces_valid_frames() {
    let mut writer = StreamWriter::new("alias");
    assert!(writer.push(&StreamEvent::Finished { reason: StopReason::Stop }).is_empty());
    let tail = writer.finish();
    assert_eq!(tail.len(), 3);
    assert_eq!(chunk_of(&tail[0])["choices"][0]["delta"]["role"], "assistant");
    assert_eq!(chunk_of(&tail[1])["choices"][0]["finish_reason"], "stop");
    assert_eq!(tail[2], "data: [DONE]\n\n");
}

#[test]
fn error_frames_are_valid_chat_error() {
    let frames = error_frames("server_error", "上游中断");
    assert_eq!(frames.len(), 2);
    assert_eq!(chunk_of(&frames[0])["error"]["message"], "上游中断");
    assert_eq!(frames[1], "data: [DONE]\n\n");
}
