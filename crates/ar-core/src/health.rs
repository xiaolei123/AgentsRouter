//! 健康登记：厂商、端点、端点+模型三级范围的冷却、熔断计数、探测许可与手动恢复。
//!
//! - **厂商级**（凭据失效、额度耗尽）：冷却 30 分钟，影响该厂商的全部端点与模型。
//! - **端点和模型级**（模型不可用）：冷却 10 分钟，只影响该端点上的这个模型。
//! - **端点级**（限流、地区受限、瞬时故障、未识别）：冷却各自时长。瞬时故障连续
//!   3 次触发熔断 60 秒；熔断到期后进入半开状态，只放行探测请求，成功才恢复。
//!
//! 冷却或熔断中的目标每 2 秒至多放行一个探测请求；窗口内的其余请求直接得到
//! 该目标最近一次的失败结果（由上层回放，不再发往上游）。
//!
//! 健康状态不持久化，重启后恢复干净，符合直觉。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

use crate::failure::FailureClass;
use crate::protocol::Protocol;

/// 凭据失效的冷却时长。
pub const CREDENTIAL_COOLDOWN: Duration = Duration::from_secs(30 * 60);
/// 额度耗尽的冷却时长。
pub const QUOTA_COOLDOWN: Duration = Duration::from_secs(30 * 60);
/// 模型不可用的冷却时长。
pub const MODEL_COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// 地区受限的冷却时长。
pub const REGION_COOLDOWN: Duration = Duration::from_secs(60);
/// 限流没有等待提示时的冷却时长。
pub const RATE_LIMIT_DEFAULT_COOLDOWN: Duration = Duration::from_secs(60);
/// 限流遵守上游等待时间时的上限。
pub const RATE_LIMIT_MAX_COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// 瞬时故障的单次冷却时长。
pub const TRANSIENT_COOLDOWN: Duration = Duration::from_secs(20);
/// 未识别失败的冷却时长。
pub const UNKNOWN_COOLDOWN: Duration = Duration::from_secs(20);
/// 连续瞬时失败多少次触发熔断。
pub const BREAKER_THRESHOLD: u32 = 3;
/// 熔断持续时间。
pub const BREAKER_OPEN: Duration = Duration::from_secs(60);
/// 冷却中的目标两次探测之间的最小间隔（毫秒）。
pub const PROBE_WINDOW_MS: i64 = 2_000;

/// 健康登记用的时钟：返回毫秒时间戳。测试里换成假时钟。
pub type HealthClock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// 系统时钟（毫秒）。
pub fn system_clock() -> HealthClock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0)
    })
}

/// 类别的默认冷却时长（限流会按上游的等待时间调整）。
pub fn default_cooldown(class: FailureClass) -> Duration {
    match class {
        FailureClass::Credential => CREDENTIAL_COOLDOWN,
        FailureClass::Quota => QUOTA_COOLDOWN,
        FailureClass::ModelUnavailable => MODEL_COOLDOWN,
        FailureClass::RateLimit => RATE_LIMIT_DEFAULT_COOLDOWN,
        FailureClass::RegionBlocked => REGION_COOLDOWN,
        FailureClass::Transient => TRANSIENT_COOLDOWN,
        FailureClass::RequestFault => Duration::ZERO,
        FailureClass::Unknown => UNKNOWN_COOLDOWN,
    }
}

/// 健康状态的范围。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    /// 整个厂商。
    Vendor(String),
    /// 厂商的某个协议端点。
    Endpoint(String, Protocol),
    /// 厂商某个端点上的某个模型。
    EndpointModel(String, Protocol, String),
}

/// 被检查的目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetRef {
    /// 厂商 id。
    pub vendor_id: String,
    /// 端点协议。
    pub protocol: Protocol,
    /// 上游模型名。
    pub model: String,
}

impl TargetRef {
    /// 构造目标引用。
    pub fn new(vendor_id: impl Into<String>, protocol: Protocol, model: impl Into<String>) -> Self {
        Self { vendor_id: vendor_id.into(), protocol, model: model.into() }
    }

    fn scopes(&self) -> [Scope; 3] {
        [
            Scope::EndpointModel(self.vendor_id.clone(), self.protocol, self.model.clone()),
            Scope::Endpoint(self.vendor_id.clone(), self.protocol),
            Scope::Vendor(self.vendor_id.clone()),
        ]
    }
}

