//! OpenAI Responses 协议适配。
//!
//! - 客户端侧：[`parse_request`]、[`write_response`]、[`StreamWriter`]。
//! - 上游侧：[`build_request`]、[`read_response`]、[`StreamReader`]。
//!
//! 自由文本工具（`custom`，如 Codex 的 `apply_patch`）：Responses 原生支持。统一
//! 表示里一律按"参数为 `{"input": "..."}` 的工具调用"处理，写出时再按工具名
//! 还原成 `custom_tool_call` 与 `response.custom_tool_call_input.*` 事件。
//!
//! 推理项：上游给出的 `encrypted_content` 会被封进信封（[`OpaqueState`]）交给
//! 客户端；回放时只有签发厂商一致才换回原始值。

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::ir::{
    push_loss, ChatRequest, ContentBlock, DocumentSource, Effort, ImageSource, InputItem, Loss,
    LossKind, OpaquePayload, OpaqueState, OutputParams, ReasoningParams, ReasoningSummary,
    ResponseFormat, Role, StopReason, StreamEvent, ToolChoice, ToolDef, Usage,
};
use crate::protocol::common::{
    array_field, bool_field, float_field, new_id, note_unknown_keys, now_secs, plain_text_or_loss,
    sanitize_tool_turns, str_field, uint_field, UpstreamContext,
};
use crate::protocol::{Protocol, ReadError, SseEvent};
use crate::CoreError;

/// 客户端请求里系统认识的顶层字段。
const KNOWN_KEYS: &[&str] = &[
    "model",
    "instructions",
    "input",
    "tools",
    "tool_choice",
    "max_output_tokens",
    "temperature",
    "top_p",
    "truncation",
    "text",
    "reasoning",
    "parallel_tool_calls",
    "stream",
    "store",
    "metadata",
    "include",
    "prompt_cache_key",
    "previous_response_id",
    "conversation",
    "service_tier",
    "user",
    "background",
    "max_tool_calls",
];

/// 内置工具在历史里留下的条目类型；它们无法跨协议表达。
const BUILTIN_HISTORY_ITEMS: &[&str] = &[
    "web_search_call",
    "file_search_call",
    "computer_call",
    "computer_call_output",
    "image_generation_call",
    "code_interpreter_call",
    "code_interpreter_call_output",
    "local_shell_call",
    "local_shell_call_output",
    "mcp_call",
    "mcp_list_tools",
    "mcp_approval_request",
    "mcp_approval_response",
];

/// 降级后的自由文本工具里，承载原始文本的参数名。
pub const CUSTOM_INPUT_FIELD: &str = "input";

/// 从降级后的参数里取出自由文本工具的原始输入。
///
/// JSON 完整时直接取字段；JSON 被截断（例如达到长度上限）时，尽力解出已经
/// 收到的字符串部分，而不是把残缺的 JSON 原样交给客户端。
pub fn custom_input_of(arguments: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(arguments) {
        if let Some(input) = value.get(CUSTOM_INPUT_FIELD).and_then(Value::as_str) {
            return input.to_owned();
        }
    }
    lenient_json_string_field(arguments, CUSTOM_INPUT_FIELD).unwrap_or_else(|| arguments.to_owned())
}

/// 在可能残缺的 JSON 文本里，取出某个字符串字段已经收到的部分。
fn lenient_json_string_field(text: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let start = text.find(&needle)? + needle.len();
    let after = &text[start..];
    let colon = after.find(':')?;
    let rest = after[colon + 1..].trim_start();
    let mut rest = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(ch) = rest.next() {
        match ch {
            '"' => break,
            '\\' => match rest.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('u') => {
                    let mut code = String::new();
                    for _ in 0..4 {
                        if let Some(digit) = rest.next() {
                            code.push(digit);
                        }
                    }
                    if let Ok(point) = u32::from_str_radix(&code, 16) {
                        out.push(char::from_u32(point).unwrap_or('\u{FFFD}'));
                    }
                }
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    Some(out)
}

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

    if body.get("previous_response_id").is_some_and(|value| !value.is_null())
        || body.get("conversation").is_some_and(|value| !value.is_null())
    {
        return Err(CoreError::Invalid(
            "第一版不支持服务端状态续接（previous_response_id / conversation），请在客户端关闭会话存储".into(),
        ));
    }

    match body.get("input") {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) => {
            request.items.push(InputItem::message(Role::User, text.clone()))
        }
        Some(Value::Array(items)) => {
            for item in items {
                parse_item(item, &mut request, &mut losses)?;
            }
        }
        Some(_) => return Err(CoreError::Invalid("input 应为字符串或数组".into())),
    }

    if let Some(instructions) = str_field(body, "instructions").filter(|text| !text.is_empty()) {
        request.system.insert(0, instructions.to_owned());
    }

    for tool in array_field(body, "tools").unwrap_or(&[]) {
        match tool.get("type").and_then(Value::as_str) {
            Some("function") => request.tools.push(ToolDef::Function {
                name: str_field(tool, "name").unwrap_or_default().to_owned(),
                description: str_field(tool, "description").map(str::to_owned),
                parameters: tool.get("parameters").cloned().filter(Value::is_object),
                strict: bool_field(tool, "strict"),
            }),
            Some("custom") => request.tools.push(ToolDef::Custom {
                name: str_field(tool, "name").unwrap_or_default().to_owned(),
                description: str_field(tool, "description").map(str::to_owned),
                format: tool.get("format").cloned(),
            }),
            Some(kind) => {
                request.tools.push(ToolDef::Builtin { kind: kind.to_owned(), raw: tool.clone() })
            }
            None => return Err(CoreError::Invalid("tools 里的条目缺少 type".into())),
        }
    }

    request.tool_choice = parse_tool_choice(body.get("tool_choice"), &mut losses);
    request.output = parse_output(body, &mut losses);
    request.reasoning = parse_reasoning(body);
    note_unknown_keys(body, KNOWN_KEYS, &mut losses);
    Ok((request, losses))
}

