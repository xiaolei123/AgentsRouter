//! 统一请求：对话项、内容块、工具定义与工具选择。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::opaque::OpaqueState;
use super::{OutputParams, ReasoningParams};

/// 消息角色。工具结果不是一种角色，而是 [`InputItem::FunctionCallResult`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// 系统提示词。
    System,
    /// 用户。
    User,
    /// 助手。
    Assistant,
}

/// 图片来源：地址或内联数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSource {
    /// 通过 URL 引用；如果是 data URL 会保留原样。
    Url(String),
    /// base64 编码的内联数据，`media_type` 形如 `image/png`。
    Base64 { media_type: String, data: String },
}

impl ImageSource {
    /// 拆开 data URL，得到媒体类型与 base64 数据；其他地址返回 `None`。
    fn split_data_url(url: &str) -> Option<(&str, &str)> {
        let rest = url.strip_prefix("data:")?;
        let (media_type, data) = rest.split_once(',')?;
        // 忽略 `;base64` 之外的参数，但要求确实是 base64。
        let base64 = media_type.split(';').any(|part| part.eq_ignore_ascii_case("base64"));
        if !base64 || media_type.is_empty() {
            return None;
        }
        Some((media_type.split(';').next().unwrap_or_default(), data))
    }

    /// 从 data URL 解析出内联图片；其他地址返回 `None`。
    pub fn parse_data_url(url: &str) -> Option<Self> {
        let (media_type, data) = Self::split_data_url(url)?;
        Some(Self::Base64 { media_type: media_type.to_owned(), data: data.to_owned() })
    }

    /// 统一成 URL 写法：内联数据转成 data URL。
    pub fn to_url(&self) -> String {
        match self {
            Self::Url(url) => url.clone(),
            Self::Base64 { media_type, data } => format!("data:{media_type};base64,{data}"),
        }
    }

    /// 媒体类型：内联数据与 data URL 取自自身；其他地址按扩展名猜测，猜不出时按 PNG 处理。
    pub fn media_type(&self) -> String {
        match self {
            Self::Url(url) => {
                if let Some(Self::Base64 { media_type, .. }) = Self::parse_data_url(url) {
                    return media_type;
                }
                let path = url.split(['?', '#']).next().unwrap_or(url);
                let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                match ext.as_str() {
                    "jpg" | "jpeg" => "image/jpeg",
                    "gif" => "image/gif",
                    "webp" => "image/webp",
                    _ => "image/png",
                }
                .to_owned()
            }
            Self::Base64 { media_type, .. } => media_type.clone(),
        }
    }

    /// 内联数据与媒体类型；URL 形式且不是 data URL 时返回 `None`。
    pub fn inline(&self) -> Option<(&str, &str)> {
        match self {
            Self::Url(url) => Self::split_data_url(url),
            Self::Base64 { media_type, data } => Some((media_type.as_str(), data.as_str())),
        }
    }
}

/// 文档来源（主要是 PDF）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentSource {
    /// 通过 URL 引用。
    Url(String),
    /// base64 编码的内联数据。
    Base64 { media_type: String, data: String, filename: String },
    /// 厂商侧的文件 id，只在原厂商处有意义。
    FileId(String),
}

impl DocumentSource {
    /// 从 data URL 解析出内联文档；其他地址返回 `None`。
    pub fn parse_data_url(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("data:")?;
        let (media_type, data) = rest.split_once(',')?;
        let base64 = media_type.split(';').any(|part| part.eq_ignore_ascii_case("base64"));
        if !base64 || media_type.is_empty() {
            return None;
        }
        Some(Self::Base64 {
            media_type: media_type.split(';').next().unwrap_or_default().to_owned(),
            data: data.to_owned(),
            filename: String::new(),
        })
    }

    /// 内联数据写成 data URL；地址与文件 id 原样返回 `None`。
    pub fn to_data_url(&self) -> Option<String> {
        match self {
            Self::Base64 { media_type, data, .. } => {
                Some(format!("data:{media_type};base64,{data}"))
            }
            Self::Url(_) | Self::FileId(_) => None,
        }
    }
}

