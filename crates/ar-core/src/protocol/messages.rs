//! Anthropic Messages 协议适配。
//!
//! - 客户端侧：[`parse_request`]、[`write_response`]、[`StreamWriter`]。
//! - 上游侧：[`build_request`]、[`read_response`]、[`StreamReader`]。
//!
//! 思考块与签名：上游返回的 `thinking` 块带签名，`redacted_thinking` 块带加密
//! 数据，二者都是只有签发厂商能验证的状态。系统把它们封进信封（[`OpaqueState`]）
//! 交给客户端；回放时只有签发厂商一致才换回原始值。
//!
//! 续接规则：请求要求开启思考、而要续接的那一轮工具调用没有带有效签名的思考块
//! 时，本次请求不发 `thinking`，避免上游因缺少思考块而拒绝。

use serde_json::{json, Value};

use crate::ir::{
    push_loss, ChatRequest, ContentBlock, DocumentSource, Effort, ImageSource, InputItem, Loss,
    LossKind, OpaquePayload, OpaqueState, OutputParams, ReasoningParams, ResponseFormat, Role,
    StopReason, StreamEvent, ToolChoice, ToolDef, Usage,
};
use crate::protocol::common::{
    array_field, bool_field, float_field, new_id, note_unknown_keys, plain_text_or_loss,
    sanitize_tool_turns, str_field, uint_field, Collected, ReasoningStyle, UpstreamContext,
};
use crate::protocol::{Protocol, ReadError, SseEvent};
use crate::CoreError;

/// 客户端请求里系统认识的顶层字段。
const KNOWN_KEYS: &[&str] = &[
    "model",
    "messages",
    "system",
    "tools",
    "tool_choice",
    "max_tokens",
    "max_completion_tokens",
    "temperature",
    "top_p",
    "top_k",
    "stop_sequences",
    "metadata",
    "stream",
    "thinking",
    "effort",
    "output_format",
    "output_config",
    "mcp_servers",
    "container",
    "context_management",
    "inference_geo",
    "service_tier",
    "caching",
    "betas",
];

/// 没有给出输出上限、模型也不知情时的默认值。
pub const DEFAULT_MAX_TOKENS: u32 = 32_000;
/// Messages 协议允许的最小思考预算。
const MIN_BUDGET_TOKENS: u32 = 1_024;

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

    for block in parse_system(body.get("system"))? {
        match block {
            ContentBlock::Text { text } => request.system.push(text),
            _ => push_loss(&mut losses, Loss::new(LossKind::SystemImage)),
        }
    }

    let messages = array_field(body, "messages")
        .ok_or_else(|| CoreError::Invalid("请求缺少 messages".into()))?;
    for message in messages {
        parse_message(message, &mut request)?;
    }

    for tool in array_field(body, "tools").unwrap_or(&[]) {
        match tool.get("type").and_then(Value::as_str) {
            None | Some("custom") => request.tools.push(ToolDef::Function {
                name: str_field(tool, "name").unwrap_or_default().to_owned(),
                description: str_field(tool, "description").map(str::to_owned),
                parameters: tool.get("input_schema").cloned().filter(Value::is_object),
                strict: None,
            }),
            Some(kind) => {
                request.tools.push(ToolDef::Builtin { kind: kind.to_owned(), raw: tool.clone() })
            }
        }
    }

    request.tool_choice = parse_tool_choice(body.get("tool_choice"));
    request.output = parse_output(body, &mut losses);
    if bool_field(body, "disable_parallel_tool_use") == Some(true) {
        request.output.parallel_tool_calls = Some(false);
    }
    request.reasoning = parse_reasoning(body);
    note_unknown_keys(body, KNOWN_KEYS, &mut losses);
    Ok((request, losses))
}

fn parse_system(system: Option<&Value>) -> Result<Vec<ContentBlock>, CoreError> {
    match system {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) => Ok(vec![ContentBlock::text(text.clone())]),
        Some(Value::Array(blocks)) => blocks.iter().map(parse_block).collect(),
        Some(_) => Err(CoreError::Invalid("system 应为字符串或文本块数组".into())),
    }
}

/// 内容块的类型字段。
fn block_type(block: &Value) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