fn parse_item(
    item: &Value,
    request: &mut ChatRequest,
    losses: &mut Vec<Loss>,
) -> Result<(), CoreError> {
    let kind = item.get("type").and_then(Value::as_str).unwrap_or("message");
    let call_id = || str_field(item, "call_id").unwrap_or_default().to_owned();
    match kind {
        "message" => {
            let role = str_field(item, "role").unwrap_or("user");
            let blocks = parse_content(item.get("content"), losses)?;
            match role {
                "system" | "developer" => {
                    for block in blocks {
                        match block {
                            ContentBlock::Text { text } => request.system.push(text),
                            _ => push_loss(losses, Loss::new(LossKind::SystemImage)),
                        }
                    }
                }
                "user" => {
                    if !blocks.is_empty() {
                        request
                            .items
                            .push(InputItem::Message { role: Role::User, content: blocks });
                    }
                }
                "assistant" => {
                    if !blocks.is_empty() {
                        request
                            .items
                            .push(InputItem::Message { role: Role::Assistant, content: blocks });
                    }
                }
                other => return Err(CoreError::Invalid(format!("不支持的消息角色: {other}"))),
            }
        }
        "function_call" => request.items.push(InputItem::FunctionCall {
            call_id: call_id(),
            name: str_field(item, "name").unwrap_or_default().to_owned(),
            arguments: str_field(item, "arguments").unwrap_or("").to_owned(),
        }),
        "function_call_output" => request.items.push(InputItem::FunctionCallResult {
            call_id: call_id(),
            name: None,
            output: parse_content(item.get("output"), losses)?,
            is_error: false,
            custom: false,
        }),
        "custom_tool_call" => request.items.push(InputItem::CustomToolCall {
            call_id: call_id(),
            name: str_field(item, "name").unwrap_or_default().to_owned(),
            input: str_field(item, "input").unwrap_or("").to_owned(),
        }),
        "custom_tool_call_output" => request.items.push(InputItem::FunctionCallResult {
            call_id: call_id(),
            name: None,
            output: parse_content(item.get("output"), losses)?,
            is_error: false,
            custom: true,
        }),
        "reasoning" => {
            let summary = summary_texts(item);
            // 只有信封形式的加密内容才能跨轮次还原；别的值当作没有状态。
            let opaque = str_field(item, "encrypted_content")
                .and_then(OpaqueState::decode)
                .filter(|state| matches!(state.payload, OpaquePayload::EncryptedReasoning { .. }));
            request.items.push(InputItem::Reasoning { summary, opaque });
        }
        "item_reference" => {
            return Err(CoreError::Invalid(
                "第一版不支持引用历史条目（item_reference），请在请求里带上完整的对话".into(),
            ));
        }
        kind if BUILTIN_HISTORY_ITEMS.contains(&kind) => {
            return Err(CoreError::Invalid(format!(
                "第一版不支持内置工具的历史记录跨协议（{kind}）"
            )));
        }
        other => return Err(CoreError::Invalid(format!("不支持的输入项类型: {other}"))),
    }
    Ok(())
}

/// 推理项的摘要文本：`summary` 数组或 `content` 里的 `reasoning_text`。
fn summary_texts(item: &Value) -> Vec<String> {
    let mut texts: Vec<String> = item
        .get("summary")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|part| str_field(part, "text"))
        .map(str::to_owned)
        .collect();
    texts.extend(
        item.get("content")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some("reasoning_text"))
            .filter_map(|part| str_field(part, "text"))
            .map(str::to_owned),
    );
    texts
}

/// 解析消息内容：字符串或部件数组。
fn parse_content(
    content: Option<&Value>,
    losses: &mut Vec<Loss>,
) -> Result<Vec<ContentBlock>, CoreError> {
    match content {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(text)) => Ok(vec![ContentBlock::text(text.clone())]),
        Some(Value::Array(parts)) => {
            let mut blocks = Vec::new();
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("input_text") | Some("output_text") | Some("summary_text") => {
                        if let Some(text) = str_field(part, "text") {
                            blocks.push(ContentBlock::text(text));
                        }
                    }
                    Some("input_image") => {
                        if let Some(url) = str_field(part, "image_url") {
                            blocks.push(ContentBlock::Image {
                                source: ImageSource::Url(url.to_owned()),
                            });
                        }
                    }
                    Some("input_file") => {
                        let file = &part["file"];
                        let source = str_field(&part["file"], "file_data")
                            .and_then(DocumentSource::parse_data_url)
                            .map(|source| match source {
                                DocumentSource::Base64 { media_type, data, .. } => {
                                    DocumentSource::Base64 {
                                        media_type,
                                        data,
                                        filename: str_field(part, "filename")
                                            .unwrap_or_default()
                                            .to_owned(),
                                    }
                                }
                                other => other,
                            })
                            .or_else(|| {
                                str_field(file, "file_url")
                                    .map(|url| DocumentSource::Url(url.to_owned()))
                            })
                            .or_else(|| {
                                str_field(file, "file_id")
                                    .map(|id| DocumentSource::FileId(id.to_owned()))
                            });
                        if let Some(source) = source {
                            blocks.push(ContentBlock::Document { source });
                        } else {
                            push_loss(
                                losses,
                                Loss::with_detail(LossKind::FileInput, "无法识别的文件引用"),
                            );
                        }
                    }
                    Some("refusal") => {
                        if let Some(text) = str_field(part, "refusal") {
                            blocks.push(ContentBlock::Refusal { text: text.to_owned() });
                        }
                    }
                    Some(other) => push_loss(
                        losses,
                        Loss::with_detail(LossKind::Other, format!("内容部件 {other}")),
                    ),
                    None => {}
                }
            }
            Ok(blocks)
        }
        Some(_) => Err(CoreError::Invalid("content 应为字符串或数组".into())),
    }
}

fn parse_tool_choice(value: Option<&Value>, losses: &mut Vec<Loss>) -> ToolChoice {
    match value {
        Some(Value::String(text)) => match text.as_str() {
            "none" => ToolChoice::None,
            "required" => ToolChoice::Required,
            _ => ToolChoice::Auto,
        },
        Some(Value::Object(_)) => match value.and_then(|v| v.get("type")).and_then(Value::as_str) {
            Some("none") => ToolChoice::None,
            Some("required") => ToolChoice::Required,
            Some("function") | Some("custom") => value
                .and_then(|v| str_field(v, "name"))
                .map(|name| ToolChoice::Named(name.to_owned()))
                .unwrap_or(ToolChoice::Auto),
            Some(other) => {
                push_loss(
                    losses,
                    Loss::with_detail(LossKind::Other, format!("tool_choice（{other}）")),
                );
                ToolChoice::Auto
            }
            None => ToolChoice::Auto,
        },
        _ => ToolChoice::Auto,
    }
}

fn parse_output(body: &Value, losses: &mut Vec<Loss>) -> OutputParams {
    if body.get("text").and_then(|text| text.get("verbosity")).is_some() {
        push_loss(losses, Loss::with_detail(LossKind::Other, "text.verbosity"));
    }
    if body.get("truncation").is_some_and(|value| value != "disabled") {
        push_loss(losses, Loss::with_detail(LossKind::Other, "truncation"));
    }
    let response_format = body.get("text").and_then(|text| text.get("format")).and_then(|format| {
        match format.get("type").and_then(Value::as_str) {
            Some("json_object") => Some(ResponseFormat::JsonObject),
            Some("json_schema") => Some(ResponseFormat::JsonSchema {
                name: str_field(format, "name").map(str::to_owned),
                description: str_field(format, "description").map(str::to_owned),
                schema: format.get("schema").cloned().unwrap_or_else(|| json!({})),
                strict: bool_field(format, "strict"),
            }),
            _ => None,
        }
    });
    OutputParams {
        max_tokens: uint_field(body, "max_output_tokens")
            .map(|value| value.min(u32::MAX as u64) as u32),
        temperature: float_field(body, "temperature"),
        top_p: float_field(body, "top_p"),
        stop: Vec::new(),
        presence_penalty: None,
        frequency_penalty: None,
        parallel_tool_calls: bool_field(body, "parallel_tool_calls"),
        response_format,
        seed: None,
    }
}

