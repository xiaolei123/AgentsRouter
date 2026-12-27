//! Responses 适配器的夹具测试。

use serde_json::{json, Value};

use super::*;
use crate::ir::ReasoningSummary;

macro_rules! fixture {
    ($name:literal) => {
        serde_json::from_str(include_str!(concat!("../../tests/fixtures/responses/", $name)))
            .unwrap_or_else(|error| panic!("夹具 {} 解析失败: {error}", $name))
    };
}

macro_rules! fixture_sse {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/responses/", $name))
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
    let event_line = lines.next().unwrap_or_default();
    let event = event_line
        .strip_prefix("event: ")
        .unwrap_or_else(|| panic!("帧应以 event: 开头: {frame:?}"))
        .to_owned();
    let data_line = lines.next().unwrap_or_default();
    let data =
        data_line.strip_prefix("data: ").unwrap_or_else(|| panic!("第二行应是 data: {frame:?}"));
    assert!(frame.ends_with("\n\n"), "帧应以空行结尾: {frame:?}");
    (event, serde_json::from_str(data).expect("数据是 JSON"))
}

fn settings(model: &str) -> WriterSettings {
    WriterSettings { model: model.to_owned(), custom_tools: Vec::new() }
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

fn usage_of(events: &[StreamEvent]) -> Usage {
    events
        .iter()
        .find_map(|event| match event {
            StreamEvent::Usage(usage) => Some(*usage),
            _ => None,
        })
        .expect("有用量")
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

// ---------- 入口：请求 → 统一表示 ----------

#[test]
fn parses_codex_shaped_request() {
    let (request, losses) = parse_request(&fixture!("request_codex.json")).expect("解析");
    assert_eq!(request.model, "gpt-5-codex");
    assert!(request.stream);
    assert_eq!(
        request.system,
        vec![
            "You are Codex, based on GPT-5. You are running as a coding agent in the Codex CLI on a user's computer."
                .to_owned(),
            "<environment_context>cwd=/repo</environment_context>".to_owned(),
        ],
        "instructions 在前，developer 消息并入系统提示词"
    );
    assert_eq!(
        request.items,
        vec![
            InputItem::message(Role::User, "Fix the failing test in src/lib.rs"),
            InputItem::Reasoning {
                summary: vec!["I need to see the test file first.".to_owned()],
                opaque: None,
            },
            InputItem::FunctionCall {
                call_id: "call_9kQ1".to_owned(),
                name: "shell".to_owned(),
                arguments: "{\"command\":[\"cat\",\"src/lib.rs\"],\"workdir\":\"/repo\",\"timeout_ms\":10000}".to_owned(),
            },
            InputItem::FunctionCallResult {
                call_id: "call_9kQ1".to_owned(),
                name: None,
                output: vec![ContentBlock::text("pub fn add(a: i32, b: i32) -> i32 { a - b }")],
                is_error: false,
                custom: false,
            },
            InputItem::CustomToolCall {
                call_id: "call_pA2x".to_owned(),
                name: "apply_patch".to_owned(),
                input: "*** Begin Patch\n*** Update File: src/lib.rs\n@@\n-    a - b\n+    a + b\n*** End Patch".to_owned(),
            },
            InputItem::FunctionCallResult {
                call_id: "call_pA2x".to_owned(),
                name: None,
                output: vec![ContentBlock::text("Success. Updated the following files:\nM src/lib.rs")],
                is_error: false,
                custom: true,
            },
        ]
    );
    assert_eq!(request.tools.len(), 2);
    assert!(matches!(
        &request.tools[0],
        ToolDef::Function { name, strict: Some(false), .. } if name == "shell"
    ));
    assert!(matches!(
        &request.tools[1],
        ToolDef::Custom { name, format: Some(_), .. } if name == "apply_patch"
    ));
    assert_eq!(request.tool_choice, ToolChoice::Auto);
    assert_eq!(request.output.parallel_tool_calls, Some(false));
    assert_eq!(
        request.reasoning,
        Some(ReasoningParams {
            effort: Some(Effort::Medium),
            summary: Some(ReasoningSummary::Auto),
            ..ReasoningParams::default()
        })
    );
    // 跨协议时无法带走的两个字段要记为损失，其余内容都进了统一表示。
    assert_eq!(
        losses,
        vec![
            Loss::with_detail(LossKind::Other, "text.verbosity"),
            Loss::with_detail(LossKind::Other, "truncation"),
        ]
    );
}

#[test]
fn parses_text_format_and_images() {
    let (request, _) = parse_request(&fixture!("request_text_format.json")).expect("解析");
    assert_eq!(request.system, vec!["Extract structured data."]);
    assert_eq!(request.output.max_tokens, Some(1200));
    let Some(ResponseFormat::JsonSchema { name, strict, schema, .. }) =
        request.output.response_format.clone()
    else {
        panic!("应是 JSON Schema");
    };
    assert_eq!(name.as_deref(), Some("person"));
    assert_eq!(strict, Some(true));
    assert_eq!(schema["properties"]["name"]["type"], "string");
    assert_eq!(request.items.len(), 4);
    let InputItem::Message { content, .. } = &request.items[1] else {
        panic!("第二项是消息");
    };
    assert_eq!(content.len(), 2);
    let ContentBlock::Image { source } = &content[1] else {
        panic!("第二块是图片");
    };
    assert_eq!(source.media_type(), "image/jpeg");
    assert!(
        matches!(&request.items[3], InputItem::Message { role: Role::Assistant, content } if matches!(&content[0], ContentBlock::Text { text } if text == "Got it."))
    );
}

#[test]
fn parses_builtin_tool_definition() {
    let (request, _) = parse_request(&fixture!("request_builtin_tool.json")).expect("解析");
    assert_eq!(request.tools.len(), 2);
    assert!(matches!(&request.tools[0], ToolDef::Builtin { kind, .. } if kind == "web_search"));
    assert!(request.has_builtin_tools());
}

#[test]
fn rejects_server_side_state_and_foreign_history() {
    let err =
        parse_request(&json!({ "model": "m", "input": "hi", "previous_response_id": "resp_1" }))
            .expect_err("应拒绝");
    assert!(err.to_string().contains("服务端状态"));
    let err = parse_request(&json!({ "model": "m", "input": "hi", "conversation": "conv_1" }))
        .expect_err("应拒绝");
    assert!(err.to_string().contains("服务端状态"));
    let err = parse_request(
        &json!({ "model": "m", "input": [{ "type": "item_reference", "id": "msg_1" }] }),
    )
    .expect_err("应拒绝");
    assert!(err.to_string().contains("item_reference"));
    let err = parse_request(&json!({ "model": "m", "input": [{ "type": "web_search_call", "id": "ws_1", "status": "completed" }] }))
        .expect_err("应拒绝");
    assert!(err.to_string().contains("内置工具"));
}

#[test]
fn reasoning_item_with_envelope_restores_opaque_state() {
    let state = OpaqueState::new(
        "vendor-a",
        OpaquePayload::EncryptedReasoning {
            item_id: Some("rs_1".to_owned()),
            encrypted_content: "gAAA-original".to_owned(),
            summary: vec!["摘要".to_owned()],
        },
    );
    let body = json!({
        "model": "m",
        "input": [{ "type": "reasoning", "id": "rs_1", "summary": [{ "type": "summary_text", "text": "摘要" }], "encrypted_content": state.encode() }]
    });
    let (request, _) = parse_request(&body).expect("解析");
    let Some(InputItem::Reasoning { summary, opaque: Some(opaque) }) = request.items.first() else {
        panic!("应有带状态的推理项: {:?}", request.items);
    };
    assert_eq!(summary, &vec!["摘要".to_owned()]);
    assert_eq!(opaque, &state, "还原出签发厂商与原始加密内容");
    assert!(opaque.issued_by("vendor-a"));
}

// ---------- 出口：统一表示 → 请求 ----------

#[test]
fn builds_request_for_responses_upstream() {
    let (request, _) = parse_request(&fixture!("request_codex.json")).expect("解析");
    let mut losses = Vec::new();
    let out =
        build_request(&request, &ctx("vendor-a", "upstream-model"), &mut losses).expect("构造");
    assert_eq!(out["model"], "upstream-model");
    assert_eq!(out["store"], false);
    assert_eq!(out["stream"], true);
    assert_eq!(
        out["instructions"],
        "You are Codex, based on GPT-5. You are running as a coding agent in the Codex CLI on a user's computer.\n\n<environment_context>cwd=/repo</environment_context>"
    );
    let input = out["input"].as_array().expect("input 是数组");
    let kinds: Vec<&str> = input.iter().map(|item| item["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        vec![
            "message",
            "function_call",
            "function_call_output",
            "custom_tool_call",
            "custom_tool_call_output"
        ]
    );
    assert_eq!(input[0]["role"], "user");
    assert_eq!(input[0]["content"][0]["type"], "input_text");
    assert_eq!(input[1]["call_id"], "call_9kQ1");
    assert_eq!(input[2]["output"], "pub fn add(a: i32, b: i32) -> i32 { a - b }");
    assert_eq!(input[3]["name"], "apply_patch");
    assert_eq!(input[4]["call_id"], "call_pA2x");
    assert_eq!(out["tools"][0]["type"], "function");
    assert_eq!(out["tools"][1]["type"], "custom", "Responses 上游原生支持自由文本工具");
    assert_eq!(out["tools"][1]["format"]["syntax"], "lark");
    assert_eq!(out["reasoning"], json!({ "effort": "medium", "summary": "auto" }));
    assert_eq!(out["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(out["parallel_tool_calls"], false);
}

#[test]
fn drops_stop_and_penalties_with_losses() {
    let mut request = ChatRequest::new("alias");
    request.output.stop = vec!["###".to_owned()];
    request.output.presence_penalty = Some(0.1);
    request.output.frequency_penalty = Some(0.2);
    request.output.seed = Some(7);
    request.items.push(InputItem::message(Role::User, "hi"));
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("v", "m"), &mut losses).expect("构造");
    for key in ["stop", "presence_penalty", "frequency_penalty", "seed"] {
        assert!(out.get(key).is_none(), "不应带 {key}");
    }
    assert_eq!(
        losses,
        vec![
            Loss::new(LossKind::StopSequence),
            Loss::with_detail(LossKind::SamplingParam, "presence_penalty"),
            Loss::with_detail(LossKind::SamplingParam, "frequency_penalty"),
            Loss::with_detail(LossKind::SamplingParam, "seed")
        ]
    );
}

#[test]
fn json_schema_maps_to_text_format() {
    let (request, _) = parse_request(&fixture!("request_text_format.json")).expect("解析");
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect("构造");
    assert_eq!(
        out["text"]["format"],
        json!({
            "type": "json_schema",
            "name": "person",
            "strict": true,
            "schema": {
                "type": "object",
                "properties": { "name": { "type": "string" }, "age": { "type": "integer" } },
                "required": ["name", "age"],
                "additionalProperties": false
            },
        })
    );
    assert_eq!(out["max_output_tokens"], 1200);
    assert_eq!(out["reasoning"], json!({ "effort": "high", "summary": "concise" }));
    // 图片：内联数据保持 data URL，外链保持原地址。
    let second = &out["input"][1]["content"];
    assert!(second[1]["image_url"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
    assert_eq!(out["input"][2]["content"][0]["image_url"], "https://example.com/photo.png");
    assert_eq!(out["input"][3]["content"][0]["type"], "output_text", "助手历史消息用 output_text");
}

#[test]
fn builtin_tools_pass_through_to_responses_upstream() {
    let (request, _) = parse_request(&fixture!("request_builtin_tool.json")).expect("解析");
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).expect("构造");
    assert_eq!(out["tools"][0], json!({ "type": "web_search" }));
}

#[test]
fn named_tool_choice_distinguishes_custom_tools() {
    let mut request = ChatRequest::new("alias");
    request.tools.push(ToolDef::Custom {
        name: "apply_patch".to_owned(),
        description: None,
        format: None,
    });
    request.tools.push(ToolDef::Function {
        name: "shell".to_owned(),
        description: None,
        parameters: None,
        strict: None,
    });
    request.tool_choice = ToolChoice::Named("apply_patch".to_owned());
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(out["tool_choice"], json!({ "type": "custom", "name": "apply_patch" }));
    request.tool_choice = ToolChoice::Named("shell".to_owned());
    let out = build_request(&request, &ctx("v", "m"), &mut Vec::new()).unwrap();
    assert_eq!(out["tool_choice"], json!({ "type": "function", "name": "shell" }));
}

#[test]
fn opaque_reasoning_replays_only_for_issuing_vendor() {
    let state = OpaqueState::new(
        "vendor-a",
        OpaquePayload::EncryptedReasoning {
            item_id: Some("rs_orig".to_owned()),
            encrypted_content: "gAAA-original".to_owned(),
            summary: vec!["原摘要".to_owned()],
        },
    );
    let mut request = ChatRequest::new("alias");
    request.items = vec![
        InputItem::Reasoning {
            summary: vec!["请求里的摘要".to_owned()],
            opaque: Some(state.clone()),
        },
        InputItem::FunctionCall {
            call_id: "c1".to_owned(),
            name: "f".to_owned(),
            arguments: "{}".to_owned(),
        },
        InputItem::tool_result("c1", "ok", false),
    ];

    let mut losses = Vec::new();
    let same = build_request(&request, &ctx("vendor-a", "m"), &mut losses).expect("构造");
    let item = &same["input"][0];
    assert_eq!(item["type"], "reasoning");
    assert_eq!(item["id"], "rs_orig");
    assert_eq!(item["encrypted_content"], "gAAA-original", "同厂商：换回原始加密内容");
    assert_eq!(item["summary"][0]["text"], "原摘要");
    assert!(losses.is_empty(), "{losses:?}");

    let mut losses = Vec::new();
    let other = build_request(&request, &ctx("vendor-b", "m"), &mut losses).expect("构造");
    assert_eq!(other["input"].as_array().unwrap().len(), 2, "换了厂商：推理项整项去掉");
    assert_eq!(losses, vec![Loss::with_detail(LossKind::ReasoningState, "换了厂商，推理项不回放")]);
}

#[test]
fn unsigned_reasoning_is_simply_not_replayed() {
    let mut request = ChatRequest::new("alias");
    request.items = vec![
        InputItem::Reasoning { summary: vec!["只是文本".to_owned()], opaque: None },
        InputItem::message(Role::User, "hi"),
    ];
    let mut losses = Vec::new();
    let out = build_request(&request, &ctx("v", "m"), &mut losses).unwrap();
    assert_eq!(out["input"].as_array().unwrap().len(), 1);
    assert!(losses.is_empty());
}

// ---------- 上游：响应 → 事件 ----------

#[test]
fn reads_text_response_object() {
    let events = read_response(&fixture!("response_text.json"), "vendor-a").expect("解析");
    assert_eq!(reasoning_texts(&events), vec!["Simple factual question."]);
    assert_eq!(texts(&events), vec!["The capital of France is Paris."]);
    let opaque = opaque_of(&events);
    assert_eq!(opaque.len(), 1);
    assert!(opaque[0].issued_by("vendor-a"));
    assert!(matches!(
        &opaque[0].payload,
        OpaquePayload::EncryptedReasoning { item_id: Some(id), encrypted_content, .. } if id == "rs_6ubk" && encrypted_content == "gAAAAABofv3QldLCl7euV4DFftCKBgfXaKvMQ3VJch10QZm6V0pW2H9TddvZKlZFTEGm4Qa5kpPK"
    ));
    assert_eq!(
        usage_of(&events),
        Usage {
            input_tokens: 34,
            output_tokens: 15,
            cache_read_tokens: 20,
            cache_write_tokens: 0,
            reasoning_tokens: 6,
        }
    );
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::Stop }));
}

#[test]
fn reads_tool_call_response_object() {
    let events = read_response(&fixture!("response_tool_call.json"), "vendor-a").expect("解析");
    assert!(events.contains(&StreamEvent::ToolCallStarted {
        index: 0,
        call_id: "call_9kQ2".to_owned(),
        name: "shell".to_owned(),
    }));
    assert!(events.contains(&StreamEvent::ToolCallStarted {
        index: 1,
        call_id: "call_pA2y".to_owned(),
        name: "apply_patch".to_owned(),
    }));
    assert!(events.contains(&StreamEvent::ToolCallDelta {
        index: 1,
        delta: json!({ "input": "*** Begin Patch\n*** Update File: src/lib.rs\n@@\n-    a - b\n+    a + b\n*** End Patch" }).to_string(),
    }));
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::ToolCalls }));
    assert_eq!(usage_of(&events).reasoning_tokens, 40);
}

