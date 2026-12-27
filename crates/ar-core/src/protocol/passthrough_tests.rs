//! 透传定点编辑的测试：除定点字段外，其余内容逐字节不变。

use serde_json::{json, Value};

use super::*;

macro_rules! fixture {
    ($protocol:literal, $name:literal) => {
        serde_json::from_str::<Value>(include_str!(concat!(
            "../../tests/fixtures/",
            $protocol,
            "/",
            $name
        )))
        .unwrap_or_else(|error| panic!("夹具 {} 解析失败: {error}", $name))
    };
}

macro_rules! fixture_sse {
    ($protocol:literal, $name:literal) => {
        include_str!(concat!("../../tests/fixtures/", $protocol, "/", $name))
    };
}

/// 把一段 SSE 文本解析成事件。
fn parse_events(text: &str) -> Vec<SseEvent> {
    let mut parser = super::super::SseParser::new();
    let mut events = parser.push(text.as_bytes());
    events.extend(parser.finish());
    events
}

/// 紧凑序列化后再比较，数字保持原始写法。
fn canonical(value: &Value) -> String {
    serde_json::to_string(value).expect("序列化")
}

/// 把 Claude Code 夹具里的原始签名封成厂商 a 签发的信封。
fn sealed_claude_request() -> (Value, String) {
    let mut body = fixture!("messages", "request_claude_code.json");
    let raw = "eqZmVyc2lnbmF0dXJlLXZlbmRvci1hLTEyMzQ1Njc4OTBhYmNkZWY".to_owned();
    let token = OpaqueState::new(
        "vendor-a",
        OpaquePayload::Thinking {
            text: "The user reports a failing test. I should read the file first.".to_owned(),
            signature: raw.clone(),
        },
    )
    .encode();
    body["messages"][1]["content"][0]["signature"] = Value::String(token);
    (body, raw)
}

#[test]
fn messages_request_same_vendor_restores_signature_and_changes_only_model() {
    let (body, raw) = sealed_claude_request();
    let mut expected = body.clone();
    expected["model"] = json!("upstream-x");
    expected["messages"][1]["content"][0]["signature"] = Value::String(raw.clone());

    let mut edited = body.clone();
    PassThrough::new(Protocol::Messages, "vendor-a", "upstream-x", "claude-alias")
        .edit_request(&mut edited);
    assert_eq!(edited["model"], "upstream-x");
    assert_eq!(edited["messages"][1]["content"][0]["signature"], raw, "同厂商：换回原始签名");
    assert_eq!(canonical(&edited), canonical(&expected), "除模型名与签名外逐字节不变");
    assert_eq!(
        edited["thinking"],
        json!({ "type": "enabled", "budget_tokens": 31999 }),
        "续接的回合有签名思考块，thinking 保留"
    );
}

#[test]
fn messages_request_other_vendor_drops_thinking() {
    let (body, _) = sealed_claude_request();
    let mut expected = body.clone();
    expected["model"] = json!("upstream-x");
    let assistant = &mut expected["messages"][1]["content"];
    assistant.as_array_mut().unwrap().remove(0);
    expected.as_object_mut().unwrap().remove("thinking");

    let mut edited = body.clone();
    PassThrough::new(Protocol::Messages, "vendor-b", "upstream-x", "claude-alias")
        .edit_request(&mut edited);
    assert_eq!(canonical(&edited), canonical(&expected));
    assert!(
        edited.get("thinking").is_none(),
        "规格：切换到另一家 Messages 上游，不发厂商 A 的思考块"
    );
}

#[test]
fn foreign_signature_without_envelope_is_dropped() {
    let mut body = fixture!("messages", "request_claude_code.json");
    PassThrough::new(Protocol::Messages, "vendor-a", "up", "alias").edit_request(&mut body);
    let kinds: Vec<&str> = body["messages"][1]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["text", "tool_use"], "不是本系统信封的签名一律视为无效");
    assert!(body.get("thinking").is_none());
}