/// 对话内容里的一个块。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentBlock {
    /// 文本。
    Text { text: String },
    /// 图片。
    Image { source: ImageSource },
    /// 文档。
    Document { source: DocumentSource },
    /// 模型的推理文本；`opaque` 是厂商签发的推理状态，跨厂商时不转发。
    Thinking { text: String, opaque: Option<OpaqueState> },
    /// 厂商加密的推理块，没有可见文本。
    RedactedThinking { opaque: OpaqueState },
    /// 模型拒绝回答时给出的说明。
    Refusal { text: String },
}

impl ContentBlock {
    /// 构造一个文本块。
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// 取出文本；非文本块返回 `None`。
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text { text } => Some(text),
            Self::Thinking { text, .. } => Some(text),
            Self::Refusal { text } => Some(text),
            Self::Image { .. } | Self::Document { .. } | Self::RedactedThinking { .. } => None,
        }
    }

    /// 是否携带推理状态。
    pub fn opaque(&self) -> Option<&OpaqueState> {
        match self {
            Self::Thinking { opaque, .. } => opaque.as_ref(),
            Self::RedactedThinking { opaque } => Some(opaque),
            Self::Text { .. }
            | Self::Image { .. }
            | Self::Document { .. }
            | Self::Refusal { .. } => None,
        }
    }
}

/// 把一组内容块里的文本按顺序拼接（用于只接受字符串的协议）。
pub fn plain_text(blocks: &[ContentBlock]) -> String {
    let mut out = String::new();
    for block in blocks {
        if let Some(text) = block.as_text() {
            out.push_str(text);
        }
    }
    out
}

/// 对话中的一项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputItem {
    /// 一条消息。
    Message { role: Role, content: Vec<ContentBlock> },
    /// 助手发起的 function 调用；`arguments` 是 JSON 字符串。
    FunctionCall { call_id: String, name: String, arguments: String },
    /// 工具执行结果；`name` 在客户端给出时保留，供只认名字的协议使用。
    FunctionCallResult {
        call_id: String,
        name: Option<String>,
        output: Vec<ContentBlock>,
        is_error: bool,
        /// 对应的是自由文本工具的调用（Responses 的 `custom_tool_call_output`）。
        custom: bool,
    },
    /// 助手对自由文本工具（Responses 的 `custom` 工具）的调用，`input` 是原始文本。
    CustomToolCall { call_id: String, name: String, input: String },
    /// 厂商的推理项；`summary` 是可见的摘要文本。
    Reasoning { summary: Vec<String>, opaque: Option<OpaqueState> },
}

impl InputItem {
    /// 构造一条纯文本消息。
    pub fn message(role: Role, text: impl Into<String>) -> Self {
        Self::Message { role, content: vec![ContentBlock::text(text)] }
    }

    /// 构造一条内容为字符串的工具结果。
    pub fn tool_result(
        call_id: impl Into<String>,
        output: impl Into<String>,
        is_error: bool,
    ) -> Self {
        Self::FunctionCallResult {
            call_id: call_id.into(),
            name: None,
            output: vec![ContentBlock::text(output)],
            is_error,
            custom: false,
        }
    }
}

/// 工具定义。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolDef {
    /// 普通的 function 工具。
    Function {
        name: String,
        description: Option<String>,
        parameters: Option<Value>,
        strict: Option<bool>,
    },
    /// 自由文本工具（Responses 的 `custom` 类型，如 `apply_patch`），`format` 是原始的格式定义。
    Custom { name: String, description: Option<String>, format: Option<Value> },
    /// 厂商内置工具（如 `web_search`），`raw` 是原始定义；只能原样发回支持它的协议。
    Builtin { kind: String, raw: Value },
}

impl ToolDef {
    /// 工具名；内置工具没有名字。
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Function { name, .. } | Self::Custom { name, .. } => Some(name),
            Self::Builtin { .. } => None,
        }
    }

    /// 是否为内置工具。
    pub fn is_builtin(&self) -> bool {
        matches!(self, Self::Builtin { .. })
    }
}

