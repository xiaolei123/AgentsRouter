//! 失败类别：把各厂商五花八门的错误表现归一成少数几类。
//!
//! 分类规则表与求值器见 `classify`；这里只放类别本身，供健康登记、尝试轨迹与
//! 界面共用。

use serde::{Deserialize, Serialize};

/// 一次上游失败的类别（客户端取消单列为取消，不属于失败类别）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    /// 凭据失效（密钥无效、鉴权失败）。
    Credential,
    /// 额度耗尽（欠费、余额不足、配额用完）。
    Quota,
    /// 模型不可用（该端点不提供这个模型）。
    ModelUnavailable,
    /// 限流。
    RateLimit,
    /// 瞬时故障（5xx、超时、连接失败）。
    Transient,
    /// 地区受限。
    RegionBlocked,
    /// 请求本身的问题（上下文超长、内容被拒等）。
    RequestFault,
    /// 未识别（无法归类时兜底，仍会切换）。
    Unknown,
}

impl FailureClass {
    /// 写进日志与响应头的稳定标识。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Credential => "credential",
            Self::Quota => "quota",
            Self::ModelUnavailable => "model_unavailable",
            Self::RateLimit => "rate_limit",
            Self::Transient => "transient",
            Self::RegionBlocked => "region_blocked",
            Self::RequestFault => "request_fault",
            Self::Unknown => "unknown",
        }
    }

    /// 界面与日志里的中文名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Credential => "密钥无效",
            Self::Quota => "额度耗尽",
            Self::ModelUnavailable => "模型不可用",
            Self::RateLimit => "限流",
            Self::Transient => "瞬时故障",
            Self::RegionBlocked => "地区受限",
            Self::RequestFault => "请求问题",
            Self::Unknown => "未识别",
        }
    }

    /// 是否应该切换到下一个目标。
    pub fn should_switch(self) -> bool {
        self != Self::RequestFault
    }

    /// 是否记入厂商健康度。
    pub fn affects_health(self) -> bool {
        !matches!(self, Self::RequestFault)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_flags() {
        assert!(FailureClass::Credential.should_switch());
        assert!(FailureClass::Unknown.should_switch());
        assert!(!FailureClass::RequestFault.should_switch());
        assert!(!FailureClass::RequestFault.affects_health());
        assert!(FailureClass::Transient.affects_health());
        assert_eq!(FailureClass::Quota.as_str(), "quota");
        assert_eq!(FailureClass::Quota.label(), "额度耗尽");
        assert_eq!(
            serde_json::to_string(&FailureClass::RegionBlocked).unwrap(),
            "\"region_blocked\""
        );
    }
}