fn parse_reasoning(body: &Value) -> Option<ReasoningParams> {
    let reasoning = body.get("reasoning").and_then(Value::as_object)?;
    let mut params = ReasoningParams::default();
    if let Some(effort) = reasoning.get("effort").and_then(Value::as_str).and_then(Effort::parse) {
        params.effort = Some(effort);
    }
    if let Some(budget) = reasoning.get("max_output_tokens").and_then(Value::as_u64) {
        params.budget_tokens = Some(budget.min(u32::MAX as u64) as u32);
    }
    params.summary =
        reasoning.get("summary").and_then(Value::as_str).and_then(|summary| match summary {
            "auto" => Some(ReasoningSummary::Auto),
            "concise" => Some(ReasoningSummary::Concise),
            "detailed" => Some(ReasoningSummary::Detailed),
            _ => None,
        });
    (params != ReasoningParams::default()).then_some(params)
}

// ============================================================
// 上游侧：统一表示 → 请求
// ============================================================

/// 把统一表示写成发往 Responses 上游的请求体。
pub fn build_request(
    request: &ChatRequest,
    ctx: &UpstreamContext,
    losses: &mut Vec<Loss>,
) -> Result<Value, CoreError> {
    let mut items = request.items.clone();
    sanitize_tool_turns(&mut items, losses);

    let mut out = json!({
        "model": ctx.upstream_model,
        "input": input_items(&items, ctx, losses),
        "stream": request.stream,
        "store": false,
    });
    if !request.system.is_empty() {
        out["instructions"] = Value::String(request.system.join("\n\n"));
    }

    if !request.tools.is_empty() {
        let custom: HashSet<&str> = request
            .tools
            .iter()
            .filter_map(|tool| match tool {
                ToolDef::Custom { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        out["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|tool| match tool {
                    ToolDef::Function { name, description, parameters, strict } => {
                        let mut value = json!({ "type": "function", "name": name });
                        if let Some(description) = description {
                            value["description"] = Value::String(description.clone());
                        }
                        if let Some(parameters) = parameters {
                            value["parameters"] = parameters.clone();
                        }
                        if let Some(strict) = strict {
                            value["strict"] = Value::Bool(*strict);
                        }
                        value
                    }
                    ToolDef::Custom { name, description, format } => {
                        let mut value = json!({ "type": "custom", "name": name });
                        if let Some(description) = description {
                            value["description"] = Value::String(description.clone());
                        }
                        if let Some(format) = format {
                            value["format"] = format.clone();
                        }
                        value
                    }
                    // 内置工具原样发回原生支持它的 Responses 上游。
                    ToolDef::Builtin { raw, .. } => raw.clone(),
                })
                .collect(),
        );
        out["tool_choice"] = match &request.tool_choice {
            ToolChoice::Auto => json!("auto"),
            ToolChoice::None => json!("none"),
            ToolChoice::Required => json!("required"),
            ToolChoice::Named(name) if custom.contains(name.as_str()) => {
                json!({ "type": "custom", "name": name })
            }
            ToolChoice::Named(name) => json!({ "type": "function", "name": name }),
        };
    }

    if let Some(max_tokens) = request.output.max_tokens {
        out["max_output_tokens"] = json!(max_tokens);
    }
    if let Some(temperature) = request.output.temperature {
        out["temperature"] = json!(temperature);
    }
    if let Some(top_p) = request.output.top_p {
        out["top_p"] = json!(top_p);
    }
    if let Some(parallel) = request.output.parallel_tool_calls {
        out["parallel_tool_calls"] = json!(parallel);
    }
    if !request.output.stop.is_empty() {
        push_loss(losses, Loss::new(LossKind::StopSequence));
    }
    if request.output.presence_penalty.is_some() {
        push_loss(losses, Loss::with_detail(LossKind::SamplingParam, "presence_penalty"));
    }
    if request.output.frequency_penalty.is_some() {
        push_loss(losses, Loss::with_detail(LossKind::SamplingParam, "frequency_penalty"));
    }
    if request.output.seed.is_some() {
        push_loss(losses, Loss::with_detail(LossKind::SamplingParam, "seed"));
    }
    if let Some(format) = &request.output.response_format {
        out["text"] = json!({ "format": match format {
            ResponseFormat::Text => json!({ "type": "text" }),
            ResponseFormat::JsonObject => json!({ "type": "json_object" }),
            ResponseFormat::JsonSchema { name, description, schema, strict } => {
                let mut value = json!({
                    "type": "json_schema",
                    "name": name.clone().unwrap_or_else(|| "response".to_owned()),
                    "schema": schema,
                });
                if let Some(description) = description {
                    value["description"] = Value::String(description.clone());
                }
                if let Some(strict) = strict {
                    value["strict"] = Value::Bool(*strict);
                }
                value
            }
        } });
    }

    if let Some(reasoning) = request.reasoning.as_ref().filter(|reasoning| !reasoning.is_disabled())
    {
        let mut object = json!({});
        if let Some(effort) = reasoning.effective_effort() {
            object["effort"] = json!(effort.as_str());
        }
        let summary = reasoning.summary.unwrap_or(ReasoningSummary::Auto);
        object["summary"] = json!(match summary {
            ReasoningSummary::Auto => "auto",
            ReasoningSummary::Concise => "concise",
            ReasoningSummary::Detailed => "detailed",
        });
        // 要拿到加密内容才能在下一轮回放推理项。
        out["reasoning"] = object;
        out["include"] = json!(["reasoning.encrypted_content"]);
    }

    Ok(out)
}

fn document_part(source: &DocumentSource) -> Value {
    match source {
        DocumentSource::Base64 { filename, .. } => json!({
            "type": "input_file",
            "filename": filename,
            "file_data": source.to_data_url(),
        }),
        DocumentSource::Url(url) => json!({ "type": "input_file", "file_url": url }),
        DocumentSource::FileId(id) => json!({ "type": "input_file", "file_id": id }),
    }
}

fn input_items(items: &[InputItem], ctx: &UpstreamContext, losses: &mut Vec<Loss>) -> Vec<Value> {
    let mut out = Vec::new();
    for item in items {
        match item {
            InputItem::Message { role, content } => {
                let parts: Vec<Value> = content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Text { text } => Some(json!({
                            "type": if *role == Role::Assistant { "output_text" } else { "input_text" },
                            "text": text,
                        })),
                        ContentBlock::Refusal { text } if *role == Role::Assistant => {
                            Some(json!({ "type": "refusal", "refusal": text }))
                        }
                        ContentBlock::Image { source } => Some(json!({ "type": "input_image", "image_url": source.to_url() })),
                        ContentBlock::Document { source } => Some(document_part(source)),
                        ContentBlock::Thinking { opaque: Some(_), .. } | ContentBlock::RedactedThinking { .. } => {
                            push_loss(losses, Loss::new(LossKind::ReasoningState));
                            None
                        }
                        ContentBlock::Thinking { text, opaque: None } => {
                            if !text.is_empty() {
                                push_loss(losses, Loss::with_detail(LossKind::ReasoningState, "没有签名的思考文本"));
                            }
                            None
                        }
                        ContentBlock::Refusal { .. } => None,
                    })
                    .collect();
                if !parts.is_empty() {
                    out.push(json!({
                        "type": "message",
                        "role": match role {
                            Role::User => "user",
                            Role::Assistant => "assistant",
                            Role::System => "system",
                        },
                        "content": parts,
                    }));
                }
            }
            InputItem::FunctionCall { call_id, name, arguments } => out.push(json!({
                "type": "function_call",
                "call_id": call_id,
                "name": name,
                "arguments": arguments,
            })),
            InputItem::CustomToolCall { call_id, name, input } => out.push(json!({
                "type": "custom_tool_call",
                "call_id": call_id,
                "name": name,
                "input": input,
            })),
            InputItem::FunctionCallResult { call_id, output, custom, .. } => out.push(json!({
                "type": if *custom { "custom_tool_call_output" } else { "function_call_output" },
                "call_id": call_id,
                "output": plain_text_or_loss(output, losses),
            })),
            InputItem::Reasoning { summary, opaque } => {
                if let Some(state) = opaque {
                    match &state.payload {
                        OpaquePayload::EncryptedReasoning {
                            item_id,
                            encrypted_content,
                            summary: original,
                        } => {
                            if state.issued_by(ctx.vendor_id) {
                                let texts = if original.is_empty() { summary } else { original };
                                out.push(json!({
                                    "type": "reasoning",
                                    "id": item_id.clone().unwrap_or_else(|| new_id("rs")),
                                    "summary": texts.iter().map(|text| json!({ "type": "summary_text", "text": text })).collect::<Vec<_>>(),
                                    "encrypted_content": encrypted_content,
                                }));
                            } else {
                                push_loss(
                                    losses,
                                    Loss::with_detail(
                                        LossKind::ReasoningState,
                                        "换了厂商，推理项不回放",
                                    ),
                                );
                            }
                        }
                        _ => push_loss(losses, Loss::new(LossKind::ReasoningState)),
                    }
                }
            }
        }
    }
    out
}

