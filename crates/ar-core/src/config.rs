//! 配置领域类型与校验：厂商、端点、代理、超时、方言开关、模型覆盖、别名与设置。
//!
//! 校验函数只做纯计算，不碰存储与网络，方便在保存前、加载后、界面输入时复用。

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::protocol::common::ReasoningStyle;
use crate::protocol::Protocol;
use crate::CoreError;

/// 默认监听地址：仅本机回环。
pub const DEFAULT_LISTEN_HOST: &str = "127.0.0.1";
/// 默认监听端口。
pub const DEFAULT_LISTEN_PORT: u16 = 7788;
/// 尝试次数上限的默认值。
pub const DEFAULT_MAX_ATTEMPTS: u32 = 4;
/// 出口访问密钥的前缀。
pub const ACCESS_KEY_PREFIX: &str = "sk-ar-";
/// 首字节超时默认值（毫秒）。
pub const DEFAULT_FIRST_BYTE_TIMEOUT_MS: u64 = 90_000;
/// 空闲超时默认值（毫秒）。
pub const DEFAULT_IDLE_TIMEOUT_MS: u64 = 300_000;
/// 连接超时固定值（毫秒）。
pub const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 10_000;

// ============================================================
// 厂商
// ============================================================

/// 厂商的一个协议端点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    /// 该端点讲的协议。
    pub protocol: Protocol,
    /// 规范化后的接口地址（已补 `/v1` 或按 `#` 原样保留）。
    pub base_url: String,
}

/// 代理设置。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProxyConfig {
    /// 跟随系统代理设置。
    #[default]
    System,
    /// 直连，不走任何代理。
    Direct,
    /// 自定义代理地址（http、https、socks5、socks5h，可带用户名密码）。
    Custom {
        /// 代理地址，例如 `socks5h://user:pass@127.0.0.1:1080`。
        url: String,
    },
}

/// 某厂商的超时设置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeouts {
    /// 首字节超时（毫秒）。
    pub first_byte_ms: u64,
    /// 空闲超时（毫秒），只对流式有意义。
    pub idle_ms: u64,
    /// 总超时（毫秒）；`None` 表示不限制。
    pub total_ms: Option<u64>,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            first_byte_ms: DEFAULT_FIRST_BYTE_TIMEOUT_MS,
            idle_ms: DEFAULT_IDLE_TIMEOUT_MS,
            total_ms: None,
        }
    }
}

/// 厂商方言开关：同一协议下不同厂商的写法差异。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quirks {
    /// 推理参数的写法；`None` 表示用协议默认风格。
    #[serde(default)]
    pub reasoning_style: Option<ReasoningStyle>,
    /// Chat：系统提示词改用 `developer` 角色。
    #[serde(default)]
    pub developer_role: bool,
    /// Chat：流式请求附带 `stream_options.include_usage`。
    #[serde(default = "default_true")]
    pub stream_options: bool,
    /// Chat：回放没有签名的推理文本（`reasoning_content`）。
    #[serde(default)]
    pub echo_reasoning_content: bool,
    /// Messages：用 `Authorization: Bearer` 而不是 `x-api-key` 传递密钥
    /// （不少兼容端点只认前者）。
    #[serde(default)]
    pub bearer_auth: bool,
    /// 模型列表路径的覆盖（例如某些兼容端点不是 `/models`）；`None` 用 `/models`。
    #[serde(default)]
    pub models_path: Option<String>,
    /// 追加到每个上游请求的请求头。
    #[serde(default)]
    pub extra_headers: BTreeMap<String, String>,
    /// 上游请求 ID 的提取规则，按协议标识（`chat_completions`、`responses`、`messages`）
    /// 映射到字段路径列表（按优先级）。路径写法：`header:<头名>`、`body:<JSON 路径>`、
    /// `sse:<JSON 路径>`；为空表示自动识别。
    #[serde(default)]
    pub request_id_rules: BTreeMap<String, Vec<String>>,
}

fn default_true() -> bool {
    true
}

impl Default for Quirks {
    fn default() -> Self {
        Self {
            reasoning_style: None,
            developer_role: false,
            stream_options: true,
            echo_reasoning_content: false,
            bearer_auth: false,
            models_path: None,
            extra_headers: BTreeMap::new(),
            request_id_rules: BTreeMap::new(),
        }
    }
}

