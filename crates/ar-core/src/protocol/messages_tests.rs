//! Messages 适配器的夹具测试。

use serde_json::{json, Value};

use super::*;
use crate::protocol::common::Collected;

macro_rules! fixture {
    ($name:literal) => {
        serde_json::from_str(include_str!(concat!("../../tests/fixtures/messages/", $name)))
            .unwrap_or_else(|error| panic!("夹具 {} 解析失败: {error}", $name))
    };
}

macro_rules! fixture_sse {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/messages/", $name))
    };
}

fn read_stream(text: &str, vendor_id: &str) -> Result<Vec<StreamEvent>, ReadError> {
    let mut parser = crate::protocol::SseParser::new();
    let events = parser.push(text.as_bytes());
    let mut reader = StreamReader::new(vendor_id);
    let mut out = Vec::new();
    for event in &events {
        out.extend(reader.push(event)?);
    }
    out.extend(reader.finish()?);
    Ok(out)
}

fn ctx<'a>(vendor: &'a str, model: &'a str) -> UpstreamContext<'a> {
    UpstreamContext::new(vendor, model)
}

/// 解析写出的帧：返回 (事件名, 数据)。
fn frame_of(frame: &str) -> (String, Value) {
    let mut lines = frame.lines();
    let event = lines
        .next()
        .unwrap_or_default()
        .strip_prefix("event: ")
        .unwrap_or_else(|| panic!("帧应以 event: 开头: {frame:?}"))
        .to_owned();
    let data = lines
        .next()
        .unwrap_or_default()
        .strip_prefix("data: ")
        .unwrap_or_else(|| panic!("第二行应是 data: {frame:?}"));
    assert!(frame.ends_with("\n\n"), "帧应以空行结尾: {frame:?}");
    (event, serde_json::from_str(data).expect("数据是 JSON"))
}