#[test]
fn reads_text_stream() {
    let events = read_stream(fixture_sse!("stream_text.sse"), "vendor-a").expect("解析");
    assert_eq!(texts(&events), vec!["The capital", " of France is Paris."]);
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::Stop }));
    assert_eq!(usage_of(&events), Usage::new(14, 9));
}

#[test]
fn reads_tool_call_stream() {
    let events = read_stream(fixture_sse!("stream_tool_call.sse"), "vendor-a").expect("解析");
    assert_eq!(
        reasoning_texts(&events),
        vec!["The diff is wrong: ", "subtraction should be addition."]
    );
    assert_eq!(opaque_of(&events).len(), 1, "推理项的 added 与 done 都带加密内容，只记一次");
    let shell_started = events.iter().position(|event| matches!(
        event,
        StreamEvent::ToolCallStarted { index: 0, call_id, name } if call_id == "call_9kQ2" && name == "shell"
    ));
    let shell_finished =
        events.iter().position(|event| matches!(event, StreamEvent::ToolCallFinished { index: 0 }));
    assert!(shell_started.unwrap() < shell_finished.unwrap(), "先开始后结束");
    let shell_args: String = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::ToolCallDelta { index: 0, delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(shell_args, "{\"command\":[\"cargo\",\"test\"],\"workdir\":\"/repo\"}");
    // 自由文本工具的输入被归一化成 {"input": "..."} 参数。
    let patch_delta = events.iter().find_map(|event| match event {
        StreamEvent::ToolCallDelta { index: 1, delta } => Some(delta.clone()),
        _ => None,
    });
    let patch_delta = patch_delta.expect("有 apply_patch 的参数增量");
    assert_eq!(
        serde_json::from_str::<Value>(&patch_delta).unwrap()["input"],
        "*** Begin Patch\n*** Update File: src/lib.rs\n@@\n-    a - b\n+    a + b\n*** End Patch"
    );
    assert!(events.contains(&StreamEvent::ToolCallFinished { index: 1 }));
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::ToolCalls }));
    let usage = usage_of(&events);
    assert_eq!((usage.input_tokens, usage.output_tokens, usage.reasoning_tokens), (512, 88, 40));
}

