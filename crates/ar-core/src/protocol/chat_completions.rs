//! OpenAI Chat Completions 协议适配。
//!
//! - 客户端侧：[`parse_request`]（请求 → 统一表示）、[`write_response`] 与
//!   [`StreamWriter`]（统一事件 → 响应或 chunk 流）。
//! - 上游侧：[`build_request`]（统一表示 → 请求）、[`read_response`] 与
//!   [`StreamReader`]（响应或流 → 统一事件）。
//!
//! 工具调用历史的约定：一条助手消息可以同时带 `content` 与 `tool_calls`，
//! 所以统一表示里紧挨着的助手消息和调用项会被合并成一条消息。

use serde_json::{json, Value};

use crate::ir::{
    push_loss, ChatRequest, ContentBlock, DocumentSource, Effort, ImageSource, InputItem, Loss,
    LossKind, OutputParams, ReasoningParams, ResponseFormat, Role, StopReason, StreamEvent,
    ToolChoice, ToolDef, Usage,
};
use crate::protocol::common::{
    array_field, bool_field, float_field, new_id, note_unknown_keys, now_secs, plain_text_or_loss,
    sanitize_tool_turns, str_field, uint_field, Collected, ReasoningStyle, UpstreamContext,
};
use crate::protocol::{Protocol, ReadError, SseEvent};
use crate::CoreError;

/// 客户端请求里系统认识的顶层字段；其余字段会记为转换损失。
const KNOWN_KEYS: &[&str] = &[
    "model",
    "messages",
    "tools",
    "tool_choice",
    "response_format",
    "max_tokens",
    "max_completion_tokens",
    "temperature",
    "top_p",
    "stop",
    "presence_penalty",
    "frequency_penalty",
    "seed",
    "parallel_tool_calls",
    "reasoning_effort",
    "reasoning",
    "thinking",
    "enable_thinking",
    "stream",
    "stream_options",
    "n",
    "user",
    "logprobs",
    "top_logprobs",
    "logit_bias",
    "prediction",
    "audio",
    "modalities",
    "store",
    "metadata",
    "service_tier",
    "prompt_cache_key",
    "web_search_options",
];

// ============================================================
// 客户端侧：请求 → 统一表示
// ============================================================

/// 把客户端请求解析成统一表示，同时返回解析阶段记录的转换损失。
pub fn parse_request(body: &Value) -> Result<(ChatRequest, Vec<Loss>), CoreError> {
    let mut losses = Vec::new();
    let model =
        str_field(body, "model").ok_or_else(|| CoreError::Invalid("请求缺少 model".into()))?;
    let mut request = ChatRequest::new(model);
    request.stream = bool_field(body, "stream").unwrap_or(false);

    let messages = array_field(body, "messages")
        .ok_or_else(|| CoreError::Invalid("请求缺少 messages".into()))?;
    for message in messages {
        parse_message(message, &mut request, &mut losses)?;
    }

    for tool in body.get("tools").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        match tool.get("type").and_then(Value::as_str) {
            Some("function") => {
                let function = &tool["function"];
                request.tools.push(ToolDef::Function {
                    name: str_field(function, "name").unwrap_or_default().to_owned(),
                    description: str_field(function, "description").map(str::to_owned),
                    parameters: function.get("parameters").cloned().filter(Value::is_object),
                    strict: bool_field(function, "strict"),
                });
            }
            Some(kind) => {
                request.tools.push(ToolDef::Builtin { kind: kind.to_owned(), raw: tool.clone() })
            }
            None => return Err(CoreError::Invalid("tools 里的条目缺少 type".into())),
        }
    }

    request.tool_choice = parse_tool_choice(body.get("tool_choice"));
    request.output = parse_output(body);
    request.reasoning = parse_reasoning(body);
    if uint_field(body, "n").is_some_and(|n| n > 1) {
        push_loss(&mut losses, Loss::with_detail(LossKind::Other, "n（只取第一个候选）"));
    }
    note_unknown_keys(body, KNOWN_KEYS, &mut losses);
    Ok((request, losses))
}