fn texts(events: &[StreamEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::TextDelta(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn reasoning_texts(events: &[StreamEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::ReasoningDelta(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn opaque_of(events: &[StreamEvent]) -> Vec<OpaqueState> {
    events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::OpaqueState(state) => Some(state.clone()),
            _ => None,
        })
        .collect()
}

fn usage_of(events: &[StreamEvent]) -> Usage {
    events.iter().fold(Usage::default(), |mut acc, event| {
        if let StreamEvent::Usage(usage) = event {
            acc.absorb(usage);
        }
        acc
    })
}

fn signed_thinking(vendor: &str, text: &str) -> ContentBlock {
    ContentBlock::Thinking {
        text: text.to_owned(),
        opaque: Some(OpaqueState::new(
            vendor,
            OpaquePayload::Thinking {
                text: text.to_owned(),
                signature: "vendor-signature".to_owned(),
            },
        )),
    }
}

/// 一个带工具调用历史、要续接的请求：思考块可按需替换。
fn tool_loop_request(thinking: Option<ContentBlock>) -> ChatRequest {
    let mut request = ChatRequest::new("alias");
    request.reasoning = Some(ReasoningParams {
        enabled: Some(true),
        budget_tokens: Some(10_000),
        ..ReasoningParams::default()
    });
    request.tools.push(ToolDef::Function {
        name: "Read".to_owned(),
        description: None,
        parameters: None,
        strict: None,
    });
    let mut content = Vec::new();
    content.extend(thinking);
    content.push(ContentBlock::text("I'll read it."));
    request.items = vec![
        InputItem::message(Role::User, "fix the test"),
        InputItem::Message { role: Role::Assistant, content },
        InputItem::FunctionCall {
            call_id: "toolu_1".to_owned(),
            name: "Read".to_owned(),
            arguments: "{\"file_path\":\"/repo/a.rs\"}".to_owned(),
        },
        InputItem::tool_result("toolu_1", "fn add() {}", false),
    ];
    request
}

// ---------- 入口：请求 → 统一表示 ----------

#[test]
fn parses_text_request() {
    let (request, losses) = parse_request(&fixture!("request_text.json")).expect("解析");
    assert_eq!(request.model, "claude-sonnet-4-5-20250929");
    assert_eq!(request.system, vec!["You are a terse assistant."]);
    assert_eq!(
        request.items,
        vec![InputItem::message(Role::User, "What is the capital of France?")]
    );
    assert_eq!(request.output.max_tokens, Some(1024));
    assert_eq!(request.output.stop, vec!["\n\n"]);
    assert_eq!(request.output.temperature, Some(0.2));
    assert!(!request.stream);
    assert_eq!(losses, vec![Loss::with_detail(LossKind::Other, "top_k")], "top_k 无法跨协议");
}

#[test]
fn parses_claude_code_shaped_request() {
    let (request, _) = parse_request(&fixture!("request_claude_code.json")).expect("解析");
    assert_eq!(request.system.len(), 3, "system 数组的每一段按顺序保留");
    assert!(request.system[0].starts_with("You are Claude Code"));
    assert!(request.stream);
    assert_eq!(request.output.max_tokens, Some(32000));
    assert_eq!(
        request.reasoning,
        Some(ReasoningParams {
            enabled: Some(true),
            budget_tokens: Some(31999),
            ..ReasoningParams::default()
        })
    );
    assert_eq!(request.tools.len(), 3);
    assert!(matches!(
        &request.tools[1],
        ToolDef::Function { name, parameters: Some(_), .. } if name == "Read"
    ));
    assert_eq!(request.tool_choice, ToolChoice::Auto);
    assert_eq!(
        request.items,
        vec![
            InputItem::message(Role::User, "Fix the failing test in src/lib.rs"),
            InputItem::Message {
                role: Role::Assistant,
                content: vec![
                    // 夹具里的签名不是信封，所以没有可还原的状态。
                    ContentBlock::Thinking {
                        text: "The user reports a failing test. I should read the file first."
                            .to_owned(),
                        opaque: None,
                    },
                    ContentBlock::text("I'll read the file first."),
                ],
            },
            InputItem::FunctionCall {
                call_id: "toolu_01A9XkCDmFq2".to_owned(),
                name: "Read".to_owned(),
                arguments: "{\"file_path\":\"/repo/src/lib.rs\"}".to_owned(),
            },
            InputItem::FunctionCallResult {
                call_id: "toolu_01A9XkCDmFq2".to_owned(),
                name: None,
                output: vec![ContentBlock::text(
                    "     1\tpub fn add(a: i32, b: i32) -> i32 {\n     2\t    a - b\n     3\t}"
                )],
                is_error: false,
                custom: false,
            },
        ]
    );
}

#[test]
fn parses_images_documents_and_tool_result_blocks() {
    let (request, _) = parse_request(&fixture!("request_images.json")).expect("解析");
    let InputItem::Message { role, content } = &request.items[0] else {
        panic!("第一项是用户消息");
    };
    assert_eq!(*role, Role::User);
    assert_eq!(content.len(), 4);
    let ContentBlock::Image { source } = &content[1] else {
        panic!("第二块是图片");
    };
    assert_eq!(source.inline(), Some(("image/png", "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")));
    assert!(
        matches!(&content[2], ContentBlock::Image { source: ImageSource::Url(url) } if url == "https://example.com/cat.jpg")
    );
    assert!(matches!(
        &content[3],
        ContentBlock::Document { source: DocumentSource::Base64 { media_type, filename, .. } } if media_type == "application/pdf" && filename == "spec.pdf"
    ));
    // 助手消息里的加密思考块。
    assert!(matches!(
        &request.items[1],
        InputItem::Message { role: Role::Assistant, content } if matches!(&content[0], ContentBlock::RedactedThinking { .. })
    ));
    // 带多块内容的工具结果，后面没有其他内容的就不再生成空的用户消息。
    match &request.items[2] {
        InputItem::FunctionCallResult { call_id, output, is_error, .. } => {
            assert_eq!(call_id, "toolu_01OlderCall");
            assert_eq!(output.len(), 2);
            assert!(!is_error);
        }
        other => panic!("第三项应是工具结果: {other:?}"),
    }
    assert_eq!(request.items.len(), 3);
}

#[test]
fn signed_thinking_block_restores_opaque_state() {
    let state = OpaqueState::new(
        "vendor-a",
        OpaquePayload::Thinking {
            text: "想一想".to_owned(), signature: "sig-original".to_owned()
        },
    );
    let body = json!({
        "model": "m",
        "max_tokens": 100,
        "messages": [{ "role": "assistant", "content": [{ "type": "thinking", "thinking": "想一想", "signature": state.encode() }] }]
    });
    let (request, _) = parse_request(&body).expect("解析");
    let Some(InputItem::Message { content, .. }) = request.items.first() else {
        panic!("应有消息");
    };
    assert_eq!(content[0].opaque(), Some(&state), "还原出签发厂商与原始签名");
}

#[test]
fn parses_tool_choice_and_parallel_flag() {
    for (choice, expected) in [
        (json!({ "type": "auto" }), ToolChoice::Auto),
        (json!({ "type": "any" }), ToolChoice::Required),
        (json!({ "type": "none" }), ToolChoice::None),
        (json!({ "type": "tool", "name": "Read" }), ToolChoice::Named("Read".to_owned())),
    ] {
        let body = json!({ "model": "m", "max_tokens": 1, "messages": [], "tool_choice": choice, "disable_parallel_tool_use": true });
        let (request, _) = parse_request(&body).expect("解析");
        assert_eq!(request.tool_choice, expected);
        assert_eq!(request.output.parallel_tool_calls, Some(false));
    }
}

#[test]
fn builtin_server_tool_is_marked_and_unsupported_blocks_error() {
    let body = json!({
        "model": "m", "max_tokens": 1, "messages": [],
        "tools": [{ "type": "web_search_20250305", "name": "web_search", "max_uses": 3 }]
    });
    let (request, _) = parse_request(&body).expect("解析");
    assert!(request.has_builtin_tools());

    let body = json!({
        "model": "m", "max_tokens": 1,
        "messages": [{ "role": "user", "content": [{ "type": "web_search_tool_result", "tool_use_id": "x", "content": [] }] }]
    });
    let err = parse_request(&body).expect_err("内置工具的历史应报错");
    assert!(err.to_string().contains("web_search_tool_result"));
}

// ---------- 出口：统一表示 → 请求 ----------

#[test]
fn builds_request_for_messages_upstream() {
    let (request, _) = parse_request(&fixture!("request_claude_code.json")).expect("解析");
    let mut losses = Vec::new();
    let out =
        build_request(&request, &ctx("vendor-a", "upstream-claude"), &mut losses).expect("构造");
    assert_eq!(out["model"], "upstream-claude");
    assert_eq!(out["max_tokens"], 32000);
    assert_eq!(out["stream"], true);
    assert_eq!(out["system"].as_array().map(Vec::len), Some(3), "system 分段按顺序出现");
    let messages = out["messages"].as_array().expect("数组");
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "user");
    let assistant = &messages[1];
    assert_eq!(assistant["role"], "assistant");
    assert_eq!(assistant["content"][0]["type"], "text", "没有可回放状态的思考块不发送");
    assert_eq!(assistant["content"][1]["type"], "tool_use");
    assert_eq!(assistant["content"][1]["id"], "toolu_01A9XkCDmFq2");
    assert_eq!(assistant["content"][1]["input"], json!({ "file_path": "/repo/src/lib.rs" }));
    assert_eq!(messages[2]["content"][0]["type"], "tool_result");
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "toolu_01A9XkCDmFq2");
    assert_eq!(messages[2]["content"][0]["is_error"], false);
    assert_eq!(out["tools"].as_array().map(Vec::len), Some(3));
    assert_eq!(out["tools"][1]["input_schema"]["required"], json!(["file_path"]));
    assert_eq!(out["tool_choice"], json!({ "type": "auto" }));
    assert_eq!(out["temperature"].as_f64(), Some(1.0));
    assert!(
        losses.iter().any(|loss| loss.detail().is_some_and(|d| d.starts_with("思考：续接"))),
        "续接的回合没有有效签名的思考块：不发 thinking 并记录原因 ({losses:?})"
    );
}

#[test]
fn max_tokens_default_follows_model_limit() {
    let mut request = ChatRequest::new("alias");
    request.items.push(InputItem::message(Role::User, "hi"));
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(out["max_tokens"], 32_000, "未知时为 32000");
    let known = UpstreamContext { max_output_tokens: Some(8192), ..ctx("v", "m") };
    let out = build_request(&request, &known, &mut Vec::new()).unwrap();
    assert_eq!(out["max_tokens"], 8192, "不高于模型已知的最大输出长度");
    request.output.max_tokens = Some(500);
    let out = build_request(&request, &known, &mut Vec::new()).unwrap();
    assert_eq!(out["max_tokens"], 500, "客户端给了就用客户端的");
}

#[test]
fn effort_becomes_thinking_budget() {
    let mut request = ChatRequest::new("alias");
    request.items.push(InputItem::message(Role::User, "hi"));
    request.reasoning =
        Some(ReasoningParams { effort: Some(Effort::High), ..ReasoningParams::default() });
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(
        out["thinking"],
        json!({ "type": "enabled", "budget_tokens": 16_384 }),
        "high 对应的预算"
    );

    request.output.max_tokens = Some(2000);
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(out["thinking"]["budget_tokens"], 1999, "预算必须小于输出上限");

    request.reasoning.as_mut().unwrap().enabled = Some(false);
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert!(out.get("thinking").is_none(), "客户端关闭思考时不发");
}

#[test]
fn structured_output_is_downgraded_into_system_prompt() {
    let mut request = ChatRequest::new("alias");
    request.system.push("Be terse.".to_owned());
    request.items.push(InputItem::message(Role::User, "extract"));
    request.output.response_format = Some(ResponseFormat::JsonSchema {
        name: Some("person".to_owned()),
        description: None,
        schema: json!({ "type": "object", "properties": { "name": { "type": "string" } } }),
        strict: Some(true),
    });
    request.output.presence_penalty = Some(0.3);
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("v", "m"), &mut losses).unwrap();
    let system = out["system"].as_array().unwrap();
    assert_eq!(system.len(), 2);
    assert_eq!(system[0]["text"], "Be terse.");
    let instruction = system[1]["text"].as_str().unwrap();
    assert!(instruction.contains("JSON Schema"), "{instruction}");
    assert!(instruction.contains("\"name\""), "指示里带着 schema 本身");
    assert!(out.get("output_format").is_none());
    assert_eq!(
        losses,
        vec![
            Loss::new(LossKind::StructuredOutput),
            Loss::with_detail(LossKind::SamplingParam, "presence_penalty")
        ],
        "日志列出转换损失"
    );
}

#[test]
fn named_tool_choice_and_temperature_clamp() {
    let mut request = ChatRequest::new("alias");
    request.items.push(InputItem::message(Role::User, "hi"));
    request.tools.push(ToolDef::Function {
        name: "Read".to_owned(),
        description: None,
        parameters: None,
        strict: None,
    });
    request.tool_choice = ToolChoice::Named("Read".to_owned());
    request.output.temperature = Some(1.7);
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(out["tool_choice"], json!({ "type": "tool", "name": "Read" }), "规格：指定工具");
    assert_eq!(out["temperature"].as_f64(), Some(1.0), "Messages 只接受 0 到 1");
}

#[test]
fn custom_tool_is_downgraded_for_messages_upstream() {
    let mut request = ChatRequest::new("alias");
    request.tools.push(ToolDef::Custom {
        name: "apply_patch".to_owned(),
        description: None,
        format: None,
    });
    request.items.push(InputItem::message(Role::User, "fix"));
    request.items.push(InputItem::CustomToolCall {
        call_id: "call_p".to_owned(),
        name: "apply_patch".to_owned(),
        input: "*** Begin Patch".to_owned(),
    });
    request.items.push(InputItem::FunctionCallResult {
        call_id: "call_p".to_owned(),
        name: None,
        output: vec![ContentBlock::text("ok")],
        is_error: false,
        custom: true,
    });
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(out["tools"][0]["name"], "apply_patch");
    assert_eq!(out["tools"][0]["input_schema"]["required"], json!(["input"]));
    assert_eq!(out["messages"][1]["content"][0]["type"], "tool_use");
    assert_eq!(out["messages"][1]["content"][0]["input"], json!({ "input": "*** Begin Patch" }));
    assert_eq!(out["messages"][2]["content"][0]["tool_use_id"], "call_p");
}

#[test]
fn builtin_tool_is_rejected_for_messages_upstream() {
    let mut request = ChatRequest::new("alias");
    request.items.push(InputItem::message(Role::User, "hi"));
    request.tools.push(ToolDef::Builtin {
        kind: "web_search".to_owned(),
        raw: json!({ "type": "web_search" }),
    });
    assert!(build_request(&request, &ctx("v", "m"), &mut Vec::new()).is_err());
}

#[test]
fn tool_result_with_image_keeps_content_blocks() {
    let mut request = ChatRequest::new("alias");
    request.items = vec![
        InputItem::message(Role::User, "look"),
        InputItem::FunctionCall {
            call_id: "c".to_owned(),
            name: "snap".to_owned(),
            arguments: "{}".to_owned(),
        },
        InputItem::FunctionCallResult {
            call_id: "c".to_owned(),
            name: None,
            output: vec![
                ContentBlock::text("here"),
                ContentBlock::Image {
                    source: ImageSource::Base64 {
                        media_type: "image/jpeg".to_owned(),
                        data: "/9j/AAA".to_owned(),
                    },
                },
            ],
            is_error: true,
            custom: false,
        },
    ];
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    let result = &out["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"][0]["type"], "text");
    assert_eq!(result["content"][1]["type"], "image");
    assert_eq!(
        result["content"][1]["source"],
        json!({ "type": "base64", "media_type": "image/jpeg", "data": "/9j/AAA" })
    );
}