#[test]
fn failed_response_in_stream_is_reported() {
    let text = concat!(
        "event: response.failed\n",
        "data: {\"type\":\"response.failed\",\"response\":{\"id\":\"resp_1\",\"status\":\"failed\",\"error\":{\"code\":\"server_error\",\"message\":\"boom\"}}}\n\n"
    );
    let err = read_stream(text, "v").expect_err("应报错");
    match err {
        ReadError::UpstreamStreamError { kind, message, .. } => {
            assert_eq!(kind, "server_error");
            assert_eq!(message, "boom");
        }
        other => panic!("unexpected: {other}"),
    }
    let failed = json!({ "id": "resp_1", "status": "failed", "error": { "code": "rate_limit_exceeded", "message": "slow down" }, "output": [] });
    assert!(read_response(&failed, "v").is_err());
}

#[test]
fn incomplete_response_maps_to_length() {
    let body = json!({
        "id": "resp_1",
        "status": "incomplete",
        "incomplete_details": { "reason": "max_output_tokens" },
        "output": [{ "type": "message", "id": "msg_1", "role": "assistant", "content": [{ "type": "output_text", "text": "trunca" }] }],
        "usage": { "input_tokens": 3, "output_tokens": 5 }
    });
    let events = read_response(&body, "v").unwrap();
    assert_eq!(texts(&events), vec!["trunca"]);
    assert_eq!(events.last(), Some(&StreamEvent::Finished { reason: StopReason::Length }));
}