fn parse_message(message: &Value, request: &mut ChatRequest) -> Result<(), CoreError> {
    let role = match str_field(message, "role") {
        Some("user") => Role::User,
        Some("assistant") => Role::Assistant,
        Some(other) => return Err(CoreError::Invalid(format!("不支持的消息角色: {other}"))),
        None => return Err(CoreError::Invalid("消息缺少 role".into())),
    };
    let raw_blocks: &[Value] = match message.get("content") {
        Some(Value::Array(blocks)) => blocks.as_slice(),
        Some(Value::Null) | None => &[],
        Some(Value::String(text)) => {
            request.items.push(InputItem::message(role, text.clone()));
            return Ok(());
        }
        Some(_) => return Err(CoreError::Invalid("content 应为字符串或块数组".into())),
    };

    // 工具结果先于同一消息里的其他内容；助手消息的正文先于工具调用。
    let mut content = Vec::new();
    match role {
        Role::User => {
            for raw in raw_blocks.iter().filter(|raw| block_type(raw) == Some("tool_result")) {
                let output = match raw.get("content") {
                    Some(Value::String(text)) => vec![ContentBlock::text(text.clone())],
                    Some(Value::Array(parts)) => {
                        parts.iter().map(parse_block).collect::<Result<_, _>>()?
                    }
                    _ => Vec::new(),
                };
                request.items.push(InputItem::FunctionCallResult {
                    call_id: str_field(raw, "tool_use_id").unwrap_or_default().to_owned(),
                    name: None,
                    output,
                    is_error: bool_field(raw, "is_error").unwrap_or(false),
                    custom: false,
                });
            }
            for raw in raw_blocks.iter().filter(|raw| block_type(raw) != Some("tool_result")) {
                content.push(parse_block(raw)?);
            }
        }
        Role::Assistant => {
            for raw in raw_blocks.iter().filter(|raw| block_type(raw) != Some("tool_use")) {
                content.push(parse_block(raw)?);
            }
            // 助手消息的正文先于工具调用。
            if !content.is_empty() {
                request.items.push(InputItem::Message { role: Role::Assistant, content });
                content = Vec::new();
            }
            for raw in raw_blocks.iter().filter(|raw| block_type(raw) == Some("tool_use")) {
                request.items.push(InputItem::FunctionCall {
                    call_id: str_field(raw, "id").unwrap_or_default().to_owned(),
                    name: str_field(raw, "name").unwrap_or_default().to_owned(),
                    arguments: json_string_of(&raw["input"]),
                });
            }
        }
        Role::System => unreachable!("上面的 role 匹配已排除 system"),
    }
    if !content.is_empty() {
        request.items.push(InputItem::Message { role, content });
    }
    Ok(())
}

/// 把 `input` 之类的 JSON 值写成紧凑的 JSON 文本；空值给 `{}`。
fn json_string_of(value: &Value) -> String {
    match value {
        Value::Null => "{}".to_owned(),
        other => other.to_string(),
    }
}

/// 解析一个非工具的内容块。
fn parse_block(block: &Value) -> Result<ContentBlock, CoreError> {
    let kind = block.get("type").and_then(Value::as_str).unwrap_or("text");
    Ok(match kind {
        "text" => ContentBlock::text(str_field(block, "text").unwrap_or_default()),
        "image" => ContentBlock::Image {
            source: match str_field(&block["source"], "type") {
                Some("url") => ImageSource::Url(
                    str_field(&block["source"], "url").unwrap_or_default().to_owned(),
                ),
                _ => ImageSource::Base64 {
                    media_type: str_field(&block["source"], "media_type")
                        .unwrap_or("image/png")
                        .to_owned(),
                    data: str_field(&block["source"], "data").unwrap_or_default().to_owned(),
                },
            },
        },
        "document" => ContentBlock::Document {
            source: match str_field(&block["source"], "type") {
                Some("url") => DocumentSource::Url(
                    str_field(&block["source"], "url").unwrap_or_default().to_owned(),
                ),
                Some("file") => DocumentSource::FileId(
                    str_field(&block["source"], "file_id").unwrap_or_default().to_owned(),
                ),
                _ => DocumentSource::Base64 {
                    media_type: str_field(&block["source"], "media_type")
                        .unwrap_or("application/pdf")
                        .to_owned(),
                    data: str_field(&block["source"], "data").unwrap_or_default().to_owned(),
                    filename: str_field(block, "title").unwrap_or("document").to_owned(),
                },
            },
        },
        "thinking" => ContentBlock::Thinking {
            text: str_field(block, "thinking").unwrap_or_default().to_owned(),
            // 只有信封形式的签名才能跨轮次还原；别的签名当作没有状态。
            opaque: str_field(block, "signature").and_then(OpaqueState::decode),
        },
        "redacted_thinking" => ContentBlock::RedactedThinking {
            opaque: OpaqueState::new(
                "",
                OpaquePayload::RedactedThinking {
                    data: str_field(block, "data").unwrap_or_default().to_owned(),
                },
            ),
        },
        other => {
            return Err(CoreError::Invalid(format!("第一版不支持的内容块类型: {other}")));
        }
    })
}

fn parse_tool_choice(value: Option<&Value>) -> ToolChoice {
    match value.and_then(|choice| choice.get("type")).and_then(Value::as_str) {
        Some("none") => ToolChoice::None,
        Some("any") => ToolChoice::Required,
        Some("tool") => value
            .and_then(|choice| str_field(choice, "name"))
            .map(|name| ToolChoice::Named(name.to_owned()))
            .unwrap_or(ToolChoice::Required),
        _ => ToolChoice::Auto,
    }
}

fn parse_output(body: &Value, losses: &mut Vec<Loss>) -> OutputParams {
    if body.get("top_k").is_some() {
        push_loss(losses, Loss::with_detail(LossKind::Other, "top_k"));
    }
    let response_format = body.get("output_format").and_then(|format| {
        match format.get("type").and_then(Value::as_str) {
            Some("json_schema") => Some(ResponseFormat::JsonSchema {
                name: None,
                description: None,
                schema: format.get("schema").cloned().unwrap_or_else(|| json!({})),
                strict: None,
            }),
            _ => None,
        }
    });
    OutputParams {
        max_tokens: uint_field(body, "max_tokens")
            .or_else(|| uint_field(body, "max_completion_tokens"))
            .map(|value| value.min(u32::MAX as u64) as u32),
        temperature: float_field(body, "temperature"),
        top_p: float_field(body, "top_p"),
        stop: body
            .get("stop_sequences")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default(),
        presence_penalty: None,
        frequency_penalty: None,
        parallel_tool_calls: None,
        response_format,
        seed: None,
    }
}