// ============================================================
// 上游侧：响应 → 统一事件
// ============================================================

fn usage_of_response(response: &Value) -> Option<Usage> {
    let usage = response.get("usage")?;
    let input = uint_field(usage, "input_tokens")?;
    Some(Usage {
        input_tokens: input,
        output_tokens: uint_field(usage, "output_tokens").unwrap_or(0),
        cache_read_tokens: uint_field(&usage["input_tokens_details"], "cached_tokens").unwrap_or(0),
        cache_write_tokens: 0,
        reasoning_tokens: uint_field(&usage["output_tokens_details"], "reasoning_tokens")
            .unwrap_or(0),
    })
}

/// 统一用量 → Responses 的 `usage`。
pub fn usage_json(usage: &Usage) -> Value {
    json!({
        "input_tokens": usage.input_tokens,
        "input_tokens_details": { "cached_tokens": usage.cache_read_tokens },
        "output_tokens": usage.output_tokens,
        "output_tokens_details": { "reasoning_tokens": usage.reasoning_tokens },
        "total_tokens": usage.total(),
    })
}

fn reasoning_events(item: &Value, vendor_id: &str) -> Vec<StreamEvent> {
    let texts = summary_texts(item);
    let mut out: Vec<StreamEvent> =
        texts.iter().cloned().map(StreamEvent::ReasoningDelta).collect();
    if let Some(encrypted) = str_field(item, "encrypted_content").filter(|value| !value.is_empty())
    {
        out.push(StreamEvent::OpaqueState(OpaqueState::new(
            vendor_id,
            OpaquePayload::EncryptedReasoning {
                item_id: str_field(item, "id").map(str::to_owned),
                encrypted_content: encrypted.to_owned(),
                summary: texts,
            },
        )));
    }
    out
}

fn call_events(index: usize, item: &Value, custom: bool) -> Vec<StreamEvent> {
    let arguments = if custom {
        json!({ CUSTOM_INPUT_FIELD: str_field(item, "input").unwrap_or("") }).to_string()
    } else {
        str_field(item, "arguments").unwrap_or("").to_owned()
    };
    let mut out = vec![StreamEvent::ToolCallStarted {
        index,
        call_id: str_field(item, "call_id").unwrap_or_default().to_owned(),
        name: str_field(item, "name").unwrap_or_default().to_owned(),
    }];
    if !arguments.is_empty() {
        out.push(StreamEvent::ToolCallDelta { index, delta: arguments });
    }
    out.push(StreamEvent::ToolCallFinished { index });
    out
}

fn stop_of_response(response: &Value, calls: usize) -> StopReason {
    match response.get("status").and_then(Value::as_str) {
        Some("incomplete") => match response["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => StopReason::Length,
            Some("content_filter") => StopReason::ContentFilter,
            Some(other) => StopReason::Other(other.to_owned()),
            None => StopReason::Length,
        },
        _ if calls > 0 => StopReason::ToolCalls,
        _ => StopReason::Stop,
    }
}