// ---------- 客户端：事件 → 响应 ----------

#[test]
fn writes_non_stream_response_object() {
    let events = read_response(&fixture!("response_text.json"), "vendor-a").unwrap();
    let out = write_response(&events, &settings("my-alias"));
    assert_eq!(out["object"], "response");
    assert_eq!(out["status"], "completed");
    assert_eq!(out["model"], "my-alias", "模型名写回客户端请求的名字");
    assert!(out["id"].as_str().unwrap().starts_with("resp_"));
    let output = out["output"].as_array().unwrap();
    assert_eq!(output[0]["type"], "reasoning");
    assert_eq!(output[0]["summary"][0]["text"], "Simple factual question.");
    assert_eq!(
        output[0]["encrypted_content"],
        opaque_of(&events)[0].encode(),
        "客户端拿到的是信封"
    );
    assert_eq!(output[1]["type"], "message");
    assert_eq!(output[1]["content"][0]["text"], "The capital of France is Paris.");
    assert_eq!(out["usage"]["input_tokens"], 34);
    assert_eq!(out["usage"]["input_tokens_details"]["cached_tokens"], 20);
    assert_eq!(out["usage"]["output_tokens_details"]["reasoning_tokens"], 6);
    assert_eq!(out["usage"]["total_tokens"], 49);
}

