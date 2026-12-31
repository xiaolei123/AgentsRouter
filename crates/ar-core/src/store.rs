//! SQLite 存储：内置迁移、全部表的读写。
//!
//! - 连接由一个互斥锁保护，单写多读。
//! - `PRAGMA user_version` 记录数据版本；启动时逐级升级，版本比程序新时拒绝打开。
//! - 外键开启：删除厂商会级联删除它的端点、模型与发现状态。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::config::{
    AliasTarget, Endpoint, ModelOverride, ProxyConfig, Quirks, RouteRule, Settings, Timeouts,
    Vendor,
};
use crate::protocol::Protocol;

/// 当前程序支持的数据库版本。
pub const SCHEMA_VERSION: i64 = 3;

/// 存储错误。
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// SQLite 本身报错。
    #[error("数据库错误: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// 数据版本比程序新：拒绝打开并提示升级程序。
    #[error("数据版本为 {found}，高于本程序支持的 {supported}；请升级 AgentsRouter 后再打开")]
    NewerSchema {
        /// 数据库里的版本。
        found: i64,
        /// 程序支持的版本。
        supported: i64,
    },
    /// 存储里的内容格式不对。
    #[error("数据格式错误: {0}")]
    Format(String),
}

/// 存储结果类型。
pub type StoreResult<T> = Result<T, StoreError>;

/// 第一版建表语句。
const MIGRATION_1: &str = r#"
CREATE TABLE vendors (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    preset_id TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    priority INTEGER NOT NULL DEFAULT 0,
    api_key TEXT NOT NULL DEFAULT '',
    proxy_mode TEXT NOT NULL DEFAULT 'system',
    proxy_url TEXT,
    first_byte_timeout_ms INTEGER NOT NULL DEFAULT 90000,
    idle_timeout_ms INTEGER NOT NULL DEFAULT 300000,
    total_timeout_ms INTEGER,
    quirks TEXT NOT NULL DEFAULT '{}',
    models_dev_provider TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE vendor_endpoints (
    vendor_id TEXT NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    protocol TEXT NOT NULL,
    base_url TEXT NOT NULL,
    PRIMARY KEY (vendor_id, protocol)
);

CREATE TABLE models (
    vendor_id TEXT NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    model_id TEXT NOT NULL,
    is_chat INTEGER NOT NULL DEFAULT 1,
    manual INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (vendor_id, model_id)
);

CREATE TABLE model_overrides (
    vendor_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    hidden INTEGER,
    context_window INTEGER,
    max_output_tokens INTEGER,
    tool_call INTEGER,
    vision INTEGER,
    reasoning INTEGER,
    PRIMARY KEY (vendor_id, model_id)
);

CREATE TABLE discovery_state (
    vendor_id TEXT PRIMARY KEY REFERENCES vendors(id) ON DELETE CASCADE,
    fetched_at INTEGER,
    last_attempt_at INTEGER,
    last_error TEXT,
    skipped INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE aliases (
    name TEXT PRIMARY KEY,
    targets TEXT,
    excluded_vendors TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE request_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL,
    protocol TEXT NOT NULL,
    public_model TEXT NOT NULL,
    vendor_id TEXT,
    upstream_model TEXT,
    status INTEGER NOT NULL,
    ok INTEGER NOT NULL,
    stream INTEGER NOT NULL,
    cancelled INTEGER NOT NULL DEFAULT 0,
    first_byte_ms INTEGER,
    total_ms INTEGER,
    usage TEXT,
    losses TEXT,
    attempts TEXT NOT NULL,
    error TEXT
);

CREATE INDEX idx_request_logs_ts ON request_logs(ts);

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

/// 第二版：请求日志新增真实首字（首个实质内容）时间。
const MIGRATION_2: &str = r#"
ALTER TABLE request_logs ADD COLUMN first_token_ms INTEGER;
"#;

/// 第三版：请求日志新增本机请求 ID、会话标识与会话索引。
const MIGRATION_3: &str = r#"
ALTER TABLE request_logs ADD COLUMN request_id TEXT;
ALTER TABLE request_logs ADD COLUMN session_key TEXT;
CREATE INDEX idx_request_logs_session ON request_logs(session_key, id DESC);
"#;

/// 内置迁移：下标 `i` 把版本从 `i` 升到 `i + 1`。
const MIGRATIONS: &[&str] = &[MIGRATION_1, MIGRATION_2, MIGRATION_3];

/// 一个厂商条目下的模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRecord {
    /// 所属厂商。
    pub vendor_id: String,
    /// 上游模型名。
    pub model_id: String,
    /// 是否为对话类模型。
    pub is_chat: bool,
    /// 是否为用户手动添加。
    pub manual: bool,
}

/// 新拉取到的模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredModel {
    /// 上游模型名。
    pub model_id: String,
    /// 是否为对话类模型。
    pub is_chat: bool,
}

/// 某厂商的模型发现状态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryState {
    /// 所属厂商。
    pub vendor_id: String,
    /// 上次成功拉取的时间（Unix 秒）。
    pub fetched_at: Option<i64>,
    /// 上次尝试的时间（Unix 秒），无论成败。
    pub last_attempt_at: Option<i64>,
    /// 上次失败的原因。
    pub last_error: Option<String>,
    /// 上次拉取跳过的坏条目数量。
    pub skipped: i64,
}

/// 请求日志的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestLogRow {
    /// 自增 id；插入时为 `None`。
    pub id: Option<i64>,
    /// 请求开始时间（Unix 秒）。
    pub ts: i64,
    /// 客户端协议标识。
    pub protocol: String,
    /// 客户端请求的模型名。
    pub public_model: String,
    /// 最终服务（或最后尝试）的厂商 id。
    pub vendor_id: Option<String>,
    /// 上游模型名。
    pub upstream_model: Option<String>,
    /// 发给客户端的 HTTP 状态码。
    pub status: i64,
    /// 是否成功。
    pub ok: bool,
    /// 是否流式。
    pub stream: bool,
    /// 客户端是否中途断开。
    pub cancelled: bool,
    /// 首字节（响应头）耗时（毫秒）。
    pub first_byte_ms: Option<i64>,
    /// 首个实质内容到达耗时（毫秒）。
    pub first_token_ms: Option<i64>,
    /// 总耗时（毫秒）。
    pub total_ms: Option<i64>,
    /// 用量 JSON。
    pub usage: Option<String>,
    /// 转换损失 JSON 数组。
    pub losses: Option<String>,
    /// 尝试轨迹 JSON 数组。
    pub attempts: String,
    /// 脱敏后的错误信息。
    pub error: Option<String>,
    /// 本机请求 ID。
    pub request_id: Option<String>,
    /// 会话标识。
    pub session_key: Option<String>,
}

/// 按会话聚合的一条汇总。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SessionSummary {
    /// 会话标识；`None` 表示未归属会话（旧日志）。
    pub session_key: Option<String>,
    /// 筛选命中的请求数。
    pub requests: usize,
    /// 其中失败的请求数（不含取消）。
    pub failed: usize,
    /// 最早请求时间（Unix 秒）。
    pub first_ts: i64,
    /// 最新请求时间（Unix 秒）。
    pub last_ts: i64,
    /// 最新一条日志 id。
    pub last_id: i64,
    /// 涉及的厂商 id（去重、排序）。
    pub vendor_ids: Vec<String>,
    /// 涉及的公开模型名（去重、排序）。
    pub models: Vec<String>,
}