#[test]
fn continuation_rule_thinking_is_sent_only_with_valid_signed_block() {
    let request = tool_loop_request(Some(signed_thinking("vendor-a", "想一想")));
    let mut losses = Vec::new();

    let same = build_request(&request, &ctx("vendor-a", "m"), &mut losses).expect("构造");
    let thinking = &same["messages"][1]["content"][0];
    assert_eq!(thinking["type"], "thinking");
    assert_eq!(thinking["signature"], "vendor-signature", "同厂商：换回原始签名");
    assert_eq!(same["thinking"], json!({ "type": "enabled", "budget_tokens": 10_000 }));
    assert!(losses.is_empty(), "{losses:?}");

    // 规格场景：切换到另一家 Messages 上游，不含厂商 A 的思考块，也不发 thinking。
    let mut losses = Vec::new();
    let other = build_request(&request, &ctx("vendor-b", "m"), &mut losses).expect("构造");
    let kinds: Vec<&str> = other["messages"][1]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["text", "tool_use"], "厂商 A 的思考块被丢弃");
    assert!(other.get("thinking").is_none(), "续接的回合没有有效签名的思考块，不发 thinking");
    assert!(losses.iter().any(|loss| loss.kind() == LossKind::ReasoningState));
}

#[test]
fn continuation_rule_unsigned_history_drops_thinking() {
    let request = tool_loop_request(Some(ContentBlock::Thinking {
        text: "来自别家的思考".to_owned(),
        opaque: None,
    }));
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("vendor-a", "m"), &mut losses).expect("构造");
    assert!(out.get("thinking").is_none(), "规格：来自其他厂商的历史，不含 thinking 字段");
    let kinds: Vec<&str> = out["messages"][1]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["text", "tool_use"]);
    assert!(losses.iter().any(|loss| loss.detail() == Some("没有签名的思考文本")));
}