/// 一个厂商实例。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vendor {
    /// 内部 id，创建时生成，之后不变。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 来自哪个预置；自定义厂商为 `None`。
    #[serde(default)]
    pub preset_id: Option<String>,
    /// 是否启用。停用后退出路由与模型列表。
    pub enabled: bool,
    /// 优先级，数值越小越优先。
    pub priority: i64,
    /// 厂商密钥（明文保存，界面默认掩码显示）。
    pub api_key: String,
    /// 各协议端点，至少一个。
    pub endpoints: Vec<Endpoint>,
    /// 代理设置。
    #[serde(default)]
    pub proxy: ProxyConfig,
    /// 超时设置。
    #[serde(default)]
    pub timeouts: Timeouts,
    /// 方言开关。
    #[serde(default)]
    pub quirks: Quirks,
    /// 在 models.dev 中对应的 provider id，用于补全模型能力。
    #[serde(default)]
    pub models_dev_provider: Option<String>,
}

impl fmt::Debug for Vendor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vendor")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("preset_id", &self.preset_id)
            .field("enabled", &self.enabled)
            .field("priority", &self.priority)
            .field("api_key", &mask_key(&self.api_key))
            .field("endpoints", &self.endpoints)
            .field("proxy", &self.proxy)
            .field("timeouts", &self.timeouts)
            .field("quirks", &self.quirks)
            .field("models_dev_provider", &self.models_dev_provider)
            .finish()
    }
}

impl Vendor {
    /// 新建一个空厂商（未保存），id 自动生成。
    pub fn new(name: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            id: new_vendor_id(),
            name: name.into(),
            preset_id: None,
            enabled: true,
            priority: 0,
            api_key: api_key.into(),
            endpoints: Vec::new(),
            proxy: ProxyConfig::System,
            timeouts: Timeouts::default(),
            quirks: Quirks::default(),
            models_dev_provider: None,
        }
    }

    /// 某个协议的端点地址（已规范化）；没有该协议端点时为 `None`。
    pub fn base_url(&self, protocol: Protocol) -> Option<&str> {
        self.endpoints
            .iter()
            .find(|endpoint| endpoint.protocol == protocol)
            .map(|endpoint| endpoint.base_url.as_str())
    }

    /// 某协议端点的完整地址：`{base}/{相对路径}`。
    pub fn endpoint_url(&self, protocol: Protocol) -> Option<String> {
        self.base_url(protocol).map(|base| upstream_url(base, protocol))
    }

    /// 密钥的掩码显示（只露末 4 位）。
    pub fn masked_key(&self) -> String {
        mask_key(&self.api_key)
    }
}

/// 生成一个新的厂商 id。
pub fn new_vendor_id() -> String {
    format!("v_{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// 把密钥掩码成只露末 4 位。
pub fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 4 {
        return "****".to_owned();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("****{tail}")
}

/// 规范化接口地址。
///
/// - 必须以 `http://` 或 `https://` 开头。
/// - 以 `#` 结尾表示原样使用：不追加 `/v1`，返回的规范化地址**保留末尾 `#`**
///   作为标记，保证对规范化结果再次规范化不会误加 `/v1`（预置与已保存厂商会反复
///   经过规范化）；真正拼接上游路径时由 [`upstream_url`] 去掉这个标记。
/// - 路径以 `/v1` 结尾则不重复追加；其他情况追加 `/v1`。
///
/// 返回的地址不含末尾斜杠（`#` 标记之前）。
pub fn normalize_base_url(input: &str) -> Result<String, CoreError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Invalid("接口地址不能为空".into()));
    }
    let (body, raw) = match trimmed.strip_suffix('#') {
        Some(body) => (body, true),
        None => (trimmed, false),
    };
    let Some((scheme, rest)) = body.split_once("://") else {
        return Err(CoreError::Invalid(format!(
            "接口地址格式不正确（缺少 http:// 或 https://）: {input}"
        )));
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(CoreError::Invalid(format!("接口地址只支持 http 与 https: {input}")));
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.starts_with(':') {
        return Err(CoreError::Invalid(format!("接口地址缺少主机名: {input}")));
    }
    let mut normalized = format!("{scheme}://{rest}");
    while normalized.ends_with('/') {
        normalized.pop();
    }
    if raw {
        return Ok(format!("{normalized}#"));
    }
    let path = &normalized[format!("{scheme}://").len() + authority.len()..];
    if path == "/v1" || path.ends_with("/v1") {
        Ok(normalized)
    } else {
        Ok(format!("{normalized}/v1"))
    }
}