/// SQLite 存储句柄。
pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    /// 打开（必要时创建）文件数据库。
    pub fn open(path: &Path) -> StoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| StoreError::Format(format!("创建数据目录失败: {error}")))?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn, true)
    }

    /// 打开一个内存数据库（测试用）。
    pub fn open_in_memory() -> StoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn, false)
    }

    fn init(mut conn: Connection, wal: bool) -> StoreResult<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        if wal {
            // 内存库不支持 WAL；失败可忽略。
            let _ = conn.pragma_update(None, "journal_mode", "WAL");
        }
        Self::migrate(&mut conn)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// 按 `user_version` 逐级升级；版本比程序新时拒绝。
    pub fn migrate(conn: &mut Connection) -> StoreResult<()> {
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema { found: version, supported: SCHEMA_VERSION });
        }
        for (index, sql) in MIGRATIONS.iter().enumerate() {
            let next = index as i64 + 1;
            if version < next {
                let tx = conn.transaction()?;
                tx.execute_batch(sql)?;
                tx.pragma_update(None, "user_version", next)?;
                tx.commit()?;
            }
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // ---------- 厂商 ----------

    /// 列出全部厂商，按优先级（数值小在前）再按名称排序。
    pub fn list_vendors(&self) -> StoreResult<Vec<Vendor>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, preset_id, enabled, priority, api_key, proxy_mode, proxy_url,
                    first_byte_timeout_ms, idle_timeout_ms, total_timeout_ms, quirks, models_dev_provider
             FROM vendors ORDER BY priority ASC, name ASC, id ASC",
        )?;
        let mut vendors = Vec::new();
        let rows = stmt.query_map([], row_to_vendor)?;
        for row in rows {
            let mut vendor = row?;
            vendor.endpoints = endpoints_of(&conn, &vendor.id)?;
            vendors.push(vendor);
        }
        Ok(vendors)
    }

    /// 读取一个厂商。
    pub fn get_vendor(&self, id: &str) -> StoreResult<Option<Vendor>> {
        let conn = self.lock();
        let mut vendor = conn
            .query_row(
                "SELECT id, name, preset_id, enabled, priority, api_key, proxy_mode, proxy_url,
                        first_byte_timeout_ms, idle_timeout_ms, total_timeout_ms, quirks, models_dev_provider
                 FROM vendors WHERE id = ?1",
                params![id],
                row_to_vendor,
            )
            .optional()?;
        if let Some(vendor) = &mut vendor {
            vendor.endpoints = endpoints_of(&conn, &vendor.id)?;
        }
        Ok(vendor)
    }

    /// 插入或更新一个厂商（连同它的端点）。
    pub fn save_vendor(&self, vendor: &Vendor, now: i64) -> StoreResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let (proxy_mode, proxy_url) = match &vendor.proxy {
            ProxyConfig::System => ("system", None),
            ProxyConfig::Direct => ("direct", None),
            ProxyConfig::Custom { url } => ("custom", Some(url.as_str())),
        };
        let quirks = serde_json::to_string(&vendor.quirks)
            .map_err(|error| StoreError::Format(error.to_string()))?;
        tx.execute(
            "INSERT INTO vendors (id, name, preset_id, enabled, priority, api_key, proxy_mode, proxy_url,
                                  first_byte_timeout_ms, idle_timeout_ms, total_timeout_ms, quirks,
                                  models_dev_provider, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, preset_id = excluded.preset_id, enabled = excluded.enabled,
                priority = excluded.priority, api_key = excluded.api_key, proxy_mode = excluded.proxy_mode,
                proxy_url = excluded.proxy_url, first_byte_timeout_ms = excluded.first_byte_timeout_ms,
                idle_timeout_ms = excluded.idle_timeout_ms, total_timeout_ms = excluded.total_timeout_ms,
                quirks = excluded.quirks, models_dev_provider = excluded.models_dev_provider,
                updated_at = excluded.updated_at",
            params![
                vendor.id,
                vendor.name,
                vendor.preset_id,
                vendor.enabled as i64,
                vendor.priority,
                vendor.api_key,
                proxy_mode,
                proxy_url,
                vendor.timeouts.first_byte_ms as i64,
                vendor.timeouts.idle_ms as i64,
                vendor.timeouts.total_ms.map(|value| value as i64),
                quirks,
                vendor.models_dev_provider,
                now,
            ],
        )?;
        tx.execute("DELETE FROM vendor_endpoints WHERE vendor_id = ?1", params![vendor.id])?;
        for endpoint in &vendor.endpoints {
            tx.execute(
                "INSERT INTO vendor_endpoints (vendor_id, protocol, base_url) VALUES (?1, ?2, ?3)",
                params![vendor.id, endpoint.protocol.as_str(), endpoint.base_url],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 删除一个厂商及其模型、端点、发现状态、模型覆盖，并清理引用它的路由规则。
    pub fn delete_vendor(&self, id: &str) -> StoreResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM vendors WHERE id = ?1", params![id])?;
        tx.execute("DELETE FROM model_overrides WHERE vendor_id = ?1", params![id])?;
        // 清理路由规则里指向该厂商的目标与排除项。
        let rules: Vec<(String, Option<String>, Option<String>)> = {
            let mut stmt = tx.prepare("SELECT name, targets, excluded_vendors FROM aliases")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (name, targets, excluded) in rules {
            let mut rule = RouteRule {
                name: name.clone(),
                targets: parse_json(targets.as_deref(), "targets")?,
                excluded_vendors: parse_json(excluded.as_deref(), "excluded_vendors")?,
            };
            let before = rule.clone();
            rule.targets.retain(|target| target.vendor_id != id);
            rule.excluded_vendors.retain(|vendor| vendor != id);
            if rule != before {
                if rule.is_empty() {
                    tx.execute("DELETE FROM aliases WHERE name = ?1", params![name])?;
                } else {
                    tx.execute(
                        "UPDATE aliases SET targets = ?2, excluded_vendors = ?3 WHERE name = ?1",
                        params![
                            name,
                            serde_json::to_string(&rule.targets)
                                .map_err(|error| StoreError::Format(error.to_string()))?,
                            serde_json::to_string(&rule.excluded_vendors)
                                .map_err(|error| StoreError::Format(error.to_string()))?,
                        ],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 按给定顺序重排厂商优先级（第 0 个最先）。
    pub fn reorder_vendors(&self, ids_in_order: &[String]) -> StoreResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for (index, id) in ids_in_order.iter().enumerate() {
            tx.execute(
                "UPDATE vendors SET priority = ?2 WHERE id = ?1",
                params![id, index as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---------- 模型 ----------

    /// 全部模型（按厂商、模型名排序）。
    pub fn list_models(&self) -> StoreResult<Vec<ModelRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT vendor_id, model_id, is_chat, manual FROM models ORDER BY vendor_id ASC, model_id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ModelRecord {
                vendor_id: row.get(0)?,
                model_id: row.get(1)?,
                is_chat: row.get::<_, i64>(2)? != 0,
                manual: row.get::<_, i64>(3)? != 0,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 用新拉取的结果替换某厂商的自动发现模型；手动添加的模型保留。
    pub fn replace_discovered_models(
        &self,
        vendor_id: &str,
        models: &[DiscoveredModel],
        now: i64,
    ) -> StoreResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM models WHERE vendor_id = ?1 AND manual = 0", params![vendor_id])?;
        for model in models {
            tx.execute(
                "INSERT INTO models (vendor_id, model_id, is_chat, manual, created_at)
                 VALUES (?1, ?2, ?3, 0, ?4)
                 ON CONFLICT(vendor_id, model_id) DO UPDATE SET is_chat = excluded.is_chat, manual = 0",
                params![vendor_id, model.model_id, model.is_chat as i64, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 手动添加一个模型。
    pub fn add_manual_model(&self, vendor_id: &str, model_id: &str, now: i64) -> StoreResult<()> {
        self.lock().execute(
            "INSERT INTO models (vendor_id, model_id, is_chat, manual, created_at)
             VALUES (?1, ?2, 1, 1, ?3)
             ON CONFLICT(vendor_id, model_id) DO UPDATE SET manual = 1, is_chat = 1",
            params![vendor_id, model_id, now],
        )?;
        Ok(())
    }

    /// 删除一个模型及其覆盖项。
    pub fn remove_model(&self, vendor_id: &str, model_id: &str) -> StoreResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM models WHERE vendor_id = ?1 AND model_id = ?2",
            params![vendor_id, model_id],
        )?;
        tx.execute(
            "DELETE FROM model_overrides WHERE vendor_id = ?1 AND model_id = ?2",
            params![vendor_id, model_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 读取全部模型覆盖。
    pub fn list_model_overrides(&self) -> StoreResult<HashMap<(String, String), ModelOverride>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT vendor_id, model_id, hidden, context_window, max_output_tokens, tool_call, vision, reasoning
             FROM model_overrides",
        )?;
        let rows = stmt.query_map([], |row| {
            let flag =
                |index: usize| row.get::<_, Option<i64>>(index).map(|value| value.map(|v| v != 0));
            Ok((
                (row.get::<_, String>(0)?, row.get::<_, String>(1)?),
                ModelOverride {
                    hidden: flag(2)?,
                    context_window: row.get::<_, Option<i64>>(3)?.map(|value| value.max(0) as u32),
                    max_output_tokens: row
                        .get::<_, Option<i64>>(4)?
                        .map(|value| value.max(0) as u32),
                    tool_call: flag(5)?,
                    vision: flag(6)?,
                    reasoning: flag(7)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 写入或清除一条模型覆盖（空覆盖会被删除）。
    pub fn set_model_override(
        &self,
        vendor_id: &str,
        model_id: &str,
        value: &ModelOverride,
    ) -> StoreResult<()> {
        let conn = self.lock();
        if value.is_empty() {
            conn.execute(
                "DELETE FROM model_overrides WHERE vendor_id = ?1 AND model_id = ?2",
                params![vendor_id, model_id],
            )?;
            return Ok(());
        }
        conn.execute(
            "INSERT INTO model_overrides (vendor_id, model_id, hidden, context_window, max_output_tokens, tool_call, vision, reasoning)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(vendor_id, model_id) DO UPDATE SET
                hidden = excluded.hidden, context_window = excluded.context_window,
                max_output_tokens = excluded.max_output_tokens, tool_call = excluded.tool_call,
                vision = excluded.vision, reasoning = excluded.reasoning",
            params![
                vendor_id,
                model_id,
                value.hidden.map(|flag| flag as i64),
                value.context_window,
                value.max_output_tokens,
                value.tool_call.map(|flag| flag as i64),
                value.vision.map(|flag| flag as i64),
                value.reasoning.map(|flag| flag as i64),
            ],
        )?;
        Ok(())
    }

    // ---------- 模型发现状态 ----------

    /// 读取某厂商的发现状态。
    pub fn discovery_state(&self, vendor_id: &str) -> StoreResult<Option<DiscoveryState>> {
        let conn = self.lock();
        Ok(conn
            .query_row(
                "SELECT vendor_id, fetched_at, last_attempt_at, last_error, skipped FROM discovery_state WHERE vendor_id = ?1",
                params![vendor_id],
                |row| {
                    Ok(DiscoveryState {
                        vendor_id: row.get(0)?,
                        fetched_at: row.get(1)?,
                        last_attempt_at: row.get(2)?,
                        last_error: row.get(3)?,
                        skipped: row.get::<_, i64>(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// 写入某厂商的发现状态。
    pub fn set_discovery_state(&self, state: &DiscoveryState) -> StoreResult<()> {
        self.lock().execute(
            "INSERT INTO discovery_state (vendor_id, fetched_at, last_attempt_at, last_error, skipped)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(vendor_id) DO UPDATE SET
                fetched_at = excluded.fetched_at, last_attempt_at = excluded.last_attempt_at,
                last_error = excluded.last_error, skipped = excluded.skipped",
            params![
                state.vendor_id,
                state.fetched_at,
                state.last_attempt_at,
                state.last_error,
                state.skipped
            ],
        )?;
        Ok(())
    }

    // ---------- 路由规则（别名与排除厂商） ----------

    /// 列出全部路由规则。
    pub fn list_route_rules(&self) -> StoreResult<Vec<RouteRule>> {
        let conn = self.lock();
        let mut stmt =
            conn.prepare("SELECT name, targets, excluded_vendors FROM aliases ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut rules = Vec::new();
        for row in rows {
            let (name, targets, excluded) = row?;
            rules.push(RouteRule {
                name,
                targets: parse_json(targets.as_deref(), "targets")?,
                excluded_vendors: parse_json(excluded.as_deref(), "excluded_vendors")?,
            });
        }
        Ok(rules)
    }

    /// 写入或清除一条路由规则（空规则会被删除）。
    pub fn save_route_rule(&self, rule: &RouteRule, now: i64) -> StoreResult<()> {
        let conn = self.lock();
        if rule.is_empty() {
            conn.execute("DELETE FROM aliases WHERE name = ?1", params![rule.name])?;
            return Ok(());
        }
        let targets: Vec<&AliasTarget> = rule.targets.iter().collect();
        conn.execute(
            "INSERT INTO aliases (name, targets, excluded_vendors, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(name) DO UPDATE SET targets = excluded.targets, excluded_vendors = excluded.excluded_vendors,
                updated_at = excluded.updated_at",
            params![
                rule.name,
                serde_json::to_string(&targets).map_err(|error| StoreError::Format(error.to_string()))?,
                serde_json::to_string(&rule.excluded_vendors).map_err(|error| StoreError::Format(error.to_string()))?,
                now,
            ],
        )?;
        Ok(())
    }

    // ---------- 设置 ----------

    /// 读取设置；从未保存过时返回默认值。
    pub fn load_settings(&self) -> StoreResult<Settings> {
        let conn = self.lock();
        let raw: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE key = 'settings'", [], |row| row.get(0))
            .optional()?;
        match raw {
            Some(raw) => serde_json::from_str(&raw)
                .map_err(|error| StoreError::Format(format!("设置格式错误: {error}"))),
            None => Ok(Settings::default()),
        }
    }

    /// 保存设置。
    pub fn save_settings(&self, settings: &Settings) -> StoreResult<()> {
        let raw = serde_json::to_string(settings)
            .map_err(|error| StoreError::Format(error.to_string()))?;
        self.lock().execute(
            "INSERT INTO settings (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![raw],
        )?;
        Ok(())
    }

    // ---------- 请求日志 ----------

    /// 追加若干条请求日志。
    pub fn insert_request_logs(&self, rows: &[RequestLogRow]) -> StoreResult<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO request_logs (ts, protocol, public_model, vendor_id, upstream_model, status, ok, stream,
                                           cancelled, first_byte_ms, first_token_ms, total_ms, usage, losses, attempts, error,
                                           request_id, session_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            )?;
            for row in rows {
                stmt.execute(params![
                    row.ts,
                    row.protocol,
                    row.public_model,
                    row.vendor_id,
                    row.upstream_model,
                    row.status,
                    row.ok as i64,
                    row.stream as i64,
                    row.cancelled as i64,
                    row.first_byte_ms,
                    row.first_token_ms,
                    row.total_ms,
                    row.usage,
                    row.losses,
                    row.attempts,
                    row.error,
                    row.request_id,
                    row.session_key,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 按时间倒序列出最近的请求日志。
    pub fn list_request_logs(&self, limit: usize) -> StoreResult<Vec<RequestLogRow>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, ts, protocol, public_model, vendor_id, upstream_model, status, ok, stream, cancelled,
                    first_byte_ms, first_token_ms, total_ms, usage, losses, attempts, error, request_id, session_key
             FROM request_logs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_request_log)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 按时间倒序分页读取请求日志，可按结果与厂商筛选；返回当前页、符合条件的总条数与
    /// 全部日志条数。
    pub fn page_request_logs(
        &self,
        limit: usize,
        offset: usize,
        ok: Option<bool>,
        vendor_id: Option<&str>,
    ) -> StoreResult<(Vec<RequestLogRow>, usize, usize)> {
        self.page_request_logs_in_session(limit, offset, ok, vendor_id, None)
    }

    /// 同 [`Self::page_request_logs`]，可限定到某个会话（`session_key` 为 `Some("")` 表示
    /// 未归属会话）；`None` 表示不按会话限定。
    pub fn page_request_logs_in_session(
        &self,
        limit: usize,
        offset: usize,
        ok: Option<bool>,
        vendor_id: Option<&str>,
        session_key: Option<&str>,
    ) -> StoreResult<(Vec<RequestLogRow>, usize, usize)> {
        let ok_param: Option<i64> = ok.map(i64::from);
        let conn = self.lock();
        let filter_sql = "(?1 IS NULL OR ok = ?1) AND (?2 IS NULL OR vendor_id = ?2)                           AND (?5 IS NULL OR COALESCE(session_key, '') = ?5)";
        let total: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM request_logs WHERE {filter_sql}"),
            params![ok_param, vendor_id, 0i64, 0i64, session_key],
            |row| row.get(0),
        )?;
        let all_total: i64 =
            conn.query_row("SELECT COUNT(*) FROM request_logs", [], |row| row.get(0))?;
        let mut stmt = conn.prepare(&format!(
            "SELECT id, ts, protocol, public_model, vendor_id, upstream_model, status, ok, stream, cancelled,
                    first_byte_ms, first_token_ms, total_ms, usage, losses, attempts, error, request_id, session_key
             FROM request_logs WHERE {filter_sql} ORDER BY id DESC LIMIT ?3 OFFSET ?4"
        ))?;
        let rows = stmt
            .query_map(
                params![ok_param, vendor_id, limit as i64, offset as i64, session_key],
                row_to_request_log,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((rows, total.max(0) as usize, all_total.max(0) as usize))
    }

    /// 按会话聚合分页：返回每个会话的汇总与符合条件的会话总数（或全部会话数）。
    /// 先按结果/厂商筛选过滤请求，再按会话标识分组；`session_key` 为 `NULL` 的旧日志
    /// 归到 `None`（未归属会话）。
    pub fn page_log_sessions(
        &self,
        limit: usize,
        offset: usize,
        ok: Option<bool>,
        vendor_id: Option<&str>,
    ) -> StoreResult<(Vec<SessionSummary>, usize)> {
        let ok_param: Option<i64> = ok.map(i64::from);
        let conn = self.lock();
        let filter_sql = "(?1 IS NULL OR ok = ?1) AND (?2 IS NULL OR vendor_id = ?2)";
        let total_sessions: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(DISTINCT COALESCE(session_key, '')) FROM request_logs WHERE {filter_sql}"
            ),
            params![ok_param, vendor_id],
            |row| row.get(0),
        )?;
        let mut stmt = conn.prepare(&format!(
            "SELECT COALESCE(session_key, '') AS sk,
                    COUNT(*) AS requests,
                    SUM(CASE WHEN ok = 0 AND cancelled = 0 THEN 1 ELSE 0 END) AS failed,
                    MIN(ts) AS first_ts,
                    MAX(ts) AS last_ts,
                    MAX(id) AS last_id
             FROM request_logs
             WHERE {filter_sql}
             GROUP BY COALESCE(session_key, '')
             ORDER BY last_id DESC
             LIMIT ?3 OFFSET ?4"
        ))?;
        let summaries = stmt
            .query_map(params![ok_param, vendor_id, limit as i64, offset as i64], |row| {
                let session: String = row.get(0)?;
                Ok(SessionSummary {
                    session_key: (!session.is_empty()).then_some(session),
                    requests: row.get::<_, i64>(1)?.max(0) as usize,
                    failed: row.get::<_, i64>(2)?.max(0) as usize,
                    first_ts: row.get(3)?,
                    last_ts: row.get(4)?,
                    last_id: row.get(5)?,
                    vendor_ids: Vec::new(),
                    models: Vec::new(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        // 每个会话的厂商与模型列表（去重、排序），按当前筛选条件统计。
        let mut summaries = summaries;
        for summary in &mut summaries {
            let key = summary.session_key.as_deref().unwrap_or("");
            let mut stmt = conn.prepare(&format!(
                "SELECT vendor_id FROM request_logs
                 WHERE {filter_sql} AND COALESCE(session_key, '') = ?3 AND vendor_id IS NOT NULL
                 GROUP BY vendor_id ORDER BY vendor_id ASC"
            ))?;
            summary.vendor_ids = stmt
                .query_map(params![ok_param, vendor_id, key], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut stmt = conn.prepare(&format!(
                "SELECT public_model FROM request_logs
                 WHERE {filter_sql} AND COALESCE(session_key, '') = ?3
                 GROUP BY public_model ORDER BY public_model ASC"
            ))?;
            summary.models = stmt
                .query_map(params![ok_param, vendor_id, key], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
        }
        Ok((summaries, total_sessions.max(0) as usize))
    }

    /// 更新某条日志里第 `attempt_index` 次尝试的上游请求 ID 与来源（矫正用）。
    /// 只重写该行的 `attempts` JSON 中的对应条目，不改其他字段与尝试。
    pub fn update_attempt_request_id(
        &self,
        log_id: i64,
        attempt_index: usize,
        value: Option<&str>,
        source: Option<&str>,
    ) -> StoreResult<()> {
        let conn = self.lock();
        let raw: Option<String> = conn
            .query_row("SELECT attempts FROM request_logs WHERE id = ?1", params![log_id], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(raw) = raw else {
            return Err(StoreError::Format(format!("找不到请求日志: {log_id}")));
        };
        let mut attempts: Vec<serde_json::Value> = serde_json::from_str(&raw)
            .map_err(|error| StoreError::Format(format!("尝试轨迹格式错误: {error}")))?;
        let Some(attempt) = attempts.get_mut(attempt_index) else {
            return Err(StoreError::Format(format!(
                "尝试序号越界: {attempt_index}（共 {} 次）",
                attempts.len()
            )));
        };
        let Some(object) = attempt.as_object_mut() else {
            return Err(StoreError::Format("尝试轨迹条目不是对象".to_owned()));
        };
        match value {
            Some(value) => {
                object.insert("upstream_request_id".to_owned(), serde_json::json!(value));
            }
            None => {
                object.remove("upstream_request_id");
            }
        }
        match source {
            Some(source) => {
                object.insert("upstream_id_source".to_owned(), serde_json::json!(source));
            }
            None => {
                object.remove("upstream_id_source");
            }
        }
        let updated = serde_json::to_string(&attempts)
            .map_err(|error| StoreError::Format(format!("尝试轨迹序列化失败: {error}")))?;
        conn.execute(
            "UPDATE request_logs SET attempts = ?1 WHERE id = ?2",
            params![updated, log_id],
        )?;
        Ok(())
    }

    /// 全部请求日志里出现过的厂商 id（去重、升序）。
    pub fn list_log_vendor_ids(&self) -> StoreResult<Vec<String>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT vendor_id FROM request_logs
             WHERE vendor_id IS NOT NULL ORDER BY vendor_id ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 清空全部请求日志。
    pub fn clear_request_logs(&self) -> StoreResult<()> {
        self.lock().execute("DELETE FROM request_logs", [])?;
        Ok(())
    }

    /// 按保留策略清理：早于 `cutoff` 的删除，再只保留最新的 `max_rows` 条。返回删除的条数。
    pub fn prune_request_logs(&self, cutoff: i64, max_rows: i64) -> StoreResult<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let mut deleted = tx.execute("DELETE FROM request_logs WHERE ts < ?1", params![cutoff])?;
        deleted += tx.execute(
            "DELETE FROM request_logs WHERE id NOT IN (SELECT id FROM request_logs ORDER BY id DESC LIMIT ?1)",
            params![max_rows],
        )?;
        tx.commit()?;
        Ok(deleted)
    }

    /// 统计 `[start, end)` 内成功请求的用量：按厂商与按模型分别汇总。
    ///
    /// 直接在请求日志表上做 SQL 聚合；`usage` 列是 JSON，坏数据按 0 计。
    pub fn aggregate_usage(&self, start: i64, end: i64) -> StoreResult<UsageSummary> {
        let conn = self.lock();
        let by_vendor =
            query_usage_groups(&conn, "vendor_id", "ok = 1 AND vendor_id IS NOT NULL", start, end)?;
        let by_model = query_usage_groups(&conn, "public_model", "ok = 1", start, end)?;
        Ok(UsageSummary { by_vendor, by_model })
    }
}

/// 用量汇总的一行（按厂商或按模型分组）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsageAggregate {
    /// 分组键：厂商 id 或公开模型名。
    pub key: String,
    /// 成功请求数。
    pub requests: i64,
    /// 输入 token 合计。
    pub input_tokens: i64,
    /// 输出 token 合计。
    pub output_tokens: i64,
    /// 缓存读取 token 合计。
    pub cache_read_tokens: i64,
    /// 缓存写入 token 合计。
    pub cache_write_tokens: i64,
    /// 推理 token 合计。
    pub reasoning_tokens: i64,
}

/// 当日用量汇总。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct UsageSummary {
    /// 按厂商汇总（按厂商 id 排序）。
    pub by_vendor: Vec<UsageAggregate>,
    /// 按模型汇总（按公开模型名排序）。
    pub by_model: Vec<UsageAggregate>,
}

/// 一天的起点（Unix 秒）。`tz_offset_secs` 是本地时区相对 UTC 的偏移（UTC+8 传 `28_800`），
/// 传 0 即 UTC 零点。日边界按该偏移下的本地自然日计算。
pub fn day_start(now: i64, tz_offset_secs: i64) -> i64 {
    let local = now + tz_offset_secs;
    local - local.rem_euclid(86_400) - tz_offset_secs
}

fn usage_sum(expr: &str) -> String {
    format!("COALESCE(SUM(CASE WHEN json_valid(usage) THEN COALESCE(json_extract(usage, '{expr}'), 0) ELSE 0 END), 0)")
}

fn query_usage_groups(
    conn: &Connection,
    group_column: &str,
    filter: &str,
    start: i64,
    end: i64,
) -> StoreResult<Vec<UsageAggregate>> {
    let sql = format!(
        "SELECT {group_column} AS k, COUNT(*) AS requests,
                {input} AS input_tokens, {output} AS output_tokens,
                {cache_read} AS cache_read_tokens, {cache_write} AS cache_write_tokens,
                {reasoning} AS reasoning_tokens
         FROM request_logs
         WHERE {filter} AND ts >= ?1 AND ts < ?2
         GROUP BY {group_column}
         ORDER BY k ASC",
        input = usage_sum("$.input_tokens"),
        output = usage_sum("$.output_tokens"),
        cache_read = usage_sum("$.cache_read_tokens"),
        cache_write = usage_sum("$.cache_write_tokens"),
        reasoning = usage_sum("$.reasoning_tokens"),
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![start, end], |row| {
        Ok(UsageAggregate {
            key: row.get(0)?,
            requests: row.get(1)?,
            input_tokens: row.get(2)?,
            output_tokens: row.get(3)?,
            cache_read_tokens: row.get(4)?,
            cache_write_tokens: row.get(5)?,
            reasoning_tokens: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn parse_json<T: serde::de::DeserializeOwned + Default>(
    raw: Option<&str>,
    field: &str,
) -> StoreResult<T> {
    match raw {
        Some(raw) if !raw.trim().is_empty() => serde_json::from_str(raw)
            .map_err(|error| StoreError::Format(format!("{field} 格式错误: {error}"))),
        _ => Ok(T::default()),
    }
}

fn endpoints_of(conn: &Connection, vendor_id: &str) -> StoreResult<Vec<Endpoint>> {
    let mut stmt =
        conn.prepare("SELECT protocol, base_url FROM vendor_endpoints WHERE vendor_id = ?1")?;
    let rows = stmt.query_map(params![vendor_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut endpoints = Vec::new();
    for row in rows {
        let (protocol, base_url) = row?;
        let protocol = Protocol::parse(&protocol)
            .ok_or_else(|| StoreError::Format(format!("未知协议: {protocol}")))?;
        endpoints.push(Endpoint { protocol, base_url });
    }
    // 固定顺序：Chat Completions、Responses、Messages。
    endpoints.sort_by_key(|endpoint| {
        Protocol::ALL
            .iter()
            .position(|protocol| *protocol == endpoint.protocol)
            .unwrap_or(usize::MAX)
    });
    Ok(endpoints)
}

fn row_to_request_log(row: &rusqlite::Row<'_>) -> rusqlite::Result<RequestLogRow> {
    Ok(RequestLogRow {
        id: Some(row.get(0)?),
        ts: row.get(1)?,
        protocol: row.get(2)?,
        public_model: row.get(3)?,
        vendor_id: row.get(4)?,
        upstream_model: row.get(5)?,
        status: row.get(6)?,
        ok: row.get::<_, i64>(7)? != 0,
        stream: row.get::<_, i64>(8)? != 0,
        cancelled: row.get::<_, i64>(9)? != 0,
        first_byte_ms: row.get(10)?,
        first_token_ms: row.get(11)?,
        total_ms: row.get(12)?,
        usage: row.get(13)?,
        losses: row.get(14)?,
        attempts: row.get(15)?,
        error: row.get(16)?,
        request_id: row.get(17)?,
        session_key: row.get(18)?,
    })
}

fn row_to_vendor(row: &rusqlite::Row<'_>) -> rusqlite::Result<Vendor> {
    let id: String = row.get(0)?;
    let quirks: String = row.get(11)?;
    let quirks: Quirks = serde_json::from_str(&quirks).unwrap_or_default();
    let proxy_mode: String = row.get(6)?;
    let proxy_url: Option<String> = row.get(7)?;
    let proxy = match (proxy_mode.as_str(), proxy_url) {
        ("direct", _) => ProxyConfig::Direct,
        ("custom", Some(url)) => ProxyConfig::Custom { url },
        _ => ProxyConfig::System,
    };
    let total_ms: Option<i64> = row.get(10)?;
    Ok(Vendor {
        id,
        name: row.get(1)?,
        preset_id: row.get(2)?,
        enabled: row.get::<_, i64>(3)? != 0,
        priority: row.get(4)?,
        api_key: row.get(5)?,
        endpoints: Vec::new(),
        proxy,
        timeouts: Timeouts {
            first_byte_ms: row.get::<_, i64>(8)? as u64,
            idle_ms: row.get::<_, i64>(9)? as u64,
            total_ms: total_ms.map(|value| value as u64),
        },
        quirks,
        models_dev_provider: row.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ModelOverride;

    fn sample_vendor(id: &str, priority: i64) -> Vendor {
        let mut vendor = Vendor::new(format!("厂商{id}"), "sk-secret-key-0001");
        vendor.id = id.to_owned();
        vendor.priority = priority;
        vendor.preset_id = Some("custom".to_owned());
        vendor.endpoints = vec![
            Endpoint {
                protocol: Protocol::ChatCompletions,
                base_url: "https://api.example.com/v1".to_owned(),
            },
            Endpoint {
                protocol: Protocol::Messages,
                base_url: "https://api.example.com/v1".to_owned(),
            },
        ];
        vendor.proxy = ProxyConfig::Custom { url: "socks5h://user:pass@127.0.0.1:1080".to_owned() };
        vendor.timeouts =
            Timeouts { first_byte_ms: 120_000, idle_ms: 300_000, total_ms: Some(600_000) };
        vendor.quirks.developer_role = true;
        vendor.quirks.extra_headers.insert("X-Foo".to_owned(), "bar".to_owned());
        vendor.models_dev_provider = Some("zhipuai".to_owned());
        vendor
    }

    #[test]
    fn vendor_crud_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let first = sample_vendor("v1", 0);
        let mut second = sample_vendor("v2", 1);
        second.enabled = false;
        second.proxy = ProxyConfig::Direct;
        store.save_vendor(&first, 100).unwrap();
        store.save_vendor(&second, 100).unwrap();

        let vendors = store.list_vendors().unwrap();
        assert_eq!(vendors.len(), 2);
        assert_eq!(vendors[0].id, "v1");
        assert_eq!(vendors[1].id, "v2");
        assert_eq!(vendors[0], first);
        assert_eq!(vendors[1], second);
        assert!(!vendors[1].enabled);
        // 端点按协议固定顺序返回。
        assert_eq!(vendors[0].endpoints[0].protocol, Protocol::ChatCompletions);
        assert_eq!(vendors[0].endpoints[1].protocol, Protocol::Messages);

        // 更新：去掉一个端点并改密钥。
        let mut updated = first.clone();
        updated.api_key = "sk-new-key-9999".to_owned();
        updated.endpoints.pop(); // 去掉 Messages 端点
        updated.proxy = ProxyConfig::System;
        store.save_vendor(&updated, 200).unwrap();
        let loaded = store.get_vendor("v1").unwrap().unwrap();
        assert_eq!(loaded, updated);
        assert_eq!(loaded.endpoints.len(), 1);

        // 重排优先级。
        store.reorder_vendors(&["v2".to_owned(), "v1".to_owned()]).unwrap();
        let vendors = store.list_vendors().unwrap();
        assert_eq!(vendors.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), vec!["v2", "v1"]);

        // 删除。
        store.delete_vendor("v1").unwrap();
        assert!(store.get_vendor("v1").unwrap().is_none());
        assert_eq!(store.list_vendors().unwrap().len(), 1);
    }

    #[test]
    fn models_and_overrides_round_trip() {
        let store = Store::open_in_memory().unwrap();
        store.save_vendor(&sample_vendor("v1", 0), 1).unwrap();
        store.save_vendor(&sample_vendor("v2", 1), 1).unwrap();
        store
            .replace_discovered_models(
                "v1",
                &[
                    DiscoveredModel { model_id: "glm-4.6".to_owned(), is_chat: true },
                    DiscoveredModel { model_id: "embedding-3".to_owned(), is_chat: false },
                ],
                10,
            )
            .unwrap();
        store.add_manual_model("v1", "my-model", 11).unwrap();
        store
            .replace_discovered_models(
                "v1",
                &[DiscoveredModel { model_id: "glm-5".to_owned(), is_chat: true }],
                12,
            )
            .unwrap();
        let models = store.list_models().unwrap();
        let ids: Vec<&str> = models.iter().map(|model| model.model_id.as_str()).collect();
        assert_eq!(ids, vec!["glm-5", "my-model"], "自动发现的被替换，手动添加的保留");

        let mut overrides = HashMap::new();
        overrides.insert(
            ("v1".to_owned(), "glm-5".to_owned()),
            ModelOverride {
                hidden: Some(true),
                context_window: Some(200_000),
                max_output_tokens: Some(16_384),
                tool_call: Some(true),
                vision: Some(false),
                reasoning: Some(true),
            },
        );
        for ((vendor, model), value) in &overrides {
            store.set_model_override(vendor, model, value).unwrap();
        }
        assert_eq!(store.list_model_overrides().unwrap(), overrides);
        // 空覆盖等于删除。
        store.set_model_override("v1", "glm-5", &ModelOverride::default()).unwrap();
        assert!(store.list_model_overrides().unwrap().is_empty());

        store.remove_model("v1", "my-model").unwrap();
        assert_eq!(store.list_models().unwrap().len(), 1);

        // 删除厂商会级联删除模型与覆盖。
        store
            .set_model_override(
                "v1",
                "glm-5",
                &ModelOverride { hidden: Some(true), ..ModelOverride::default() },
            )
            .unwrap();
        store.delete_vendor("v1").unwrap();
        assert!(store.list_models().unwrap().is_empty());
        assert!(store.list_model_overrides().unwrap().is_empty());
    }

    #[test]
    fn discovery_state_round_trip() {
        let store = Store::open_in_memory().unwrap();
        store.save_vendor(&sample_vendor("v1", 0), 1).unwrap();
        assert!(store.discovery_state("v1").unwrap().is_none());
        let state = DiscoveryState {
            vendor_id: "v1".to_owned(),
            fetched_at: Some(1_700_000_000),
            last_attempt_at: Some(1_700_000_100),
            last_error: Some("连接超时".to_owned()),
            skipped: 2,
        };
        store.set_discovery_state(&state).unwrap();
        assert_eq!(store.discovery_state("v1").unwrap(), Some(state.clone()));

        let mut updated = state;
        updated.last_error = None;
        updated.skipped = 0;
        store.set_discovery_state(&updated).unwrap();
        assert_eq!(store.discovery_state("v1").unwrap(), Some(updated));

        // 删除厂商会级联删除发现状态。
        store.delete_vendor("v1").unwrap();
        assert!(store.discovery_state("v1").unwrap().is_none());
    }

    #[test]
    fn route_rules_round_trip_and_vendor_delete_cleans_them() {
        let store = Store::open_in_memory().unwrap();
        store.save_vendor(&sample_vendor("v1", 0), 1).unwrap();
        store.save_vendor(&sample_vendor("v2", 1), 1).unwrap();
        let alias = RouteRule {
            name: "coding".to_owned(),
            targets: vec![
                AliasTarget { vendor_id: "v2".to_owned(), model: "b-model".to_owned() },
                AliasTarget { vendor_id: "v1".to_owned(), model: "a-model".to_owned() },
            ],
            excluded_vendors: vec![],
        };
        let exclusion = RouteRule {
            name: "glm-4.6".to_owned(),
            targets: vec![],
            excluded_vendors: vec!["v1".to_owned()],
        };
        store.save_route_rule(&alias, 1).unwrap();
        store.save_route_rule(&exclusion, 1).unwrap();
        let mut rules = store.list_route_rules().unwrap();
        rules.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(rules, vec![alias.clone(), exclusion.clone()]);
        assert!(alias.is_alias());
        assert!(!exclusion.is_alias());

        // 删除 v1：别名里指向 v1 的目标被去掉，排除项里的 v1 被去掉，空规则删除。
        store.delete_vendor("v1").unwrap();
        let rules = store.list_route_rules().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, "coding");
        assert_eq!(rules[0].targets.len(), 1);
        assert_eq!(rules[0].targets[0].vendor_id, "v2");

        // 空规则等于删除。
        store.save_route_rule(&RouteRule::default(), 2).unwrap();
        assert_eq!(store.list_route_rules().unwrap().len(), 1);
    }

    #[test]
    fn settings_round_trip() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.load_settings().unwrap(), Settings::default());
        let mut settings = Settings {
            access_key: "sk-ar-test".to_owned(),
            listen_port: 8899,
            max_attempts: 6,
            session_affinity: false,
            ..Settings::default()
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().unwrap(), settings);
        settings.require_access_key = false;
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().unwrap(), settings);
    }

    fn sample_log(ts: i64, ok: bool) -> RequestLogRow {
        RequestLogRow {
            id: None,
            ts,
            protocol: "messages".to_owned(),
            public_model: "coding".to_owned(),
            vendor_id: Some("v1".to_owned()),
            upstream_model: Some("glm-4.6".to_owned()),
            status: if ok { 200 } else { 502 },
            ok,
            stream: true,
            cancelled: false,
            first_byte_ms: Some(123),
            first_token_ms: Some(150),
            total_ms: Some(456),
            usage: Some("{\"input_tokens\":10}".to_owned()),
            losses: Some("[\"停止序列\"]".to_owned()),
            attempts: "[{\"vendor_id\":\"v1\",\"outcome\":\"ok\"}]".to_owned(),
            error: None,
            request_id: None,
            session_key: None,
        }
    }

    #[test]
    fn request_logs_round_trip_and_prune() {
        let store = Store::open_in_memory().unwrap();
        store
            .insert_request_logs(&[
                sample_log(100, true),
                sample_log(200, false),
                sample_log(300, true),
            ])
            .unwrap();
        let logs = store.list_request_logs(10).unwrap();
        assert_eq!(logs.len(), 3);
        assert_eq!(logs[0].ts, 300, "按时间倒序");
        assert!(logs[0].ok);
        assert!(!logs[1].ok);
        assert_eq!(logs[1].attempts, "[{\"vendor_id\":\"v1\",\"outcome\":\"ok\"}]");
        assert_eq!(logs[0].first_token_ms, Some(150), "首字时间往返");
        assert!(logs[0].id.is_some());

        // 只保留最新 2 条。
        assert_eq!(store.prune_request_logs(0, 2).unwrap(), 1);
        assert_eq!(store.list_request_logs(10).unwrap().len(), 2);
        // 删掉早于 250 的。
        assert_eq!(store.prune_request_logs(250, 100).unwrap(), 1);
        let logs = store.list_request_logs(10).unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].ts, 300);

        store.clear_request_logs().unwrap();
        assert!(store.list_request_logs(10).unwrap().is_empty());
    }

    #[test]
    fn request_logs_page_filters_counts_and_vendor_ids() {
        let store = Store::open_in_memory().unwrap();
        let mut rows = Vec::new();
        for index in 0..5 {
            let mut row = sample_log(100 + index, index % 2 == 0);
            row.vendor_id = Some(if index < 3 { "A".to_owned() } else { "B".to_owned() });
            rows.push(row);
        }
        store.insert_request_logs(&rows).unwrap();

        // 第一页：最新在前，返回筛选总数与全部总数。
        let (page, total, all_total) = store.page_request_logs(2, 0, None, None).unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!((total, all_total), (5, 5));
        assert_eq!(page[0].ts, 104, "新的在前");
        assert_eq!(page[1].ts, 103);

        // 第二页。
        let (page, total, _) = store.page_request_logs(2, 2, None, None).unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].ts, 102);
        assert_eq!(total, 5);

        // 超出范围为空，总数不变。
        let (page, total, _) = store.page_request_logs(2, 10, None, None).unwrap();
        assert!(page.is_empty());
        assert_eq!(total, 5);

        // 结果筛选：index 偶数成功（3 条）。
        let (page, total, all_total) = store.page_request_logs(10, 0, Some(true), None).unwrap();
        assert_eq!(page.len(), 3);
        assert_eq!((total, all_total), (3, 5));
        assert!(page.iter().all(|row| row.ok));

        // 厂商筛选：B 的 2 条。
        let (page, total, all_total) = store.page_request_logs(10, 0, None, Some("B")).unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!((total, all_total), (2, 5));
        assert!(page.iter().all(|row| row.vendor_id.as_deref() == Some("B")));

        // 结果 + 厂商组合：B 的成功 1 条（index 4）。
        let (page, total, _) = store.page_request_logs(10, 0, Some(true), Some("B")).unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].ts, 104);
        assert_eq!(total, 1);

        // 厂商列表：去重升序。
        assert_eq!(store.list_log_vendor_ids().unwrap(), vec!["A".to_owned(), "B".to_owned()]);

        // 清空后为空。
        store.clear_request_logs().unwrap();
        let (page, total, all_total) =
            store.page_request_logs(10, 0, Some(true), Some("B")).unwrap();
        assert!(page.is_empty());
        assert_eq!((total, all_total), (0, 0));
        assert!(store.list_log_vendor_ids().unwrap().is_empty());
    }

    fn log_row(ts: i64, vendor: &str, model: &str, ok: bool, usage: Option<&str>) -> RequestLogRow {
        RequestLogRow {
            id: None,
            ts,
            protocol: "messages".to_owned(),
            public_model: model.to_owned(),
            vendor_id: Some(vendor.to_owned()),
            upstream_model: Some(model.to_owned()),
            status: if ok { 200 } else { 502 },
            ok,
            stream: false,
            cancelled: false,
            first_byte_ms: Some(10),
            first_token_ms: None,
            total_ms: Some(20),
            usage: usage.map(str::to_owned),
            losses: None,
            attempts: "[]".to_owned(),
            error: None,
            request_id: None,
            session_key: None,
        }
    }

    #[test]
    fn day_start_honors_timezone_offset() {
        // 2026-12-29T23:00Z：UTC+8 下已是本地 2026-12-30 07:00，日起点为本地 12-30 00:00（= 12-29T16:00Z）。
        assert_eq!(day_start(1_798_585_200, 28_800), 1_798_560_000);
        // 2026-12-29T15:30Z：UTC+8 下是本地 12-29 23:30，日起点为本地 12-29 00:00（= 12-28T16:00Z）。
        assert_eq!(day_start(1_798_558_200, 28_800), 1_798_473_600);
        // 负偏移：2026-12-30T03:00Z 在 UTC-5 下是本地 12-29 22:00，日起点为 12-29T05:00Z。
        assert_eq!(day_start(1_798_599_600, -18_000), 1_798_520_400);
        // 偏移 0 即 UTC 零点。
        assert_eq!(day_start(1_798_585_200, 0), 1_798_502_400);
    }

    #[test]
    fn usage_aggregation_groups_by_vendor_and_model_within_day() {
        let store = Store::open_in_memory().unwrap();
        let day = 1_700_000_000 - (1_700_000_000 % 86_400);
        assert_eq!(day_start(1_700_000_000, 0), day);
        let rows = vec![
            log_row(
                day + 10,
                "A",
                "m1",
                true,
                Some(
                    r#"{"input_tokens":10,"output_tokens":5,"cache_read_tokens":0,"cache_write_tokens":0,"reasoning_tokens":0}"#,
                ),
            ),
            log_row(
                day + 20,
                "A",
                "m1",
                true,
                Some(
                    r#"{"input_tokens":20,"output_tokens":7,"cache_read_tokens":3,"cache_write_tokens":2,"reasoning_tokens":1}"#,
                ),
            ),
            log_row(
                day + 30,
                "A",
                "m2",
                true,
                Some(
                    r#"{"input_tokens":100,"output_tokens":1,"cache_read_tokens":0,"cache_write_tokens":0,"reasoning_tokens":0}"#,
                ),
            ),
            // 失败的请求不计入用量。
            log_row(
                day + 40,
                "A",
                "m2",
                false,
                Some(
                    r#"{"input_tokens":999,"output_tokens":999,"cache_read_tokens":0,"cache_write_tokens":0,"reasoning_tokens":0}"#,
                ),
            ),
            // B 的请求，用量里的缓存字段。
            log_row(
                day + 50,
                "B",
                "m2",
                true,
                Some(
                    r#"{"input_tokens":50,"output_tokens":10,"cache_read_tokens":30,"cache_write_tokens":4,"reasoning_tokens":6}"#,
                ),
            ),
            // 没有用量的成功请求：请求数算，token 记 0。
            log_row(day + 60, "B", "m1", true, None),
            // 坏 JSON 的用量按 0 计。
            log_row(day + 70, "B", "m1", true, Some("not json")),
            // 昨天的请求不计入当日。
            log_row(
                day - 10,
                "A",
                "m1",
                true,
                Some(
                    r#"{"input_tokens":1000,"output_tokens":1000,"cache_read_tokens":0,"cache_write_tokens":0,"reasoning_tokens":0}"#,
                ),
            ),
        ];
        store.insert_request_logs(&rows).unwrap();
        let summary = store.aggregate_usage(day, day + 86_400).unwrap();
        assert_eq!(
            summary.by_vendor,
            vec![
                UsageAggregate {
                    key: "A".to_owned(),
                    requests: 3,
                    input_tokens: 130,
                    output_tokens: 13,
                    cache_read_tokens: 3,
                    cache_write_tokens: 2,
                    reasoning_tokens: 1,
                },
                UsageAggregate {
                    key: "B".to_owned(),
                    requests: 3,
                    input_tokens: 50,
                    output_tokens: 10,
                    cache_read_tokens: 30,
                    cache_write_tokens: 4,
                    reasoning_tokens: 6,
                },
            ]
        );
        assert_eq!(
            summary.by_model,
            vec![
                UsageAggregate {
                    key: "m1".to_owned(),
                    requests: 4,
                    input_tokens: 30,
                    output_tokens: 12,
                    cache_read_tokens: 3,
                    cache_write_tokens: 2,
                    reasoning_tokens: 1,
                },
                UsageAggregate {
                    key: "m2".to_owned(),
                    requests: 2,
                    input_tokens: 150,
                    output_tokens: 11,
                    cache_read_tokens: 30,
                    cache_write_tokens: 4,
                    reasoning_tokens: 6,
                },
            ]
        );

        // 清空日志后汇总归零。
        store.clear_request_logs().unwrap();
        let summary = store.aggregate_usage(day, day + 86_400).unwrap();
        assert!(summary.by_vendor.is_empty());
        assert!(summary.by_model.is_empty());
    }

    #[test]
    fn page_log_sessions_groups_filters_and_isolates_unnamed() {
        let store = Store::open_in_memory().unwrap();
        let mut rows = Vec::new();
        // 会话 s1：成功 + 失败；会话 s2：成功；旧日志（无会话标识）一条。
        for (ts, session, ok, vendor) in [
            (100_i64, Some("s1"), true, "A"),
            (110, Some("s1"), false, "B"),
            (120, Some("s2"), true, "A"),
            (130, None, true, "A"),
        ] {
            let mut row = sample_log(ts, ok);
            row.session_key = session.map(str::to_owned);
            row.vendor_id = Some(vendor.to_owned());
            rows.push(row);
        }
        store.insert_request_logs(&rows).unwrap();

        // 全部会话：按最新日志倒序，未归属会话（NULL）单独成组。
        let (sessions, total) = store.page_log_sessions(10, 0, None, None).unwrap();
        assert_eq!(total, 3);
        assert_eq!(sessions.len(), 3);
        assert_eq!(sessions[0].session_key, None, "未归属最新");
        assert_eq!(sessions[0].requests, 1);
        assert_eq!(sessions[1].session_key.as_deref(), Some("s2"));
        let s1 = &sessions[2];
        assert_eq!(s1.session_key.as_deref(), Some("s1"));
        assert_eq!(s1.requests, 2);
        assert_eq!(s1.failed, 1);
        assert_eq!(s1.first_ts, 100);
        assert_eq!(s1.last_ts, 110);
        assert_eq!(s1.vendor_ids, vec!["A".to_owned(), "B".to_owned()]);
        assert_eq!(s1.models, vec!["coding".to_owned()]);

        // 分页：每页 1 个会话。
        let (page, total) = store.page_log_sessions(1, 0, None, None).unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(total, 3);
        let (page, _) = store.page_log_sessions(1, 2, None, None).unwrap();
        assert_eq!(page[0].session_key.as_deref(), Some("s1"));

        // 结果筛选：只剩失败的 s1。
        let (sessions, total) = store.page_log_sessions(10, 0, Some(false), None).unwrap();
        assert_eq!(total, 1);
        assert_eq!(sessions[0].session_key.as_deref(), Some("s1"));
        assert_eq!(sessions[0].failed, 1);
        assert_eq!(sessions[0].requests, 1);

        // 厂商筛选：A 的会话为 s2 与未归属；s1 中 B 的失败不命中，但 A 的成功仍命中。
        let (sessions, total) = store.page_log_sessions(10, 0, None, Some("A")).unwrap();
        assert_eq!(total, 3);
        assert!(sessions.iter().all(|session| session.vendor_ids == vec!["A".to_owned()]));

        // 会话内请求分页（含未归属会话键 ""）。
        let (rows, total, _) =
            store.page_request_logs_in_session(10, 0, None, None, Some("s1")).unwrap();
        assert_eq!(total, 2);
        assert_eq!(rows[0].ts, 110, "新的在前");
        assert_eq!(rows[1].ts, 100);
        let (rows, total, _) =
            store.page_request_logs_in_session(10, 0, None, None, Some("")).unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0].ts, 130);
    }

    #[test]
    fn update_attempt_request_id_only_touches_target_attempt() {
        let store = Store::open_in_memory().unwrap();
        let mut row = sample_log(100, true);
        row.attempts = r#"[{"vendor_id":"v1","upstream_request_id":"old","upstream_id_source":"header:x-request-id"},{"vendor_id":"v2","upstream_request_id":"keep"}]"#.to_owned();
        store.insert_request_logs(&[row]).unwrap();
        let log_id = store.list_request_logs(1).unwrap()[0].id.unwrap();

        store.update_attempt_request_id(log_id, 0, Some("new"), Some("manual")).unwrap();
        let logs = store.list_request_logs(1).unwrap();
        let attempts: Vec<serde_json::Value> = serde_json::from_str(&logs[0].attempts).unwrap();
        assert_eq!(attempts[0]["upstream_request_id"], "new");
        assert_eq!(attempts[0]["upstream_id_source"], "manual");
        assert_eq!(attempts[1]["upstream_request_id"], "keep", "其他尝试不改");
        assert_eq!(attempts[1]["upstream_id_source"], serde_json::Value::Null);

        // 越界的尝试序号返回错误，不修改数据。
        assert!(store.update_attempt_request_id(log_id, 5, Some("x"), None).is_err());
        assert!(store.update_attempt_request_id(999_999, 0, Some("x"), None).is_err());
        let logs = store.list_request_logs(1).unwrap();
        assert_eq!(
            logs[0].attempts,
            r#"[{"vendor_id":"v1","upstream_request_id":"new","upstream_id_source":"manual"},{"vendor_id":"v2","upstream_request_id":"keep"}]"#
        );
    }

    #[test]
    fn migrating_to_v3_keeps_old_logs_with_null_request_id_and_session_key() {
        let dir =
            std::env::temp_dir().join(format!("ar-store-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v2.db");
        {
            // 模拟只执行过前两版迁移的旧数据库。
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(MIGRATION_1).unwrap();
            conn.execute_batch(MIGRATION_2).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            conn.execute(
                "INSERT INTO request_logs (ts, protocol, public_model, status, ok, stream, cancelled,
                                           first_byte_ms, first_token_ms, total_ms, usage, losses, attempts, error)
                 VALUES (100, 'messages', 'legacy', 200, 1, 1, 0, 42, 50, 200, NULL, '[]', '[]', NULL)",
                [],
            )
            .unwrap();
        }

        let store = Store::open(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let logs = store.list_request_logs(10).unwrap();
        assert_eq!(logs.len(), 1, "旧日志保留");
        assert_eq!(logs[0].request_id, None, "旧日志没有本机请求 ID");
        assert_eq!(logs[0].session_key, None, "旧日志没有会话标识");

        let mut row = sample_log(200, true);
        row.request_id = Some("req_abc".to_owned());
        row.session_key = Some("sess-1".to_owned());
        store.insert_request_logs(&[row]).unwrap();
        let logs = store.list_request_logs(10).unwrap();
        assert_eq!(logs[0].request_id.as_deref(), Some("req_abc"), "升级后可写入请求 ID");
        assert_eq!(logs[0].session_key.as_deref(), Some("sess-1"), "升级后可写入会话标识");

        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrating_from_v1_keeps_old_logs_and_adds_null_first_token_ms() {
        let dir =
            std::env::temp_dir().join(format!("ar-store-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("legacy.db");
        {
            // 模拟只执行过第一版迁移的旧数据库。
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(MIGRATION_1).unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
            conn.execute(
                "INSERT INTO request_logs (ts, protocol, public_model, status, ok, stream, cancelled,
                                           first_byte_ms, total_ms, usage, losses, attempts, error)
                 VALUES (100, 'messages', 'legacy', 200, 1, 1, 0, 42, 200, NULL, '[]', '[]', NULL)",
                [],
            )
            .unwrap();
        }

        let store = Store::open(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let logs = store.list_request_logs(10).unwrap();
        assert_eq!(logs.len(), 1, "旧日志保留");
        assert_eq!(logs[0].public_model, "legacy");
        assert_eq!(logs[0].first_byte_ms, Some(42));
        assert_eq!(logs[0].first_token_ms, None, "旧日志没有首字时间");

        let mut row = sample_log(200, true);
        row.first_token_ms = Some(321);
        store.insert_request_logs(&[row]).unwrap();
        let logs = store.list_request_logs(10).unwrap();
        assert_eq!(logs[0].first_token_ms, Some(321), "升级后可写入首字时间");

        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("ar-store-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.list_vendors().unwrap().len(), 0);
        }
        // 手工把版本改成比程序新。
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        }
        match Store::open(&path) {
            Err(StoreError::NewerSchema { found, supported }) => {
                assert_eq!(found, SCHEMA_VERSION + 1);
                assert_eq!(supported, SCHEMA_VERSION);
            }
            Ok(_) => panic!("版本比程序新时应拒绝打开"),
            Err(other) => panic!("应报版本过新，却是: {other}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_database_persists_and_sets_user_version() {
        let dir =
            std::env::temp_dir().join(format!("ar-store-test-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("nested").join("agents-router.db");
        {
            let store = Store::open(&path).unwrap();
            store.save_vendor(&sample_vendor("v1", 0), 1).unwrap();
            store
                .replace_discovered_models(
                    "v1",
                    &[DiscoveredModel { model_id: "m".to_owned(), is_chat: true }],
                    1,
                )
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.list_vendors().unwrap().len(), 1);
        assert_eq!(store.list_models().unwrap().len(), 1);
        let conn = Connection::open(&path).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