#[test]
fn fresh_conversation_sends_thinking_without_history() {
    let mut request = ChatRequest::new("alias");
    request.items.push(InputItem::message(Role::User, "hi"));
    request.reasoning = Some(ReasoningParams {
        enabled: Some(true),
        budget_tokens: Some(2048),
        ..ReasoningParams::default()
    });
    request.output.max_tokens = Some(500);
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("v", "m"), &mut losses).unwrap();
    assert!(out.get("thinking").is_none(), "输出上限放不下思考预算");
    assert!(losses
        .iter()
        .any(|loss| loss.detail().is_some_and(|d| d.starts_with("思考：输出上限"))));
}

#[test]
fn redacted_thinking_replays_only_for_issuing_vendor() {
    let state = OpaqueState::new(
        "vendor-a",
        OpaquePayload::RedactedThinking { data: "opaque-data".to_owned() },
    );
    let request = tool_loop_request(Some(ContentBlock::RedactedThinking { opaque: state }));
    let same = build_request(&request, &ctx("vendor-a", "m"), &mut Vec::new()).unwrap();
    assert_eq!(
        same["messages"][1]["content"][0],
        json!({ "type": "redacted_thinking", "data": "opaque-data" })
    );
    assert_eq!(same["thinking"]["budget_tokens"], 10_000, "加密思考块也算有效的思考块");

    let mut losses = Vec::new();
    let other = build_request(&request, &ctx("vendor-b", "m"), &mut losses).unwrap();
    assert!(other.get("thinking").is_none());
    assert!(losses.iter().any(|loss| loss.kind() == LossKind::ReasoningState));
}

