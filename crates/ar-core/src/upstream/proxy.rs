//! 系统代理探测与代理地址解析。
//!
//! 跟随系统（默认模式）时：
//! - Windows：读取注册表 `Internet Settings` 的 `ProxyEnable`、`ProxyServer`、
//!   `ProxyOverride`、`AutoConfigURL`；
//! - macOS：解析 `scutil --proxy` 的输出；
//! - Linux：读取 `all_proxy` / `https_proxy` / `http_proxy` 与 `no_proxy` 环境变量。
//!
//! 只配置了 PAC 自动脚本时无法求值，返回 [`SystemProxy::PacOnly`]，由上层退回
//! 直连并在界面提示用户手动填写代理。

use crate::config::validate_proxy_url;

/// 系统代理探测结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SystemProxy {
    /// 没有系统代理。
    #[default]
    None,
    /// 固定代理地址（带协议前缀），`bypass` 是不走代理的主机模式。
    Fixed {
        /// 代理地址，例如 `http://127.0.0.1:7890`。
        url: String,
        /// 绕过代理的主机模式（`*` 通配）。
        bypass: Vec<String>,
    },
    /// 只配置了 PAC 自动脚本。
    PacOnly {
        /// PAC 脚本地址。
        pac_url: String,
    },
}

/// 解析 Windows 注册表里的 Internet Settings 值。
///
/// 参数对应注册表里的四个值，缺失时传 `None`：
/// - `proxy_enable`：`ProxyEnable`（`"1"` 表示启用）；
/// - `proxy_server`：`ProxyServer`，形如 `127.0.0.1:7890` 或
///   `http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:1080`；
/// - `proxy_override`：`ProxyOverride`，分号分隔的绕过列表，`<local>` 表示本地地址；
/// - `auto_config_url`：`AutoConfigURL`，PAC 脚本地址。
pub fn parse_windows_settings(
    proxy_enable: Option<&str>,
    proxy_server: Option<&str>,
    proxy_override: Option<&str>,
    auto_config_url: Option<&str>,
) -> SystemProxy {
    let enabled = proxy_enable
        .is_some_and(|value| value.trim() == "1" || value.trim().eq_ignore_ascii_case("true"));
    if enabled {
        if let Some(url) = proxy_server.and_then(parse_proxy_server_value) {
            let bypass = proxy_override.map(parse_bypass_list).unwrap_or_default();
            return SystemProxy::Fixed { url, bypass };
        }
    }
    match auto_config_url.map(str::trim).filter(|value| !value.is_empty()) {
        Some(pac_url) => SystemProxy::PacOnly { pac_url: pac_url.to_owned() },
        None => SystemProxy::None,
    }
}

/// 解析 `ProxyServer` 的值：单个地址，或 `协议=地址` 的分号列表。
fn parse_proxy_server_value(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if !raw.contains('=') {
        return normalize_proxy_url(raw);
    }
    // 按协议挑一个：优先 https，其次 http，最后 socks。
    let mut https = None;
    let mut http = None;
    let mut socks = None;
    for entry in raw.split(';') {
        let Some((scheme, address)) = entry.split_once('=') else {
            continue;
        };
        let address = address.trim();
        if address.is_empty() {
            continue;
        }
        match scheme.trim().to_ascii_lowercase().as_str() {
            "https" => https = Some(address.to_owned()),
            "http" => http = Some(address.to_owned()),
            "socks" | "socks5" | "socks4" => socks = Some(address.to_owned()),
            _ => {}
        }
    }
    if let Some(address) = https.or(http) {
        return normalize_proxy_url(&address);
    }
    socks.map(|address| format!("socks5h://{address}"))
}

/// 解析绕过列表：分号（或逗号）分隔；`<local>` 与空项忽略。
fn parse_bypass_list(raw: &str) -> Vec<String> {
    raw.split([';', ','])
        .map(str::trim)
        .filter(|item| !item.is_empty() && !item.eq_ignore_ascii_case("<local>"))
        .map(str::to_owned)
        .collect()
}

/// 把 `host:port` 补成带协议前缀的地址；已经带协议时只做小写规范化。
fn normalize_proxy_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = if raw.contains("://") {
        let (scheme, rest) = raw.split_once("://")?;
        format!("{}://{rest}", scheme.to_ascii_lowercase())
    } else {
        format!("http://{raw}")
    };
    validate_proxy_url(&candidate).ok()?;
    Some(candidate)
}