fn upstream_error(response: &Value) -> ReadError {
    let error = response.get("error").unwrap_or(response);
    ReadError::UpstreamStreamError {
        kind: error
            .get("code")
            .or_else(|| error.get("type"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        message: str_field(error, "message").unwrap_or("上游返回错误").to_owned(),
        raw: response.clone(),
    }
}

/// 把上游的非流式响应对象解析成事件序列。
pub fn read_response(body: &Value, vendor_id: &str) -> Result<Vec<StreamEvent>, ReadError> {
    if matches!(body.get("status").and_then(Value::as_str), Some("failed") | Some("cancelled")) {
        return Err(upstream_error(body));
    }
    let mut out = Vec::new();
    let mut calls = 0;
    for item in body.get("output").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => {
                for part in
                    item.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
                {
                    match part.get("type").and_then(Value::as_str) {
                        Some("output_text") => {
                            if let Some(text) =
                                str_field(part, "text").filter(|text| !text.is_empty())
                            {
                                out.push(StreamEvent::TextDelta(text.to_owned()));
                            }
                        }
                        Some("refusal") => {
                            if let Some(text) =
                                str_field(part, "refusal").filter(|text| !text.is_empty())
                            {
                                out.push(StreamEvent::RefusalDelta(text.to_owned()));
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("reasoning") => out.extend(reasoning_events(item, vendor_id)),
            // 工具调用的序号从 0 连续编号，与输出项的下标无关。
            Some("function_call") => {
                out.extend(call_events(calls, item, false));
                calls += 1;
            }
            Some("custom_tool_call") => {
                out.extend(call_events(calls, item, true));
                calls += 1;
            }
            Some(kind) if BUILTIN_HISTORY_ITEMS.contains(&kind) => {
                return Err(ReadError::malformed(
                    Protocol::Responses,
                    format!("内置工具的调用无法跨协议（{kind}）"),
                ));
            }
            _ => {}
        }
    }
    if let Some(usage) = usage_of_response(body) {
        out.push(StreamEvent::Usage(usage));
    }
    out.push(StreamEvent::Finished { reason: stop_of_response(body, calls) });
    Ok(out)
}

#[derive(Debug, Default)]
struct CallProgress {
    custom: bool,
    arguments: String,
    /// 已经产生过参数增量。
    emitted: bool,
    finished: bool,
}

/// 上游 SSE 的读取器：把命名事件流解析成统一事件。
///
/// Responses 的 `output_index` 把推理项、消息项也计入，不连续；这里把它映射成
/// 从 0 开始的工具调用序号。
#[derive(Debug, Default)]
pub struct StreamReader {
    vendor_id: String,
    /// `output_index` → 工具调用序号。
    slots: Vec<Option<usize>>,
    calls: Vec<CallProgress>,
    reasoning_seen: HashSet<String>,
    finish: Option<StopReason>,
}

impl StreamReader {
    /// 新建读取器；`vendor_id` 用来封装推理状态信封的签发方。
    pub fn new(vendor_id: &str) -> Self {
        Self { vendor_id: vendor_id.to_owned(), ..Self::default() }
    }

    /// 取某个输出项的工具调用序号，没有就分配一个。
    fn slot(&mut self, output_index: usize) -> usize {
        while self.slots.len() <= output_index {
            self.slots.push(None);
        }
        if self.slots[output_index].is_none() {
            let next = self.calls.len();
            self.slots[output_index] = Some(next);
            self.calls.push(CallProgress::default());
        }
        self.slots[output_index].unwrap_or(0)
    }

    fn slot_of(&self, output_index: usize) -> Option<usize> {
        self.slots.get(output_index).copied().flatten()
    }

    /// 处理一个 SSE 事件。
    pub fn push(&mut self, event: &SseEvent) -> Result<Vec<StreamEvent>, ReadError> {
        let Some(value) = event.json() else {
            return Ok(Vec::new());
        };
        let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
        let item_index = uint_field(&value, "output_index").unwrap_or(0) as usize;
        let mut out = Vec::new();
        match kind {
            "response.output_text.delta" => {
                if let Some(delta) = str_field(&value, "delta").filter(|text| !text.is_empty()) {
                    out.push(StreamEvent::TextDelta(delta.to_owned()));
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                if let Some(delta) = str_field(&value, "delta").filter(|text| !text.is_empty()) {
                    out.push(StreamEvent::ReasoningDelta(delta.to_owned()));
                }
            }
            "response.refusal.delta" => {
                if let Some(delta) = str_field(&value, "delta").filter(|text| !text.is_empty()) {
                    out.push(StreamEvent::RefusalDelta(delta.to_owned()));
                }
            }
            "response.output_item.added" => {
                let item = &value["item"];
                match item.get("type").and_then(Value::as_str) {
                    Some("function_call") | Some("custom_tool_call") => {
                        let call = self.slot(item_index);
                        self.calls[call].custom = item["type"] == "custom_tool_call";
                        out.push(StreamEvent::ToolCallStarted {
                            index: call,
                            call_id: str_field(item, "call_id").unwrap_or_default().to_owned(),
                            name: str_field(item, "name").unwrap_or_default().to_owned(),
                        });
                    }
                    Some("reasoning") => out.extend(self.reasoning_state(item)),
                    _ => {}
                }
            }
            "response.function_call_arguments.delta" => {
                if let (Some(call), Some(delta)) = (
                    self.slot_of(item_index),
                    str_field(&value, "delta").filter(|text| !text.is_empty()),
                ) {
                    self.calls[call].arguments.push_str(delta);
                    self.calls[call].emitted = true;
                    out.push(StreamEvent::ToolCallDelta { index: call, delta: delta.to_owned() });
                }
            }
            "response.custom_tool_call_input.delta" => {
                // 原始文本先攒着，等 JSON 完整再按降级后的参数形式发出。
                if let (Some(call), Some(delta)) =
                    (self.slot_of(item_index), str_field(&value, "delta"))
                {
                    self.calls[call].arguments.push_str(delta);
                }
            }
            "response.function_call_arguments.done" | "response.custom_tool_call_input.done" => {
                let field = if kind.ends_with("arguments.done") { "arguments" } else { "input" };
                if let Some(call) = self.slot_of(item_index) {
                    self.complete_call(call, str_field(&value, field), &mut out);
                }
            }
            "response.output_item.done" => {
                let item = &value["item"];
                match item.get("type").and_then(Value::as_str) {
                    Some("function_call") | Some("custom_tool_call") => {
                        let field =
                            if item["type"] == "custom_tool_call" { "input" } else { "arguments" };
                        if let Some(call) = self.slot_of(item_index) {
                            self.complete_call(call, str_field(item, field), &mut out);
                        }
                    }
                    Some("reasoning") => out.extend(self.reasoning_state(item)),
                    _ => {}
                }
            }
            "response.completed" | "response.incomplete" => {
                let response = &value["response"];
                if let Some(usage) = usage_of_response(response) {
                    out.push(StreamEvent::Usage(usage));
                }
                self.finish = Some(stop_of_response(response, self.calls.len()));
            }
            "response.failed" | "response.error" => {
                return Err(upstream_error(if value.get("response").is_some() {
                    &value["response"]
                } else {
                    &value
                }))
            }
            _ => {}
        }
        Ok(out)
    }

    fn reasoning_state(&mut self, item: &Value) -> Vec<StreamEvent> {
        let Some(encrypted) =
            str_field(item, "encrypted_content").filter(|value| !value.is_empty())
        else {
            return Vec::new();
        };
        let id = str_field(item, "id").unwrap_or_default().to_owned();
        // added 与 done 两个时刻都会带上加密内容，只发一次。
        if !id.is_empty() && !self.reasoning_seen.insert(id.clone()) {
            return Vec::new();
        }
        vec![StreamEvent::OpaqueState(OpaqueState::new(
            &self.vendor_id,
            OpaquePayload::EncryptedReasoning {
                item_id: (!id.is_empty()).then_some(id),
                encrypted_content: encrypted.to_owned(),
                summary: summary_texts(item),
            },
        ))]
    }

    /// 工具调用参数发完：保证至少有一段参数增量，然后宣告结束。
    fn complete_call(&mut self, call: usize, final_text: Option<&str>, out: &mut Vec<StreamEvent>) {
        if let Some(final_text) = final_text {
            // 分片事件一次都没来过（非流式形状或上游省略了增量）时，整段参数作为一次增量。
            if !self.calls[call].emitted {
                let arguments = if self.calls[call].custom {
                    json!({ CUSTOM_INPUT_FIELD: final_text }).to_string()
                } else {
                    final_text.to_owned()
                };
                if !arguments.is_empty() {
                    self.calls[call].arguments = arguments.clone();
                    self.calls[call].emitted = true;
                    out.push(StreamEvent::ToolCallDelta { index: call, delta: arguments });
                }
            }
        }
        if !self.calls[call].finished {
            self.calls[call].finished = true;
            out.push(StreamEvent::ToolCallFinished { index: call });
        }
    }

    /// 流结束：补上未完成的工具调用和总的结束事件。
    pub fn finish(&mut self) -> Result<Vec<StreamEvent>, ReadError> {
        let mut out = Vec::new();
        for (index, call) in self.calls.iter().enumerate() {
            if !call.finished {
                out.push(StreamEvent::ToolCallFinished { index });
            }
        }
        let reason = self.finish.take().unwrap_or(if self.calls.is_empty() {
            StopReason::Stop
        } else {
            StopReason::ToolCalls
        });
        out.push(StreamEvent::Finished { reason });
        Ok(out)
    }
}

// ============================================================
// 客户端侧：统一事件 → 响应
// ============================================================

/// 输出里的一个项（推理、消息或工具调用）。
#[derive(Debug)]
enum Item {
    Reasoning {
        id: String,
        summary: String,
        encrypted: Option<String>,
        summary_open: bool,
    },
    Message {
        id: String,
        text: String,
        refusal: String,
        text_open: bool,
        refusal_open: bool,
        parts: usize,
    },
    Call {
        id: String,
        ir_index: usize,
        call_id: String,
        name: String,
        custom: bool,
        arguments: String,
        done: bool,
    },
}

pub use crate::protocol::common::WriterSettings;

fn item_value(item: &Item) -> Value {
    match item {
        Item::Reasoning { id, summary, encrypted, .. } => json!({
            "type": "reasoning",
            "id": id,
            "summary": if summary.is_empty() {
                json!([])
            } else {
                json!([{ "type": "summary_text", "text": summary }])
            },
            "encrypted_content": encrypted.clone().map(Value::String).unwrap_or(Value::Null),
        }),
        Item::Message { id, text, refusal, text_open, refusal_open, .. } => {
            let mut content = Vec::new();
            if !text.is_empty() || *text_open {
                content.push(json!({ "type": "output_text", "text": text, "annotations": [] }));
            }
            if !refusal.is_empty() || *refusal_open {
                content.push(json!({ "type": "refusal", "refusal": refusal }));
            }
            json!({
                "type": "message",
                "id": id,
                "status": "completed",
                "role": "assistant",
                "content": content,
            })
        }
        Item::Call { id, call_id, name, custom, arguments, done, .. } => {
            let status = if *done { "completed" } else { "in_progress" };
            if *custom {
                json!({
                    "type": "custom_tool_call",
                    "id": id,
                    "call_id": call_id,
                    "name": name,
                    "input": custom_input_of(arguments),
                    "status": status,
                })
            } else {
                json!({
                    "type": "function_call",
                    "id": id,
                    "call_id": call_id,
                    "name": name,
                    "arguments": arguments,
                    "status": status,
                })
            }
        }
    }
}

/// 把事件序列写成一个 `response` 对象。
pub fn write_response(events: &[StreamEvent], settings: &WriterSettings) -> Value {
    let mut writer = StreamWriter::new(settings);
    for event in events {
        let _ = writer.push(event);
    }
    writer.assemble()
}

/// 提交失败后发给客户端的错误帧（已开始流式输出时使用）。
pub fn error_frames(code: &str, message: &str) -> Vec<String> {
    let error = json!({ "type": "upstream_error", "code": code, "message": message });
    vec![format!(
        "event: error\ndata: {}\n\n",
        json!({
            "type": "error",
            "code": code,
            "message": message,
            "param": null,
            "sequence_number": 0,
            "error": error,
        })
    )]
}

/// 把统一事件写成 Responses 的命名事件流。
///
/// 状态模型：同一时刻只有一个"打开的项"。推理文本、正文、拒绝说明在同一个
/// 消息项里切换时只换内容部件；遇到另一种项（例如工具调用）就关闭当前项，
/// 之后的内容另起一项并占用新的 `output_index`。
#[derive(Debug)]
pub struct StreamWriter {
    settings: WriterSettings,
    id: String,
    created: u64,
    sequence: u64,
    started: bool,
    items: Vec<Item>,
    /// 打开的项在 `items` 里的下标。
    open: Option<usize>,
    finish: Option<StopReason>,
    usage: Usage,
}

impl StreamWriter {
    /// 新建写出器。
    pub fn new(settings: &WriterSettings) -> Self {
        Self {
            settings: settings.clone(),
            id: new_id("resp"),
            created: now_secs(),
            sequence: 0,
            started: false,
            items: Vec::new(),
            open: None,
            finish: None,
            usage: Usage::default(),
        }
    }

    fn is_custom(&self, name: &str) -> bool {
        self.settings.custom_tools.iter().any(|custom| custom == name)
    }

    fn event(&mut self, kind: &str, mut fields: Value) -> String {
        fields["type"] = json!(kind);
        fields["sequence_number"] = json!(self.sequence);
        self.sequence += 1;
        format!("event: {kind}\ndata: {fields}\n\n")
    }

    /// `response.created` / `response.completed` 这类携带整个响应对象的事件。
    fn response_event(&mut self, kind: &str, response: &Value) -> String {
        self.event(kind, json!({ "response": response }))
    }

    /// 当前的响应对象快照。
    fn response(&self, status: &str, reason: Option<&StopReason>) -> Value {
        json!({
            "id": self.id,
            "object": "response",
            "created_at": self.created,
            "status": status,
            "error": null,
            "incomplete_details": match reason {
                Some(StopReason::Length) => json!({ "reason": "max_output_tokens" }),
                Some(StopReason::ContentFilter) => json!({ "reason": "content_filter" }),
                _ => Value::Null,
            },
            "model": self.settings.model,
            "output": self.items.iter().map(item_value).collect::<Vec<_>>(),
            "parallel_tool_calls": true,
            "usage": if self.usage.is_empty() {
                Value::Null
            } else {
                usage_json(&self.usage)
            },
        })
    }

    fn open_is_reasoning(&self) -> bool {
        self.open.is_some_and(|index| matches!(self.items[index], Item::Reasoning { .. }))
    }

    /// 关闭打开的内容部件；推理项随摘要部件一起结束。
    fn close_part(&mut self, frames: &mut Vec<String>) {
        let Some(index) = self.open else {
            return;
        };
        match &mut self.items[index] {
            Item::Reasoning { id, summary, summary_open, .. } if *summary_open => {
                *summary_open = false;
                let (id, text) = (id.clone(), summary.clone());
                frames.push(self.event(
                    "response.reasoning_summary_text.done",
                    json!({ "item_id": id, "output_index": index, "summary_index": 0, "text": text }),
                ));
                frames.push(self.event(
                    "response.reasoning_summary_part.done",
                    json!({ "item_id": id, "output_index": index, "summary_index": 0, "part": { "type": "summary_text", "text": text } }),
                ));
                let item = item_value(&self.items[index]);
                frames.push(self.event(
                    "response.output_item.done",
                    json!({ "output_index": index, "item": item }),
                ));
                self.open = None;
            }
            Item::Message { id, text, text_open, .. } if *text_open => {
                *text_open = false;
                let (id, text) = (id.clone(), text.clone());
                frames.push(self.event(
                    "response.output_text.done",
                    json!({ "item_id": id, "output_index": index, "content_index": 0, "text": text }),
                ));
                frames.push(self.event(
                    "response.content_part.done",
                    json!({ "item_id": id, "output_index": index, "content_index": 0, "part": { "type": "output_text", "text": text, "annotations": [] } }),
                ));
            }
            Item::Message { id, refusal, refusal_open, parts, .. } if *refusal_open => {
                *refusal_open = false;
                let (id, refusal, content_index) = (id.clone(), refusal.clone(), *parts - 1);
                frames.push(self.event(
                    "response.refusal.done",
                    json!({ "item_id": id, "output_index": index, "content_index": content_index, "refusal": refusal }),
                ));
                frames.push(self.event(
                    "response.content_part.done",
                    json!({ "item_id": id, "output_index": index, "content_index": content_index, "part": { "type": "refusal", "refusal": refusal } }),
                ));
            }
            _ => {}
        }
    }

    /// 关闭打开的项：部件、消息项都以 `output_item.done` 结束。
    fn close_open(&mut self, frames: &mut Vec<String>) {
        self.close_part(frames);
        let Some(index) = self.open else {
            return;
        };
        if matches!(self.items[index], Item::Message { .. }) {
            let item = item_value(&self.items[index]);
            frames.push(self.event(
                "response.output_item.done",
                json!({ "output_index": index, "item": item }),
            ));
        }
        self.open = None;
    }

    /// 确保有一个摘要部件打开的推理项，返回它的下标。
    fn ensure_reasoning(&mut self, frames: &mut Vec<String>) -> usize {
        if self.open_is_reasoning() {
            return self.open.unwrap_or(0);
        }
        self.close_open(frames);
        self.items.push(Item::Reasoning {
            id: new_id("rs"),
            summary: String::new(),
            encrypted: None,
            summary_open: true,
        });
        let index = self.items.len() - 1;
        let item = item_value(&self.items[index]);
        let id = match &self.items[index] {
            Item::Reasoning { id, .. } => id.clone(),
            _ => unreachable!("刚推入的是推理项"),
        };
        frames.push(
            self.event(
                "response.output_item.added",
                json!({ "output_index": index, "item": item }),
            ),
        );
        frames.push(self.event(
            "response.reasoning_summary_part.added",
            json!({ "item_id": id, "output_index": index, "summary_index": 0, "part": { "type": "summary_text", "text": "" } }),
        ));
        self.open = Some(index);
        index
    }

    /// 确保消息项的正文部件打开，返回消息项的下标。
    fn ensure_text(&mut self, frames: &mut Vec<String>) -> usize {
        if let Some(index) = self.open {
            if let Item::Message { text_open, .. } = &self.items[index] {
                if *text_open {
                    return index;
                }
            }
        }
        self.close_open(frames);
        self.items.push(Item::Message {
            id: new_id("msg"),
            text: String::new(),
            refusal: String::new(),
            text_open: true,
            refusal_open: false,
            parts: 1,
        });
        let index = self.items.len() - 1;
        let item = item_value(&self.items[index]);
        let id = match &self.items[index] {
            Item::Message { id, .. } => id.clone(),
            _ => unreachable!("刚推入的是消息项"),
        };
        frames.push(
            self.event(
                "response.output_item.added",
                json!({ "output_index": index, "item": item }),
            ),
        );
        frames.push(self.event(
            "response.content_part.added",
            json!({ "item_id": id, "output_index": index, "content_index": 0, "part": { "type": "output_text", "text": "", "annotations": [] } }),
        ));
        self.open = Some(index);
        index
    }

    /// 确保消息项的拒绝部件打开；正文部件若打开则先关闭。返回消息项的下标。
    fn ensure_refusal(&mut self, frames: &mut Vec<String>) -> usize {
        let mut fresh = true;
        if let Some(index) = self.open {
            if let Item::Message { refusal_open, text_open, .. } = &self.items[index] {
                if *refusal_open {
                    return index;
                }
                fresh = false;
                if *text_open {
                    self.close_part(frames);
                }
            }
        }
        if fresh {
            self.close_open(frames);
            self.items.push(Item::Message {
                id: new_id("msg"),
                text: String::new(),
                refusal: String::new(),
                text_open: false,
                refusal_open: true,
                parts: 1,
            });
            self.open = Some(self.items.len() - 1);
        } else if let Some(index) = self.open {
            if let Item::Message { refusal_open, parts, .. } = &mut self.items[index] {
                *refusal_open = true;
                *parts += 1;
            }
        }
        let index = self.open.unwrap_or(0);
        let item = item_value(&self.items[index]);
        let (id, content_index) = match &self.items[index] {
            Item::Message { id, parts, .. } => (id.clone(), parts - 1),
            _ => unreachable!("打开的是消息项"),
        };
        if fresh {
            frames.push(self.event(
                "response.output_item.added",
                json!({ "output_index": index, "item": item }),
            ));
        }
        frames.push(self.event(
            "response.content_part.added",
            json!({ "item_id": id, "output_index": index, "content_index": content_index, "part": { "type": "refusal", "refusal": "" } }),
        ));
        index
    }

    fn call_position(&self, ir_index: usize) -> Option<usize> {
        self.items.iter().position(|item| {
            matches!(
                item,
                Item::Call {
                    ir_index: candidate,
                    ..
                } if *candidate == ir_index
            )
        })
    }

    /// 写出一个事件，返回要发给客户端的 SSE 帧。
    pub fn push(&mut self, event: &StreamEvent) -> Vec<String> {
        let mut frames = Vec::new();
        // 第一个实质事件到达时才开始发生命周期事件。
        if !self.started && event.is_substantive() {
            self.started = true;
            let in_progress = self.response("in_progress", None);
            frames.push(self.response_event("response.created", &in_progress));
            frames.push(self.response_event("response.in_progress", &in_progress));
        }
        match event {
            StreamEvent::Started | StreamEvent::Ping => {}
            StreamEvent::Usage(usage) => self.usage.absorb(usage),
            StreamEvent::Finished { reason } => self.finish = Some(reason.clone()),
            StreamEvent::ReasoningDelta(text) => {
                let index = self.ensure_reasoning(&mut frames);
                let id = match &mut self.items[index] {
                    Item::Reasoning { id, summary, .. } => {
                        summary.push_str(text);
                        id.clone()
                    }
                    _ => unreachable!("ensure_reasoning 保证是推理项"),
                };
                frames.push(self.event(
                    "response.reasoning_summary_text.delta",
                    json!({ "item_id": id, "output_index": index, "summary_index": 0, "delta": text }),
                ));
            }
            StreamEvent::OpaqueState(state) => {
                if let OpaquePayload::EncryptedReasoning { item_id, .. } = &state.payload {
                    let index = self.ensure_reasoning(&mut frames);
                    if let Item::Reasoning { id, encrypted, .. } = &mut self.items[index] {
                        // 客户端只拿得到信封，不暴露厂商的原始加密内容。
                        *encrypted = Some(state.encode());
                        if let Some(original) = item_id {
                            *id = original.clone();
                        }
                    }
                }
            }
            StreamEvent::TextDelta(text) => {
                let index = self.ensure_text(&mut frames);
                let id = match &mut self.items[index] {
                    Item::Message { id, text: buffer, .. } => {
                        buffer.push_str(text);
                        id.clone()
                    }
                    _ => unreachable!("ensure_text 保证是消息项"),
                };
                frames.push(self.event(
                    "response.output_text.delta",
                    json!({ "item_id": id, "output_index": index, "content_index": 0, "delta": text }),
                ));
            }
            StreamEvent::RefusalDelta(text) => {
                let index = self.ensure_refusal(&mut frames);
                let (id, content_index) = match &mut self.items[index] {
                    Item::Message { id, refusal, parts, .. } => {
                        refusal.push_str(text);
                        (id.clone(), *parts - 1)
                    }
                    _ => unreachable!("ensure_refusal 保证是消息项"),
                };
                frames.push(self.event(
                    "response.refusal.delta",
                    json!({ "item_id": id, "output_index": index, "content_index": content_index, "delta": text }),
                ));
            }
            StreamEvent::ToolCallStarted { index, call_id, name } => {
                self.close_open(&mut frames);
                self.items.push(Item::Call {
                    id: if self.is_custom(name) { new_id("ctc") } else { new_id("fc") },
                    ir_index: *index,
                    call_id: call_id.clone(),
                    name: name.clone(),
                    custom: self.is_custom(name),
                    arguments: String::new(),
                    done: false,
                });
                let position = self.items.len() - 1;
                let item = item_value(&self.items[position]);
                frames.push(self.event(
                    "response.output_item.added",
                    json!({ "output_index": position, "item": item }),
                ));
            }
            StreamEvent::ToolCallDelta { index, delta } => {
                if let Some(position) = self.call_position(*index) {
                    let (custom, id) = match &self.items[position] {
                        Item::Call { custom, id, .. } => (*custom, id.clone()),
                        _ => unreachable!("call_position 只命中调用项"),
                    };
                    // 自由文本工具的参数增量是 JSON 片段，攒到结束时一次还原成原始文本。
                    if !custom {
                        if let Item::Call { arguments, .. } = &mut self.items[position] {
                            arguments.push_str(delta);
                        }
                        frames.push(self.event(
                            "response.function_call_arguments.delta",
                            json!({ "item_id": id, "output_index": position, "delta": delta }),
                        ));
                    } else if let Item::Call { arguments, .. } = &mut self.items[position] {
                        arguments.push_str(delta);
                    }
                }
            }
            StreamEvent::ToolCallFinished { index } => self.finish_call(*index, &mut frames),
        }
        frames
    }

    fn finish_call(&mut self, ir_index: usize, frames: &mut Vec<String>) {
        let Some(position) = self.call_position(ir_index) else {
            return;
        };
        let (done, custom, id) = match &self.items[position] {
            Item::Call { done, custom, id, .. } => (*done, *custom, id.clone()),
            _ => unreachable!(),
        };
        if done {
            return;
        }
        let arguments = match &mut self.items[position] {
            Item::Call { arguments, done, .. } => {
                *done = true;
                arguments.clone()
            }
            _ => unreachable!(),
        };
        if custom {
            let raw = custom_input_of(&arguments);
            if !raw.is_empty() {
                frames.push(self.event(
                    "response.custom_tool_call_input.delta",
                    json!({ "item_id": id, "output_index": position, "delta": raw }),
                ));
            }
            frames.push(self.event(
                "response.custom_tool_call_input.done",
                json!({ "item_id": id, "output_index": position, "input": raw }),
            ));
        } else {
            frames.push(self.event(
                "response.function_call_arguments.done",
                json!({ "item_id": id, "output_index": position, "arguments": arguments }),
            ));
        }
        let item = item_value(&self.items[position]);
        frames.push(
            self.event(
                "response.output_item.done",
                json!({ "output_index": position, "item": item }),
            ),
        );
    }

    /// 流结束：关闭打开的项，发出 `response.completed` 或 `response.incomplete`。
    pub fn finish(&mut self) -> Vec<String> {
        let mut frames = Vec::new();
        if !self.started {
            self.started = true;
            let in_progress = self.response("in_progress", None);
            frames.push(self.response_event("response.created", &in_progress));
            frames.push(self.response_event("response.in_progress", &in_progress));
        }
        self.close_open(&mut frames);
        for item in &mut self.items {
            if let Item::Call { done, .. } = item {
                *done = true;
            }
        }
        let has_calls = self.items.iter().any(|item| matches!(item, Item::Call { .. }));
        let reason = self.finish.clone().unwrap_or(if has_calls {
            StopReason::ToolCalls
        } else {
            StopReason::Stop
        });
        let (kind, status) = match reason {
            StopReason::Length | StopReason::ContentFilter => ("response.incomplete", "incomplete"),
            _ => ("response.completed", "completed"),
        };
        let response = self.response(status, Some(&reason));
        frames.push(self.response_event(kind, &response));
        frames
    }

    /// 不出帧，只把事件折叠成最终的 `response` 对象（非流式响应）。
    pub fn assemble(&mut self) -> Value {
        let _ = self.finish();
        let has_calls = self.items.iter().any(|item| matches!(item, Item::Call { .. }));
        let reason = self.finish.clone().unwrap_or(if has_calls {
            StopReason::ToolCalls
        } else {
            StopReason::Stop
        });
        let status = match reason {
            StopReason::Length | StopReason::ContentFilter => "incomplete",
            _ => "completed",
        };
        self.response(status, Some(&reason))
    }
}

#[cfg(test)]
#[path = "responses_tests.rs"]
mod tests;