fn parse_reasoning(body: &Value) -> Option<ReasoningParams> {
    let mut params = ReasoningParams::default();
    match body.get("thinking").and_then(|thinking| thinking.get("type")).and_then(Value::as_str) {
        Some("enabled") => params.enabled = Some(true),
        Some("disabled") => params.enabled = Some(false),
        _ => {}
    }
    if let Some(budget) = body
        .get("thinking")
        .and_then(|thinking| thinking.get("budget_tokens"))
        .and_then(Value::as_u64)
    {
        params.budget_tokens = Some(budget.min(u32::MAX as u64) as u32);
    }
    // 新版的输出强度参数：{"type":"parameter","value":"high"}。
    if let Some(effort) = body
        .get("effort")
        .and_then(|effort| effort.get("value"))
        .and_then(Value::as_str)
        .or_else(|| body.get("effort").and_then(Value::as_str))
        .and_then(Effort::parse)
    {
        params.effort = Some(effort);
    }
    (params != ReasoningParams::default()).then_some(params)
}

// ============================================================
// 上游侧：统一表示 → 请求
// ============================================================

/// 把统一表示写成发往 Messages 上游的请求体。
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
    if ctx.effective_style(Protocol::Messages) != ReasoningStyle::MessagesThinking {
        push_loss(losses, Loss::with_detail(LossKind::Other, "推理风格与 Messages 协议不匹配"));
    }

    let mut items = request.items.clone();
    sanitize_tool_turns(&mut items, losses);

    // 输出上限：Messages 必须有，缺省时不超过模型已知上限。
    let max_tokens = request
        .output
        .max_tokens
        .or(ctx.max_output_tokens)
        .unwrap_or(DEFAULT_MAX_TOKENS)
        .min(DEFAULT_MAX_TOKENS);

    let mut system: Vec<Value> =
        request.system.iter().map(|text| json!({ "type": "text", "text": text })).collect();
    if let Some(format) = &request.output.response_format {
        system.push(json!({ "type": "text", "text": structured_output_instruction(format) }));
        push_loss(losses, Loss::new(LossKind::StructuredOutput));
    }

    let mut messages = Vec::new();
    for item in &items {
        match item {
            InputItem::Message { role: Role::User, content } => {
                let blocks = user_blocks(content);
                if !blocks.is_empty() {
                    push_message(&mut messages, "user", blocks);
                }
            }
            InputItem::Message { role: Role::System, content } => {
                let text: String = content.iter().filter_map(ContentBlock::as_text).collect();
                if !text.is_empty() {
                    system.push(json!({ "type": "text", "text": text }));
                }
            }
            InputItem::Message { role: Role::Assistant, content } => {
                let mut blocks = Vec::new();
                for block in content {
                    match block {
                        ContentBlock::Text { text } if !text.is_empty() => {
                            blocks.push(json!({ "type": "text", "text": text }))
                        }
                        ContentBlock::Refusal { text } if !text.is_empty() => {
                            blocks.push(json!({ "type": "text", "text": text }))
                        }
                        ContentBlock::Thinking { opaque: Some(state), .. } => {
                            match &state.payload {
                                OpaquePayload::Thinking { text, signature }
                                    if state.issued_by(ctx.vendor_id) =>
                                {
                                    blocks.push(json!({ "type": "thinking", "thinking": text, "signature": signature }));
                                }
                                _ => push_loss(
                                    losses,
                                    Loss::with_detail(
                                        LossKind::ReasoningState,
                                        "换了厂商，思考块不回放",
                                    ),
                                ),
                            }
                        }
                        ContentBlock::RedactedThinking { opaque } => match &opaque.payload {
                            OpaquePayload::RedactedThinking { data }
                                if opaque.issued_by(ctx.vendor_id) =>
                            {
                                blocks.push(json!({ "type": "redacted_thinking", "data": data }));
                            }
                            _ => push_loss(
                                losses,
                                Loss::with_detail(
                                    LossKind::ReasoningState,
                                    "换了厂商，加密思考块不回放",
                                ),
                            ),
                        },
                        ContentBlock::Thinking { .. } => {
                            push_loss(
                                losses,
                                Loss::with_detail(LossKind::ReasoningState, "没有签名的思考文本"),
                            );
                        }
                        ContentBlock::Image { .. } | ContentBlock::Document { .. } => {
                            push_loss(
                                losses,
                                Loss::with_detail(LossKind::FileInput, "助手消息中的图片或文件"),
                            );
                        }
                        ContentBlock::Text { .. } | ContentBlock::Refusal { .. } => {}
                    }
                }
                if !blocks.is_empty() {
                    push_message(&mut messages, "assistant", blocks);
                }
            }
            InputItem::FunctionCall { call_id, name, arguments } => {
                push_tool_use(&mut messages, call_id, name, arguments);
            }
            InputItem::CustomToolCall { call_id, name, input } => {
                push_tool_use(&mut messages, call_id, name, &json!({ "input": input }).to_string());
            }
            InputItem::FunctionCallResult { call_id, output, is_error, .. } => {
                let content = tool_result_content(output, losses);
                push_message(
                    &mut messages,
                    "user",
                    vec![
                        json!({ "type": "tool_result", "tool_use_id": call_id, "content": content, "is_error": is_error }),
                    ],
                );
            }
            InputItem::Reasoning { opaque: Some(_), .. } => {
                push_loss(losses, Loss::new(LossKind::ReasoningState));
            }
            InputItem::Reasoning { opaque: None, .. } => {}
        }
    }
    if messages.is_empty() {
        return Err(CoreError::Invalid("对话里没有可以发给 Messages 上游的消息".into()));
    }
    let turn_without_thinking = continued_turn_lacks_thinking(&messages);

    let mut out = json!({
        "model": ctx.upstream_model,
        "max_tokens": max_tokens,
        "messages": messages,
        "stream": request.stream,
    });
    if !system.is_empty() {
        out["system"] = Value::Array(system);
    }
    if !request.tools.is_empty() {
        out["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|tool| match tool {
                    ToolDef::Function { name, description, parameters, .. } => {
                        let mut value = json!({ "name": name, "input_schema": parameters.clone().unwrap_or_else(|| json!({ "type": "object" })) });
                        if let Some(description) = description {
                            value["description"] = Value::String(description.clone());
                        }
                        value
                    }
                    ToolDef::Custom { name, description, .. } => {
                        let mut value = json!({
                            "name": name,
                            "input_schema": {
                                "type": "object",
                                "properties": { "input": { "type": "string", "description": "工具的原始文本输入" } },
                                "required": ["input"],
                            },
                        });
                        if let Some(description) = description {
                            value["description"] = Value::String(description.clone());
                        }
                        value
                    }
                    ToolDef::Builtin { .. } => unreachable!("内置工具已在开头拦截"),
                })
                .collect(),
        );
        out["tool_choice"] = match &request.tool_choice {
            ToolChoice::Auto => json!({ "type": "auto" }),
            ToolChoice::None => json!({ "type": "none" }),
            ToolChoice::Required => json!({ "type": "any" }),
            ToolChoice::Named(name) => json!({ "type": "tool", "name": name }),
        };
        if request.output.parallel_tool_calls == Some(false)
            && request.tool_choice != ToolChoice::None
        {
            out["disable_parallel_tool_use"] = json!(true);
        }
    }

    if let Some(temperature) = request.output.temperature {
        // Messages 只接受 0 到 1。
        out["temperature"] = json!(temperature.clamp(0.0, 1.0));
    }
    if let Some(top_p) = request.output.top_p {
        out["top_p"] = json!(top_p);
    }
    if !request.output.stop.is_empty() {
        out["stop_sequences"] = json!(request.output.stop);
    }
    for (key, value) in [
        ("presence_penalty", request.output.presence_penalty.is_some()),
        ("frequency_penalty", request.output.frequency_penalty.is_some()),
        ("seed", request.output.seed.is_some()),
    ] {
        if value {
            push_loss(losses, Loss::with_detail(LossKind::SamplingParam, key));
        }
    }

    write_thinking(&mut out, request, max_tokens, turn_without_thinking, losses);
    Ok(out)
}