/// 解析 macOS `scutil --proxy` 的输出。
pub fn parse_scutil_output(text: &str) -> SystemProxy {
    let mut values = std::collections::HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(':') {
            values.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    let enabled = |key: &str| values.get(key).is_some_and(|value| value == "1");
    let address = |host_key: &str, port_key: &str| -> Option<String> {
        let host = values.get(host_key).filter(|host| !host.is_empty())?;
        let port = values.get(port_key).map(String::as_str);
        Some(match port {
            Some(port) => format!("{host}:{port}"),
            None => host.clone(),
        })
    };
    let chosen = if enabled("HTTPSEnable") {
        address("HTTPSProxy", "HTTPSPort")
    } else if enabled("HTTPEnable") {
        address("HTTPProxy", "HTTPPort")
    } else if enabled("SOCKSEnable") {
        address("SOCKSProxy", "SOCKSPort").map(|address| format!("socks5h://{address}"))
    } else {
        None
    };
    if let Some(address) = chosen {
        if let Some(url) = normalize_proxy_url(&address) {
            // scutil 的 ExceptionsList 是数组结构，解析起来不可靠；绕过列表留空，
            // 回环地址由 HTTP 客户端统一排除。
            return SystemProxy::Fixed { url, bypass: Vec::new() };
        }
    }
    if enabled("ProxyAutoConfigEnable") {
        if let Some(pac_url) = values.get("ProxyAutoConfigURLString").filter(|url| !url.is_empty())
        {
            return SystemProxy::PacOnly { pac_url: pac_url.clone() };
        }
    }
    SystemProxy::None
}

/// 解析 Linux 环境变量里的代理设置。
pub fn parse_env_proxy(get: impl Fn(&str) -> Option<String>) -> SystemProxy {
    let proxy = get("all_proxy")
        .or_else(|| get("ALL_PROXY"))
        .or_else(|| get("https_proxy"))
        .or_else(|| get("HTTPS_PROXY"))
        .or_else(|| get("http_proxy"))
        .or_else(|| get("HTTP_PROXY"))
        .filter(|value| !value.trim().is_empty());
    let Some(raw) = proxy else {
        return SystemProxy::None;
    };
    let Some(url) = normalize_proxy_url(&raw) else {
        return SystemProxy::None;
    };
    let bypass = get("no_proxy")
        .or_else(|| get("NO_PROXY"))
        .map(|raw| parse_bypass_list(&raw))
        .unwrap_or_default();
    SystemProxy::Fixed { url, bypass }
}

/// 探测当前系统的代理设置。
pub fn detect_system_proxy() -> SystemProxy {
    #[cfg(windows)]
    {
        let settings = read_windows_internet_settings();
        parse_windows_settings(
            settings.proxy_enable.as_deref(),
            settings.proxy_server.as_deref(),
            settings.proxy_override.as_deref(),
            settings.auto_config_url.as_deref(),
        )
    }
    #[cfg(target_os = "macos")]
    {
        match std::process::Command::new("scutil").arg("--proxy").output() {
            Ok(output) => parse_scutil_output(&String::from_utf8_lossy(&output.stdout)),
            Err(_) => SystemProxy::None,
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        parse_env_proxy(|key| std::env::var(key).ok())
    }
}

/// Windows 注册表 `Internet Settings` 里的四个值（文本形式）。
#[cfg(windows)]
#[derive(Debug, Clone, Default)]
pub struct WindowsInternetSettings {
    /// `ProxyEnable`。
    pub proxy_enable: Option<String>,
    /// `ProxyServer`。
    pub proxy_server: Option<String>,
    /// `ProxyOverride`。
    pub proxy_override: Option<String>,
    /// `AutoConfigURL`。
    pub auto_config_url: Option<String>,
}

/// 读取当前用户的 Windows 代理设置。
#[cfg(windows)]
pub fn read_windows_internet_settings() -> WindowsInternetSettings {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) =
        hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
    else {
        return WindowsInternetSettings::default();
    };
    let text = |name: &str| -> Option<String> {
        key.get_value::<String, _>(name)
            .ok()
            .or_else(|| key.get_value::<u32, _>(name).ok().map(|value| value.to_string()))
    };
    WindowsInternetSettings {
        proxy_enable: text("ProxyEnable"),
        proxy_server: text("ProxyServer"),
        proxy_override: text("ProxyOverride"),
        auto_config_url: text("AutoConfigURL"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_host_port_with_bypass() {
        let proxy = parse_windows_settings(
            Some("1"),
            Some("127.0.0.1:7890"),
            Some("localhost;127.*;<local>;*.internal"),
            None,
        );
        assert_eq!(
            proxy,
            SystemProxy::Fixed {
                url: "http://127.0.0.1:7890".to_owned(),
                bypass: vec!["localhost".to_owned(), "127.*".to_owned(), "*.internal".to_owned()],
            }
        );
    }

    #[test]
    fn per_protocol_list_prefers_https_then_http_then_socks() {
        let both = parse_windows_settings(
            Some("1"),
            Some("http=127.0.0.1:8080;https=127.0.0.1:8443"),
            None,
            None,
        );
        assert_eq!(
            both,
            SystemProxy::Fixed { url: "http://127.0.0.1:8443".to_owned(), bypass: vec![] }
        );
        let http_only = parse_windows_settings(
            Some("1"),
            Some("https=proxy.example.com:443;http=127.0.0.1:8080"),
            None,
            None,
        );
        assert_eq!(
            http_only,
            SystemProxy::Fixed { url: "http://proxy.example.com:443".to_owned(), bypass: vec![] }
        );
        let socks_only =
            parse_windows_settings(Some("1"), Some("socks=127.0.0.1:1080"), None, None);
        assert_eq!(
            socks_only,
            SystemProxy::Fixed { url: "socks5h://127.0.0.1:1080".to_owned(), bypass: vec![] }
        );
        // 带协议的写法保持原协议。
        let explicit =
            parse_windows_settings(Some("1"), Some("http=HTTP://127.0.0.1:3128"), None, None);
        assert_eq!(
            explicit,
            SystemProxy::Fixed { url: "http://127.0.0.1:3128".to_owned(), bypass: vec![] }
        );
    }

    #[test]
    fn disabled_proxy_falls_through_to_pac_then_none() {
        assert_eq!(
            parse_windows_settings(Some("0"), Some("127.0.0.1:7890"), None, None),
            SystemProxy::None
        );
        assert_eq!(
            parse_windows_settings(
                Some("0"),
                Some("127.0.0.1:7890"),
                None,
                Some("http://pac.example.com/proxy.pac")
            ),
            SystemProxy::PacOnly { pac_url: "http://pac.example.com/proxy.pac".to_owned() }
        );
        assert_eq!(parse_windows_settings(None, None, None, None), SystemProxy::None);
        // 启用了但地址无效：退回看 PAC。
        assert_eq!(
            parse_windows_settings(Some("1"), Some("bad proxy"), None, Some("http://pac")),
            SystemProxy::PacOnly { pac_url: "http://pac".to_owned() }
        );
    }

    #[test]
    fn scutil_output_is_parsed() {
        let output = "\n<dictionary> {\n    HTTPEnable : 1\n    HTTPPort : 7890\n    HTTPProxy : 127.0.0.1\n    HTTPSEnable : 0\n    ProxyAutoConfigEnable : 0\n}\n";
        assert_eq!(
            parse_scutil_output(output),
            SystemProxy::Fixed { url: "http://127.0.0.1:7890".to_owned(), bypass: vec![] }
        );
        let https_output = "<dictionary> {\n    HTTPEnable : 0\n    HTTPSEnable : 1\n    HTTPSPort : 443\n    HTTPSProxy : proxy.example.com\n}\n";
        assert_eq!(
            parse_scutil_output(https_output),
            SystemProxy::Fixed { url: "http://proxy.example.com:443".to_owned(), bypass: vec![] }
        );
        let socks_output = "<dictionary> {\n    SOCKSEnable : 1\n    SOCKSPort : 1080\n    SOCKSProxy : 127.0.0.1\n}\n";
        assert_eq!(
            parse_scutil_output(socks_output),
            SystemProxy::Fixed { url: "socks5h://127.0.0.1:1080".to_owned(), bypass: vec![] }
        );
        let pac_output = "<dictionary> {\n    ProxyAutoConfigEnable : 1\n    ProxyAutoConfigURLString : http://wpad/wpad.dat\n}\n";
        assert_eq!(
            parse_scutil_output(pac_output),
            SystemProxy::PacOnly { pac_url: "http://wpad/wpad.dat".to_owned() }
        );
        assert_eq!(parse_scutil_output("<dictionary> {\n}\n"), SystemProxy::None);
    }

    #[test]
    fn env_proxy_parsing() {
        let from_env = |pairs: &[(&str, &str)]| {
            let map: std::collections::HashMap<String, String> =
                pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            parse_env_proxy(move |key| map.get(key).cloned())
        };
        assert_eq!(from_env(&[]), SystemProxy::None);
        assert_eq!(
            from_env(&[
                ("https_proxy", "http://127.0.0.1:7890"),
                ("no_proxy", "localhost,.internal")
            ]),
            SystemProxy::Fixed {
                url: "http://127.0.0.1:7890".to_owned(),
                bypass: vec!["localhost".to_owned(), ".internal".to_owned()],
            }
        );
        assert_eq!(
            from_env(&[
                ("all_proxy", "socks5://127.0.0.1:1080"),
                ("http_proxy", "http://127.0.0.1:1")
            ]),
            SystemProxy::Fixed { url: "socks5://127.0.0.1:1080".to_owned(), bypass: vec![] }
        );
        // 地址无法解析时当作没有代理。
        assert_eq!(from_env(&[("http_proxy", "ftp://bad")]), SystemProxy::None);
    }

    /// 在 Windows 真机上读取实际注册表值并打印，供人工确认（默认忽略）。
    #[cfg(windows)]
    #[test]
    #[ignore = "需要 Windows 真机；用 cargo test -- --ignored --nocapture 运行并人工确认"]
    #[allow(clippy::print_stdout)]
    fn reads_real_windows_registry() {
        let settings = read_windows_internet_settings();
        println!("注册表原始值: {settings:?}");
        println!("解析结果: {:?}", detect_system_proxy());
    }
}
