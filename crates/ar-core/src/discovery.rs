//! 模型发现的调度：何时拉取、失败退避、并发去重，以及与配置快照的联动。
//!
//! 触发时机：
//! - 保存厂商后立即拉取（[`Trigger::Save`]，不受退避限制）；
//! - 启动时刷新超过 24 小时的列表（[`Trigger::Startup`]）；
//! - 请求未知模型时同步刷新过期列表，至多等 5 秒（[`Trigger::UnknownModel`]）；
//! - 手动刷新（[`Trigger::Manual`]，不受退避与新鲜度限制）。
//!
//! 拉取失败后 5 分钟内不再自动重试（`Startup` 与 `UnknownModel` 受此限制）。

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::Vendor;
use crate::snapshot::ConfigState;
use crate::store::{DiscoveredModel, DiscoveryState, Store};
use crate::upstream::client::ClientRegistry;
use crate::upstream::models::fetch_models;
use crate::upstream::transport::Timeouts;

/// 列表的新鲜期：24 小时。
pub const FRESH_FOR: i64 = 24 * 3600;
/// 失败后的自动重试退避：5 分钟。
pub const FAILURE_BACKOFF: i64 = 5 * 60;
/// 未知模型触发同步刷新时的默认等待上限。
pub const UNKNOWN_MODEL_WAIT: Duration = Duration::from_secs(5);

/// 时钟：返回 Unix 秒。测试里换成假时钟。
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// 系统时钟。
pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0)
    })
}

/// 一次拉取的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetched {
    /// 模型。
    pub models: Vec<DiscoveredModel>,
    /// 跳过的坏条目。
    pub skipped: usize,
}

/// 模型列表的获取方式；真实实现走 HTTP，测试里换成脚本。
pub trait ModelFetcher: Send + Sync {
    /// 拉取某厂商全部端点的模型并合并。
    fn fetch<'a>(
        &'a self,
        vendor: &'a Vendor,
    ) -> Pin<Box<dyn Future<Output = Result<Fetched, String>> + Send + 'a>>;
}

/// 用真实 HTTP 客户端拉取：遍历厂商的所有端点，合并去重；任一成功即算成功。
pub struct HttpModelFetcher {
    /// 按厂商缓存的 HTTP 客户端。
    pub clients: Arc<ClientRegistry>,
}

impl ModelFetcher for HttpModelFetcher {
    fn fetch<'a>(
        &'a self,
        vendor: &'a Vendor,
    ) -> Pin<Box<dyn Future<Output = Result<Fetched, String>> + Send + 'a>> {
        Box::pin(async move {
            let client = self.clients.client_for(vendor).map_err(|error| error.to_string())?;
            let timeouts = Timeouts::from_config(&vendor.timeouts);
            let mut merged: Vec<DiscoveredModel> = Vec::new();
            let mut skipped = 0usize;
            let mut errors: Vec<String> = Vec::new();
            let mut any_ok = false;
            for endpoint in &vendor.endpoints {
                match fetch_models(&client, vendor, endpoint, &timeouts).await {
                    Ok(outcome) => {
                        any_ok = true;
                        skipped += outcome.skipped;
                        for model in outcome.models {
                            if !merged.iter().any(|existing| existing.model_id == model.model_id) {
                                merged.push(model);
                            }
                        }
                    }
                    Err(error) => errors.push(format!("{}: {error}", endpoint.protocol)),
                }
            }
            if any_ok {
                Ok(Fetched { models: merged, skipped })
            } else {
                Err(errors.join("；"))
            }
        })
    }
}

/// 什么触发了这次拉取。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// 保存厂商（新建或改动地址、密钥）。
    Save,
    /// 启动时刷新过期列表。
    Startup,
    /// 请求了未知模型。
    UnknownModel,
    /// 用户手动刷新。
    Manual,
}

impl Trigger {
    /// 是否跳过失败退避。
    fn bypasses_backoff(self) -> bool {
        matches!(self, Trigger::Save | Trigger::Manual)
    }
}