/// 结构化输出降级后，附加在系统提示词末尾的指示。
fn structured_output_instruction(format: &ResponseFormat) -> String {
    match format {
        ResponseFormat::Text => String::new(),
        ResponseFormat::JsonObject => "请只输出一个合法的 JSON 对象，不要输出任何其他文字。".to_owned(),
        ResponseFormat::JsonSchema { schema, .. } => format!(
            "请严格按下面的 JSON Schema 输出一个 JSON 值，不要输出任何其他文字，也不要用代码块包裹：\n{}",
            serde_json::to_string_pretty(schema).unwrap_or_else(|_| schema.to_string())
        ),
    }
}

/// 把同角色的相邻消息合并（Messages 会把相邻同角色消息视为需要合并的转折）。
fn push_message(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if let Some(last) = messages.last_mut() {
        if last["role"] == role {
            if let Some(content) = last["content"].as_array_mut() {
                content.extend(blocks);
                return;
            }
        }
    }
    messages.push(json!({ "role": role, "content": blocks }));
}

fn push_tool_use(messages: &mut Vec<Value>, call_id: &str, name: &str, arguments: &str) {
    let input: Value = serde_json::from_str(arguments).unwrap_or_else(|_| json!({}));
    push_message(
        messages,
        "assistant",
        vec![json!({ "type": "tool_use", "id": call_id, "name": name, "input": input })],
    );
}

fn user_blocks(blocks: &[ContentBlock]) -> Vec<Value> {
    blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(json!({ "type": "text", "text": text })),
            ContentBlock::Refusal { text } => Some(json!({ "type": "text", "text": text })),
            ContentBlock::Image { source } => Some(json!({ "type": "image", "source": image_source(source) })),
            ContentBlock::Document { source } => Some(json!({ "type": "document", "source": document_source(source), "title": title_of(source) })),
            ContentBlock::Thinking { .. } | ContentBlock::RedactedThinking { .. } => None,
        })
        .collect()
}

fn image_source(source: &ImageSource) -> Value {
    match source.inline() {
        Some((media_type, data)) => {
            json!({ "type": "base64", "media_type": media_type, "data": data })
        }
        None => match source {
            ImageSource::Url(url) => json!({ "type": "url", "url": url }),
            ImageSource::Base64 { .. } => unreachable!("inline 已覆盖内联数据"),
        },
    }
}

fn document_source(source: &DocumentSource) -> Value {
    match source {
        DocumentSource::Base64 { media_type, data, .. } => {
            json!({ "type": "base64", "media_type": media_type, "data": data })
        }
        DocumentSource::Url(url) => json!({ "type": "url", "url": url }),
        DocumentSource::FileId(id) => json!({ "type": "file", "file_id": id }),
    }
}