fn parse_message(
    message: &Value,
    request: &mut ChatRequest,
    losses: &mut Vec<Loss>,
) -> Result<(), CoreError> {
    let role = str_field(message, "role").unwrap_or("user");
    match role {
        "system" | "developer" => {
            for block in parse_content(message.get("content"))? {
                match block {
                    ContentBlock::Text { text } => request.system.push(text),
                    _ => push_loss(losses, Loss::new(LossKind::SystemImage)),
                }
            }
        }
        "user" => {
            let blocks = parse_content(message.get("content"))?;
            request.items.push(InputItem::Message { role: Role::User, content: blocks });
        }
        "assistant" => {
            let mut blocks = Vec::new();
            let reasoning =
                str_field(message, "reasoning_content").or_else(|| str_field(message, "reasoning"));
            if let Some(reasoning) = reasoning.filter(|text| !text.is_empty()) {
                blocks.push(ContentBlock::Thinking { text: reasoning.to_owned(), opaque: None });
            }
            blocks.extend(parse_content(message.get("content"))?);
            if !blocks.is_empty() {
                request.items.push(InputItem::Message { role: Role::Assistant, content: blocks });
            }
            for call in message
                .get("tool_calls")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[])
            {
                let function = &call["function"];
                request.items.push(InputItem::FunctionCall {
                    call_id: str_field(call, "id").unwrap_or_default().to_owned(),
                    name: str_field(function, "name").unwrap_or_default().to_owned(),
                    arguments: str_field(function, "arguments").unwrap_or("").to_owned(),
                });
            }
        }
        "tool" => {
            let call_id = str_field(message, "tool_call_id")
                .ok_or_else(|| CoreError::Invalid("tool 消息缺少 tool_call_id".into()))?;
            request.items.push(InputItem::FunctionCallResult {
                call_id: call_id.to_owned(),
                name: str_field(message, "name").map(str::to_owned),
                output: parse_content(message.get("content"))?,
                is_error: false,
                custom: false,
            });
        }
        // 旧版的 function 角色：`name` 既是工具名也是调用 id。
        "function" => {
            let call_id = str_field(message, "name")
                .ok_or_else(|| CoreError::Invalid("function 消息缺少 name".into()))?;
            request.items.push(InputItem::FunctionCallResult {
                call_id: call_id.to_owned(),
                name: Some(call_id.to_owned()),
                output: parse_content(message.get("content"))?,
                is_error: false,
                custom: false,
            });
        }
        other => return Err(CoreError::Invalid(format!("不支持的消息角色: {other}"))),
    }
    Ok(())
}

/// 解析 `content`：字符串、null 或部件数组。
fn parse_content(content: Option<&Value>) -> Result<Vec<ContentBlock>, CoreError> {
    match content {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) => Ok(vec![ContentBlock::text(text.clone())]),
        Some(Value::Array(parts)) => {
            let mut blocks = Vec::new();
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("text") | Some("output_text") | Some("input_text") => {
                        if let Some(text) = str_field(part, "text") {
                            blocks.push(ContentBlock::text(text));
                        }
                    }
                    Some("image_url") => {
                        let url = part["image_url"]["url"]
                            .as_str()
                            .or_else(|| part["image_url"].as_str());
                        if let Some(url) = url {
                            blocks.push(ContentBlock::Image {
                                source: ImageSource::Url(url.to_owned()),
                            });
                        }
                    }
                    Some("file") => {
                        let file = &part["file"];
                        if let Some(data) = str_field(file, "file_data") {
                            blocks.push(ContentBlock::Document {
                                source: DocumentSource::Url(data.to_owned()),
                            });
                        } else if let Some(id) = str_field(file, "file_id") {
                            blocks.push(ContentBlock::Document {
                                source: DocumentSource::FileId(id.to_owned()),
                            });
                        }
                    }
                    Some("refusal") => {
                        if let Some(text) = str_field(part, "refusal") {
                            blocks.push(ContentBlock::Refusal { text: text.to_owned() });
                        }
                    }
                    _ => {}
                }
            }
            Ok(blocks)
        }
        Some(_) => Err(CoreError::Invalid("content 应为字符串或数组".into())),
    }
}

fn parse_tool_choice(value: Option<&Value>) -> ToolChoice {
    match value {
        Some(Value::String(text)) => match text.as_str() {
            "none" => ToolChoice::None,
            "required" => ToolChoice::Required,
            _ => ToolChoice::Auto,
        },
        Some(Value::Object(_)) => {
            let kind = value.and_then(|v| v.get("type")).and_then(Value::as_str);
            let name = value
                .and_then(|v| v.get("function").or_else(|| v.get("tools")))
                .and_then(
                    |target| {
                        if target.is_object() {
                            target.get("name")
                        } else {
                            Some(target)
                        }
                    },
                )
                .and_then(Value::as_str);
            match (kind, name) {
                (Some("none"), _) => ToolChoice::None,
                (Some("required") | Some("any"), _) => ToolChoice::Required,
                (Some("function") | Some("tool"), Some(name)) => ToolChoice::Named(name.to_owned()),
                _ => ToolChoice::Auto,
            }
        }
        _ => ToolChoice::Auto,
    }
}