#[test]
fn responses_request_restores_or_drops_reasoning_items() {
    let mut body = fixture!("responses", "request_codex.json");
    let raw = "gAAAA-original-encrypted".to_owned();
    let token = OpaqueState::new(
        "vendor-a",
        OpaquePayload::EncryptedReasoning {
            item_id: Some("rs_orig".to_owned()),
            encrypted_content: raw.clone(),
            summary: vec!["I need to see the test file first.".to_owned()],
        },
    )
    .encode();
    body["input"][1]["encrypted_content"] = Value::String(token.clone());
    body["input"][1]["id"] = json!("rs_client_side");

    let mut same = body.clone();
    PassThrough::new(Protocol::Responses, "vendor-a", "up", "alias").edit_request(&mut same);
    assert_eq!(same["input"][1]["encrypted_content"], raw);
    assert_eq!(same["input"][1]["id"], "rs_orig", "推理项 id 也换回原值");
    let mut expected = body.clone();
    expected["model"] = json!("up");
    expected["input"][1]["encrypted_content"] = Value::String(raw.clone());
    expected["input"][1]["id"] = json!("rs_orig");
    assert_eq!(canonical(&same), canonical(&expected));

    let mut other = body.clone();
    PassThrough::new(Protocol::Responses, "vendor-b", "up", "alias").edit_request(&mut other);
    let kinds: Vec<&str> = other["input"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "message",
            "function_call",
            "function_call_output",
            "message",
            "custom_tool_call",
            "custom_tool_call_output"
        ],
        "developer 消息保留，推理项整项去掉"
    );
}

#[test]
fn chat_request_only_model_changes_and_unknown_fields_survive_verbatim() {
    let base = fixture!("chat_completions", "request_tools.json");
    // 直接用文本塞进一个系统不认识的字段，数字写法刻意五花八门。
    let text = canonical(&base).replacen(
        "{",
        r#"{"x_custom_field":{"a":[1,2.50,1e3,12345678901234567890],"nested":{"keep":true}},"#,
        1,
    );
    let body: Value = serde_json::from_str(&text).expect("仍是合法 JSON");
    let mut expected = body.clone();
    expected["model"] = json!("up");
    let mut edited = body.clone();
    PassThrough::new(Protocol::ChatCompletions, "vendor-a", "up", "alias")
        .edit_request(&mut edited);
    assert_eq!(canonical(&edited), canonical(&expected));
    let text = canonical(&edited);
    assert!(text.contains("2.50"), "小数尾零保留");
    assert!(text.contains("1e+3"), "科学计数法保留（serde_json 只补上指数的正号）");
    assert!(text.contains("12345678901234567890"), "大整数保留");
    assert!(text.contains("x_custom_field"), "系统不认识的字段原样到达上游");
}

#[test]
fn non_stream_response_edits_only_model_and_opaque_state() {
    // Messages
    let body = fixture!("messages", "response_tool_use.json");
    let mut edited = body.clone();
    let raw = str_field(&body["content"][0], "signature").unwrap().to_owned();
    PassThrough::new(Protocol::Messages, "vendor-a", "up", "alias").edit_response(&mut edited);
    assert_eq!(edited["model"], "alias", "规格：响应中的 model 为客户端请求的名字");
    let token = edited["content"][0]["signature"].as_str().unwrap();
    let state = OpaqueState::decode(token).expect("是信封");
    assert!(state.issued_by("vendor-a"));
    assert_eq!(
        state.payload,
        OpaquePayload::Thinking {
            text: "The function has a bug: it subtracts instead of adding. I'll apply a patch."
                .to_owned(),
            signature: raw.clone(),
        }
    );
    let mut expected = body.clone();
    expected["model"] = json!("alias");
    expected["content"][0]["signature"] = edited["content"][0]["signature"].clone();
    assert_eq!(canonical(&edited), canonical(&expected));

    // Responses
    let body = fixture!("responses", "response_text.json");
    let mut edited = body.clone();
    PassThrough::new(Protocol::Responses, "vendor-a", "up", "alias").edit_response(&mut edited);
    assert_eq!(edited["model"], "alias");
    let state =
        OpaqueState::decode(edited["output"][0]["encrypted_content"].as_str().unwrap()).unwrap();
    assert!(matches!(
        state.payload,
        OpaquePayload::EncryptedReasoning { encrypted_content, .. } if encrypted_content.starts_with("gAAAAABofv3Q")
    ));
    let mut expected = body.clone();
    expected["model"] = json!("alias");
    expected["output"][0]["encrypted_content"] = edited["output"][0]["encrypted_content"].clone();
    assert_eq!(canonical(&edited), canonical(&expected));

    // Chat
    let body = fixture!("chat_completions", "response_text.json");
    let mut edited = body.clone();
    PassThrough::new(Protocol::ChatCompletions, "vendor-a", "up", "alias")
        .edit_response(&mut edited);
    let mut expected = body.clone();
    expected["model"] = json!("alias");
    assert_eq!(canonical(&edited), canonical(&expected));
}