fn title_of(source: &DocumentSource) -> String {
    match source {
        DocumentSource::Base64 { filename, .. } if !filename.is_empty() => filename.clone(),
        _ => "document".to_owned(),
    }
}

fn tool_result_content(output: &[ContentBlock], losses: &mut Vec<Loss>) -> Value {
    if output.iter().all(|block| matches!(block, ContentBlock::Text { .. })) {
        return Value::String(plain_text_or_loss(output, losses));
    }
    Value::Array(user_blocks(output))
}

/// 要续接的那一轮工具调用（最后一条带 `tool_use` 的助手消息）是否带有效签名的思考块。
fn continued_turn_lacks_thinking(messages: &[Value]) -> bool {
    let Some(assistant) = messages.iter().rev().find(|message| {
        message["role"] == "assistant"
            && message["content"]
                .as_array()
                .is_some_and(|content| content.iter().any(|block| block["type"] == "tool_use"))
    }) else {
        // 没有要续接的工具调用，不触发规则。
        return false;
    };
    !assistant["content"].as_array().is_some_and(|content| {
        content.iter().any(|block| {
            (block["type"] == "thinking"
                && str_field(block, "signature").is_some_and(|s| !s.is_empty()))
                || block["type"] == "redacted_thinking"
        })
    })
}

fn write_thinking(
    out: &mut Value,
    request: &ChatRequest,
    max_tokens: u32,
    turn_without_thinking: bool,
    losses: &mut Vec<Loss>,
) {
    let Some(reasoning) = request.reasoning.as_ref().filter(|reasoning| reasoning.is_enabled())
    else {
        return;
    };
    if turn_without_thinking {
        push_loss(
            losses,
            Loss::with_detail(
                LossKind::Other,
                "思考：续接的工具回合没有有效签名的思考块，本次不发 thinking",
            ),
        );
        return;
    }
    if max_tokens <= MIN_BUDGET_TOKENS {
        push_loss(losses, Loss::with_detail(LossKind::Other, "思考：输出上限太小，放不下思考预算"));
        return;
    }
    // 预算必须小于输出上限，且不低于协议下限。
    let budget = reasoning
        .effective_budget()
        .unwrap_or(MIN_BUDGET_TOKENS)
        .clamp(MIN_BUDGET_TOKENS, max_tokens - 1);
    out["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
}

// ============================================================
// 上游侧：响应 → 统一事件
// ============================================================

/// Messages 的 `stop_reason` → 统一的结束原因。
pub fn stop_from_reason(reason: Option<&str>) -> StopReason {
    match reason {
        Some("max_tokens") | Some("model_context_window_exceeded") => StopReason::Length,
        Some("tool_use") => StopReason::ToolCalls,
        Some("refusal") => StopReason::ContentFilter,
        Some("pause_turn") | Some("end_turn") | None => StopReason::Stop,
        Some(other) => StopReason::Other(other.to_owned()),
    }
}

/// 统一的结束原因 → Messages 的 `stop_reason`。
pub fn reason_from_stop(reason: &StopReason) -> String {
    match reason {
        StopReason::Stop => "end_turn".to_owned(),
        StopReason::Length => "max_tokens".to_owned(),
        StopReason::ToolCalls => "tool_use".to_owned(),
        StopReason::ContentFilter => "refusal".to_owned(),
        StopReason::Other(other) => other.clone(),
    }
}

/// Messages 的 `usage` → 统一用量（输入不含缓存部分，这里加回去）。
pub fn usage_of(usage: &Value) -> Option<Usage> {
    let input = uint_field(usage, "input_tokens")?;
    let cache_read = uint_field(usage, "cache_read_input_tokens").unwrap_or(0);
    let cache_write = uint_field(usage, "cache_creation_input_tokens").unwrap_or(0);
    Some(Usage {
        input_tokens: input + cache_read + cache_write,
        output_tokens: uint_field(usage, "output_tokens").unwrap_or(0),
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
        reasoning_tokens: 0,
    })
}

/// 统一用量 → Messages 的 `usage`。
pub fn usage_json(usage: &Usage) -> Value {
    let mut out = json!({
        "input_tokens": usage.uncached_input(),
        "output_tokens": usage.output_tokens,
    });
    if usage.cache_write_tokens > 0 {
        out["cache_creation_input_tokens"] = json!(usage.cache_write_tokens);
    }
    if usage.cache_read_tokens > 0 {
        out["cache_read_input_tokens"] = json!(usage.cache_read_tokens);
    }
    out
}

/// 把一个内容块解析成事件；`index` 是工具调用的连续序号（只在 `tool_use` 块里有意义）。
fn block_events(index: usize, block: &Value, vendor_id: &str) -> Vec<StreamEvent> {
    let mut out = Vec::new();
    match block.get("type").and_then(Value::as_str) {
        Some("text") => {
            if let Some(text) = str_field(block, "text").filter(|text| !text.is_empty()) {
                out.push(StreamEvent::TextDelta(text.to_owned()));
            }
        }
        Some("thinking") => {
            let text = str_field(block, "thinking").unwrap_or_default();
            if !text.is_empty() {
                out.push(StreamEvent::ReasoningDelta(text.to_owned()));
            }
            if let Some(signature) =
                str_field(block, "signature").filter(|signature| !signature.is_empty())
            {
                out.push(StreamEvent::OpaqueState(OpaqueState::new(
                    vendor_id,
                    OpaquePayload::Thinking {
                        text: text.to_owned(),
                        signature: signature.to_owned(),
                    },
                )));
            }
        }
        Some("redacted_thinking") => out.push(StreamEvent::OpaqueState(OpaqueState::new(
            vendor_id,
            OpaquePayload::RedactedThinking {
                data: str_field(block, "data").unwrap_or_default().to_owned(),
            },
        ))),
        Some("tool_use") => {
            out.push(StreamEvent::ToolCallStarted {
                index,
                call_id: str_field(block, "id").unwrap_or_default().to_owned(),
                name: str_field(block, "name").unwrap_or_default().to_owned(),
            });
            let arguments = json_string_of(&block["input"]);
            if arguments != "{}" {
                out.push(StreamEvent::ToolCallDelta { index, delta: arguments });
            }
            out.push(StreamEvent::ToolCallFinished { index });
        }
        _ => {}
    }
    out
}

/// 把上游的非流式响应解析成事件序列。
pub fn read_response(body: &Value, vendor_id: &str) -> Result<Vec<StreamEvent>, ReadError> {
    if body.get("type").and_then(Value::as_str) == Some("error") {
        return Err(upstream_error(&body["error"]));
    }
    let mut out = Vec::new();
    // 工具调用的序号从 0 连续编号，与内容块的下标无关。
    let mut next_call = 0;
    for block in body.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        let call = if block.get("type").and_then(Value::as_str) == Some("tool_use") {
            let call = next_call;
            next_call += 1;
            call
        } else {
            0
        };
        out.extend(block_events(call, block, vendor_id));
    }
    if let Some(usage) = body.get("usage").and_then(usage_of) {
        out.push(StreamEvent::Usage(usage));
    }
    out.push(StreamEvent::Finished {
        reason: stop_from_reason(body.get("stop_reason").and_then(Value::as_str)),
    });
    Ok(out)
}

