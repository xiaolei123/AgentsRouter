//! 不可变配置快照与变更通知。
//!
//! 处理请求时只读取快照（一个 `Arc`），读操作无锁；配置变更时从存储重新加载
//! 生成新快照，整体替换并通知订阅者。这样修改后的新请求立即看到新配置，正在
//! 处理的请求继续使用旧快照，互不影响。

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use tokio::sync::watch;

use crate::config::{ModelOverride, RouteRule, Settings, Vendor};
use crate::store::{ModelRecord, Store, StoreResult};

/// 某一时刻的完整配置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigSnapshot {
    /// 全部厂商，按优先级（数值小在前）再按名称排序。
    pub vendors: Vec<Vendor>,
    /// 全部模型。
    pub models: Vec<ModelRecord>,
    /// 模型覆盖，键为 `(vendor_id, model_id)`。
    pub overrides: HashMap<(String, String), ModelOverride>,
    /// 路由规则（别名与排除厂商）。
    pub route_rules: Vec<RouteRule>,
    /// 全局设置。
    pub settings: Settings,
}

impl ConfigSnapshot {
    /// 从存储加载一份完整快照。
    pub fn load(store: &Store) -> StoreResult<Self> {
        let mut vendors = store.list_vendors()?;
        // 存储已按优先级排序；这里再按同一规则稳定排序一次。
        vendors.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.name.cmp(&b.name)));
        Ok(Self {
            vendors,
            models: store.list_models()?,
            overrides: store.list_model_overrides()?,
            route_rules: store.list_route_rules()?,
            settings: store.load_settings()?,
        })
    }

    /// 按 id 找厂商。
    pub fn vendor(&self, id: &str) -> Option<&Vendor> {
        self.vendors.iter().find(|vendor| vendor.id == id)
    }

    /// 全部启用的厂商，按优先级排序。
    pub fn enabled_vendors(&self) -> impl Iterator<Item = &Vendor> {
        self.vendors.iter().filter(|vendor| vendor.enabled)
    }

    /// 某个厂商的某个模型是否被隐藏（覆盖里明确为隐藏才算）。
    pub fn is_hidden(&self, vendor_id: &str, model_id: &str) -> bool {
        self.overrides
            .get(&(vendor_id.to_owned(), model_id.to_owned()))
            .and_then(|value| value.hidden)
            .unwrap_or(false)
    }

    /// 某个厂商的模型覆盖。
    pub fn override_of(&self, vendor_id: &str, model_id: &str) -> Option<&ModelOverride> {
        self.overrides.get(&(vendor_id.to_owned(), model_id.to_owned()))
    }

    /// 模型名对应的路由规则。
    pub fn route_rule(&self, name: &str) -> Option<&RouteRule> {
        self.route_rules.iter().find(|rule| rule.name == name)
    }

    /// 某厂商的模型清单。
    pub fn models_of<'a>(
        &'a self,
        vendor_id: &'a str,
    ) -> impl Iterator<Item = &'a ModelRecord> + 'a {
        self.models.iter().filter(move |model| model.vendor_id == vendor_id)
    }
}

/// 共享的配置状态：当前快照 + 变更通知。
pub struct ConfigState {
    current: RwLock<Arc<ConfigSnapshot>>,
    version: watch::Sender<u64>,
}

impl ConfigState {
    /// 用初始快照构造。
    pub fn new(snapshot: ConfigSnapshot) -> Self {
        let (version, _) = watch::channel(1);
        Self { current: RwLock::new(Arc::new(snapshot)), version }
    }

    /// 当前快照。
    pub fn snapshot(&self) -> Arc<ConfigSnapshot> {
        let guard = self.current.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(&guard)
    }

    /// 替换快照并通知订阅者。
    pub fn replace(&self, snapshot: ConfigSnapshot) {
        {
            let mut guard = self.current.write().unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Arc::new(snapshot);
        }
        self.version.send_modify(|version| *version += 1);
    }

    /// 从存储重新加载并替换快照。
    pub fn reload(&self, store: &Store) -> StoreResult<Arc<ConfigSnapshot>> {
        let snapshot = ConfigSnapshot::load(store)?;
        self.replace(snapshot);
        Ok(self.snapshot())
    }

    /// 当前版本号；每次替换递增。
    pub fn version(&self) -> u64 {
        *self.version.borrow()
    }

    /// 订阅变更：替换后 `changed()` 会返回，读到新的版本号。
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }
}

impl Default for ConfigState {
    fn default() -> Self {
        Self::new(ConfigSnapshot::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Endpoint;
    use crate::protocol::Protocol;

    fn vendor(id: &str) -> Vendor {
        let mut vendor = Vendor::new("测试", "key");
        vendor.id = id.to_owned();
        vendor.endpoints = vec![Endpoint {
            protocol: Protocol::ChatCompletions,
            base_url: "https://api.example.com/v1".to_owned(),
        }];
        vendor
    }

    #[test]
    fn snapshot_loads_everything_from_store() {
        let store = Store::open_in_memory().unwrap();
        let mut a = vendor("a");
        a.priority = 2;
        let mut b = vendor("b");
        b.priority = 1;
        b.enabled = false;
        store.save_vendor(&a, 1).unwrap();
        store.save_vendor(&b, 1).unwrap();
        let snapshot = ConfigSnapshot::load(&store).unwrap();
        assert_eq!(
            snapshot.vendors.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert_eq!(
            snapshot.enabled_vendors().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            vec!["a"]
        );
        assert!(snapshot.vendor("b").is_some());
        assert!(snapshot.vendor("nope").is_none());

        // 修改后重新加载得到新快照。
        store.reorder_vendors(&["a".to_owned(), "b".to_owned()]).unwrap();
        let reloaded = ConfigSnapshot::load(&store).unwrap();
        assert_eq!(reloaded.vendors[0].id, "a");
    }

    #[test]
    fn new_requests_see_new_snapshot_after_change_and_subscribers_are_notified() {
        let state = ConfigState::default();
        let first = state.snapshot();
        assert!(first.vendors.is_empty());
        let mut rx = state.subscribe();
        assert_eq!(state.version(), 1);

        let mut snapshot = ConfigSnapshot::default();
        snapshot.vendors.push(vendor("a"));
        state.replace(snapshot);

        // 新请求读到的快照立即包含新配置；旧快照不可变，仍是空。
        let second = state.snapshot();
        assert_eq!(second.vendors.len(), 1);
        assert!(first.vendors.is_empty(), "已经拿到的旧快照不受影响");
        assert_eq!(state.version(), 2);

        // 订阅者收到通知并能读到新版本号。
        assert!(rx.has_changed().unwrap());
        assert_eq!(*rx.borrow_and_update(), 2);
        assert!(!rx.has_changed().unwrap());

        // 再替换一次，订阅者再次收到通知。
        state.replace(ConfigSnapshot::default());
        assert!(rx.has_changed().unwrap());
        assert_eq!(*rx.borrow_and_update(), 3);
        assert!(state.snapshot().vendors.is_empty());
    }

    #[test]
    fn reload_reads_store_and_bumps_version() {
        let store = Store::open_in_memory().unwrap();
        store.save_vendor(&vendor("a"), 1).unwrap();
        let state = ConfigState::default();
        let snapshot = state.reload(&store).unwrap();
        assert_eq!(snapshot.vendors.len(), 1);
        assert_eq!(state.version(), 2);
    }
}