#[test]
fn tool_call_completion_has_completed_status() {
    let events = vec![
        StreamEvent::ToolCallStarted {
            index: 0,
            call_id: "call_1".to_owned(),
            name: "shell".to_owned(),
        },
        StreamEvent::ToolCallDelta { index: 0, delta: "{\"a\":1}".to_owned() },
        StreamEvent::ToolCallFinished { index: 0 },
        StreamEvent::Finished { reason: StopReason::ToolCalls },
    ];
    let out = write_response(&events, &settings("alias"));
    assert_eq!(out["status"], "completed", "规格：上游因工具调用结束时 status 为 completed");
    let call = &out["output"][0];
    assert_eq!(call["type"], "function_call");
    assert_eq!(call["call_id"], "call_1");
    assert_eq!(call["arguments"], "{\"a\":1}");
    assert_eq!(call["status"], "completed");
}

#[test]
fn length_completion_is_incomplete() {
    let events = vec![
        StreamEvent::TextDelta("半句".to_owned()),
        StreamEvent::Finished { reason: StopReason::Length },
    ];
    let out = write_response(&events, &settings("alias"));
    assert_eq!(out["status"], "incomplete");
    assert_eq!(out["incomplete_details"]["reason"], "max_output_tokens");
    assert_eq!(out["output"][0]["content"][0]["text"], "半句");
}

