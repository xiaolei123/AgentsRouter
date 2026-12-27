//! 会话粘性：提取会话标识，记录每个会话上一次成功服务的厂商。
//!
//! 会话标识的提取优先级（规格 `routing/session-affinity`）：
//! 1. 请求头 `x-claude-code-session-id`、`x-claude-session-id`、`session_id`、`x-session-id`；
//! 2. 请求体 `prompt_cache_key`、`metadata.user_id`；
//! 3. 都没有时取"系统提示 + 前两条用户消息文本"的哈希。
//!
//! 绑定保存在进程内的 LRU 里（上限 1 万条，1 小时无请求过期）。粘性只调整
//! 目标顺序，从不阻止故障转移。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use http::HeaderMap;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ir::{ChatRequest, ContentBlock, InputItem, Role};
use crate::routing::Target;

/// 会话绑定在没有新请求多久后失效：1 小时（毫秒）。
pub const SESSION_TTL_MS: i64 = 60 * 60 * 1000;
/// 进程内最多记住的会话数。
pub const SESSION_CAPACITY: usize = 10_000;

/// 会话粘性用的时钟：毫秒时间戳。
pub type SessionClock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// 系统时钟（毫秒）。
pub fn system_clock() -> SessionClock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0)
    })
}

/// 按优先级检查的请求头。
pub const SESSION_HEADERS: [&str; 4] =
    ["x-claude-code-session-id", "x-claude-session-id", "session_id", "x-session-id"];

/// 提取会话标识。
pub fn extract_session_key(headers: &HeaderMap, body: &Value, request: &ChatRequest) -> String {
    for name in SESSION_HEADERS {
        if let Some(value) = headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return value.to_owned();
        }
    }
    if let Some(key) = body
        .get("prompt_cache_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return key.to_owned();
    }
    if let Some(user) = body
        .get("metadata")
        .and_then(|metadata| metadata.get("user_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return user.to_owned();
    }
    conversation_prefix_hash(request)
}