/// 解析输出参数。
pub fn parse_output(body: &Value) -> OutputParams {
    let stop = match body.get("stop") {
        Some(Value::String(text)) => vec![text.clone()],
        Some(Value::Array(items)) => {
            items.iter().filter_map(Value::as_str).map(str::to_owned).collect()
        }
        _ => Vec::new(),
    };
    let response_format = body.get("response_format").and_then(|format| {
        match format.get("type").and_then(Value::as_str) {
            Some("json_object") => Some(ResponseFormat::JsonObject),
            Some("json_schema") => {
                let schema = &format["json_schema"];
                Some(ResponseFormat::JsonSchema {
                    name: str_field(schema, "name").map(str::to_owned),
                    description: str_field(schema, "description").map(str::to_owned),
                    schema: schema.get("schema").cloned().unwrap_or_else(|| json!({})),
                    strict: bool_field(schema, "strict"),
                })
            }
            _ => None,
        }
    });
    OutputParams {
        max_tokens: uint_field(body, "max_tokens")
            .or_else(|| uint_field(body, "max_completion_tokens"))
            .map(|value| value.min(u32::MAX as u64) as u32),
        temperature: float_field(body, "temperature"),
        top_p: float_field(body, "top_p"),
        stop,
        presence_penalty: float_field(body, "presence_penalty"),
        frequency_penalty: float_field(body, "frequency_penalty"),
        parallel_tool_calls: bool_field(body, "parallel_tool_calls"),
        response_format,
        seed: uint_field(body, "seed"),
    }
}

/// 解析推理控制：`reasoning_effort`、`thinking` 对象、`enable_thinking`、`reasoning` 对象。
pub fn parse_reasoning(body: &Value) -> Option<ReasoningParams> {
    let mut params = ReasoningParams::default();
    if let Some(effort) = str_field(body, "reasoning_effort").and_then(Effort::parse) {
        params.effort = Some(effort);
    }
    if let Some(thinking) = body.get("thinking").and_then(Value::as_object) {
        match thinking.get("type").and_then(Value::as_str) {
            Some("enabled") => params.enabled = Some(true),
            Some("disabled") => params.enabled = Some(false),
            _ => {}
        }
        if let Some(budget) = thinking.get("budget_tokens").and_then(Value::as_u64) {
            params.budget_tokens = Some(budget.min(u32::MAX as u64) as u32);
        }
    }
    if let Some(enabled) = bool_field(body, "enable_thinking") {
        params.enabled = Some(enabled);
    }
    if let Some(reasoning) = body.get("reasoning").and_then(Value::as_object) {
        if let Some(effort) =
            reasoning.get("effort").and_then(Value::as_str).and_then(Effort::parse)
        {
            params.effort = Some(effort);
        }
        if let Some(budget) = reasoning.get("max_tokens").and_then(Value::as_u64) {
            params.budget_tokens = Some(budget.min(u32::MAX as u64) as u32);
        }
    }
    (params != ReasoningParams::default()).then_some(params)
}

// ============================================================
// 上游侧：统一表示 → 请求
// ============================================================