/// 最近一次失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastFailure {
    /// 类别。
    pub class: FailureClass,
    /// 上游状态码（有的话）。
    pub status: Option<u16>,
    /// 错误说明（已脱敏）。
    pub message: String,
    /// 发生时间（毫秒）。
    pub at_ms: i64,
}

/// 放行结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    /// 目标健康，正常发送。
    Normal,
    /// 冷却或熔断中的探测请求（每 2 秒至多一个）。
    Probe,
    /// 探测窗口内：不发往上游，直接回放最近一次失败。
    Replay(LastFailure),
}

/// 目标的健康状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    /// 正常。
    Normal,
    /// 冷却中。
    Cooling,
    /// 熔断中。
    BreakerOpen,
    /// 熔断到期后的半开状态：等待探测成功。
    HalfOpen,
}

#[derive(Debug, Clone, Default)]
struct ScopeState {
    cooldown_until: Option<i64>,
    cooldown_reason: Option<FailureClass>,
    cooldown_message: Option<String>,
    consecutive_transient: u32,
    /// `Some` 表示熔断计数已触发；值大于当前时间时熔断中，否则处于半开。
    breaker_until: Option<i64>,
    /// 最近一次尝试（正常请求或探测）的时间。
    last_attempt_at: Option<i64>,
    last_failure: Option<LastFailure>,
}

impl ScopeState {
    /// 当前是否阻挡正常请求；返回存在时的状态。熔断优先于普通冷却。
    fn blocking_state(&self, now: i64) -> Option<HealthState> {
        match self.breaker_until {
            Some(until) if until > now => return Some(HealthState::BreakerOpen),
            Some(_) => return Some(HealthState::HalfOpen),
            None => {}
        }
        if self.cooldown_until.is_some_and(|until| until > now) {
            return Some(HealthState::Cooling);
        }
        None
    }

    fn is_clear(&self) -> bool {
        self.cooldown_until.is_none()
            && self.breaker_until.is_none()
            && self.consecutive_transient == 0
            && self.last_failure.is_none()
            && self.last_attempt_at.is_none()
    }

    fn failure_view(&self, now: i64) -> LastFailure {
        self.last_failure.clone().unwrap_or(LastFailure {
            class: self.cooldown_reason.unwrap_or(FailureClass::Unknown),
            status: None,
            message: self.cooldown_message.clone().unwrap_or_default(),
            at_ms: now,
        })
    }
}

/// 健康状态的一个快照行（界面展示用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScopeReport {
    /// 厂商 id。
    pub vendor_id: String,
    /// 端点协议（厂商级为 `None`）。
    pub protocol: Option<Protocol>,
    /// 模型名（只有模型级才有）。
    pub model: Option<String>,
    /// 状态。
    pub state: HealthState,
    /// 原因。
    pub reason: Option<FailureClass>,
    /// 原因说明。
    pub message: Option<String>,
    /// 预计恢复时间（毫秒时间戳）。
    pub until_ms: Option<i64>,
    /// 连续瞬时失败次数。
    pub consecutive_transient: u32,
}

/// 健康登记表。
pub struct Health {
    inner: Mutex<HashMap<Scope, ScopeState>>,
    clock: HealthClock,
}

impl Default for Health {
    fn default() -> Self {
        Self::new(system_clock())
    }
}