// ---------- 上游：响应 → 事件 ----------

#[test]
fn reads_text_response() {
    let events = read_response(&fixture!("response_text.json"), "vendor-a").expect("解析");
    assert_eq!(texts(&events), vec!["The capital of France is Paris."]);
    assert_eq!(
        usage_of(&events),
        Usage {
            input_tokens: 18,
            output_tokens: 10,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
        }
    );
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::Stop }));
}

#[test]
fn reads_tool_use_response() {
    let events = read_response(&fixture!("response_tool_use.json"), "vendor-a").expect("解析");
    assert_eq!(
        reasoning_texts(&events),
        vec!["The function has a bug: it subtracts instead of adding. I'll apply a patch."]
    );
    assert_eq!(
        opaque_of(&events),
        vec![OpaqueState::new(
            "vendor-a",
            OpaquePayload::Thinking {
                text: "The function has a bug: it subtracts instead of adding. I'll apply a patch."
                    .to_owned(),
                signature: "eqZmVyc2lnbmF0dXJlLXZlbmRvci1hLTEyMzQ1Njc4OTBhYmNkZWY".to_owned(),
            }
        )]
    );
    assert!(events.contains(&StreamEvent::ToolCallStarted {
        index: 0,
        call_id: "toolu_01A9ZEBmGq3s".to_owned(),
        name: "Edit".to_owned(),
    }));
    assert!(events.contains(&StreamEvent::ToolCallDelta {
        index: 0,
        delta:
            json!({ "file_path": "/repo/src/lib.rs", "old_string": "a - b", "new_string": "a + b" })
                .to_string(),
    }));
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::ToolCalls }));
    let usage = usage_of(&events);
    assert_eq!(usage.input_tokens, 830, "Anthropic 的 input_tokens 不含缓存，这里加回去");
    assert_eq!((usage.cache_read_tokens, usage.cache_write_tokens), (110, 300));
}

