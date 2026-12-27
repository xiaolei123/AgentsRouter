//! 不透明推理状态的信封。
//!
//! 厂商会在推理内容上附带只有它自己能验证的状态：Anthropic 风格的思考签名与
//! 加密思考块、Responses 风格的 `encrypted_content`。多轮工具调用时客户端会把
//! 它们原样带回来，而下一轮可能落到另一家厂商，所以系统不透传原始值，而是把
//! 原始值连同签发厂商一起封进一个信封交给客户端：
//!
//! ```text
//! ar1.<base64url(JSON {"v":1,"iss":"<厂商 id>","p":{...原始状态...}})>
//! ```
//!
//! 还原时只有签发厂商与当前目标一致才换回原始值，否则整块丢弃（规格：跨厂商
//! 的推理状态不转发）。不是信封的值（例如别的工具留下的原始签名）一律视为
//! 无效状态。

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};

/// 信封前缀。
pub const ENVELOPE_PREFIX: &str = "ar1.";
/// 当前信封版本。
const ENVELOPE_VERSION: u8 = 1;

/// 厂商原始的推理状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpaquePayload {
    /// Anthropic 风格的思考块：可见文本加签名。
    Thinking {
        /// 思考文本。
        text: String,
        /// 厂商签名。
        signature: String,
    },
    /// Anthropic 风格的加密思考块。
    RedactedThinking {
        /// 厂商给的加密数据。
        data: String,
    },
    /// Responses 风格的推理项。
    EncryptedReasoning {
        /// 推理项 id，可能没有。
        item_id: Option<String>,
        /// 加密内容。
        encrypted_content: String,
        /// 摘要文本，多段。
        summary: Vec<String>,
    },
}

/// 带签发厂商的推理状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueState {
    /// 签发厂商的内部 id。
    pub issuer: String,
    /// 原始状态。
    pub payload: OpaquePayload,
}

/// 线上传输的信封形状。
#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u8,
    iss: String,
    p: OpaquePayload,
}

impl OpaqueState {
    /// 新建一个状态。
    pub fn new(issuer: impl Into<String>, payload: OpaquePayload) -> Self {
        Self { issuer: issuer.into(), payload }
    }

    /// 是否由指定厂商签发。
    pub fn issued_by(&self, vendor_id: &str) -> bool {
        self.issuer == vendor_id
    }

    /// 编码成信封字符串。
    pub fn encode(&self) -> String {
        let envelope =
            Envelope { v: ENVELOPE_VERSION, iss: self.issuer.clone(), p: self.payload.clone() };
        // 状态只含字符串与整数，序列化不会失败；万一失败就用空对象占位。
        let body = serde_json::to_vec(&envelope).unwrap_or_else(|_| b"{}".to_vec());
        format!("{ENVELOPE_PREFIX}{}", URL_SAFE_NO_PAD.encode(body))
    }

    /// 从信封字符串还原；不是信封或版本不支持时返回 `None`。
    pub fn decode(token: &str) -> Option<Self> {
        let raw = token.strip_prefix(ENVELOPE_PREFIX)?;
        let body = URL_SAFE_NO_PAD.decode(raw).ok()?;
        let envelope: Envelope = serde_json::from_slice(&body).ok()?;
        if envelope.v != ENVELOPE_VERSION {
            return None;
        }
        Some(Self { issuer: envelope.iss, payload: envelope.p })
    }

    /// 从信封字符串还原，并要求签发厂商与 `vendor_id` 一致。
    pub fn decode_for(token: &str, vendor_id: &str) -> Option<Self> {
        let state = Self::decode(token)?;
        state.issued_by(vendor_id).then_some(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_roundtrip() {
        let state = OpaqueState::new(
            "vendor-a",
            OpaquePayload::Thinking {
                text: "先查天气".to_owned(),
                signature: "eqZmVyc2ln".to_owned(),
            },
        );
        let token = state.encode();
        assert!(token.starts_with(ENVELOPE_PREFIX));
        assert!(!token.contains('='), "base64url 不带填充");
        assert_eq!(OpaqueState::decode(&token), Some(state));
    }

    #[test]
    fn encrypted_reasoning_roundtrip() {
        let state = OpaqueState::new(
            "vendor-b",
            OpaquePayload::EncryptedReasoning {
                item_id: Some("rs_abc".to_owned()),
                encrypted_content: "gAAAA".to_owned(),
                summary: vec!["想了想".to_owned()],
            },
        );
        let token = state.encode();
        assert_eq!(OpaqueState::decode(&token), Some(state.clone()));
        assert_eq!(OpaqueState::decode_for(&token, "vendor-b"), Some(state));
    }

    #[test]
    fn issuer_mismatch_is_rejected() {
        let token = OpaqueState::new(
            "vendor-a",
            OpaquePayload::RedactedThinking { data: "opaque".to_owned() },
        )
        .encode();
        // 换了一家厂商：能解出信封，但不还原。
        assert!(OpaqueState::decode_for(&token, "vendor-b").is_none());
        assert!(OpaqueState::decode(&token).is_some());
    }

    #[test]
    fn foreign_values_are_not_envelopes() {
        assert!(OpaqueState::decode("eqZmVyc2ln").is_none());
        assert!(OpaqueState::decode("").is_none());
        assert!(OpaqueState::decode("ar1.not-base64!").is_none());
        assert!(OpaqueState::decode("ar1.bnVsbA").is_none(), "合法 base64 但不是信封 JSON");
    }

    #[test]
    fn unknown_version_is_rejected() {
        // {"v":2,"iss":"x","p":{"thinking":{"text":"a","signature":"b"}}}
        let legacy = format!(
            "{ENVELOPE_PREFIX}{}",
            URL_SAFE_NO_PAD
                .encode(br#"{"v":2,"iss":"x","p":{"thinking":{"text":"a","signature":"b"}}}"#)
        );
        assert!(OpaqueState::decode(&legacy).is_none());
    }
}