/// 规范化后的地址 + 协议相对路径 → 完整的上游端点地址（去掉原样标记 `#`）。
pub fn upstream_url(base_url: &str, protocol: Protocol) -> String {
    let base = base_url.trim_end_matches('#').trim_end_matches('/');
    format!("{base}/{}", protocol.relative_path())
}

/// 校验代理地址；合法时返回拆分结果。
pub fn validate_proxy_url(input: &str) -> Result<ProxyUrl, CoreError> {
    let trimmed = input.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(CoreError::Invalid(
            "代理地址需要以 http://、https://、socks5:// 或 socks5h:// 开头".into(),
        ));
    };
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "socks5" | "socks5h") {
        return Err(CoreError::Invalid(format!(
            "不支持的代理协议 {scheme}；支持 http、https、socks5、socks5h"
        )));
    }
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err(CoreError::Invalid("代理地址格式不正确".into()));
    }
    let (userinfo, hostport) = match rest.rsplit_once('@') {
        Some((userinfo, hostport)) => (Some(userinfo), hostport),
        None => (None, rest),
    };
    let hostport = hostport.split('/').next().unwrap_or_default();
    let (host, port) = match hostport.rsplit_once(':') {
        // IPv6 字面量带方括号：[::1]:1080
        Some((host, port)) if !host.ends_with(']') || host.starts_with('[') => (host, Some(port)),
        _ => (hostport, None),
    };
    if host.is_empty() {
        return Err(CoreError::Invalid("代理地址缺少主机名".into()));
    }
    let port = match port {
        Some(port) => Some(
            port.parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| CoreError::Invalid(format!("代理端口不合法: {port}")))?,
        ),
        None => None,
    };
    let (username, password) = match userinfo {
        Some(info) => match info.split_once(':') {
            Some((user, pass)) => (Some(user.to_owned()), Some(pass.to_owned())),
            None => (Some(info.to_owned()), None),
        },
        None => (None, None),
    };
    Ok(ProxyUrl {
        scheme,
        host: host.trim_matches(['[', ']']).to_owned(),
        port,
        username,
        password,
    })
}

/// 拆分后的代理地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyUrl {
    /// 小写协议名。
    pub scheme: String,
    /// 主机名（IPv6 已去方括号）。
    pub host: String,
    /// 端口。
    pub port: Option<u16>,
    /// 用户名。
    pub username: Option<String>,
    /// 密码。
    pub password: Option<String>,
}

/// 校验一个厂商的全部字段。
pub fn validate_vendor(vendor: &Vendor) -> Result<(), CoreError> {
    if vendor.name.trim().is_empty() {
        return Err(CoreError::Invalid("厂商名称不能为空".into()));
    }
    if vendor.endpoints.is_empty() {
        return Err(CoreError::Invalid("至少填写一种协议地址".into()));
    }
    for (index, endpoint) in vendor.endpoints.iter().enumerate() {
        // 地址本身已经在保存前规范化；这里再校验一次格式与协议重复。
        let normalized = normalize_base_url(&endpoint.base_url)?;
        if normalized != endpoint.base_url {
            return Err(CoreError::Invalid(format!("端点地址尚未规范化: {}", endpoint.base_url)));
        }
        if vendor.endpoints[..index].iter().any(|other| other.protocol == endpoint.protocol) {
            return Err(CoreError::Invalid(format!("协议 {} 的地址重复", endpoint.protocol)));
        }
    }
    if let ProxyConfig::Custom { url } = &vendor.proxy {
        validate_proxy_url(url)?;
    }
    if vendor.timeouts.first_byte_ms == 0 || vendor.timeouts.idle_ms == 0 {
        return Err(CoreError::Invalid("超时时间必须大于 0".into()));
    }
    if vendor.timeouts.total_ms == Some(0) {
        return Err(CoreError::Invalid("总超时必须大于 0，或留空表示不限制".into()));
    }
    validate_request_id_rules(&vendor.quirks.request_id_rules)?;
    Ok(())
}