fn upstream_error(error: &Value) -> ReadError {
    ReadError::UpstreamStreamError {
        kind: str_field(error, "type").unwrap_or_default().to_owned(),
        message: str_field(error, "message").unwrap_or("上游返回错误").to_owned(),
        raw: json!({ "error": error }),
    }
}

#[derive(Debug, Default)]
struct BlockState {
    kind: String,
    thinking: String,
    signature: String,
    /// `tool_use` 块对应的连续工具调用序号。
    call: Option<usize>,
}

/// 上游 SSE 的读取器：把 Anthropic 事件流解析成统一事件。
#[derive(Debug, Default)]
pub struct StreamReader {
    vendor_id: String,
    blocks: Vec<BlockState>,
    stop_reason: Option<StopReason>,
    next_call: usize,
    done: bool,
}

impl StreamReader {
    /// 新建读取器；`vendor_id` 用来封装推理状态信封的签发方。
    pub fn new(vendor_id: &str) -> Self {
        Self { vendor_id: vendor_id.to_owned(), ..Self::default() }
    }

    fn block(&mut self, index: usize) -> &mut BlockState {
        while self.blocks.len() <= index {
            self.blocks.push(BlockState::default());
        }
        &mut self.blocks[index]
    }

    /// 处理一个 SSE 事件。
    pub fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError> {
        let Some(value) = event.json() else {
            return Ok(Vec::new());
        };
        let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
        let index = uint_field(&value, "index").unwrap_or(0) as usize;
        let mut out = Vec::new();
        match kind {
            "message_start" => {
                if let Some(usage) =
                    value.get("message").and_then(|message| message.get("usage")).and_then(usage_of)
                {
                    out.push(StreamEvent::Usage(Usage { output_tokens: 0, ..usage }));
                }
            }
            "content_block_start" => {
                let block = &value["content_block"];
                let block_kind =
                    block.get("type").and_then(Value::as_str).unwrap_or_default().to_owned();
                let state = self.block(index);
                state.kind = block_kind.clone();
                match block_kind.as_str() {
                    "tool_use" => {
                        // 工具调用的序号从 0 连续编号，与内容块的下标无关。
                        let call = self.next_call;
                        self.next_call += 1;
                        self.block(index).call = Some(call);
                        out.push(StreamEvent::ToolCallStarted {
                            index: call,
                            call_id: str_field(block, "id").unwrap_or_default().to_owned(),
                            name: str_field(block, "name").unwrap_or_default().to_owned(),
                        });
                    }
                    "redacted_thinking" => out.push(StreamEvent::OpaqueState(OpaqueState::new(
                        &self.vendor_id,
                        OpaquePayload::RedactedThinking {
                            data: str_field(block, "data").unwrap_or_default().to_owned(),
                        },
                    ))),
                    _ => {}
                }
            }
            "content_block_delta" => match value["delta"].get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    if let Some(text) =
                        str_field(&value["delta"], "text").filter(|text| !text.is_empty())
                    {
                        out.push(StreamEvent::TextDelta(text.to_owned()));
                    }
                }
                Some("thinking_delta") => {
                    let text = str_field(&value["delta"], "thinking").unwrap_or_default();
                    self.block(index).thinking.push_str(text);
                    if !text.is_empty() {
                        out.push(StreamEvent::ReasoningDelta(text.to_owned()));
                    }
                }
                Some("signature_delta") => {
                    let signature = str_field(&value["delta"], "signature").unwrap_or_default();
                    self.block(index).signature.push_str(signature);
                }
                Some("input_json_delta") => {
                    let call = self.blocks.get(index).and_then(|state| state.call).unwrap_or(0);
                    if let Some(partial) =
                        str_field(&value["delta"], "partial_json").filter(|text| !text.is_empty())
                    {
                        out.push(StreamEvent::ToolCallDelta {
                            index: call,
                            delta: partial.to_owned(),
                        });
                    }
                }
                _ => {}
            },
            "content_block_stop" => {
                let block = std::mem::take(self.block(index));
                match block.kind.as_str() {
                    "thinking" if !block.signature.is_empty() => {
                        out.push(StreamEvent::OpaqueState(OpaqueState::new(
                            &self.vendor_id,
                            OpaquePayload::Thinking {
                                text: block.thinking,
                                signature: block.signature,
                            },
                        )))
                    }
                    "tool_use" => {
                        out.push(StreamEvent::ToolCallFinished { index: block.call.unwrap_or(0) })
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = value["delta"].get("stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(stop_from_reason(Some(reason)));
                }
                if let Some(output) =
                    value.get("usage").and_then(|usage| uint_field(usage, "output_tokens"))
                {
                    out.push(StreamEvent::Usage(Usage {
                        output_tokens: output,
                        ..Usage::default()
                    }));
                }
            }
            "message_stop" => {
                self.done = true;
                out.push(StreamEvent::Finished {
                    reason: self.stop_reason.take().unwrap_or(StopReason::Stop),
                });
            }
            "ping" => out.push(StreamEvent::Ping),
            "error" => return Err(upstream_error(&value["error"])),
            _ => {}
        }
        Ok(out)
    }