/// 一次刷新的结果。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum RefreshOutcome {
    /// 拉取成功。
    Updated {
        /// 拉到的模型数。
        fetched: usize,
        /// 跳过的坏条目数。
        skipped: usize,
    },
    /// 拉取失败，已记录原因与时间。
    Failed {
        /// 失败原因。
        error: String,
    },
    /// 因为失败退避而跳过。
    SkippedBackoff,
    /// 列表仍然新鲜而跳过。
    SkippedFresh,
}

/// 模型发现调度器。
pub struct Discovery {
    store: Arc<Store>,
    config: Arc<ConfigState>,
    fetcher: Arc<dyn ModelFetcher>,
    clock: Clock,
    /// 未知模型触发时的等待上限；默认 5 秒，测试里调小。
    unknown_model_wait: Duration,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Discovery {
    /// 新建调度器。
    pub fn new(
        store: Arc<Store>,
        config: Arc<ConfigState>,
        fetcher: Arc<dyn ModelFetcher>,
        clock: Clock,
    ) -> Self {
        Self {
            store,
            config,
            fetcher,
            clock,
            unknown_model_wait: UNKNOWN_MODEL_WAIT,
            locks: Mutex::new(HashMap::new()),
        }
    }

    /// 调整未知模型触发的等待上限（测试用）。
    pub fn with_unknown_model_wait(mut self, wait: Duration) -> Self {
        self.unknown_model_wait = wait;
        self
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn vendor_lock(&self, vendor_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(
            locks
                .entry(vendor_id.to_owned())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    fn state_of(&self, vendor_id: &str) -> DiscoveryState {
        self.store.discovery_state(vendor_id).ok().flatten().unwrap_or_else(|| DiscoveryState {
            vendor_id: vendor_id.to_owned(),
            ..DiscoveryState::default()
        })
    }

    /// 刷新一个厂商；同一厂商的并发刷新会排队。
    pub async fn refresh(&self, vendor: &Vendor, trigger: Trigger) -> RefreshOutcome {
        let lock = self.vendor_lock(&vendor.id);
        let _guard = lock.lock().await;
        let now = self.now();
        let mut state = self.state_of(&vendor.id);

        if !trigger.bypasses_backoff()
            && state.last_error.is_some()
            && state.last_attempt_at.is_some_and(|at| now - at < FAILURE_BACKOFF)
        {
            return RefreshOutcome::SkippedBackoff;
        }
        if trigger == Trigger::Startup && state.fetched_at.is_some_and(|at| now - at < FRESH_FOR) {
            return RefreshOutcome::SkippedFresh;
        }

        match self.fetcher.fetch(vendor).await {
            Ok(fetched) => {
                let count = fetched.models.len();
                if let Err(error) =
                    self.store.replace_discovered_models(&vendor.id, &fetched.models, now)
                {
                    return RefreshOutcome::Failed {
                        error: format!("写入模型列表失败: {error}")
                    };
                }
                state.fetched_at = Some(now);
                state.last_attempt_at = Some(now);
                state.last_error = None;
                state.skipped = fetched.skipped as i64;
                let _ = self.store.set_discovery_state(&state);
                let _ = self.config.reload(&self.store);
                RefreshOutcome::Updated { fetched: count, skipped: fetched.skipped }
            }
            Err(error) => {
                state.last_attempt_at = Some(now);
                state.last_error = Some(error.clone());
                let _ = self.store.set_discovery_state(&state);
                RefreshOutcome::Failed { error }
            }
        }
    }

    /// 按 id 刷新（从存储读出厂商）。
    pub async fn refresh_by_id(&self, vendor_id: &str, trigger: Trigger) -> RefreshOutcome {
        match self.store.get_vendor(vendor_id) {
            Ok(Some(vendor)) => self.refresh(&vendor, trigger).await,
            Ok(None) => RefreshOutcome::Failed { error: format!("找不到厂商 {vendor_id}") },
            Err(error) => RefreshOutcome::Failed { error: error.to_string() },
        }
    }

    /// 启动时刷新所有过期（超过 24 小时或从未拉取）的厂商列表。
    pub async fn refresh_stale_on_startup(&self) -> Vec<(String, RefreshOutcome)> {
        let Ok(vendors) = self.store.list_vendors() else {
            return Vec::new();
        };
        let now = self.now();
        let mut results = Vec::new();
        for vendor in vendors {
            let state = self.state_of(&vendor.id);
            let stale = state.fetched_at.is_none_or(|at| now - at >= FRESH_FOR);
            if stale {
                let outcome = self.refresh(&vendor, Trigger::Startup).await;
                results.push((vendor.id.clone(), outcome));
            }
        }
        results
    }

    /// 未知模型触发：刷新已过期的厂商列表（每个至多等 5 秒，总计也受同一上限约束），
    /// 最后返回该模型名是否已经出现在任一厂商的列表里。
    pub async fn unknown_model_refresh(&self, model: &str) -> bool {
        let Ok(vendors) = self.store.list_vendors() else {
            return false;
        };
        let deadline = tokio::time::Instant::now() + self.unknown_model_wait;
        let now = self.now();
        for vendor in vendors.iter().filter(|vendor| vendor.enabled) {
            let state = self.state_of(&vendor.id);
            let fresh = state.fetched_at.is_some_and(|at| now - at < FRESH_FOR);
            if fresh {
                continue;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let outcome =
                tokio::time::timeout(remaining, self.refresh(vendor, Trigger::UnknownModel)).await;
            match outcome {
                Ok(RefreshOutcome::Updated { .. }) => {
                    if self.model_known(model) {
                        return true;
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        self.model_known(model)
    }

    /// 某个模型名是否已出现在任一厂商的模型列表里。
    pub fn model_known(&self, model: &str) -> bool {
        self.store
            .list_models()
            .map(|models| {
                models
                    .iter()
                    .any(|record| record.is_chat && record.model_id.eq_ignore_ascii_case(model))
            })
            .unwrap_or(false)
    }
}

impl crate::failover::UnknownModelPolicy for Discovery {
    fn refresh<'a>(&'a self, model: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move { self.unknown_model_refresh(model).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Endpoint;
    use crate::protocol::Protocol;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    struct FakeFetcher {
        calls: AtomicUsize,
        results: Mutex<Vec<Result<Fetched, String>>>,
        delay: Duration,
    }

    impl FakeFetcher {
        fn new(results: Vec<Result<Fetched, String>>) -> Arc<Self> {
            Arc::new(Self {
                calls: AtomicUsize::new(0),
                results: Mutex::new(results),
                delay: Duration::ZERO,
            })
        }

        fn with_delay(mut self: Arc<Self>, delay: Duration) -> Arc<Self> {
            Arc::get_mut(&mut self).expect("单引用").delay = delay;
            self
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl ModelFetcher for FakeFetcher {
        fn fetch<'a>(
            &'a self,
            _vendor: &'a Vendor,
        ) -> Pin<Box<dyn Future<Output = Result<Fetched, String>> + Send + 'a>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                if !self.delay.is_zero() {
                    tokio::time::sleep(self.delay).await;
                }
                let mut results = self.results.lock().unwrap();
                if results.is_empty() {
                    Ok(Fetched::default())
                } else {
                    results.remove(0)
                }
            })
        }
    }

    fn chat_vendor() -> Vendor {
        let mut vendor = Vendor::new("测试", "key");
        vendor.endpoints = vec![Endpoint {
            protocol: Protocol::ChatCompletions,
            base_url: "https://api.example.com/v1".to_owned(),
        }];
        vendor
    }

    fn model(id: &str) -> DiscoveredModel {
        DiscoveredModel { model_id: id.to_owned(), is_chat: true }
    }

    struct Harness {
        store: Arc<Store>,
        config: Arc<ConfigState>,
        clock: Arc<AtomicI64>,
    }

    impl Harness {
        fn new(vendor: &Vendor) -> Self {
            let store = Arc::new(Store::open_in_memory().unwrap());
            store.save_vendor(vendor, 1).unwrap();
            let config =
                Arc::new(ConfigState::new(crate::snapshot::ConfigSnapshot::load(&store).unwrap()));
            Self { store, config, clock: Arc::new(AtomicI64::new(1_000_000)) }
        }

        fn discovery(&self, fetcher: Arc<FakeFetcher>) -> Discovery {
            let clock: Clock = {
                let clock = Arc::clone(&self.clock);
                Arc::new(move || clock.load(Ordering::SeqCst))
            };
            Discovery::new(Arc::clone(&self.store), Arc::clone(&self.config), fetcher, clock)
        }

        fn advance(&self, seconds: i64) {
            self.clock.fetch_add(seconds, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn save_trigger_fetches_models_and_refreshes_snapshot() {
        let vendor = chat_vendor();
        let harness = Harness::new(&vendor);
        let fetcher = FakeFetcher::new(vec![Ok(Fetched {
            models: vec![model("glm-4.6"), model("glm-5")],
            skipped: 1,
        })]);
        let discovery = harness.discovery(fetcher.clone());
        assert!(harness.config.snapshot().models.is_empty());

        let outcome = discovery.refresh(&vendor, Trigger::Save).await;
        assert_eq!(outcome, RefreshOutcome::Updated { fetched: 2, skipped: 1 });
        assert_eq!(fetcher.calls(), 1);
        let models = harness.store.list_models().unwrap();
        assert_eq!(models.len(), 2);
        // 新请求立即读到新快照。
        assert_eq!(harness.config.snapshot().models.len(), 2);
        let state = harness.store.discovery_state(&vendor.id).unwrap().unwrap();
        assert_eq!(state.fetched_at, Some(1_000_000));
        assert_eq!(state.last_error, None);
        assert_eq!(state.skipped, 1);
    }

    #[tokio::test]
    async fn startup_refreshes_only_stale_lists() {
        let vendor = chat_vendor();
        let harness = Harness::new(&vendor);
        let fetcher = FakeFetcher::new(vec![
            Ok(Fetched { models: vec![model("m1")], skipped: 0 }),
            Ok(Fetched::default()),
        ]);
        let discovery = harness.discovery(fetcher.clone());

        // 从未拉取过：算过期，会被刷新。
        let results = discovery.refresh_stale_on_startup().await;
        assert_eq!(results.len(), 1);
        assert!(matches!(results[0].1, RefreshOutcome::Updated { fetched: 1, .. }));
        assert_eq!(fetcher.calls(), 1);

        // 刚拉过（1 小时后）：不刷新。
        harness.advance(3600);
        let results = discovery.refresh_stale_on_startup().await;
        assert!(results.is_empty());
        assert_eq!(fetcher.calls(), 1);

        // 超过 24 小时：刷新。
        harness.advance(24 * 3600);
        let results = discovery.refresh_stale_on_startup().await;
        assert_eq!(results.len(), 1);
        assert_eq!(fetcher.calls(), 2);

        // 显式 Startup 触发在新鲜期内跳过。
        let outcome = discovery.refresh(&vendor, Trigger::Startup).await;
        assert_eq!(outcome, RefreshOutcome::SkippedFresh);
        assert_eq!(fetcher.calls(), 2);
    }

    #[tokio::test]
    async fn unknown_model_triggers_sync_refresh_within_budget() {
        let vendor = chat_vendor();
        let harness = Harness::new(&vendor);
        let fetcher = FakeFetcher::new(vec![Ok(Fetched {
            models: vec![model("brand-new-model")],
            skipped: 0,
        })]);
        let discovery = harness.discovery(fetcher.clone());

        // 从未拉取过：同步刷新后找到模型。
        assert!(discovery.unknown_model_refresh("brand-new-model").await);
        assert_eq!(fetcher.calls(), 1);

        // 列表新鲜时不再刷新；找不到就是找不到。
        assert!(!discovery.unknown_model_refresh("does-not-exist").await);
        assert_eq!(fetcher.calls(), 1);

        // 列表再次过期，但刷新没有带来目标模型：返回 false。
        harness.advance(25 * 3600);
        let fetcher2 =
            FakeFetcher::new(vec![Ok(Fetched { models: vec![model("other-model")], skipped: 0 })]);
        let discovery2 = harness.discovery(fetcher2.clone());
        assert!(!discovery2.unknown_model_refresh("brand-new-model").await);
        assert_eq!(fetcher2.calls(), 1, "过期后确实刷新了一次");
    }

    #[tokio::test]
    async fn sync_refresh_gives_up_after_wait_budget() {
        let vendor = chat_vendor();
        let harness = Harness::new(&vendor);
        let fetcher =
            FakeFetcher::new(vec![Ok(Fetched { models: vec![model("slow-model")], skipped: 0 })])
                .with_delay(Duration::from_millis(500));
        let discovery =
            harness.discovery(fetcher.clone()).with_unknown_model_wait(Duration::from_millis(30));
        let started = std::time::Instant::now();
        assert!(!discovery.unknown_model_refresh("slow-model").await);
        assert!(started.elapsed() < Duration::from_millis(400), "至多等设定的时间就返回");
    }

    #[tokio::test]
    async fn failure_sets_five_minute_backoff_but_manual_bypasses_it() {
        let vendor = chat_vendor();
        let harness = Harness::new(&vendor);
        let fetcher = FakeFetcher::new(vec![
            Err("连接超时".to_owned()),
            Ok(Fetched { models: vec![model("m1")], skipped: 0 }),
            Err("又失败".to_owned()),
            Ok(Fetched { models: vec![model("m2")], skipped: 0 }),
        ]);
        let discovery = harness.discovery(fetcher.clone());

        // 第一次失败。
        let outcome = discovery.refresh(&vendor, Trigger::Save).await;
        assert_eq!(outcome, RefreshOutcome::Failed { error: "连接超时".to_owned() });
        let state = harness.store.discovery_state(&vendor.id).unwrap().unwrap();
        assert_eq!(state.last_error.as_deref(), Some("连接超时"));
        assert_eq!(state.last_attempt_at, Some(1_000_000));

        // 30 秒后未知模型触发：退避中，不发起拉取。
        harness.advance(30);
        let outcome = discovery.refresh(&vendor, Trigger::UnknownModel).await;
        assert_eq!(outcome, RefreshOutcome::SkippedBackoff);
        assert_eq!(fetcher.calls(), 1);
        assert!(!discovery.unknown_model_refresh("m1").await);
        assert_eq!(fetcher.calls(), 1, "退避期间未知模型触发也不拉取");

        // 手动刷新不受退避限制。
        let outcome = discovery.refresh(&vendor, Trigger::Manual).await;
        assert!(matches!(outcome, RefreshOutcome::Updated { fetched: 1, .. }));
        assert_eq!(fetcher.calls(), 2);

        // 成功后 last_error 清空，退避解除。
        let state = harness.store.discovery_state(&vendor.id).unwrap().unwrap();
        assert_eq!(state.last_error, None);

        // 再失败一次；超过 5 分钟后自动重试恢复。
        let outcome = discovery.refresh(&vendor, Trigger::Manual).await;
        assert!(matches!(outcome, RefreshOutcome::Failed { .. }));
        assert_eq!(fetcher.calls(), 3);
        harness.advance(301);
        // 用 UnknownModel 触发（它不看新鲜度，只看退避）。
        let outcome = discovery.refresh(&vendor, Trigger::UnknownModel).await;
        assert!(matches!(outcome, RefreshOutcome::Updated { fetched: 1, .. }));
        assert_eq!(fetcher.calls(), 4);
    }

    #[tokio::test]
    async fn refresh_by_id_reads_vendor_from_store() {
        let vendor = chat_vendor();
        let harness = Harness::new(&vendor);
        let fetcher = FakeFetcher::new(vec![Ok(Fetched::default())]);
        let discovery = harness.discovery(fetcher);
        assert!(matches!(
            discovery.refresh_by_id(&vendor.id, Trigger::Manual).await,
            RefreshOutcome::Updated { fetched: 0, .. }
        ));
        assert!(matches!(
            discovery.refresh_by_id("missing", Trigger::Manual).await,
            RefreshOutcome::Failed { .. }
        ));
    }
}
