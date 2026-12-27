//! 每厂商一个 HTTP 客户端：代理模式、连接超时，变更后重建。
//!
//! 首字节、空闲、总超时由传输层（[`super::transport`]）按请求控制，不在
//! `reqwest::Client` 上设置，这样同一厂商的不同请求可以各自计时。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, USER_AGENT};
use reqwest::Proxy;

use crate::config::{ProxyConfig, Vendor, DEFAULT_CONNECT_TIMEOUT_MS};
use crate::upstream::proxy::{detect_system_proxy, SystemProxy};
use crate::CoreError;

/// 跟随系统代理时，回环地址不走代理（避免本机服务的流量被系统代理截走）。
/// 自定义代理是用户明确指定的，按原样生效，不再排除回环地址。
const LOOPBACK_NO_PROXY: &str = "localhost,127.0.0.1,::1,[::1]";

/// 客户端构建结果：客户端 + 是否经代理。
#[derive(Debug, Clone)]
pub struct BuiltClient {
    /// `reqwest` 客户端。
    pub client: reqwest::Client,
    /// 这个客户端是否配置了代理（探测结果与自定义都算）。
    pub has_proxy: bool,
}

/// 依据厂商配置构建 HTTP 客户端。
pub fn build_client(vendor: &Vendor) -> Result<BuiltClient, CoreError> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(DEFAULT_CONNECT_TIMEOUT_MS))
        .user_agent(format!("AgentsRouter/{}", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none());

    let mut has_proxy = false;
    match &vendor.proxy {
        ProxyConfig::Direct => {
            builder = builder.no_proxy();
        }
        ProxyConfig::Custom { url } => {
            crate::config::validate_proxy_url(url)?;
            let proxy = Proxy::all(url)
                .map_err(|error| CoreError::Invalid(format!("代理地址不可用: {error}")))?;
            builder = builder.proxy(proxy);
            has_proxy = true;
        }
        ProxyConfig::System => match detect_system_proxy() {
            SystemProxy::Fixed { url, bypass } => {
                let mut no_proxy = String::from(LOOPBACK_NO_PROXY);
                for host in &bypass {
                    no_proxy.push(',');
                    no_proxy.push_str(host);
                }
                let proxy = Proxy::all(&url)
                    .map_err(|error| CoreError::Invalid(format!("系统代理地址不可用: {error}")))?
                    .no_proxy(reqwest::NoProxy::from_string(&no_proxy));
                builder = builder.proxy(proxy);
                has_proxy = true;
            }
            // 没有系统代理，或只配了 PAC（无法求值）：直连。
            SystemProxy::None | SystemProxy::PacOnly { .. } => {
                builder = builder.no_proxy();
            }
        },
    }

    let mut headers = HeaderMap::new();
    for (name, value) in &vendor.quirks.extra_headers {
        let name = HeaderName::from_bytes(name.trim().as_bytes())
            .map_err(|error| CoreError::Invalid(format!("请求头名不合法 {name}: {error}")))?;
        let value = HeaderValue::from_str(value.trim())
            .map_err(|error| CoreError::Invalid(format!("请求头 {name} 的值不合法: {error}")))?;
        headers.insert(name, value);
    }
    headers.insert(
        USER_AGENT,
        HeaderValue::from_str(&format!("AgentsRouter/{}", env!("CARGO_PKG_VERSION")))
            .unwrap_or_else(|_| HeaderValue::from_static("AgentsRouter")),
    );
    builder = builder.default_headers(headers);

    let client = builder
        .build()
        .map_err(|error| CoreError::Invalid(format!("构建 HTTP 客户端失败: {error}")))?;
    Ok(BuiltClient { client, has_proxy })
}

/// 客户端的指纹：代理设置变化时需要重建。
fn fingerprint(vendor: &Vendor) -> String {
    match &vendor.proxy {
        ProxyConfig::System => "system".to_owned(),
        ProxyConfig::Direct => "direct".to_owned(),
        ProxyConfig::Custom { url } => format!("custom:{url}"),
    }
}

/// 按厂商缓存 HTTP 客户端；配置变化时重建。
#[derive(Default)]
pub struct ClientRegistry {
    entries: Mutex<HashMap<String, (String, Arc<BuiltClient>)>>,
}

impl ClientRegistry {
    /// 新建空注册表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 取某厂商的客户端；指纹变化时重建。
    pub fn client_for(&self, vendor: &Vendor) -> Result<Arc<BuiltClient>, CoreError> {
        let key = fingerprint(vendor);
        {
            let entries = self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some((cached_key, client)) = entries.get(&vendor.id) {
                if *cached_key == key {
                    return Ok(Arc::clone(client));
                }
            }
        }
        let built = Arc::new(build_client(vendor)?);
        let mut entries = self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.insert(vendor.id.clone(), (key, Arc::clone(&built)));
        Ok(built)
    }

    /// 依据当前厂商列表清理已删除的厂商。
    pub fn retain(&self, vendors: &[Vendor]) {
        let mut entries = self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.retain(|id, _| vendors.iter().any(|vendor| &vendor.id == id));
    }

    /// 当前缓存的客户端数量（测试用）。
    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Endpoint, ProxyConfig};
    use crate::protocol::Protocol;

    fn vendor(id: &str, proxy: ProxyConfig) -> Vendor {
        let mut vendor = Vendor::new("测试", "key");
        vendor.id = id.to_owned();
        vendor.proxy = proxy;
        vendor.endpoints = vec![Endpoint {
            protocol: Protocol::ChatCompletions,
            base_url: "https://api.example.com/v1".to_owned(),
        }];
        vendor
    }

    #[test]
    fn builds_clients_for_every_proxy_mode() {
        for proxy in [
            ProxyConfig::Direct,
            ProxyConfig::System,
            ProxyConfig::Custom { url: "socks5h://user:pass@127.0.0.1:1080".to_owned() },
        ] {
            let built = build_client(&vendor("v", proxy.clone()))
                .unwrap_or_else(|error| panic!("{proxy:?} 构建失败: {error}"));
            match proxy {
                ProxyConfig::Direct | ProxyConfig::System => {}
                ProxyConfig::Custom { .. } => assert!(built.has_proxy),
            }
        }
        let bad = build_client(&vendor("v", ProxyConfig::Custom { url: "ftp://nope".to_owned() }));
        assert!(bad.is_err());
        // 不合法的额外请求头在构建时被拒绝。
        let mut broken = vendor("v", ProxyConfig::Direct);
        broken.quirks.extra_headers.insert("bad header".to_owned(), "v".to_owned());
        assert!(build_client(&broken).is_err());
    }

    #[test]
    fn registry_reuses_and_rebuilds_on_change() {
        let registry = ClientRegistry::new();
        let first = vendor("v1", ProxyConfig::Direct);
        let a = registry.client_for(&first).unwrap();
        let b = registry.client_for(&first).unwrap();
        assert!(Arc::ptr_eq(&a, &b), "配置没变时复用同一个客户端");
        assert_eq!(registry.len(), 1);

        let mut changed = first.clone();
        changed.proxy = ProxyConfig::Custom { url: "http://127.0.0.1:7890".to_owned() };
        let c = registry.client_for(&changed).unwrap();
        assert!(!Arc::ptr_eq(&a, &c), "代理变化后重建客户端");
        assert!(c.has_proxy);

        let other = vendor("v2", ProxyConfig::Direct);
        registry.client_for(&other).unwrap();
        assert_eq!(registry.len(), 2);
        registry.retain(std::slice::from_ref(&other));
        assert_eq!(registry.len(), 1, "清理掉不再存在的厂商");
    }
}