/// 把统一表示写成发往 Chat Completions 上游的请求体。
pub fn build_request(
    request: &ChatRequest,
    ctx: &UpstreamContext,
    losses: &mut Vec<Loss>,
) -> Result<Value, CoreError> {
    for tool in &request.tools {
        if let ToolDef::Builtin { kind, .. } = tool {
            return Err(CoreError::Invalid(format!(
                "内置工具（{kind}）仅在厂商原生支持该协议时可用"
            )));
        }
    }

    let mut items = request.items.clone();
    sanitize_tool_turns(&mut items, losses);

    let mut messages: Vec<Value> = Vec::new();
    if !request.system.is_empty() {
        let role = if ctx.developer_role { "developer" } else { "system" };
        messages.push(json!({ "role": role, "content": request.system.join("\n\n") }));
    }

    // 紧挨着的助手消息与调用项合并成一条消息。
    let mut pending: Option<Value> = None;
    let mut pending_reasoning: Option<String> = None;

    for item in &items {
        match item {
            InputItem::Message { role: Role::User, content } => {
                flush(&mut pending, &mut messages);
                messages.push(json!({ "role": "user", "content": content_parts(content, losses) }));
            }
            InputItem::Message { role: Role::System, content } => {
                flush(&mut pending, &mut messages);
                let text: String = content.iter().filter_map(ContentBlock::as_text).collect();
                if let Some(last) = messages.last_mut().filter(|message| {
                    matches!(message["role"].as_str(), Some("system") | Some("developer"))
                }) {
                    let joined =
                        format!("{}\n\n{text}", last["content"].as_str().unwrap_or_default());
                    last["content"] = Value::String(joined);
                } else {
                    messages.push(json!({ "role": "system", "content": text }));
                }
            }
            InputItem::Message { role: Role::Assistant, content } => {
                flush(&mut pending, &mut messages);
                let text: String = content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Text { text } | ContentBlock::Refusal { text } => {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                    .collect();
                let inline_reasoning: String = content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Thinking { text, opaque: None } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                for block in content {
                    if block.opaque().is_some() {
                        push_loss(losses, Loss::new(LossKind::ReasoningState));
                    } else if matches!(
                        block,
                        ContentBlock::Image { .. } | ContentBlock::Document { .. }
                    ) {
                        push_loss(
                            losses,
                            Loss::with_detail(LossKind::FileInput, "助手消息中的图片或文件"),
                        );
                    }
                }
                let mut message = json!({ "role": "assistant", "content": text });
                if ctx.echo_reasoning_content {
                    let reasoning = match pending_reasoning.take() {
                        Some(previous) if !inline_reasoning.is_empty() => {
                            format!("{previous}\n{inline_reasoning}")
                        }
                        Some(previous) => previous,
                        None => inline_reasoning,
                    };
                    if !reasoning.is_empty() {
                        message["reasoning_content"] = Value::String(reasoning);
                    }
                } else {
                    pending_reasoning = None;
                }
                pending = Some(message);
            }
            InputItem::FunctionCall { call_id, name, arguments } => {
                let message = pending
                    .get_or_insert_with(|| json!({ "role": "assistant", "content": Value::Null }));
                push_tool_call(
                    message,
                    json!({ "id": call_id, "type": "function", "function": { "name": name, "arguments": arguments } }),
                );
            }
            InputItem::CustomToolCall { call_id, name, input } => {
                let message = pending
                    .get_or_insert_with(|| json!({ "role": "assistant", "content": Value::Null }));
                push_tool_call(
                    message,
                    json!({
                        "id": call_id,
                        "type": "function",
                        "function": { "name": name, "arguments": json!({ "input": input }).to_string() },
                    }),
                );
            }
            InputItem::FunctionCallResult { call_id, output, .. } => {
                flush(&mut pending, &mut messages);
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": plain_text_or_loss(output, losses),
                }));
            }
            InputItem::Reasoning { summary, opaque } => {
                if opaque.is_some() {
                    push_loss(losses, Loss::new(LossKind::ReasoningState));
                } else if ctx.echo_reasoning_content && !summary.is_empty() {
                    pending_reasoning = Some(summary.join("\n"));
                }
            }
        }
    }
    flush(&mut pending, &mut messages);

    let mut out = json!({
        "model": ctx.upstream_model,
        "messages": messages,
        "stream": request.stream,
    });

    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| match tool {
                ToolDef::Function { name, description, parameters, strict } => {
                    let mut function = json!({
                        "name": name,
                        "parameters": parameters.clone().unwrap_or_else(|| json!({ "type": "object" })),
                    });
                    if let Some(description) = description {
                        function["description"] = Value::String(description.clone());
                    }
                    if let Some(strict) = strict {
                        function["strict"] = Value::Bool(*strict);
                    }
                    json!({ "type": "function", "function": function })
                }
                // 自由文本工具降级成只有一个字符串参数的 function。
                ToolDef::Custom { name, description, .. } => {
                    let mut function = json!({
                        "name": name,
                        "parameters": {
                            "type": "object",
                            "properties": { "input": { "type": "string", "description": "工具的原始文本输入" } },
                            "required": ["input"],
                        },
                    });
                    if let Some(description) = description {
                        function["description"] = Value::String(description.clone());
                    }
                    json!({ "type": "function", "function": function })
                }
                ToolDef::Builtin { .. } => unreachable!("内置工具已在开头拦截"),
            })
            .collect();
        out["tools"] = Value::Array(tools);
        out["tool_choice"] = match &request.tool_choice {
            ToolChoice::Auto => json!("auto"),
            ToolChoice::None => json!("none"),
            ToolChoice::Required => json!("required"),
            ToolChoice::Named(name) => json!({ "type": "function", "function": { "name": name } }),
        };
    }

    write_output(&mut out, &request.output);
    write_reasoning(&mut out, request.reasoning.as_ref(), ctx, losses);

    if request.stream && ctx.stream_options {
        out["stream_options"] = json!({ "include_usage": true });
    }
    Ok(out)
}

fn flush(pending: &mut Option<Value>, messages: &mut Vec<Value>) {
    if let Some(message) = pending.take() {
        messages.push(message);
    }
}

fn push_tool_call(message: &mut Value, call: Value) {
    if !message["tool_calls"].is_array() {
        message["tool_calls"] = json!([]);
    }
    if let Some(calls) = message["tool_calls"].as_array_mut() {
        calls.push(call);
    }
}