/// 校验上游请求 ID 提取规则：协议已知、数量与长度有界、路径格式合法。
pub fn validate_request_id_rules(rules: &BTreeMap<String, Vec<String>>) -> Result<(), CoreError> {
    for (protocol, paths) in rules {
        if Protocol::parse(protocol).is_none() {
            return Err(CoreError::Invalid(format!("请求 ID 规则的协议不认识: {protocol}")));
        }
        if paths.len() > 8 {
            return Err(CoreError::Invalid("请求 ID 规则每个协议最多 8 条".into()));
        }
        for path in paths {
            validate_request_id_path(path)?;
        }
    }
    Ok(())
}

/// 校验单条上游请求 ID 路径（`header:<name>` / `body:<path>` / `sse:<path>`）。
pub fn validate_request_id_path(path: &str) -> Result<(), CoreError> {
    if path.len() > 200 {
        return Err(CoreError::Invalid("请求 ID 规则路径过长".into()));
    }
    let Some((kind, rest)) = path.split_once(':') else {
        return Err(CoreError::Invalid(format!(
            "请求 ID 规则路径需要以 header:、body: 或 sse: 开头: {path}"
        )));
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return Err(CoreError::Invalid(format!("请求 ID 规则路径缺少字段: {path}")));
    }
    match kind {
        "header" => {
            if rest.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) {
                return Err(CoreError::Invalid(format!("请求头名不合法: {rest}")));
            }
            Ok(())
        }
        "body" | "sse" => {
            if !rest.starts_with('$') {
                return Err(CoreError::Invalid(format!("JSON 路径需要以 $ 开头: {path}")));
            }
            Ok(())
        }
        _ => Err(CoreError::Invalid(format!(
            "请求 ID 规则路径需要以 header:、body: 或 sse: 开头: {path}"
        ))),
    }
}

// ============================================================
// 模型覆盖与路由规则
// ============================================================

/// 对单个厂商的单个模型的覆盖（隐藏、能力）。字段为 `None` 表示沿用默认。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOverride {
    /// 是否隐藏。
    #[serde(default)]
    pub hidden: Option<bool>,
    /// 上下文窗口覆盖。
    #[serde(default)]
    pub context_window: Option<u32>,
    /// 最大输出长度覆盖。
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    /// 是否支持工具调用。
    #[serde(default)]
    pub tool_call: Option<bool>,
    /// 是否支持图片输入。
    #[serde(default)]
    pub vision: Option<bool>,
    /// 是否支持推理。
    #[serde(default)]
    pub reasoning: Option<bool>,
}

impl ModelOverride {
    /// 是否没有任何覆盖项。
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// 别名的一个目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AliasTarget {
    /// 厂商 id。
    pub vendor_id: String,
    /// 该厂商的上游模型名。
    pub model: String,
}

/// 路由规则：按模型名保存的别名目标与排除厂商，存在同一张 `aliases` 表里。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteRule {
    /// 模型名（公开名）。
    pub name: String,
    /// 别名的有序目标；为空表示这条规则只是排除厂商，不是别名。
    #[serde(default)]
    pub targets: Vec<AliasTarget>,
    /// 自动聚合时要排除的厂商 id。
    #[serde(default)]
    pub excluded_vendors: Vec<String>,
}

impl RouteRule {
    /// 是否是一个别名（有目标）。
    pub fn is_alias(&self) -> bool {
        !self.targets.is_empty()
    }

    /// 是否既没有目标也没有排除项。
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.excluded_vendors.is_empty()
    }
}

// ============================================================
// 设置
// ============================================================

/// 全局设置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// 监听地址；第一版只允许回环地址。
    pub listen_host: String,
    /// 监听端口。
    pub listen_port: u16,
    /// 出口访问密钥。
    pub access_key: String,
    /// 是否要求请求携带出口访问密钥。
    pub require_access_key: bool,
    /// 尝试次数上限。
    pub max_attempts: u32,
    /// 是否启用会话粘性。
    pub session_affinity: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            listen_host: DEFAULT_LISTEN_HOST.to_owned(),
            listen_port: DEFAULT_LISTEN_PORT,
            access_key: String::new(),
            require_access_key: true,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            session_affinity: true,
        }
    }
}