#[test]
fn sealed_state_round_trips_through_next_request() {
    // 上游响应 → 客户端拿到的信封 → 下一轮请求 → 同厂商还原为原始签名。
    let response = fixture!("messages", "response_tool_use.json");
    let original = response["content"][0]["signature"].as_str().unwrap().to_owned();
    let pass = PassThrough::new(Protocol::Messages, "vendor-a", "up", "alias");
    let mut sealed = response.clone();
    pass.edit_response(&mut sealed);
    let token = sealed["content"][0]["signature"].as_str().unwrap().to_owned();

    let mut request = json!({
        "model": "alias",
        "max_tokens": 100,
        "thinking": { "type": "enabled", "budget_tokens": 50 },
        "messages": [
            { "role": "user", "content": "go" },
            { "role": "assistant", "content": [
                { "type": "thinking", "thinking": "...", "signature": token },
                { "type": "tool_use", "id": "toolu_01A9ZEBmGq3s", "name": "Edit", "input": {} }
            ] },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "toolu_01A9ZEBmGq3s", "content": "ok" }] }
        ]
    });
    pass.edit_request(&mut request);
    assert_eq!(
        request["messages"][1]["content"][0]["signature"], original,
        "还原为上游当初给的原始签名"
    );
    assert_eq!(request["thinking"]["budget_tokens"], 50);
}

