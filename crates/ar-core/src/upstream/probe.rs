//! 连通性测试：用模型列表接口探测厂商，不消耗模型额度；把结果分成
//! 成功、地址不可达、代理连接失败、密钥无效四类（另有其他 HTTP 错误）。

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::config::Vendor;
use crate::protocol::Protocol;
use crate::upstream::client::BuiltClient;
use crate::upstream::models::{
    apply_auth, models_url, parse_anthropic_models, parse_openai_models,
};
use crate::upstream::transport::{self, Timeouts, TransportErrorKind};

/// 探测时读取响应体的上限。
const MAX_PROBE_BODY: usize = 4 << 20;

/// 连通性测试的结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ProbeOutcome {
    /// 成功：返回耗时与模型数量（能数出来的话）。
    Ok {
        /// 耗时（毫秒）。
        elapsed_ms: u64,
        /// 模型列表里的条目数。
        models: Option<usize>,
    },
    /// 密钥无效（401 或 403）。
    InvalidKey {
        /// 状态码。
        status: u16,
        /// 响应摘要。
        detail: String,
    },
    /// 代理连接失败。
    ProxyFailed {
        /// 细节。
        detail: String,
    },
    /// 地址不可达（连接失败、超时、TLS 错误等）。
    Unreachable {
        /// 细节。
        detail: String,
    },
    /// 其他 HTTP 错误。
    Other {
        /// 状态码（有的话）。
        status: Option<u16>,
        /// 细节。
        detail: String,
    },
}

/// 对厂商做连通性测试：按 Chat、Messages、Responses 的顺序挑端点，遇到确定性的
/// 成功、密钥无效或代理失败就停下；全部端点都返回"其他错误"时返回最后一个。
pub async fn probe(client: &BuiltClient, vendor: &Vendor, timeouts: &Timeouts) -> ProbeOutcome {
    let mut endpoints: Vec<_> = vendor.endpoints.iter().collect();
    endpoints.sort_by_key(|endpoint| match endpoint.protocol {
        Protocol::ChatCompletions => 0,
        Protocol::Messages => 1,
        Protocol::Responses => 2,
    });
    if endpoints.is_empty() {
        return ProbeOutcome::Unreachable { detail: "没有配置任何协议地址".to_owned() };
    }
    let mut last: Option<ProbeOutcome> = None;
    for endpoint in endpoints {
        let outcome = probe_endpoint(client, vendor, endpoint, timeouts).await;
        match outcome {
            ProbeOutcome::Other { .. } => last = Some(outcome),
            definitive => return definitive,
        }
    }
    last.unwrap_or(ProbeOutcome::Other { status: None, detail: "探测失败".to_owned() })
}

async fn probe_endpoint(
    client: &BuiltClient,
    vendor: &Vendor,
    endpoint: &crate::config::Endpoint,
    timeouts: &Timeouts,
) -> ProbeOutcome {
    let started = Instant::now();
    let url = models_url(vendor, endpoint);
    let request = apply_auth(client.client.get(url), vendor, endpoint.protocol);
    let response = match transport::send(request, timeouts, client.has_proxy).await {
        Ok(response) => response,
        Err(error) => {
            return match error.kind {
                TransportErrorKind::Connect if error.via_proxy => {
                    ProbeOutcome::ProxyFailed { detail: error.detail }
                }
                _ => ProbeOutcome::Unreachable { detail: error.detail },
            };
        }
    };
    let status = response.status;
    let bytes = match response.read_to_end(MAX_PROBE_BODY).await {
        Ok(bytes) => bytes,
        Err(error) => {
            return ProbeOutcome::Unreachable { detail: error.detail };
        }
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;
    if (200..300).contains(&status) {
        let models = serde_json::from_slice::<serde_json::Value>(&bytes).ok().map(|body| {
            match endpoint.protocol {
                Protocol::Messages => parse_anthropic_models(&body).models.len(),
                _ => parse_openai_models(&body).0.len(),
            }
        });
        return ProbeOutcome::Ok { elapsed_ms, models };
    }
    let detail: String = String::from_utf8_lossy(&bytes).chars().take(300).collect();
    if status == 401 || status == 403 {
        ProbeOutcome::InvalidKey { status, detail }
    } else {
        ProbeOutcome::Other { status: Some(status), detail }
    }
}