    /// 流结束：没收到 `message_stop` 时按已知的结束原因收尾。
    /// 流结束：已经收到 `message_stop` 就不再补发；否则按已知的结束原因收尾。
    pub fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError> {
        if self.done {
            return Ok(Vec::new());
        }
        self.done = true;
        Ok(vec![StreamEvent::Finished {
            reason: self.stop_reason.take().unwrap_or(StopReason::Stop),
        }])
    }
}

// ============================================================
// 客户端侧：统一事件 → 响应
// ============================================================

/// 把事件折叠成 Messages 的内容块序列。
fn content_blocks(collected: &Collected) -> Vec<Value> {
    let mut blocks = Vec::new();
    let mut reasoning_text = collected.reasoning.clone();
    for state in &collected.opaque {
        match &state.payload {
            OpaquePayload::Thinking { text, .. } => {
                blocks.push(
                    json!({ "type": "thinking", "thinking": text, "signature": state.encode() }),
                );
                // 这段文本已经随思考块输出，从待处理的推理文本里去掉。
                if reasoning_text.starts_with(text.as_str()) {
                    reasoning_text = reasoning_text[text.len()..].to_owned();
                }
            }
            OpaquePayload::RedactedThinking { .. } => {
                blocks.push(json!({ "type": "redacted_thinking", "data": state.encode() }));
            }
            OpaquePayload::EncryptedReasoning { summary, .. } => {
                // Responses 风格的推理项没有 Messages 能回放的形态，只把摘要当作思考文本展示。
                let text = summary.join("");
                if !text.is_empty() {
                    blocks.push(json!({ "type": "thinking", "thinking": text, "signature": "" }));
                    if reasoning_text.starts_with(&text) {
                        reasoning_text = reasoning_text[text.len()..].to_owned();
                    }
                }
            }
        }
    }
    if !reasoning_text.trim().is_empty() {
        blocks.push(json!({ "type": "thinking", "thinking": reasoning_text, "signature": "" }));
    }
    if !collected.text.is_empty() {
        blocks.push(json!({ "type": "text", "text": collected.text }));
    }
    for call in &collected.tool_calls {
        let input: Value = serde_json::from_str(&call.arguments).unwrap_or_else(|_| json!({}));
        blocks.push(
            json!({ "type": "tool_use", "id": call.call_id, "name": call.name, "input": input }),
        );
    }
    blocks
}

/// 把事件序列写成一个 `message` 响应。
pub fn write_response(events: &[StreamEvent], model: &str) -> Value {
    let collected = Collected::from_events(events);
    let has_calls = collected.has_tool_calls();
    let reason = collected.stop_reason.clone().unwrap_or(StopReason::Stop);
    let reason =
        if reason == StopReason::Stop && has_calls { StopReason::ToolCalls } else { reason };
    json!({
        "id": new_id("msg"),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": content_blocks(&collected),
        "stop_reason": reason_from_stop(&reason),
        "stop_sequence": null,
        "usage": usage_json(&collected.usage),
    })
}

/// 提交失败后发给客户端的错误帧（已开始流式输出时使用）。
pub fn error_frames(code: &str, message: &str) -> Vec<String> {
    vec![format!(
        "event: error\ndata: {}\n\n",
        json!({ "type": "error", "error": { "type": "api_error", "code": code, "message": message } })
    )]
}

/// 保活帧。
pub fn heartbeat() -> String {
    "event: ping\ndata: {\"type\":\"ping\"}\n\n".to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    Text,
    Thinking,
    Tool,
    Redacted,
}

/// 把统一事件写成 Anthropic 的事件流。
#[derive(Debug)]
pub struct StreamWriter {
    model: String,
    started: bool,
    index: usize,
    open: Option<Open>,
    usage: Usage,
    finish: Option<StopReason>,
    collected: Collected,
}

impl StreamWriter {
    /// 新建写出器；`model` 是写回给客户端的模型名。
    pub fn new(model: &str) -> Self {
        Self {
            model: model.to_owned(),
            started: false,
            index: 0,
            open: None,
            usage: Usage::default(),
            finish: None,
            collected: Collected::default(),
        }
    }