#[test]
fn reads_text_stream() {
    let events = read_stream(fixture_sse!("stream_text.sse"), "vendor-a").expect("解析");
    assert_eq!(texts(&events), vec!["The capital", " of France is Paris."]);
    assert!(events.contains(&StreamEvent::Ping));
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::Stop }));
    let usage = usage_of(&events);
    assert_eq!((usage.input_tokens, usage.output_tokens), (18, 10));
}

#[test]
fn reads_thinking_stream_with_signature_and_redacted() {
    let events = read_stream(fixture_sse!("stream_thinking.sse"), "vendor-a").expect("解析");
    assert_eq!(
        reasoning_texts(&events),
        vec!["The function has a bug: ", "it subtracts instead of adding."]
    );
    assert_eq!(
        opaque_of(&events),
        vec![
            OpaqueState::new(
                "vendor-a",
                OpaquePayload::Thinking {
                    text: "The function has a bug: it subtracts instead of adding.".to_owned(),
                    signature: "eqZmVyc2lnbmF0dXJlLXZlbmRvci1hLTEyMzQ1Njc4OTBhYmNkZWY".to_owned(),
                },
            ),
            OpaqueState::new(
                "vendor-a",
                OpaquePayload::RedactedThinking {
                    data: "EqZmVyc2lnbmF0dXJlLXZlbmRvci1hLXJlZGFjdGVk".to_owned(),
                }
            ),
        ],
        "签名的两个增量拼成一段；加密思考块单独成状态"
    );
    assert_eq!(usage_of(&events).cache_write_tokens, 300);
}