/// 把内容块写成 Chat 的 `content`：全是文本时用字符串，否则用部件数组。
fn content_parts(blocks: &[ContentBlock], losses: &mut Vec<Loss>) -> Value {
    if blocks
        .iter()
        .all(|block| matches!(block, ContentBlock::Text { .. } | ContentBlock::Refusal { .. }))
    {
        let text: String = blocks.iter().filter_map(ContentBlock::as_text).collect();
        return Value::String(text);
    }
    let parts: Vec<Value> = blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } | ContentBlock::Refusal { text } => Some(json!({ "type": "text", "text": text })),
            ContentBlock::Image { source } => Some(json!({ "type": "image_url", "image_url": { "url": source.to_url() } })),
            ContentBlock::Document { source } => match source {
                DocumentSource::Base64 { media_type, data, filename } => Some(json!({
                    "type": "file",
                    "file": { "filename": filename, "file_data": format!("data:{media_type};base64,{data}") },
                })),
                DocumentSource::Url(_) | DocumentSource::FileId(_) => {
                    push_loss(losses, Loss::with_detail(LossKind::FileInput, "Chat 只支持内联文件"));
                    None
                }
            },
            ContentBlock::Thinking { .. } | ContentBlock::RedactedThinking { .. } => None,
        })
        .collect();
    Value::Array(parts)
}

fn write_output(out: &mut Value, output: &OutputParams) {
    if let Some(max_tokens) = output.max_tokens {
        out["max_tokens"] = json!(max_tokens);
    }
    if let Some(temperature) = output.temperature {
        out["temperature"] = json!(temperature);
    }
    if let Some(top_p) = output.top_p {
        out["top_p"] = json!(top_p);
    }
    if !output.stop.is_empty() {
        out["stop"] = json!(output.stop);
    }
    if let Some(presence) = output.presence_penalty {
        out["presence_penalty"] = json!(presence);
    }
    if let Some(frequency) = output.frequency_penalty {
        out["frequency_penalty"] = json!(frequency);
    }
    if let Some(seed) = output.seed {
        out["seed"] = json!(seed);
    }
    if let Some(parallel) = output.parallel_tool_calls {
        out["parallel_tool_calls"] = json!(parallel);
    }
    if let Some(format) = &output.response_format {
        out["response_format"] = match format {
            ResponseFormat::Text => json!({ "type": "text" }),
            ResponseFormat::JsonObject => json!({ "type": "json_object" }),
            ResponseFormat::JsonSchema { name, description, schema, strict } => {
                let mut json_schema = json!({
                    "name": name.clone().unwrap_or_else(|| "response".to_owned()),
                    "schema": schema,
                });
                if let Some(description) = description {
                    json_schema["description"] = Value::String(description.clone());
                }
                if let Some(strict) = strict {
                    json_schema["strict"] = Value::Bool(*strict);
                }
                json!({ "type": "json_schema", "json_schema": json_schema })
            }
        };
    }
}

fn write_reasoning(
    out: &mut Value,
    reasoning: Option<&ReasoningParams>,
    ctx: &UpstreamContext,
    losses: &mut Vec<Loss>,
) {
    let Some(reasoning) = reasoning else {
        return;
    };
    let style = ctx.effective_style(Protocol::ChatCompletions);
    if style == ReasoningStyle::None {
        if reasoning.enabled.is_some() || reasoning.is_enabled() {
            push_loss(losses, Loss::with_detail(LossKind::Other, "推理控制"));
        }
        return;
    }
    let enabled = reasoning.enabled.or(Some(reasoning.is_enabled()));
    match style {
        ReasoningStyle::ChatEffort => {
            if let Some(effort) = reasoning.effective_effort().filter(|_| enabled != Some(false)) {
                out["reasoning_effort"] = json!(effort.as_str());
            }
        }
        ReasoningStyle::ChatThinkingObject => match enabled {
            Some(true) => {
                let mut thinking = json!({ "type": "enabled" });
                // 没有显式预算时由强度换算。
                if let Some(budget) = reasoning.effective_budget() {
                    thinking["budget_tokens"] = json!(budget);
                }
                out["thinking"] = thinking;
            }
            Some(false) => out["thinking"] = json!({ "type": "disabled" }),
            None => {}
        },
        ReasoningStyle::ChatEnableThinking => {
            if let Some(enabled) = enabled {
                out["enable_thinking"] = json!(enabled);
            }
        }
        ReasoningStyle::ChatReasoningObject => {
            if let Some(effort) = reasoning.effective_effort().filter(|_| enabled != Some(false)) {
                let mut object = json!({ "effort": effort.as_str() });
                if let Some(budget) = reasoning.budget_tokens {
                    object["max_tokens"] = json!(budget);
                }
                out["reasoning"] = object;
            }
        }
        ReasoningStyle::None
        | ReasoningStyle::MessagesThinking
        | ReasoningStyle::ResponsesReasoning => {}
    }
}