#[test]
fn custom_tool_call_is_restored_for_responses_client() {
    let events = vec![
        StreamEvent::ToolCallStarted {
            index: 0,
            call_id: "call_p".to_owned(),
            name: "apply_patch".to_owned(),
        },
        StreamEvent::ToolCallDelta { index: 0, delta: "{\"input\":\"*** Begin".to_owned() },
        StreamEvent::ToolCallDelta { index: 0, delta: " Patch\\n*** End Patch\"}".to_owned() },
        StreamEvent::ToolCallFinished { index: 0 },
        StreamEvent::Finished { reason: StopReason::ToolCalls },
    ];
    let custom_settings =
        WriterSettings { model: "alias".to_owned(), custom_tools: vec!["apply_patch".to_owned()] };
    let out = write_response(&events, &custom_settings);
    let call = &out["output"][0];
    assert_eq!(call["type"], "custom_tool_call", "规格：还原为 custom_tool_call 项");
    assert_eq!(call["name"], "apply_patch");
    assert_eq!(call["input"], "*** Begin Patch\n*** End Patch", "input 是那个字符串参数的值");
    assert!(call["id"].as_str().unwrap().starts_with("ctc_"));

    let plain = write_response(&events, &settings("alias"));
    assert_eq!(plain["output"][0]["type"], "function_call", "没声明为 custom 的工具按普通调用写出");
}