impl Health {
    /// 用指定时钟新建。
    pub fn new(clock: HealthClock) -> Self {
        Self { inner: Mutex::new(HashMap::new()), clock }
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Scope, ScopeState>> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 目标当前是否健康可用（没有任何冷却或熔断阻挡）。
    pub fn is_available(&self, target: &TargetRef) -> bool {
        let now = self.now();
        let inner = self.lock();
        target
            .scopes()
            .iter()
            .all(|scope| inner.get(scope).is_none_or(|state| state.blocking_state(now).is_none()))
    }

    /// 目标当前的状态。
    pub fn state_of(&self, target: &TargetRef) -> HealthState {
        let now = self.now();
        let inner = self.lock();
        for scope in target.scopes() {
            if let Some(state) = inner.get(&scope).and_then(|state| state.blocking_state(now)) {
                return state;
            }
        }
        HealthState::Normal
    }

    /// 目标被阻挡时，最早到期的解除时间（毫秒时间戳）；半开状态返回当前时间。
    pub fn blocked_until(&self, target: &TargetRef) -> Option<i64> {
        let now = self.now();
        let inner = self.lock();
        let mut earliest: Option<i64> = None;
        for scope in target.scopes() {
            let Some(state) = inner.get(&scope) else {
                continue;
            };
            if let Some(until) = state.cooldown_until.filter(|until| *until > now) {
                earliest = Some(earliest.map_or(until, |current| current.min(until)));
            }
            if let Some(until) = state.breaker_until {
                // 半开状态视为"现在"即可尝试探测。
                let end = until.max(now);
                earliest = Some(earliest.map_or(end, |current| current.min(end)));
            }
        }
        earliest
    }

    /// 申请放行一个目标请求：健康时正常放行；冷却或熔断中每 2 秒放行一个探测；
    /// 窗口内的其余请求直接得到最近一次失败。
    pub fn admit(&self, target: &TargetRef) -> Admission {
        let now = self.now();
        let mut inner = self.lock();
        let mut blocking: Option<(Scope, HealthState)> = None;
        for scope in target.scopes() {
            if let Some(scope_state) = inner.get(&scope) {
                if let Some(state) = scope_state.blocking_state(now) {
                    blocking = Some((scope, state));
                    break;
                }
            }
        }
        let Some((scope, _state)) = blocking else {
            return Admission::Normal;
        };
        let Some(scope_state) = inner.get_mut(&scope) else {
            return Admission::Normal;
        };
        if let Some(last) = scope_state.last_attempt_at {
            if now - last < PROBE_WINDOW_MS {
                return Admission::Replay(scope_state.failure_view(now));
            }
        }
        scope_state.last_attempt_at = Some(now);
        Admission::Probe
    }

    /// 记录一次成功：清除该目标涉及的厂商、端点、模型三级状态。
    pub fn record_success(&self, target: &TargetRef) {
        let mut inner = self.lock();
        for scope in target.scopes() {
            inner.remove(&scope);
        }
    }

    /// 记录一次失败：按类别落到对应范围并设置冷却。
    ///
    /// `RequestFault` 不改变健康状态。`RateLimit` 的冷却由 `cooldown` 传入（按
    /// 上游的等待时间算好）；其他类别用 [`default_cooldown`]。
    pub fn record_failure(
        &self,
        target: &TargetRef,
        class: FailureClass,
        retry_after: Option<Duration>,
        status: Option<u16>,
        message: &str,
    ) {
        if !class.affects_health() {
            return;
        }
        let now = self.now();
        let cooldown = match class {
            FailureClass::RateLimit => {
                retry_after.unwrap_or(RATE_LIMIT_DEFAULT_COOLDOWN).min(RATE_LIMIT_MAX_COOLDOWN)
            }
            other => default_cooldown(other),
        };
        let cooldown_ms = cooldown.as_millis() as i64;
        let scope = match class {
            FailureClass::Credential | FailureClass::Quota => {
                Scope::Vendor(target.vendor_id.clone())
            }
            FailureClass::ModelUnavailable => Scope::EndpointModel(
                target.vendor_id.clone(),
                target.protocol,
                target.model.clone(),
            ),
            _ => Scope::Endpoint(target.vendor_id.clone(), target.protocol),
        };
        let mut inner = self.lock();
        let state = inner.entry(scope).or_default();
        let until = now + cooldown_ms;
        state.cooldown_until =
            Some(state.cooldown_until.map_or(until, |existing| existing.max(until)));
        state.cooldown_reason = Some(class);
        state.cooldown_message = Some(message.to_owned());
        state.last_failure =
            Some(LastFailure { class, status, message: message.to_owned(), at_ms: now });
        // 这次的失败本身就是最近一次尝试；探测窗口从它开始算。
        state.last_attempt_at = Some(now);
        if class == FailureClass::Transient {
            state.consecutive_transient = state.consecutive_transient.saturating_add(1);
            let half_open_failure = state.breaker_until.is_some();
            if state.consecutive_transient >= BREAKER_THRESHOLD || half_open_failure {
                state.breaker_until = Some(now + BREAKER_OPEN.as_millis() as i64);
            }
        }
    }

    /// 手动恢复：清除某厂商的全部冷却与熔断状态。
    pub fn clear_vendor(&self, vendor_id: &str) {
        let mut inner = self.lock();
        inner.retain(|scope, _| match scope {
            Scope::Vendor(id) | Scope::Endpoint(id, _) | Scope::EndpointModel(id, _, _) => {
                id != vendor_id
            }
        });
    }

    /// 清除全部状态（测试与"重置"用）。
    pub fn clear_all(&self) {
        self.lock().clear();
    }

    /// 列出当前所有非正常状态（界面展示与测试用）。
    pub fn active_issues(&self) -> Vec<ScopeReport> {
        let now = self.now();
        let inner = self.lock();
        let mut reports = Vec::new();
        for (scope, state) in inner.iter() {
            let Some(health) = state.blocking_state(now) else {
                continue;
            };
            let (vendor_id, protocol, model) = match scope {
                Scope::Vendor(id) => (id.clone(), None, None),
                Scope::Endpoint(id, protocol) => (id.clone(), Some(*protocol), None),
                Scope::EndpointModel(id, protocol, model) => {
                    (id.clone(), Some(*protocol), Some(model.clone()))
                }
            };
            let until_ms = match health {
                HealthState::Cooling => state.cooldown_until,
                HealthState::BreakerOpen => state.breaker_until,
                HealthState::HalfOpen | HealthState::Normal => None,
            };
            reports.push(ScopeReport {
                vendor_id,
                protocol,
                model,
                state: health,
                reason: state.cooldown_reason,
                message: state.cooldown_message.clone(),
                until_ms,
                consecutive_transient: state.consecutive_transient,
            });
        }
        reports.sort_by(|a, b| {
            (a.vendor_id.as_str(), a.protocol.map(|protocol| protocol.as_str()), a.model.as_deref())
                .cmp(&(
                    b.vendor_id.as_str(),
                    b.protocol.map(|protocol| protocol.as_str()),
                    b.model.as_deref(),
                ))
        });
        reports
    }

    /// 清理已经完全不阻挡请求、也没有历史意义的状态（可选的内存整理）。
    pub fn prune_expired(&self) {
        let now = self.now();
        let mut inner = self.lock();
        inner.retain(|_, state| {
            state.blocking_state(now).is_some()
                || !state.is_clear() && state.cooldown_until.is_some_and(|until| until > now)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    struct Harness {
        health: Health,
        now: Arc<AtomicI64>,
    }

    impl Harness {
        fn new() -> Self {
            let now = Arc::new(AtomicI64::new(1_000_000));
            let clock_now = Arc::clone(&now);
            let health = Health::new(Arc::new(move || clock_now.load(Ordering::SeqCst)));
            Self { health, now }
        }

        fn advance(&self, ms: i64) {
            self.now.fetch_add(ms, Ordering::SeqCst);
        }

        fn ms(&self) -> i64 {
            self.now.load(Ordering::SeqCst)
        }
    }

    fn target(model: &str) -> TargetRef {
        TargetRef::new("vendor-a", Protocol::Messages, model)
    }

    fn other_vendor(model: &str) -> TargetRef {
        TargetRef::new("vendor-b", Protocol::ChatCompletions, model)
    }

    #[test]
    fn credential_failure_cools_vendor_for_30_minutes() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(&a, FailureClass::Credential, None, Some(401), "密钥无效");
        assert!(!h.health.is_available(&a));
        // 同一厂商的其他模型、其他端点同样被挡。
        let other_model = TargetRef::new("vendor-a", Protocol::ChatCompletions, "m2");
        assert!(!h.health.is_available(&other_model));
        assert_eq!(h.health.state_of(&other_model), HealthState::Cooling);
        // 其他厂商不受影响。
        assert!(h.health.is_available(&other_vendor("m1")));

        // 30 分钟后恢复；到期后的第一个请求正常放行。
        h.advance(30 * 60 * 1000 - 1);
        assert!(!h.health.is_available(&a));
        h.advance(1);
        assert!(h.health.is_available(&a));
        assert_eq!(h.health.admit(&a), Admission::Normal);
    }

    #[test]
    fn model_unavailable_only_cools_that_model_on_that_endpoint() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(
            &a,
            FailureClass::ModelUnavailable,
            None,
            Some(404),
            "model_not_found",
        );
        assert!(!h.health.is_available(&a));
        // 同厂商的另一个模型不受影响。
        let other_model = TargetRef::new("vendor-a", Protocol::Messages, "m2");
        assert!(h.health.is_available(&other_model));
        // 同模型在另一协议端点上也不受影响。
        let other_endpoint = TargetRef::new("vendor-a", Protocol::ChatCompletions, "m1");
        assert!(h.health.is_available(&other_endpoint));

        h.advance(10 * 60 * 1000);
        assert!(h.health.is_available(&a), "模型不可用冷却 10 分钟");
    }

    #[test]
    fn rate_limit_uses_given_wait_time_endpoint_scope() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(
            &a,
            FailureClass::RateLimit,
            Some(Duration::from_secs(120)),
            Some(429),
            "slow down",
        );
        assert!(!h.health.is_available(&a));
        // 端点级：其他模型也被挡。
        assert!(!h.health.is_available(&TargetRef::new("vendor-a", Protocol::Messages, "m2")));
        h.advance(119_000);
        assert!(!h.health.is_available(&a));
        h.advance(1_000);
        assert!(h.health.is_available(&a), "冷却时长取上游给的 120 秒");
        assert_eq!(h.health.admit(&a), Admission::Normal);
    }

    #[test]
    fn rate_limit_wait_time_capped_at_10_minutes_and_defaults_to_60s() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(
            &a,
            FailureClass::RateLimit,
            Some(Duration::from_secs(3600)),
            Some(429),
            "wait a day",
        );
        h.advance(10 * 60 * 1000);
        assert!(h.health.is_available(&a), "上限 10 分钟");

        let b = other_vendor("m1");
        h.health.record_failure(&b, FailureClass::RateLimit, None, Some(429), "slow");
        h.advance(59_000);
        assert!(!h.health.is_available(&b));
        h.advance(1_000);
        assert!(h.health.is_available(&b), "没有等待提示时冷却 60 秒");
    }