impl Settings {
    /// 校验设置。
    pub fn validate(&self) -> Result<(), CoreError> {
        if !matches!(self.listen_host.as_str(), "127.0.0.1" | "localhost" | "::1") {
            return Err(CoreError::Invalid(
                "监听地址只能是本机回环地址（127.0.0.1、localhost 或 ::1）".into(),
            ));
        }
        if self.listen_port == 0 {
            return Err(CoreError::Invalid("监听端口必须在 1 到 65535 之间".into()));
        }
        if self.max_attempts == 0 {
            return Err(CoreError::Invalid("尝试次数上限至少为 1".into()));
        }
        if self.require_access_key && self.access_key.trim().is_empty() {
            return Err(CoreError::Invalid("开启访问密钥校验时，访问密钥不能为空".into()));
        }
        Ok(())
    }
}

/// 生成一个新的出口访问密钥：`sk-ar-` 加 32 位十六进制随机字符。
pub fn generate_access_key() -> String {
    let a = uuid::Uuid::new_v4().simple().to_string();
    let b = uuid::Uuid::new_v4().simple().to_string();
    format!("{ACCESS_KEY_PREFIX}{}{}", &a[..16], &b[..16])
}

/// 常量时间比较，用于校验访问密钥。
pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right) {
        diff |= a ^ b;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_missing_v1() {
        assert_eq!(
            normalize_base_url("https://api.example.com").unwrap(),
            "https://api.example.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://api.example.com/").unwrap(),
            "https://api.example.com/v1"
        );
    }

    #[test]
    fn keeps_existing_v1() {
        assert_eq!(
            normalize_base_url("https://api.example.com/v1").unwrap(),
            "https://api.example.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://api.example.com/v1/").unwrap(),
            "https://api.example.com/v1"
        );
    }

    #[test]
    fn hash_suffix_uses_address_as_is() {
        assert_eq!(
            normalize_base_url("https://api.example.com/custom#").unwrap(),
            "https://api.example.com/custom#"
        );
        assert_eq!(
            normalize_base_url("https://open.bigmodel.cn/api/paas/v4#").unwrap(),
            "https://open.bigmodel.cn/api/paas/v4#"
        );
        assert_eq!(
            normalize_base_url("https://api.example.com/custom/#").unwrap(),
            "https://api.example.com/custom#"
        );
        assert_eq!(
            upstream_url("https://api.example.com/custom#", Protocol::ChatCompletions),
            "https://api.example.com/custom/chat/completions"
        );
    }

    #[test]
    fn raw_address_normalization_is_idempotent() {
        // 预置与已保存厂商会反复经过规范化：带 # 的原样地址不能被再次追加 /v1。
        let once = normalize_base_url("https://open.bigmodel.cn/api/paas/v4#").unwrap();
        let twice = normalize_base_url(&once).unwrap();
        assert_eq!(twice, once);
        assert_eq!(
            upstream_url(&twice, Protocol::ChatCompletions),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        // 普通地址同样幂等。
        let plain = normalize_base_url("https://api.example.com").unwrap();
        assert_eq!(normalize_base_url(&plain).unwrap(), plain);
    }

    #[test]
    fn other_path_gets_v1_appended() {
        assert_eq!(
            normalize_base_url("https://api.example.com/api").unwrap(),
            "https://api.example.com/api/v1"
        );
    }

    #[test]
    fn rejects_bad_base_urls() {
        for bad in ["", "api.example.com", "ftp://api.example.com", "https://", "https://:443/x"] {
            assert!(normalize_base_url(bad).is_err(), "{bad:?} 应被拒绝");
        }
    }

    #[test]
    fn request_id_rules_round_trip_and_validate() {
        // 合法规则：按协议映射到若干路径。
        let mut rules = BTreeMap::new();
        rules.insert(
            "messages".to_owned(),
            vec!["header:x-request-id".to_owned(), "body:$.id".to_owned()],
        );
        rules.insert("chat_completions".to_owned(), vec!["sse:$.message.id".to_owned()]);
        assert!(validate_request_id_rules(&rules).is_ok());

        // 序列化往返保持兼容，缺省字段也能解析。
        let quirks = Quirks { request_id_rules: rules.clone(), ..Quirks::default() };
        let raw = serde_json::to_string(&quirks).unwrap();
        let back: Quirks = serde_json::from_str(&raw).unwrap();
        assert_eq!(back.request_id_rules, rules);
        let legacy: Quirks = serde_json::from_str("{}").unwrap();
        assert!(legacy.request_id_rules.is_empty(), "旧配置缺省为空（自动识别）");

        // 协议不认识的规则、非法路径、空路径、超量都被拒绝。
        let mut unknown = BTreeMap::new();
        unknown.insert("unknown".to_owned(), vec!["header:x-request-id".to_owned()]);
        assert!(validate_request_id_rules(&unknown).is_err());

        for bad in ["x-request-id", "header:", "body:id", "sse:", "url:foo", "header:a b"] {
            assert!(validate_request_id_path(bad).is_err(), "{bad:?} 应被拒绝");
        }
        for good in ["header:x-request-id", "body:$.id", "body:$.message.id", "sse:$.response.id"] {
            assert!(validate_request_id_path(good).is_ok(), "{good:?} 应合法");
        }

        let mut too_many = BTreeMap::new();
        too_many.insert(
            "messages".to_owned(),
            (0..9).map(|index| format!("header:x-{index}")).collect::<Vec<_>>(),
        );
        assert!(validate_request_id_rules(&too_many).is_err(), "每个协议最多 8 条");

        // 厂商校验把规则校验串起来。
        let mut vendor = valid_vendor();
        vendor
            .quirks
            .request_id_rules
            .insert("messages".to_owned(), vec!["header:x-request-id".to_owned()]);
        assert!(validate_vendor(&vendor).is_ok());
        vendor.quirks.request_id_rules.insert("messages".to_owned(), vec!["bad".to_owned()]);
        assert!(validate_vendor(&vendor).is_err());
    }

    #[test]
    fn endpoint_url_joins_with_relative_path() {
        let mut vendor = Vendor::new("测试", "k");
        vendor.endpoints = vec![
            Endpoint {
                protocol: Protocol::ChatCompletions,
                base_url: "https://api.example.com/v1".to_owned(),
            },
            Endpoint {
                protocol: Protocol::Messages,
                base_url: "https://api.example.com/custom".to_owned(),
            },
        ];
        assert_eq!(
            vendor.endpoint_url(Protocol::ChatCompletions).as_deref(),
            Some("https://api.example.com/v1/chat/completions")
        );
        assert_eq!(
            vendor.endpoint_url(Protocol::Messages).as_deref(),
            Some("https://api.example.com/custom/messages")
        );
        assert_eq!(vendor.endpoint_url(Protocol::Responses), None);
    }

    #[test]
    fn proxy_validation_accepts_supported_schemes() {
        for good in [
            "http://127.0.0.1:7890",
            "https://proxy.example.com:443",
            "socks5://127.0.0.1:1080",
            "socks5h://user:pass@proxy.example.com:1080",
            "http://user@host:3128",
            "socks5://[::1]:1080",
        ] {
            assert!(validate_proxy_url(good).is_ok(), "{good} 应合法");
        }
        let parsed = validate_proxy_url("socks5h://user:pass@proxy.example.com:1080").unwrap();
        assert_eq!(parsed.scheme, "socks5h");
        assert_eq!(parsed.host, "proxy.example.com");
        assert_eq!(parsed.port, Some(1080));
        assert_eq!(parsed.username.as_deref(), Some("user"));
        assert_eq!(parsed.password.as_deref(), Some("pass"));
    }

    #[test]
    fn proxy_validation_rejects_bad_addresses() {
        for bad in [
            "ftp://host:21",
            "http://",
            "socks5://:1080",
            "not a url",
            "http://host:99999",
            "http://host:0",
            "http://ho st:80",
            "justhost:1080",
        ] {
            assert!(validate_proxy_url(bad).is_err(), "{bad:?} 应被拒绝");
        }
    }

    fn valid_vendor() -> Vendor {
        let mut vendor = Vendor::new("智谱", "secret-key-1234");
        vendor.endpoints = vec![Endpoint {
            protocol: Protocol::ChatCompletions,
            base_url: "https://open.bigmodel.cn/api/paas/v4/v1".to_owned(),
        }];
        vendor
    }

    #[test]
    fn vendor_validation() {
        assert!(validate_vendor(&valid_vendor()).is_ok());

        let mut no_endpoint = valid_vendor();
        no_endpoint.endpoints.clear();
        assert!(validate_vendor(&no_endpoint)
            .unwrap_err()
            .to_string()
            .contains("至少填写一种协议地址"));

        let mut blank = valid_vendor();
        blank.name = "  ".to_owned();
        assert!(validate_vendor(&blank).is_err());

        let mut raw_vendor = valid_vendor();
        raw_vendor.endpoints[0].base_url = "https://open.bigmodel.cn/api/paas/v4#".to_owned();
        assert!(validate_vendor(&raw_vendor).is_ok(), "带 # 的原样地址是合法的规范形式");

        let mut unnormalized = valid_vendor();
        unnormalized.endpoints[0].base_url = "https://api.example.com".to_owned();
        assert!(validate_vendor(&unnormalized).is_err());

        let mut duplicate = valid_vendor();
        duplicate.endpoints.push(duplicate.endpoints[0].clone());
        assert!(validate_vendor(&duplicate).is_err());

        let mut bad_proxy = valid_vendor();
        bad_proxy.proxy = ProxyConfig::Custom { url: "ftp://x".to_owned() };
        assert!(validate_vendor(&bad_proxy).is_err());

        let mut zero_timeout = valid_vendor();
        zero_timeout.timeouts.first_byte_ms = 0;
        assert!(validate_vendor(&zero_timeout).is_err());
    }

    #[test]
    fn default_timeouts() {
        let timeouts = Timeouts::default();
        assert_eq!(timeouts.first_byte_ms, 90_000);
        assert_eq!(timeouts.idle_ms, 300_000);
        assert_eq!(timeouts.total_ms, None);
    }

    #[test]
    fn debug_hides_key_and_mask_shows_last_four() {
        let vendor = valid_vendor();
        let debug = format!("{vendor:?}");
        assert!(!debug.contains("secret-key-1234"), "{debug}");
        assert!(debug.contains("****1234"));
        assert_eq!(mask_key("sk-12345678"), "****5678");
        assert_eq!(mask_key("abc"), "****");
        assert_eq!(vendor.masked_key(), "****1234");
    }

    #[test]
    fn settings_validation() {
        let mut settings = Settings::default();
        assert_eq!(settings.listen_host, "127.0.0.1");
        assert_eq!(settings.listen_port, 7788);
        assert_eq!(settings.max_attempts, 4);
        assert!(settings.require_access_key);
        assert!(settings.session_affinity);
        // 默认密钥为空，开启校验时不允许。
        assert!(settings.validate().is_err());
        settings.access_key = generate_access_key();
        assert!(settings.validate().is_ok());

        let mut lan = settings.clone();
        lan.listen_host = "0.0.0.0".to_owned();
        assert!(lan.validate().is_err());

        let mut zero = settings.clone();
        zero.max_attempts = 0;
        assert!(zero.validate().is_err());

        let mut port0 = settings.clone();
        port0.listen_port = 0;
        assert!(port0.validate().is_err());
    }

    #[test]
    fn access_key_shape_and_constant_time_eq() {
        let key = generate_access_key();
        assert!(key.starts_with("sk-ar-"));
        assert_eq!(key.len(), ACCESS_KEY_PREFIX.len() + 32);
        assert!(constant_time_eq(&key, &key));
        assert!(!constant_time_eq(&key, "sk-ar-nope"));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(!constant_time_eq("abc", "abcd"));
    }

    #[test]
    fn quirks_defaults_deserialize_from_empty_object() {
        let quirks: Quirks = serde_json::from_str("{}").unwrap();
        assert_eq!(quirks, Quirks::default());
        assert!(quirks.stream_options);
        assert!(!quirks.developer_role);
    }
}