#[test]
fn stream_emits_lifecycle_only_at_first_substantive_event() {
    let mut writer = StreamWriter::new(&settings("alias"));
    assert!(writer.push(&StreamEvent::Started).is_empty(), "生命周期事件不触发写出");
    assert!(writer.push(&StreamEvent::Usage(Usage::new(1, 1))).is_empty());
    let frames = writer.push(&StreamEvent::TextDelta("你".to_owned()));
    let kinds: Vec<String> = frames.iter().map(|frame| frame_of(frame).0).collect();
    assert_eq!(
        kinds,
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.content_part.added",
            "response.output_text.delta",
        ]
    );
    let (created_kind, created) = frame_of(&frames[0]);
    assert_eq!(created["type"], created_kind);
    assert_eq!(created["response"]["status"], "in_progress");
    assert_eq!(created["response"]["model"], "alias");
    let (added_kind, added) = frame_of(&frames[2]);
    assert_eq!(added["type"], added_kind);
    assert_eq!(added["item"]["type"], "message");
    assert_eq!(added["output_index"], 0);
    let (_, delta) = frame_of(&frames[4]);
    assert_eq!(delta["delta"], "你");
    assert_eq!(delta["content_index"], 0);
}

#[test]
fn text_stream_has_consistent_sequence_and_completion() {
    let mut writer = StreamWriter::new(&settings("alias"));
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
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.content_part.added",
            "response.output_text.delta",
            "response.output_text.delta",
            "response.output_text.done",
            "response.content_part.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    for (position, (_, data)) in parsed.iter().enumerate() {
        assert_eq!(data["sequence_number"], position, "序号连续递增");
        if !data["response"].is_null() {
            assert_eq!(data["response"]["id"], parsed[0].1["response"]["id"], "响应 id 保持一致");
        }
    }
    let (_, done) = &parsed[6];
    assert_eq!(done["text"], "The capital of France is Paris.");
    let (_, item_done) = &parsed[8];
    assert_eq!(item_done["item"]["content"][0]["text"], "The capital of France is Paris.");
    let (kind, completed) = &parsed[9];
    assert_eq!(kind, "response.completed");
    assert_eq!(completed["response"]["status"], "completed");
    assert_eq!(completed["response"]["usage"]["input_tokens"], 14);
    assert_eq!(completed["response"]["output"].as_array().unwrap().len(), 1);
}

#[test]
fn reasoning_stream_carries_envelope_in_item_done() {
    let mut writer = StreamWriter::new(&settings("alias"));
    let mut frames = Vec::new();
    for event in read_stream(fixture_sse!("stream_tool_call.sse"), "vendor-a").unwrap() {
        frames.extend(writer.push(&event));
    }
    frames.extend(writer.finish());
    let parsed: Vec<(String, Value)> = frames.iter().map(|frame| frame_of(frame)).collect();
    let kinds: Vec<&str> = parsed.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.reasoning_summary_part.added",
            "response.reasoning_summary_text.delta",
            "response.reasoning_summary_text.delta",
            "response.reasoning_summary_text.done",
            "response.reasoning_summary_part.done",
            "response.output_item.done",
            "response.output_item.added",
            "response.function_call_arguments.delta",
            "response.function_call_arguments.delta",
            "response.function_call_arguments.done",
            "response.output_item.done",
            // apply_patch 没有被这个客户端声明为 custom，所以按普通 function_call 写出。
            "response.output_item.added",
            "response.function_call_arguments.delta",
            "response.function_call_arguments.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    assert_eq!(parsed[14].1["item"]["type"], "function_call");
    assert_eq!(parsed[14].1["item"]["name"], "apply_patch");
    let (_, reasoning_done) = &parsed[8];
    assert_eq!(reasoning_done["item"]["type"], "reasoning");
    assert_eq!(reasoning_done["item"]["id"], "rs_71aa", "推理项 id 用上游的原值");
    assert_eq!(
        reasoning_done["item"]["summary"][0]["text"],
        "The diff is wrong: subtraction should be addition."
    );
    let encrypted = reasoning_done["item"]["encrypted_content"].as_str().unwrap();
    let state = OpaqueState::decode(encrypted).expect("应是信封");
    assert!(state.issued_by("vendor-a"));
    let (_, args_done) = &parsed[12];
    assert_eq!(args_done["arguments"], "{\"command\":[\"cargo\",\"test\"],\"workdir\":\"/repo\"}");
    assert_eq!(args_done["output_index"], 1);
}