// ============================================================
// 上游侧：响应 → 统一事件
// ============================================================

/// 把上游的非流式响应解析成事件序列。
pub fn read_response(body: &Value) -> Result<Vec<StreamEvent>, ReadError> {
    let choice = body
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| ReadError::malformed(Protocol::ChatCompletions, "响应缺少 choices[0]"))?;
    let message = &choice["message"];
    let mut out = Vec::new();
    if let Some(reasoning) =
        str_field(message, "reasoning_content").or_else(|| str_field(message, "reasoning"))
    {
        if !reasoning.is_empty() {
            out.push(StreamEvent::ReasoningDelta(reasoning.to_owned()));
        }
    }
    out.extend(content_texts(message.get("content")).into_iter().map(StreamEvent::TextDelta));
    if let Some(refusal) = str_field(message, "refusal").filter(|text| !text.is_empty()) {
        out.push(StreamEvent::RefusalDelta(refusal.to_owned()));
    }
    for (index, call) in message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let arguments = str_field(&call["function"], "arguments").unwrap_or("");
        out.push(StreamEvent::ToolCallStarted {
            index,
            call_id: str_field(call, "id").unwrap_or_default().to_owned(),
            name: str_field(&call["function"], "name").unwrap_or_default().to_owned(),
        });
        if !arguments.is_empty() {
            out.push(StreamEvent::ToolCallDelta { index, delta: arguments.to_owned() });
        }
        out.push(StreamEvent::ToolCallFinished { index });
    }
    if let Some(usage) = parse_usage(body) {
        out.push(StreamEvent::Usage(usage));
    }
    out.push(StreamEvent::Finished {
        reason: stop_from_finish(choice.get("finish_reason").and_then(Value::as_str)),
    });
    Ok(out)
}

/// `content` 里的文本：字符串或文本部件数组。
fn content_texts(content: Option<&Value>) -> Vec<String> {
    match content {
        Some(Value::String(text)) if !text.is_empty() => vec![text.clone()],
        Some(Value::Array(parts)) => {
            parts.iter().filter_map(|part| str_field(part, "text")).map(str::to_owned).collect()
        }
        _ => Vec::new(),
    }
}

/// Chat 的 `finish_reason` → 统一的结束原因。
pub fn stop_from_finish(finish: Option<&str>) -> StopReason {
    match finish {
        Some("stop") | None => StopReason::Stop,
        Some("length") => StopReason::Length,
        Some("tool_calls") | Some("function_call") => StopReason::ToolCalls,
        Some("content_filter") => StopReason::ContentFilter,
        Some(other) => StopReason::Other(other.to_owned()),
    }
}

/// 统一的结束原因 → Chat 的 `finish_reason`。
pub fn finish_from_stop(reason: &StopReason) -> String {
    match reason {
        StopReason::Stop => "stop".to_owned(),
        StopReason::Length => "length".to_owned(),
        StopReason::ToolCalls => "tool_calls".to_owned(),
        StopReason::ContentFilter => "content_filter".to_owned(),
        StopReason::Other(other) => other.clone(),
    }
}

fn parse_usage(body: &Value) -> Option<Usage> {
    let value = body.get("usage")?;
    let input = uint_field(value, "prompt_tokens")?;
    Some(Usage {
        input_tokens: input,
        output_tokens: uint_field(value, "completion_tokens").unwrap_or(0),
        cache_read_tokens: uint_field(&value["prompt_tokens_details"], "cached_tokens")
            .unwrap_or(0),
        cache_write_tokens: 0,
        reasoning_tokens: uint_field(&value["completion_tokens_details"], "reasoning_tokens")
            .unwrap_or(0),
    })
}

/// 统一用量 → Chat 的 `usage`。
pub fn usage_json(usage: &Usage) -> Value {
    let mut out = json!({
        "prompt_tokens": usage.input_tokens,
        "completion_tokens": usage.output_tokens,
        "total_tokens": usage.total(),
    });
    if usage.cache_read_tokens > 0 {
        out["prompt_tokens_details"] = json!({ "cached_tokens": usage.cache_read_tokens });
    }
    if usage.reasoning_tokens > 0 {
        out["completion_tokens_details"] = json!({ "reasoning_tokens": usage.reasoning_tokens });
    }
    out
}

#[derive(Debug, Default)]
struct CallState {
    call_id: String,
    name: Option<String>,
    started: bool,
}