/// 工具选择。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolChoice {
    /// 由模型决定。
    Auto,
    /// 禁止调用工具。
    None,
    /// 必须调用至少一个工具。
    Required,
    /// 指定工具名。
    Named(String),
}

/// 统一请求。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    /// 客户端请求的公开模型名（别名或 `厂商/模型`）。
    pub model: String,
    /// 系统提示词，按原始顺序分段。
    pub system: Vec<String>,
    /// 对话项。
    pub items: Vec<InputItem>,
    /// 工具定义。
    pub tools: Vec<ToolDef>,
    /// 工具选择。
    pub tool_choice: ToolChoice,
    /// 输出参数。
    pub output: OutputParams,
    /// 推理控制；`None` 表示客户端没有提。
    pub reasoning: Option<ReasoningParams>,
    /// 是否流式。
    pub stream: bool,
}

impl ChatRequest {
    /// 只带模型名的空请求。
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            system: Vec::new(),
            items: Vec::new(),
            tools: Vec::new(),
            tool_choice: ToolChoice::Auto,
            output: OutputParams::default(),
            reasoning: None,
            stream: false,
        }
    }

    /// 是否包含只能原样发回的内置工具。
    pub fn has_builtin_tools(&self) -> bool {
        self.tools.iter().any(ToolDef::is_builtin)
    }

    /// 以纯文本对话项的顺序给出 `call_id`，用于判断工具回合是否完整。
    pub fn call_ids(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter_map(|item| match item {
            InputItem::FunctionCall { call_id, .. } | InputItem::CustomToolCall { call_id, .. } => {
                Some(call_id.as_str())
            }
            InputItem::Message { .. }
            | InputItem::FunctionCallResult { .. }
            | InputItem::Reasoning { .. } => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_url_roundtrip() {
        let source =
            ImageSource::parse_data_url("data:image/png;base64,AAAA").expect("应是 data URL");
        assert_eq!(
            source,
            ImageSource::Base64 { media_type: "image/png".to_owned(), data: "AAAA".to_owned() }
        );
        assert_eq!(source.to_url(), "data:image/png;base64,AAAA");
        assert_eq!(source.media_type(), "image/png");
        assert!(ImageSource::parse_data_url("https://example.com/a.png").is_none());
    }

    #[test]
    fn url_media_type_guess() {
        let source = ImageSource::Url("https://example.com/a.JPEG?x=1#f".to_owned());
        assert_eq!(source.media_type(), "image/jpeg");
        assert!(source.inline().is_none());
    }

    #[test]
    fn plain_text_skips_non_text() {
        let blocks = vec![
            ContentBlock::text("你好"),
            ContentBlock::Image { source: ImageSource::Url("https://x/y.png".to_owned()) },
            ContentBlock::text("，世界"),
        ];
        assert_eq!(plain_text(&blocks), "你好，世界");
    }

    #[test]
    fn request_json_roundtrip() {
        let request = ChatRequest {
            system: vec!["系统".to_owned()],
            items: vec![
                InputItem::message(Role::User, "问题"),
                InputItem::FunctionCall {
                    call_id: "call_1".to_owned(),
                    name: "lookup".to_owned(),
                    arguments: "{\"q\":1}".to_owned(),
                },
                InputItem::tool_result("call_1", "结果", false),
            ],
            tools: vec![ToolDef::Function {
                name: "lookup".to_owned(),
                description: None,
                parameters: Some(serde_json::json!({"type": "object"})),
                strict: None,
            }],
            tool_choice: ToolChoice::Named("lookup".to_owned()),
            ..ChatRequest::new("vendor-a/model-x")
        };
        let json = serde_json::to_string(&request).expect("序列化");
        let back: ChatRequest = serde_json::from_str(&json).expect("反序列化");
        assert_eq!(back, request);
        assert!(!back.has_builtin_tools());
        assert_eq!(back.call_ids().collect::<Vec<_>>(), vec!["call_1"]);
    }
}