    fn frame(&self, value: Value) -> String {
        format!("event: {}\ndata: {}\n\n", value["type"].as_str().unwrap_or_default(), value)
    }

    fn close_block(&mut self) -> Option<String> {
        self.open.take().map(|_| {
            let frame = self.frame(json!({ "type": "content_block_stop", "index": self.index }));
            self.index += 1;
            frame
        })
    }

    /// 写出一个事件，返回要发给客户端的 SSE 帧。
    pub fn push(&mut self, event: &StreamEvent) -> Vec<String> {
        let mut frames = Vec::new();
        if !self.started && event.is_substantive() {
            self.started = true;
            frames.push(self.frame(json!({
                "type": "message_start",
                "message": {
                    "id": new_id("msg"),
                    "type": "message",
                    "role": "assistant",
                    "model": self.model,
                    "content": [],
                    "stop_reason": null,
                    "stop_sequence": null,
                    "usage": usage_json(&self.usage),
                },
            })));
        }
        self.collected.absorb(std::slice::from_ref(event));
        match event {
            StreamEvent::Started | StreamEvent::Ping | StreamEvent::ToolCallFinished { .. } => {}
            StreamEvent::Usage(usage) => self.usage.absorb(usage),
            StreamEvent::Finished { reason } => self.finish = Some(reason.clone()),
            StreamEvent::TextDelta(text) => {
                if self.open != Some(Open::Text) {
                    frames.extend(self.close_block());
                    self.open = Some(Open::Text);
                    frames.push(self.frame(json!({ "type": "content_block_start", "index": self.index, "content_block": { "type": "text", "text": "" } })));
                }
                frames.push(self.frame(json!({ "type": "content_block_delta", "index": self.index, "delta": { "type": "text_delta", "text": text } })));
            }
            StreamEvent::ReasoningDelta(text) => {
                if self.open != Some(Open::Thinking) {
                    frames.extend(self.close_block());
                    self.open = Some(Open::Thinking);
                    frames.push(self.frame(json!({ "type": "content_block_start", "index": self.index, "content_block": { "type": "thinking", "thinking": "" } })));
                }
                frames.push(self.frame(json!({ "type": "content_block_delta", "index": self.index, "delta": { "type": "thinking_delta", "thinking": text } })));
            }
            StreamEvent::RefusalDelta(text) => {
                // Messages 没有拒绝事件，按正文输出并在结束时标记 refusal。
                if self.open != Some(Open::Text) {
                    frames.extend(self.close_block());
                    self.open = Some(Open::Text);
                    frames.push(self.frame(json!({ "type": "content_block_start", "index": self.index, "content_block": { "type": "text", "text": "" } })));
                }
                frames.push(self.frame(json!({ "type": "content_block_delta", "index": self.index, "delta": { "type": "text_delta", "text": text } })));
            }
            StreamEvent::OpaqueState(state) => match &state.payload {
                OpaquePayload::Thinking { .. } => {
                    if self.open != Some(Open::Thinking) {
                        frames.extend(self.close_block());
                        self.open = Some(Open::Thinking);
                        frames.push(self.frame(json!({ "type": "content_block_start", "index": self.index, "content_block": { "type": "thinking", "thinking": "" } })));
                    }
                    frames.push(self.frame(json!({ "type": "content_block_delta", "index": self.index, "delta": { "type": "signature_delta", "signature": state.encode() } })));
                }
                OpaquePayload::RedactedThinking { .. } => {
                    frames.extend(self.close_block());
                    self.open = Some(Open::Redacted);
                    frames.push(self.frame(json!({ "type": "content_block_start", "index": self.index, "content_block": { "type": "redacted_thinking", "data": state.encode() } })));
                    frames.extend(self.close_block());
                }
                OpaquePayload::EncryptedReasoning { .. } => {}
            },
            StreamEvent::ToolCallStarted { call_id, name, .. } => {
                frames.extend(self.close_block());
                self.open = Some(Open::Tool);
                frames.push(self.frame(json!({ "type": "content_block_start", "index": self.index, "content_block": { "type": "tool_use", "id": call_id, "name": name, "input": {} } })));
            }
            StreamEvent::ToolCallDelta { delta, .. } => {
                frames.push(self.frame(json!({ "type": "content_block_delta", "index": self.index, "delta": { "type": "input_json_delta", "partial_json": delta } })));
            }
        }
        frames
    }

    /// 流结束：关闭打开的块，发出 `message_delta` 与 `message_stop`。
    pub fn finish(&mut self) -> Vec<String> {
        let mut frames = Vec::new();
        if !self.started {
            self.started = true;
            frames.push(self.frame(json!({
                "type": "message_start",
                "message": {
                    "id": new_id("msg"),
                    "type": "message",
                    "role": "assistant",
                    "model": self.model,
                    "content": [],
                    "stop_reason": null,
                    "stop_sequence": null,
                    "usage": usage_json(&self.usage),
                },
            })));
        }
        frames.extend(self.close_block());
        let reason = self.finish.clone().unwrap_or(if self.collected.has_tool_calls() {
            StopReason::ToolCalls
        } else {
            StopReason::Stop
        });
        frames.push(self.frame(json!({
            "type": "message_delta",
            "delta": { "stop_reason": reason_from_stop(&reason), "stop_sequence": null },
            "usage": usage_json(&self.usage),
        })));
        frames.push(self.frame(json!({ "type": "message_stop" })));
        frames
    }
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;