#[test]
fn reads_tool_use_stream() {
    let events = read_stream(fixture_sse!("stream_tool_use.sse"), "vendor-a").expect("解析");
    assert_eq!(texts(&events), vec!["Found the bug. Applying a patch."]);
    let args: String = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::ToolCallDelta { delta, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    let parsed: Value = serde_json::from_str(&args).expect("分片拼起来是合法 JSON");
    assert_eq!(parsed["new_string"], "a + b");
    assert!(events.contains(&StreamEvent::ToolCallFinished { index: 0 }));
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::ToolCalls }));
    assert_eq!(usage_of(&events).output_tokens, 64);
}

#[test]
fn error_event_in_stream_is_reported() {
    let err = read_stream(fixture_sse!("stream_error.sse"), "vendor-a").expect_err("应报错");
    match err {
        ReadError::UpstreamStreamError { kind, message, .. } => {
            assert_eq!(kind, "overloaded_error");
            assert_eq!(message, "Overloaded");
        }
        other => panic!("unexpected: {other}"),
    }
}

// ---------- 客户端：事件 → 响应 ----------

#[test]
fn writes_non_stream_message() {
    let events = read_response(&fixture!("response_tool_use.json"), "vendor-a").unwrap();
    let out = write_response(&events, "my-alias");
    assert_eq!(out["type"], "message");
    assert_eq!(out["role"], "assistant");
    assert_eq!(out["model"], "my-alias");
    let content = out["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "thinking");
    assert_eq!(
        content[0]["thinking"],
        "The function has a bug: it subtracts instead of adding. I'll apply a patch."
    );
    assert_eq!(content[0]["signature"], opaque_of(&events)[0].encode(), "客户端拿到的是信封");
    assert_eq!(content[1]["text"], "Found the bug. Applying a patch.");
    assert_eq!(content[2]["type"], "tool_use");
    assert_eq!(content[2]["input"]["old_string"], "a - b");
    assert_eq!(out["stop_reason"], "tool_use");
    let usage = &out["usage"];
    assert_eq!(usage["input_tokens"], 420, "不含缓存部分的输入");
    assert_eq!(usage["cache_creation_input_tokens"], 300);
    assert_eq!(usage["cache_read_input_tokens"], 110);
    assert_eq!(usage["output_tokens"], 64);
}

#[test]
fn unsigned_reasoning_text_is_still_shown() {
    let events = vec![
        StreamEvent::ReasoningDelta("来自 Chat 上游的推理".to_owned()),
        StreamEvent::TextDelta("答案".to_owned()),
        StreamEvent::Finished { reason: StopReason::Stop },
    ];
    let out = write_response(&events, "alias");
    let content = out["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "thinking");
    assert_eq!(content[0]["signature"], "", "没有签名的思考块照样展示，但不会被回放");
    assert_eq!(content[1]["text"], "答案");
    assert_eq!(out["stop_reason"], "end_turn");
}

#[test]
fn stop_reason_mapping() {
    for (reason, expected) in [
        (StopReason::Stop, "end_turn"),
        (StopReason::Length, "max_tokens"),
        (StopReason::ToolCalls, "tool_use"),
        (StopReason::ContentFilter, "refusal"),
    ] {
        let out = write_response(&[StreamEvent::Finished { reason: reason.clone() }], "alias");
        assert_eq!(out["stop_reason"], expected);
    }
}

#[test]
fn writes_text_stream_in_anthropic_shape() {
    let mut writer = StreamWriter::new("alias");
    let mut frames = Vec::new();
    for event in read_stream(fixture_sse!("stream_text.sse"), "vendor-a").unwrap() {
        frames.extend(writer.push(&event));
    }
    frames.extend(writer.finish());
    let parsed: Vec<(String, Value)> = frames.iter().map(|frame| frame_of(frame)).collect();
    let kinds: Vec<&str> = parsed.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop",
        ],
        "心跳不转发，由出口统一发送"
    );
    let (_, start) = &parsed[0];
    assert_eq!(start["message"]["model"], "alias");
    assert_eq!(start["message"]["role"], "assistant");
    assert_eq!(start["message"]["usage"]["input_tokens"], 18, "message_start 就带上输入用量");
    assert_eq!(parsed[1].1["content_block"], json!({ "type": "text", "text": "" }));
    assert_eq!(parsed[2].1["delta"], json!({ "type": "text_delta", "text": "The capital" }));
    assert_eq!(parsed[4].1["index"], 0);
    let (_, delta) = &parsed[5];
    assert_eq!(delta["delta"]["stop_reason"], "end_turn");
    assert_eq!(delta["usage"]["output_tokens"], 10);
    assert_eq!(delta["usage"]["input_tokens"], 18);
}