    #[test]
    fn region_and_unknown_cool_endpoint_for_short_durations() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(
            &a,
            FailureClass::RegionBlocked,
            None,
            Some(403),
            "unsupported_country_region_territory",
        );
        h.advance(59_000);
        assert!(!h.health.is_available(&a));
        h.advance(1_000);
        assert!(h.health.is_available(&a), "地区受限冷却 60 秒");

        h.health.record_failure(&a, FailureClass::Unknown, None, Some(404), "<html>");
        h.advance(19_000);
        assert!(!h.health.is_available(&a));
        h.advance(1_000);
        assert!(h.health.is_available(&a), "未识别冷却 20 秒");
    }

    #[test]
    fn transient_failures_breaker_opens_after_three() {
        let h = Harness::new();
        let a = target("m1");
        for round in 1..=2 {
            h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "unavailable");
            assert_eq!(h.health.state_of(&a), HealthState::Cooling);
            assert!(h
                .health
                .active_issues()
                .iter()
                .all(|issue| issue.state == HealthState::Cooling));
            h.advance(20_000);
            assert!(h.health.is_available(&a), "第 {round} 次瞬时失败只冷却 20 秒，不熔断");
        }
        h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "unavailable");
        assert_eq!(h.health.state_of(&a), HealthState::BreakerOpen, "连续 3 次触发熔断");
        h.advance(20_000);
        assert_eq!(h.health.state_of(&a), HealthState::BreakerOpen, "20 秒后仍在熔断中");
        h.advance(40_000);
        assert_eq!(h.health.state_of(&a), HealthState::HalfOpen, "60 秒后进入半开，等待探测");
        assert!(!h.health.is_available(&a), "半开状态只放行探测");
    }

    #[test]
    fn half_open_probe_success_recovers_and_failure_reopens_breaker() {
        let h = Harness::new();
        let a = target("m1");
        for _ in 0..3 {
            h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "unavailable");
        }
        h.advance(60_000);
        assert_eq!(h.health.state_of(&a), HealthState::HalfOpen);
        h.advance(5_000); // 探测窗口已过
        assert_eq!(h.health.admit(&a), Admission::Probe, "熔断到期后放行探测");
        assert!(
            matches!(h.health.admit(&a), Admission::Replay(_)),
            "探测后的 2 秒内其余请求回放上次失败"
        );

        // 探测失败：重新熔断 60 秒。
        h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "still down");
        assert_eq!(h.health.state_of(&a), HealthState::BreakerOpen);
        h.advance(59_000);
        assert_eq!(h.health.state_of(&a), HealthState::BreakerOpen);
        h.advance(1_000);
        assert_eq!(h.health.state_of(&a), HealthState::HalfOpen);

        // 探测成功：恢复并清零计数。
        h.advance(2_000);
        assert_eq!(h.health.admit(&a), Admission::Probe);
        h.health.record_success(&a);
        assert!(h.health.is_available(&a));
        assert_eq!(h.health.state_of(&a), HealthState::Normal);
        assert!(h.health.active_issues().is_empty());
    }

    #[test]
    fn success_resets_consecutive_transient_count() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "x");
        h.advance(20_000);
        h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "x");
        h.advance(20_000);
        h.health.record_success(&a);
        // 计数清零后，再一次瞬时失败不应触发熔断。
        h.health.record_failure(&a, FailureClass::Transient, None, Some(503), "x");
        assert_eq!(h.health.state_of(&a), HealthState::Cooling);
        let issue = h.health.active_issues().into_iter().next().expect("有一条冷却记录");
        assert_eq!(issue.consecutive_transient, 1);
    }

    #[test]
    fn probe_throttle_allows_one_probe_every_two_seconds() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(&a, FailureClass::Credential, None, Some(401), "bad key");
        // 刚失败：2 秒内的请求直接得到最近一次失败，不发往上游。
        match h.health.admit(&a) {
            Admission::Replay(last) => {
                assert_eq!(last.class, FailureClass::Credential);
                assert_eq!(last.status, Some(401));
                assert_eq!(last.message, "bad key");
            }
            other => panic!("应是 Replay: {other:?}"),
        }
        h.advance(1_999);
        assert!(matches!(h.health.admit(&a), Admission::Replay(_)), "2 秒内仍是回放");
        h.advance(1);
        assert_eq!(h.health.admit(&a), Admission::Probe, "满 2 秒放行一个探测");
        assert!(matches!(h.health.admit(&a), Admission::Replay(_)), "探测后的窗口内其余请求回放");
        h.advance(2_000);
        assert_eq!(h.health.admit(&a), Admission::Probe, "再过 2 秒又放行一个探测");
    }

    #[test]
    fn manual_recovery_clears_all_scopes_of_vendor_only() {
        let h = Harness::new();
        let a = target("m1");
        let b = other_vendor("m1");
        h.health.record_failure(&a, FailureClass::Quota, None, Some(402), "余额不足");
        h.health.record_failure(&b, FailureClass::Quota, None, Some(402), "余额不足");
        assert_eq!(h.health.active_issues().len(), 2);
        h.health.clear_vendor("vendor-a");
        assert!(h.health.is_available(&a));
        assert_eq!(h.health.admit(&a), Admission::Normal);
        assert!(!h.health.is_available(&b), "其他厂商不受影响");
        assert_eq!(h.health.active_issues().len(), 1);
    }

    #[test]
    fn request_fault_does_not_touch_health() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(
            &a,
            FailureClass::RequestFault,
            None,
            Some(400),
            "context length exceeded",
        );
        assert!(h.health.is_available(&a));
        assert!(h.health.active_issues().is_empty());
    }

    #[test]
    fn reports_include_reason_and_recovery_time() {
        let h = Harness::new();
        let a = target("m1");
        h.health.record_failure(&a, FailureClass::Credential, None, Some(401), "密钥无效");
        let issues = h.health.active_issues();
        assert_eq!(issues.len(), 1);
        let issue = &issues[0];
        assert_eq!(issue.vendor_id, "vendor-a");
        assert_eq!(issue.protocol, None);
        assert_eq!(issue.model, None);
        assert_eq!(issue.state, HealthState::Cooling);
        assert_eq!(issue.reason, Some(FailureClass::Credential));
        assert_eq!(issue.message.as_deref(), Some("密钥无效"));
        assert_eq!(issue.until_ms, Some(h.ms() + 30 * 60 * 1000));
        assert_eq!(h.health.blocked_until(&a), Some(h.ms() + 30 * 60 * 1000));
    }
}