/// 上游 SSE 的读取器：把 chunk 流解析成统一事件。
#[derive(Debug, Default)]
pub struct StreamReader {
    calls: Vec<CallState>,
    finish: Option<StopReason>,
}

impl StreamReader {
    /// 新建读取器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 处理一个 SSE 事件。
    pub fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError> {
        if event.data.trim() == "[DONE]" {
            return Ok(Vec::new());
        }
        let Some(value) = event.json() else {
            return Ok(Vec::new());
        };
        if let Some(error) = value.get("error").filter(|error| error.is_object()) {
            return Err(ReadError::UpstreamStreamError {
                kind: error
                    .get("type")
                    .or_else(|| error.get("code"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                message: str_field(error, "message").unwrap_or("上游返回错误").to_owned(),
                raw: value,
            });
        }

        let mut out = Vec::new();
        if let Some(usage) = parse_usage(&value) {
            out.push(StreamEvent::Usage(usage));
        }
        if let Some(choice) =
            value.get("choices").and_then(Value::as_array).and_then(|choices| choices.first())
        {
            let delta = &choice["delta"];
            if let Some(reasoning) = str_field(delta, "reasoning_content")
                .or_else(|| str_field(delta, "reasoning"))
                .filter(|text| !text.is_empty())
            {
                out.push(StreamEvent::ReasoningDelta(reasoning.to_owned()));
            }
            out.extend(content_texts(delta.get("content")).into_iter().map(StreamEvent::TextDelta));
            if let Some(refusal) = str_field(delta, "refusal").filter(|text| !text.is_empty()) {
                out.push(StreamEvent::RefusalDelta(refusal.to_owned()));
            }
            for part in
                delta.get("tool_calls").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
            {
                self.tool_call(part, &mut out);
            }
            if let Some(finish) = choice.get("finish_reason").and_then(Value::as_str) {
                self.finish = Some(stop_from_finish(Some(finish)));
            }
        }
        Ok(out)
    }

    /// 流结束：补上工具调用的结束事件和总的结束事件。
    pub fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError> {
        let mut out = Vec::new();
        let any_started = self.calls.iter().any(|state| state.started);
        for (index, state) in self.calls.iter().enumerate() {
            if state.started {
                out.push(StreamEvent::ToolCallFinished { index });
            }
        }
        // 没有给出结束原因但出现过工具调用时，按工具调用结束。
        let reason = self.finish.take().unwrap_or(if any_started {
            StopReason::ToolCalls
        } else {
            StopReason::Stop
        });
        out.push(StreamEvent::Finished { reason });
        Ok(out)
    }

    fn tool_call(&mut self, part: &Value, out: &mut Vec<StreamEvent>) {
        let index = uint_field(part, "index").unwrap_or(0) as usize;
        let id = str_field(part, "id").filter(|id| !id.is_empty());
        let name = part["function"]["name"].as_str().filter(|name| !name.is_empty());
        let arguments = part["function"]["arguments"].as_str().unwrap_or("");
        while self.calls.len() <= index {
            self.calls.push(CallState::default());
        }
        let state = &mut self.calls[index];
        if let Some(id) = id {
            state.call_id = id.to_owned();
        }
        if let Some(name) = name {
            state.name = Some(name.to_owned());
        }
        // 等到 id 与工具名都齐了再宣告开始，客户端那边需要工具名。
        if !state.started
            && ((!state.call_id.is_empty() && state.name.is_some()) || !arguments.is_empty())
        {
            state.started = true;
            if state.call_id.is_empty() {
                state.call_id = new_id("call");
            }
            out.push(StreamEvent::ToolCallStarted {
                index,
                call_id: state.call_id.clone(),
                name: state.name.clone().unwrap_or_default(),
            });
        }
        if !arguments.is_empty() {
            out.push(StreamEvent::ToolCallDelta { index, delta: arguments.to_owned() });
        }
    }
}

// ============================================================
// 客户端侧：统一事件 → 响应
// ============================================================

/// 把事件序列写成一个 `chat.completion` 响应。
pub fn write_response(events: &[StreamEvent], model: &str) -> Value {
    let collected = Collected::from_events(events);
    let has_calls = collected.has_tool_calls();
    let mut message = json!({ "role": "assistant" });
    message["content"] = if collected.text.is_empty() && has_calls {
        Value::Null
    } else {
        Value::String(collected.text.clone())
    };
    if !collected.reasoning.is_empty() {
        message["reasoning_content"] = Value::String(collected.reasoning.clone());
    }
    if !collected.refusal.is_empty() {
        message["refusal"] = Value::String(collected.refusal.clone());
    }
    if has_calls {
        message["tool_calls"] = Value::Array(
            collected
                .tool_calls
                .iter()
                .map(|call| {
                    json!({
                        "id": call.call_id,
                        "type": "function",
                        "function": { "name": call.name, "arguments": call.arguments },
                    })
                })
                .collect(),
        );
    }
    let reason = collected.stop_reason.clone().unwrap_or(StopReason::Stop);
    let reason =
        if reason == StopReason::Stop && has_calls { StopReason::ToolCalls } else { reason };
    json!({
        "id": new_id("chatcmpl-"),
        "object": "chat.completion",
        "created": now_secs(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "logprobs": null,
            "finish_reason": finish_from_stop(&reason),
        }],
        "usage": usage_json(&collected.usage),
    })
}

/// 提交失败后发给客户端的错误帧（已开始流式输出时使用）。
pub fn error_frames(code: &str, message: &str) -> Vec<String> {
    vec![
        format!(
            "data: {}\n\n",
            json!({ "error": { "message": message, "type": "upstream_error", "code": code } })
        ),
        "data: [DONE]\n\n".to_owned(),
    ]
}

/// 把统一事件写成 Chat Completions 的 chunk 流。
#[derive(Debug)]
pub struct StreamWriter {
    id: String,
    created: u64,
    model: String,
    started: bool,
    calls_started: usize,
    finish: Option<StopReason>,
    usage: Usage,
}

impl StreamWriter {
    /// 新建写出器；`model` 是写回给客户端的模型名。
    pub fn new(model: &str) -> Self {
        Self {
            id: new_id("chatcmpl-"),
            created: now_secs(),
            model: model.to_owned(),
            started: false,
            calls_started: 0,
            finish: None,
            usage: Usage::default(),
        }
    }