/// 以"系统提示 + 前两条用户消息文本"计算的哈希。
pub fn conversation_prefix_hash(request: &ChatRequest) -> String {
    let mut hasher = Sha256::new();
    for system in &request.system {
        hasher.update(system.as_bytes());
        hasher.update(b"\n");
    }
    hasher.update(b"--\n");
    let mut users = 0;
    for item in &request.items {
        if users >= 2 {
            break;
        }
        if let InputItem::Message { role: Role::User, content } = item {
            for text in content.iter().filter_map(ContentBlock::as_text) {
                hasher.update(text.as_bytes());
            }
            hasher.update(b"\n");
            users += 1;
        }
    }
    let digest = hasher.finalize();
    let mut out = String::from("h:");
    for byte in digest.iter().take(12) {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[derive(Debug, Clone)]
struct Binding {
    vendor_id: String,
    last_seen_ms: i64,
    /// 单调递增的访问序号，时间戳相同时用它判 LRU。
    seq: u64,
}

#[derive(Default)]
struct Inner {
    bindings: HashMap<String, Binding>,
    seq: u64,
}

/// 会话粘性存储。
pub struct SessionAffinity {
    inner: Mutex<Inner>,
    clock: SessionClock,
    capacity: usize,
    ttl_ms: i64,
}

impl Default for SessionAffinity {
    fn default() -> Self {
        Self::new(system_clock())
    }
}

impl SessionAffinity {
    /// 用指定时钟新建（默认上限 1 万条、1 小时过期）。
    pub fn new(clock: SessionClock) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            clock,
            capacity: SESSION_CAPACITY,
            ttl_ms: SESSION_TTL_MS,
        }
    }

    /// 调整容量上限（测试用）。
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity.max(1);
        self
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next_seq(inner: &mut Inner) -> u64 {
        inner.seq += 1;
        inner.seq
    }

    /// 记录某会话上一次成功服务的厂商。
    pub fn bind(&self, session: &str, vendor_id: &str) {
        let now = self.now();
        let mut inner = self.lock();
        let seq = Self::next_seq(&mut inner);
        inner.bindings.insert(
            session.to_owned(),
            Binding { vendor_id: vendor_id.to_owned(), last_seen_ms: now, seq },
        );
        if inner.bindings.len() > self.capacity {
            // 先清过期的，再按最久未使用淘汰。
            let ttl = self.ttl_ms;
            inner.bindings.retain(|_, binding| now - binding.last_seen_ms <= ttl);
            while inner.bindings.len() > self.capacity {
                let Some(oldest) = inner
                    .bindings
                    .iter()
                    .min_by_key(|(_, binding)| binding.seq)
                    .map(|(session, _)| session.clone())
                else {
                    break;
                };
                inner.bindings.remove(&oldest);
            }
        }
    }

    /// 查询某会话绑定的厂商；超过 1 小时没有请求则失效并清除。
    ///
    /// 读到绑定视为该会话来了新请求：刷新时间戳（滑动过期）。
    pub fn bound_vendor(&self, session: &str) -> Option<String> {
        let now = self.now();
        let mut inner = self.lock();
        let expired = inner
            .bindings
            .get(session)
            .is_some_and(|binding| now - binding.last_seen_ms > self.ttl_ms);
        if expired {
            inner.bindings.remove(session);
            return None;
        }
        let seq = {
            inner.seq += 1;
            inner.seq
        };
        inner.bindings.get_mut(session).map(|binding| {
            binding.last_seen_ms = now;
            binding.seq = seq;
            binding.vendor_id.clone()
        })
    }

    /// 忘记某会话的绑定。
    pub fn forget(&self, session: &str) {
        self.lock().bindings.remove(session);
    }

    /// 清空全部绑定。
    pub fn clear(&self) {
        self.lock().bindings.clear();
    }

    /// 当前记住的会话数。
    pub fn len(&self) -> usize {
        self.lock().bindings.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 按粘性调整目标顺序：绑定的厂商在本次目标列表里且 `is_available` 判为可用时，
    /// 把它（的各个目标）稳定地移到最前面；否则顺序不变。
    ///
    /// `session` 为 `None`（没有会话标识或用户关闭了粘性）时原样返回。
    pub fn apply(
        &self,
        session: Option<&str>,
        targets: Vec<Target>,
        is_available: impl Fn(&Target) -> bool,
    ) -> Vec<Target> {
        let Some(session) = session else {
            return targets;
        };
        let Some(bound) = self.bound_vendor(session) else {
            return targets;
        };
        let bound_available =
            targets.iter().any(|target| target.vendor_id == bound && is_available(target));
        if !bound_available {
            return targets;
        }
        let (mut front, rest): (Vec<Target>, Vec<Target>) = targets
            .into_iter()
            .partition(|target| target.vendor_id == bound && is_available(target));
        front.extend(rest);
        front
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Protocol;
    use std::sync::atomic::{AtomicI64, Ordering};

    fn make_request(system: &[&str], user_messages: &[&str]) -> ChatRequest {
        let mut request = ChatRequest::new("alias");
        request.system = system.iter().map(|text| (*text).to_owned()).collect();
        for (index, text) in user_messages.iter().enumerate() {
            if index > 0 {
                request.items.push(InputItem::message(Role::Assistant, "好的"));
            }
            request.items.push(InputItem::message(Role::User, *text));
        }
        request
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().expect("合法头值"));
        }
        map
    }

    fn target(vendor: &str) -> Target {
        Target {
            vendor_id: vendor.to_owned(),
            protocol: Protocol::Messages,
            upstream_model: "m".to_owned(),
        }
    }

    #[test]
    fn header_priority_order() {
        let request = make_request(&[], &["hi"]);
        let body = Value::Null;
        let all = headers(&[
            ("x-session-id", "d"),
            ("session_id", "c"),
            ("x-claude-session-id", "b"),
            ("x-claude-code-session-id", "a"),
        ]);
        assert_eq!(extract_session_key(&all, &body, &request), "a");
        let without_first =
            headers(&[("x-session-id", "d"), ("session_id", "c"), ("x-claude-session-id", "b")]);
        assert_eq!(extract_session_key(&without_first, &body, &request), "b");
        let without_second = headers(&[("x-session-id", "d"), ("session_id", "c")]);
        assert_eq!(extract_session_key(&without_second, &body, &request), "c");
        let only_last = headers(&[("x-session-id", "d")]);
        assert_eq!(extract_session_key(&only_last, &body, &request), "d");
        // 空白值不算。
        let blank = headers(&[("x-claude-code-session-id", "   "), ("x-session-id", "d")]);
        assert_eq!(extract_session_key(&blank, &body, &request), "d");
    }

    #[test]
    fn body_fields_then_conversation_hash() {
        let request = make_request(&["你是助手"], &["第一个问题", "第二个问题", "第三个问题"]);
        let body = serde_json::json!({
            "prompt_cache_key": "cache-key-1",
            "metadata": { "user_id": "user-x-session-abc" }
        });
        assert_eq!(extract_session_key(&HeaderMap::new(), &body, &request), "cache-key-1");

        let body = serde_json::json!({ "metadata": { "user_id": "user_123_session_abc" } });
        assert_eq!(extract_session_key(&HeaderMap::new(), &body, &request), "user_123_session_abc");

        // 哈希：系统提示与前两条用户消息决定标识。
        let body = Value::Null;
        let key = extract_session_key(&HeaderMap::new(), &body, &request);
        assert!(key.starts_with("h:"), "{key}");
        assert_eq!(key.len(), 2 + 24);
        // 第三条用户消息变化不影响。
        let mut longer = request.clone();
        longer.items.push(InputItem::message(Role::User, "追问"));
        assert_eq!(extract_session_key(&HeaderMap::new(), &body, &longer), key);
        // 第二条用户消息变化会影响。
        let changed = make_request(&["你是助手"], &["第一个问题", "改了第二个问题", "第三个问题"]);
        assert_ne!(extract_session_key(&HeaderMap::new(), &body, &changed), key);
        // 系统提示变化会影响。
        let other_system = make_request(&["别的系统提示"], &["第一个问题", "第二个问题"]);
        assert_ne!(extract_session_key(&HeaderMap::new(), &body, &other_system), key);
    }

    #[test]
    fn sticks_to_last_successful_vendor_when_available() {
        let affinity = SessionAffinity::default();
        affinity.bind("s1", "B");
        let ordered =
            affinity.apply(Some("s1"), vec![target("A"), target("B"), target("C")], |_| true);
        let vendors: Vec<&str> = ordered.iter().map(|t| t.vendor_id.as_str()).collect();
        assert_eq!(vendors, vec!["B", "A", "C"], "上次成功的厂商排到首位");
    }

    #[test]
    fn bound_vendor_not_in_targets_keeps_normal_order() {
        let affinity = SessionAffinity::default();
        affinity.bind("s1", "Z");
        let ordered = affinity.apply(Some("s1"), vec![target("A"), target("B")], |_| true);
        assert_eq!(
            ordered.iter().map(|t| t.vendor_id.as_str()).collect::<Vec<_>>(),
            vec!["A", "B"]
        );
        // 没有绑定、或没有会话标识：顺序不变。
        let ordered = affinity.apply(Some("unknown"), vec![target("A"), target("B")], |_| true);
        assert_eq!(ordered[0].vendor_id, "A");
        let ordered = affinity.apply(None, vec![target("B"), target("A")], |_| true);
        assert_eq!(ordered[0].vendor_id, "B");
    }

    #[test]
    fn unavailable_bound_vendor_does_not_block_failover() {
        let affinity = SessionAffinity::default();
        affinity.bind("s1", "B");
        // 绑定厂商处于冷却（不可用）：保持正常顺序，粘性不阻止切换。
        let ordered = affinity
            .apply(Some("s1"), vec![target("A"), target("B")], |target| target.vendor_id != "B");
        assert_eq!(
            ordered.iter().map(|t| t.vendor_id.as_str()).collect::<Vec<_>>(),
            vec!["A", "B"]
        );
    }

    #[test]
    fn binding_expires_after_one_hour_without_requests() {
        let now = Arc::new(AtomicI64::new(1_000_000));
        let clock_now = Arc::clone(&now);
        let affinity = SessionAffinity::new(Arc::new(move || clock_now.load(Ordering::SeqCst)));
        affinity.bind("s1", "B");
        assert_eq!(affinity.bound_vendor("s1").as_deref(), Some("B"));

        // 59 分钟时有请求：仍然绑定，并且时间戳后移。
        now.fetch_add(59 * 60 * 1000, Ordering::SeqCst);
        assert_eq!(affinity.bound_vendor("s1").as_deref(), Some("B"));
        // 再过 59 分钟（距上次访问 59 分钟）：仍有效。
        now.fetch_add(59 * 60 * 1000, Ordering::SeqCst);
        assert_eq!(affinity.bound_vendor("s1").as_deref(), Some("B"));
        // 超过 1 小时无请求：失效。
        now.fetch_add(61 * 60 * 1000, Ordering::SeqCst);
        assert_eq!(affinity.bound_vendor("s1"), None);
        let ordered = affinity.apply(Some("s1"), vec![target("A"), target("B")], |_| true);
        assert_eq!(ordered[0].vendor_id, "A", "过期后按正常顺序");
    }

    #[test]
    fn sessions_do_not_affect_each_other() {
        let affinity = SessionAffinity::default();
        affinity.bind("s1", "B");
        affinity.bind("s2", "A");
        // 会话 1 改绑到 C，不影响会话 2。
        affinity.bind("s1", "C");
        assert_eq!(affinity.bound_vendor("s1").as_deref(), Some("C"));
        assert_eq!(affinity.bound_vendor("s2").as_deref(), Some("A"));
        let ordered = affinity.apply(Some("s2"), vec![target("B"), target("A")], |_| true);
        assert_eq!(ordered[0].vendor_id, "A");
    }

    #[test]
    fn lru_evicts_least_recently_used_when_capacity_is_reached() {
        let now = Arc::new(AtomicI64::new(1_000_000));
        let clock_now = Arc::clone(&now);
        let affinity = SessionAffinity::new(Arc::new(move || clock_now.load(Ordering::SeqCst)))
            .with_capacity(2);
        affinity.bind("s1", "A");
        affinity.bind("s2", "B");
        // 访问 s1，让它变成最近使用。
        assert_eq!(affinity.bound_vendor("s1").as_deref(), Some("A"));
        affinity.bind("s3", "C");
        assert_eq!(affinity.len(), 2);
        assert_eq!(affinity.bound_vendor("s2"), None, "最久未使用的 s2 被淘汰");
        assert_eq!(affinity.bound_vendor("s1").as_deref(), Some("A"));
        assert_eq!(affinity.bound_vendor("s3").as_deref(), Some("C"));
        affinity.forget("s1");
        assert_eq!(affinity.bound_vendor("s1"), None);
        affinity.clear();
        assert!(affinity.is_empty());
    }
}