#[test]
fn custom_tool_call_stream_uses_custom_events() {
    let mut writer = StreamWriter::new(&WriterSettings {
        model: "alias".to_owned(),
        custom_tools: vec!["apply_patch".to_owned()],
    });
    let mut frames = Vec::new();
    frames.extend(writer.push(&StreamEvent::ToolCallStarted {
        index: 0,
        call_id: "call_p".to_owned(),
        name: "apply_patch".to_owned(),
    }));
    frames.extend(writer.push(&StreamEvent::ToolCallDelta {
        index: 0,
        delta: "{\"input\": \"*** Begin\"".to_owned(),
    }));
    assert_eq!(frames.len(), 3, "JSON 片段增量不直接转发，只有生命周期与项开始");
    frames.extend(writer.push(&StreamEvent::ToolCallFinished { index: 0 }));
    let parsed: Vec<(String, Value)> = frames.iter().map(|frame| frame_of(frame)).collect();
    let kinds: Vec<&str> = parsed.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.custom_tool_call_input.delta",
            "response.custom_tool_call_input.done",
            "response.output_item.done",
        ]
    );
    assert_eq!(parsed[2].1["item"]["type"], "custom_tool_call");
    assert_eq!(parsed[3].1["delta"], "*** Begin");
    assert_eq!(parsed[4].1["input"], "*** Begin");
    assert_eq!(parsed[5].1["item"]["input"], "*** Begin");
}

#[test]
fn incomplete_stream_ends_with_response_incomplete() {
    let mut writer = StreamWriter::new(&settings("alias"));
    writer.push(&StreamEvent::TextDelta("x".to_owned()));
    writer.push(&StreamEvent::Finished { reason: StopReason::Length });
    let frames = writer.finish();
    let (kind, data) = frame_of(frames.last().unwrap());
    assert_eq!(kind, "response.incomplete");
    assert_eq!(data["response"]["status"], "incomplete");
    assert_eq!(data["response"]["incomplete_details"]["reason"], "max_output_tokens");
}

#[test]
fn refusal_is_its_own_content_part() {
    let mut writer = StreamWriter::new(&settings("alias"));
    let mut frames = Vec::new();
    frames.extend(writer.push(&StreamEvent::TextDelta("抱歉".to_owned())));
    frames.extend(writer.push(&StreamEvent::RefusalDelta("我不能".to_owned())));
    frames.extend(writer.finish());
    let parsed: Vec<(String, Value)> = frames.iter().map(|frame| frame_of(frame)).collect();
    let kinds: Vec<&str> = parsed.iter().map(|(kind, _)| kind.as_str()).collect();
    assert!(kinds.contains(&"response.refusal.delta"));
    assert!(kinds.contains(&"response.refusal.done"));
    let (_, completed) = parsed.last().unwrap();
    let content = completed["response"]["output"][0]["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "output_text");
    assert_eq!(content[1]["type"], "refusal");
    assert_eq!(content[1]["refusal"], "我不能");
}

#[test]
fn error_frame_has_both_shapes() {
    let frames = error_frames("server_error", "上游中断");
    let (kind, data) = frame_of(&frames[0]);
    assert_eq!(kind, "error");
    assert_eq!(data["type"], "error");
    assert_eq!(data["message"], "上游中断");
    assert_eq!(data["error"]["code"], "server_error");
}