    /// 写出一个事件，返回要发给客户端的 SSE 帧。
    pub fn push(&mut self, event: &StreamEvent) -> Vec<String> {
        let delta = match event {
            StreamEvent::Started
            | StreamEvent::Ping
            | StreamEvent::OpaqueState(_)
            | StreamEvent::ToolCallFinished { .. } => return Vec::new(),
            StreamEvent::Usage(usage) => {
                self.usage.absorb(usage);
                return Vec::new();
            }
            StreamEvent::Finished { reason } => {
                self.finish = Some(reason.clone());
                return Vec::new();
            }
            StreamEvent::TextDelta(text) => json!({ "content": text }),
            StreamEvent::ReasoningDelta(text) => json!({ "reasoning_content": text }),
            StreamEvent::RefusalDelta(text) => json!({ "refusal": text }),
            StreamEvent::ToolCallStarted { index, call_id, name } => {
                self.calls_started += 1;
                json!({
                    "tool_calls": [{
                        "index": index,
                        "id": call_id,
                        "type": "function",
                        "function": { "name": name, "arguments": "" },
                    }],
                })
            }
            StreamEvent::ToolCallDelta { index, delta } => {
                json!({ "tool_calls": [{ "index": index, "function": { "arguments": delta } }] })
            }
        };
        let mut frames = Vec::new();
        if !self.started {
            self.started = true;
            frames.push(self.frame(json!({ "role": "assistant", "content": "" }), None));
        }
        frames.push(self.frame(delta, None));
        frames
    }

    /// 流结束：结束 chunk、用量 chunk 与 `[DONE]`。
    pub fn finish(&mut self) -> Vec<String> {
        let mut frames = Vec::new();
        if !self.started {
            self.started = true;
            frames.push(self.frame(json!({ "role": "assistant", "content": "" }), None));
        }
        let reason = self.finish.clone().unwrap_or(if self.calls_started > 0 {
            StopReason::ToolCalls
        } else {
            StopReason::Stop
        });
        frames.push(self.frame(json!({}), Some(&finish_from_stop(&reason))));
        if !self.usage.is_empty() {
            frames.push(format!(
                "data: {}\n\n",
                json!({
                    "id": self.id,
                    "object": "chat.completion.chunk",
                    "created": self.created,
                    "model": self.model,
                    "choices": [],
                    "usage": usage_json(&self.usage),
                })
            ));
        }
        frames.push("data: [DONE]\n\n".to_owned());
        frames
    }

    fn frame(&self, delta: Value, finish_reason: Option<&str>) -> String {
        format!(
            "data: {}\n\n",
            json!({
                "id": self.id,
                "object": "chat.completion.chunk",
                "created": self.created,
                "model": self.model,
                "choices": [{
                    "index": 0,
                    "delta": delta,
                    "logprobs": null,
                    "finish_reason": finish_reason,
                }],
            })
        )
    }
}

#[cfg(test)]
#[path = "chat_completions_tests.rs"]
mod tests;