#[test]
fn messages_stream_replaces_signature_deltas_with_one_envelope() {
    let pass = PassThrough::new(Protocol::Messages, "vendor-a", "up", "alias");
    let mut editor = pass.stream();
    let original = parse_events(fixture_sse!("messages", "stream_thinking.sse"));
    let edited: Vec<SseEvent> = original.iter().flat_map(|event| editor.push(event)).collect();
    // 一个签名增量被吞掉，换成一条合成事件；其余事件数量不变。
    assert_eq!(edited.len(), original.len() - 1, "两个签名增量换成一个合成事件");
    let kinds: Vec<String> = edited
        .iter()
        .map(|event| event.json().unwrap()["type"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        kinds.iter().filter(|kind| kind.as_str() == "content_block_delta").count(),
        4,
        "两段思考增量 + 一段正文 + 一条合成签名"
    );
    let synthetic = edited
        .iter()
        .find(|event| event.json().unwrap()["delta"]["type"] == "signature_delta")
        .expect("有合成的签名事件");
    let state =
        OpaqueState::decode(synthetic.json().unwrap()["delta"]["signature"].as_str().unwrap())
            .unwrap();
    assert_eq!(
        state.payload,
        OpaquePayload::Thinking {
            text: "The function has a bug: it subtracts instead of adding.".to_owned(),
            signature: "eqZmVyc2lnbmF0dXJlLXZlbmRvci1hLTEyMzQ1Njc4OTBhYmNkZWY".to_owned(),
        },
        "两段签名增量拼成一段，连同思考文本一起封进信封"
    );
    let start = edited[0].json().unwrap();
    assert_eq!(start["message"]["model"], "alias");
    let redacted = edited
        .iter()
        .find(|event| event.json().unwrap()["content_block"]["type"] == "redacted_thinking")
        .map(|event| event.json().unwrap()["content_block"]["data"].as_str().unwrap().to_owned())
        .unwrap();
    assert!(OpaqueState::decode(&redacted).is_some(), "加密思考块也换成信封");
    // 没被改动的事件与原始事件逐字节一致：两边都去掉签名增量与 redacted_thinking 的
    // 块开始事件（前者被合成、后者被封成信封，上面已单独断言）。
    let is_signature = |event: &SseEvent| {
        event.json().is_some_and(|data| data["delta"]["type"] == "signature_delta")
    };
    let is_redacted_start = |event: &SseEvent| {
        event.json().is_some_and(|data| {
            data["type"] == "content_block_start"
                && data["content_block"]["type"] == "redacted_thinking"
        })
    };
    let before_kept: Vec<SseEvent> = original
        .iter()
        .filter(|event| !is_signature(event) && !is_redacted_start(event))
        .map(|event| {
            let mut data = event.json().unwrap();
            if data["type"] == "message_start" {
                data["message"]["model"] = json!("alias");
            }
            SseEvent { event: event.event.clone(), data: data.to_string(), id: None, retry: None }
        })
        .collect();
    let after_kept: Vec<SseEvent> = edited
        .iter()
        .filter(|event| !is_signature(event) && !is_redacted_start(event))
        .map(|event| SseEvent {
            event: event.event.clone(),
            data: event.json().unwrap().to_string(),
            id: None,
            retry: None,
        })
        .collect();
    assert_eq!(before_kept, after_kept, "除签名与加密思考块的封装外逐字节不变");
}

#[test]
fn responses_and_chat_streams_rewrite_model_and_reasoning() {
    let pass = PassThrough::new(Protocol::Responses, "vendor-a", "up", "alias");
    let mut editor = pass.stream();
    let original = parse_events(fixture_sse!("responses", "stream_tool_call.sse"));
    let edited: Vec<SseEvent> = original.iter().flat_map(|event| editor.push(event)).collect();
    assert_eq!(edited.len(), original.len(), "Responses 的流不增不减事件");
    for (before, after) in original.iter().zip(edited.iter()) {
        let before = before.json().unwrap();
        let after = after.json().unwrap();
        let mut expected = before.clone();
        if before.get("response").is_some() {
            assert_eq!(after["response"]["model"], "alias");
            expected["response"]["model"] = json!("alias");
        }
        if before["item"]["type"] == "reasoning" && !before["item"]["encrypted_content"].is_null() {
            assert!(
                OpaqueState::decode(after["item"]["encrypted_content"].as_str().unwrap()).is_some()
            );
            expected["item"]["encrypted_content"] = after["item"]["encrypted_content"].clone();
        }
        // completed 事件里的 response.output 也会把推理项封进信封。
        if let (Some(items), Some(edited_items)) = (
            before
                .get("response")
                .and_then(|response| response.get("output"))
                .and_then(Value::as_array)
                .cloned(),
            after
                .get("response")
                .and_then(|response| response.get("output"))
                .and_then(Value::as_array)
                .cloned(),
        ) {
            for (position, item) in items.iter().enumerate() {
                if item["type"] == "reasoning" && !item["encrypted_content"].is_null() {
                    let sealed = &edited_items[position]["encrypted_content"];
                    assert!(OpaqueState::decode(sealed.as_str().unwrap()).is_some());
                    expected["response"]["output"][position]["encrypted_content"] = sealed.clone();
                }
            }
        }
        assert_eq!(canonical(&after), canonical(&expected), "除模型名与推理状态外逐字节不变");
    }

    let pass = PassThrough::new(Protocol::ChatCompletions, "vendor-a", "up", "alias");
    let mut editor = pass.stream();
    let original = parse_events(fixture_sse!("chat_completions", "stream_text.sse"));
    let edited: Vec<SseEvent> = original.iter().flat_map(|event| editor.push(event)).collect();
    assert_eq!(edited.len(), original.len());
    assert_eq!(edited.last().unwrap().data, "[DONE]", "[DONE] 原样保留");
    for (before, after) in original.iter().zip(edited.iter()) {
        let Some(mut before) = before.json() else {
            // [DONE] 不是 JSON，原样保留。
            assert_eq!(after.data, "[DONE]");
            continue;
        };
        if before.get("model").is_some() {
            before["model"] = json!("alias");
        }
        assert_eq!(canonical(&after.json().unwrap()), canonical(&before));
    }
}
