//! 统一的脱敏与截断：厂商密钥、出口访问密钥不进入日志或发给客户端的错误体。
//!
//! 规则（设计 D17）：
//! - 把文本里出现的所有已配置密钥（各厂商的密钥与出口访问密钥）替换为 `sk-***`；
//! - 截断到 500 字符；
//! - 先脱敏再截断，避免密钥恰好跨在截断边界上泄露前半个。
//!
//! 请求体与响应体不记录，日志里只留错误信息、尝试轨迹与用量。

/// 错误信息保留的最大字符数。
pub const MAX_ERROR_CHARS: usize = 500;
/// 密钥的脱敏替代文本。
pub const REDACTED: &str = "sk-***";

/// 一组已知密钥的脱敏器。
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// 按长度从长到短排列，避免长密钥被短密钥先替换掉一部分。
    secrets: Vec<String>,
}

impl Redactor {
    /// 用一组密钥构造；空串与过短的片段会被忽略。
    pub fn new(secrets: impl IntoIterator<Item = String>) -> Self {
        let mut secrets: Vec<String> = secrets
            .into_iter()
            .map(|secret| secret.trim().to_owned())
            .filter(|secret| secret.len() >= 4)
            .collect();
        secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        secrets.dedup();
        Self { secrets }
    }

    /// 收集一份配置快照里的全部密钥：各厂商密钥 + 出口访问密钥。
    pub fn from_snapshot(snapshot: &crate::snapshot::ConfigSnapshot) -> Self {
        let mut secrets: Vec<String> =
            snapshot.vendors.iter().map(|vendor| vendor.api_key.clone()).collect();
        if !snapshot.settings.access_key.is_empty() {
            secrets.push(snapshot.settings.access_key.clone());
        }
        Self::new(secrets)
    }

    /// 已知密钥的数量。
    pub fn len(&self) -> usize {
        self.secrets.len()
    }

    /// 是否没有已知密钥。
    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    /// 只做密钥替换，不截断。
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for secret in &self.secrets {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), REDACTED);
            }
        }
        out
    }

    /// 脱敏并截断到 500 字符。
    pub fn sanitize(&self, text: &str) -> String {
        truncate_chars(&self.redact(text), MAX_ERROR_CHARS)
    }
}

/// 把错误信息截断到 500 字符（按字符而不是字节）。
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        text.chars().take(max_chars).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redactor() -> Redactor {
        Redactor::new([
            "sk-vendor-secret-AAAA".to_owned(),
            "sk-vendor-secret-AAAA-longer".to_owned(),
            "sk-ar-access-key".to_owned(),
            "".to_owned(),
            "ab".to_owned(),
        ])
    }

    #[test]
    fn replaces_all_configured_secrets() {
        let r = redactor();
        assert_eq!(r.len(), 3, "空串和过短片段被忽略");
        let text = "Incorrect API key provided: sk-vendor-secret-AAAA-longer. Also saw sk-vendor-secret-AAAA and sk-ar-access-key.";
        let out = r.sanitize(text);
        assert!(!out.contains("sk-vendor-secret-AAAA"), "{out}");
        assert!(!out.contains("sk-ar-access-key"), "{out}");
        assert_eq!(out.matches(REDACTED).count(), 3, "{out}");
        assert!(out.contains("Incorrect API key provided"), "{out}");
    }

    #[test]
    fn longer_secret_is_replaced_first() {
        let r = redactor();
        // 长密钥包含短密钥：先替换长的，剩下不会被拆成半截。
        let out = r.redact("key=sk-vendor-secret-AAAA-longer");
        assert_eq!(out, format!("key={REDACTED}"));
    }

    #[test]
    fn truncates_to_500_chars_after_redaction() {
        let r = redactor();
        let secret = "sk-vendor-secret-AAAA";
        // 让密钥恰好跨在 500 字符的边界上：脱敏后长度变短，再截断，不会漏出半截密钥。
        let mut text = "x".repeat(494);
        text.push_str(secret);
        text.push_str(&"y".repeat(200));
        let out = r.sanitize(&text);
        assert_eq!(out.chars().count(), MAX_ERROR_CHARS);
        assert!(!out.contains("sk-vendor"), "截断不能漏出密钥片段: {out}");
        assert!(
            out.ends_with("xxxxxxsk-***"),
            "脱敏后的完整形式应在边界内: {}",
            &out[out.len() - 20..]
        );
    }

    #[test]
    fn multibyte_text_truncates_by_chars() {
        let text = "错".repeat(600);
        let out = truncate_chars(&text, MAX_ERROR_CHARS);
        assert_eq!(out.chars().count(), 500);
        assert_eq!(out.len(), 500 * 3, "每个汉字 3 字节");
    }

    #[test]
    fn short_text_untouched() {
        let r = redactor();
        assert_eq!(r.sanitize("请求失败：余额不足"), "请求失败：余额不足");
        assert_eq!(r.sanitize(""), "");
        let empty = Redactor::new(Vec::<String>::new());
        assert!(empty.is_empty());
        assert_eq!(
            empty.sanitize("sk-vendor-secret-AAAA"),
            "sk-vendor-secret-AAAA",
            "没有配置密钥时不改文本"
        );
    }
}