#[test]
fn thinking_stream_emits_envelope_signature() {
    let mut writer = StreamWriter::new("alias");
    let mut frames = Vec::new();
    for event in read_stream(fixture_sse!("stream_thinking.sse"), "vendor-a").unwrap() {
        frames.extend(writer.push(&event));
    }
    frames.extend(writer.finish());
    let parsed: Vec<(String, Value)> = frames.iter().map(|frame| frame_of(frame)).collect();
    let kinds: Vec<&str> = parsed.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_delta",
            "content_block_delta",
            "content_block_stop",
            "content_block_start",
            "content_block_stop",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop",
        ]
    );
    assert_eq!(parsed[1].1["content_block"]["type"], "thinking");
    let signature = parsed[4].1["delta"]["signature"].as_str().unwrap();
    assert_eq!(parsed[4].1["delta"]["type"], "signature_delta");
    let state = OpaqueState::decode(signature).expect("应是信封");
    assert!(state.issued_by("vendor-a"));
    assert_eq!(parsed[6].1["content_block"]["type"], "redacted_thinking");
    assert!(OpaqueState::decode(parsed[6].1["content_block"]["data"].as_str().unwrap()).is_some());
    assert_eq!(parsed[9].1["delta"]["text"], "Found the bug.");
}

#[test]
fn tool_use_stream_writes_input_json_delta() {
    let mut writer = StreamWriter::new("alias");
    let mut frames = Vec::new();
    for event in read_stream(fixture_sse!("stream_tool_use.sse"), "vendor-a").unwrap() {
        frames.extend(writer.push(&event));
    }
    frames.extend(writer.finish());
    let parsed: Vec<(String, Value)> = frames.iter().map(|frame| frame_of(frame)).collect();
    let start = parsed
        .iter()
        .find(|(_, data)| data["content_block"]["type"] == "tool_use")
        .map(|(_, data)| data.clone())
        .expect("有 tool_use 块");
    assert_eq!(start["content_block"]["id"], "toolu_01A9ZEBmGq3s");
    assert_eq!(start["content_block"]["name"], "Edit");
    assert_eq!(start["content_block"]["input"], json!({}));
    let partials: Vec<&str> = parsed
        .iter()
        .filter(|(_, data)| data["delta"]["type"] == "input_json_delta")
        .filter_map(|(_, data)| data["delta"]["partial_json"].as_str())
        .collect();
    assert_eq!(partials.len(), 3);
    let (_, delta) = parsed.iter().rev().nth(1).unwrap();
    assert_eq!(delta["delta"]["stop_reason"], "tool_use");
}

#[test]
fn heartbeat_and_error_frames() {
    assert_eq!(heartbeat(), "event: ping\ndata: {\"type\":\"ping\"}\n\n");
    let (kind, data) = frame_of(&error_frames("overloaded_error", "上游过载")[0]);
    assert_eq!(kind, "error");
    assert_eq!(data["error"]["message"], "上游过载");
}

#[test]
fn collected_helper_agrees_with_blocks() {
    let events = read_stream(fixture_sse!("stream_tool_use.sse"), "vendor-a").unwrap();
    let collected = Collected::from_events(&events);
    assert_eq!(collected.tool_calls.len(), 1);
    assert_eq!(collected.tool_calls[0].name, "Edit");
}
