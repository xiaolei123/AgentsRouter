//! 请求日志：记录结构、有界缓冲落库、保留策略、清空与实时事件。
//!
//! 热路径只把记录塞进有界 channel（满了就丢并计数，不阻塞响应）；后台任务批量
//! 写入 SQLite，并顺带执行保留策略（7 天或 5000 条，先到为准）。落库后通过
//! broadcast 发事件，界面据此实时追加。
//!
//! 不记录密钥、完整请求体或响应体；错误信息由调用方先用 [`crate::redact::Redactor`]
//! 脱敏并截断。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::failure::FailureClass;
use crate::ir::Usage;
use crate::protocol::Protocol;
use crate::store::{RequestLogRow, Store, StoreError, StoreResult};

/// 日志保留天数。
pub const KEEP_DAYS: i64 = 7;
/// 日志最多保留的条数。
pub const MAX_ROWS: i64 = 5000;
/// 日志缓冲队列的容量。
pub const LOG_BUFFER: usize = 512;
/// 实时事件的广播容量。
pub const BROADCAST_CAPACITY: usize = 256;
/// 后台批量落库的最长等待时间。
const FLUSH_INTERVAL: Duration = Duration::from_millis(400);
/// 一批最多攒多少条就先落库。
const BATCH_LIMIT: usize = 200;

/// 请求日志的时钟：返回 Unix 秒。测试里换成假时钟。
pub type LogClock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// 生成一个本机请求 ID：`req_` 加 32 位十六进制随机字符。
pub fn generate_request_id() -> String {
    format!("req_{}", uuid::Uuid::new_v4().simple())
}

/// 系统时钟（秒）。
pub fn system_clock() -> LogClock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0)
    })
}

/// 未识别上游请求 ID 时保存的一个候选字段（已脱敏、截断）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpstreamIdCandidate {
    /// 字段位置，如 `header:x-request-id`、`body:$.id`、`sse:$.message.id`。
    pub source: String,
    /// 展示名。
    pub label: String,
    /// 脱敏并截断后的值。
    pub value: String,
}

/// 一次尝试的日志。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptLog {
    /// 厂商 id。
    pub vendor_id: String,
    /// 上游模型名。
    pub upstream_model: String,
    /// 使用的协议端点。
    pub protocol: Protocol,
    /// 失败类别；`None` 表示这次尝试成功。
    pub class: Option<FailureClass>,
    /// 上游状态码（有的话）。
    pub status: Option<u16>,
    /// 这次尝试的耗时（毫秒）。
    pub duration_ms: u64,
    /// 首字节耗时（毫秒）：从发出请求到收到响应头。
    pub first_byte_ms: Option<u64>,
    /// 是否来自探测窗口的回放（没有真实请求）。
    pub replayed: bool,
    /// 失败时的错误说明（已脱敏、截断）。
    pub message: Option<String>,
    /// 上游厂商返回的请求 ID（已脱敏、截断）；没有识别到为 `None`。
    #[serde(default)]
    pub upstream_request_id: Option<String>,
    /// 上游请求 ID 的来源，如 `header:x-request-id`、`body:$.id`、`manual`。
    #[serde(default)]
    pub upstream_id_source: Option<String>,
    /// 未识别上游请求 ID 时的候选字段快照（已脱敏、截断、最多 10 条）。
    #[serde(default)]
    pub upstream_id_candidates: Vec<UpstreamIdCandidate>,
}

/// 一条请求日志。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestLog {
    /// 数据库自增 id（落库前为 `None`）。
    #[serde(default)]
    pub id: Option<i64>,
    /// 请求开始时间（Unix 秒）。
    pub ts: i64,
    /// 客户端协议。
    pub protocol: Protocol,
    /// 客户端请求的模型名。
    pub public_model: String,
    /// 是否流式。
    pub stream: bool,
    /// 是否成功。
    pub ok: bool,
    /// 发给客户端的 HTTP 状态码。
    pub status: u16,
    /// 客户端是否中途断开。
    pub cancelled: bool,
    /// 最终服务的厂商 id。
    #[serde(default)]
    pub vendor_id: Option<String>,
    /// 最终服务的上游模型名。
    #[serde(default)]
    pub upstream_model: Option<String>,
    /// 首字节（响应头）耗时（毫秒）。
    #[serde(default)]
    pub first_byte_ms: Option<u64>,
    /// 首个实质内容到达耗时（毫秒，与总耗时同一起点）；仅流式请求且提交后有值。
    #[serde(default)]
    pub first_token_ms: Option<u64>,
    /// 总耗时（毫秒）。
    pub total_ms: u64,
    /// token 用量（上游返回了才有）。
    #[serde(default)]
    pub usage: Option<Usage>,
    /// 转换损失项。
    #[serde(default)]
    pub losses: Vec<String>,
    /// 尝试轨迹。
    #[serde(default)]
    pub attempts: Vec<AttemptLog>,
    /// 失败时的错误说明（已脱敏、截断）。
    #[serde(default)]
    pub error: Option<String>,
    /// 本机生成的请求 ID（响应头 `x-agents-router-request-id` 返回同一值）。
    #[serde(default)]
    pub request_id: Option<String>,
    /// 会话标识（与请求入口解析出的会话标识一致）；旧日志为 `None`。
    #[serde(default)]
    pub session_key: Option<String>,
}

impl RequestLog {
    /// 转成存储行。
    pub fn to_row(&self) -> RequestLogRow {
        RequestLogRow {
            id: self.id,
            ts: self.ts,
            protocol: self.protocol.as_str().to_owned(),
            public_model: self.public_model.clone(),
            vendor_id: self.vendor_id.clone(),
            upstream_model: self.upstream_model.clone(),
            status: self.status as i64,
            ok: self.ok,
            stream: self.stream,
            cancelled: self.cancelled,
            first_byte_ms: self.first_byte_ms.map(|value| value as i64),
            first_token_ms: self.first_token_ms.map(|value| value as i64),
            total_ms: Some(self.total_ms as i64),
            usage: self.usage.as_ref().and_then(|usage| serde_json::to_string(usage).ok()),
            losses: serde_json::to_string(&self.losses).ok(),
            attempts: serde_json::to_string(&self.attempts).unwrap_or_else(|_| "[]".to_owned()),
            error: self.error.clone(),
            request_id: self.request_id.clone(),
            session_key: self.session_key.clone(),
        }
    }

    /// 从存储行还原。
    pub fn from_row(row: RequestLogRow) -> Self {
        let protocol = Protocol::parse(&row.protocol).unwrap_or(Protocol::ChatCompletions);
        Self {
            id: row.id,
            ts: row.ts,
            protocol,
            public_model: row.public_model,
            stream: row.stream,
            ok: row.ok,
            status: row.status as u16,
            cancelled: row.cancelled,
            vendor_id: row.vendor_id,
            upstream_model: row.upstream_model,
            first_byte_ms: row.first_byte_ms.map(|value| value.max(0) as u64),
            first_token_ms: row.first_token_ms.map(|value| value.max(0) as u64),
            total_ms: row.total_ms.unwrap_or(0).max(0) as u64,
            usage: row.usage.as_deref().and_then(|raw| serde_json::from_str(raw).ok()),
            losses: row
                .losses
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default(),
            attempts: serde_json::from_str(&row.attempts).unwrap_or_default(),
            error: row.error,
            request_id: row.request_id,
            session_key: row.session_key,
        }
    }
}

/// 请求日志的去处：引擎在请求结束时把日志交给它。
pub trait LogSink: Send + Sync {
    /// 记录一条日志（应是非阻塞的）。
    fn record(&self, log: RequestLog);
}

enum Message {
    Log(Box<RequestLog>),
    Flush(oneshot::Sender<()>),
    Clear(oneshot::Sender<StoreResult<()>>),
}

/// 请求日志写入器：有界缓冲 + 后台批量落库 + 保留策略 + 实时事件。
pub struct LogWriter {
    tx: mpsc::Sender<Message>,
    events: broadcast::Sender<RequestLog>,
    dropped: Arc<AtomicU64>,
}

impl LogWriter {
    /// 用默认保留策略（7 天 / 5000 条）启动。
    pub fn spawn(store: Arc<Store>, clock: LogClock) -> Self {
        Self::spawn_with_limits(store, clock, KEEP_DAYS, MAX_ROWS)
    }

    /// 用指定保留策略启动（测试里用小限额或大限额）。
    pub fn spawn_with_limits(
        store: Arc<Store>,
        clock: LogClock,
        keep_days: i64,
        max_rows: i64,
    ) -> Self {
        let (tx, mut rx) = mpsc::channel::<Message>(LOG_BUFFER);
        let (events, _) = broadcast::channel::<RequestLog>(BROADCAST_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let task_events = events.clone();
        let task_dropped = Arc::clone(&dropped);
        tokio::spawn(async move {
            let mut batch: Vec<RequestLog> = Vec::new();
            let mut ticker = tokio::time::interval(FLUSH_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let flush = |batch: &mut Vec<RequestLog>,
                         store: &Store,
                         events: &broadcast::Sender<RequestLog>| {
                if batch.is_empty() {
                    return;
                }
                let now = clock();
                let logs = std::mem::take(batch);
                let rows: Vec<RequestLogRow> = logs.iter().map(RequestLog::to_row).collect();
                if store.insert_request_logs(&rows).is_err() {
                    task_dropped.fetch_add(rows.len() as u64, Ordering::Relaxed);
                    return;
                }
                let cutoff = now - keep_days * 86_400;
                let _ = store.prune_request_logs(cutoff, max_rows);
                for log in logs {
                    let _ = events.send(log);
                }
            };
            loop {
                tokio::select! {
                    message = rx.recv() => match message {
                        None => {
                            flush(&mut batch, &store, &task_events);
                            break;
                        }
                        Some(Message::Log(log)) => {
                            batch.push(*log);
                            if batch.len() >= BATCH_LIMIT {
                                flush(&mut batch, &store, &task_events);
                            }
                        }
                        Some(Message::Flush(reply)) => {
                            // 把队列里排在 Flush 之前的日志也收进来。
                            while let Ok(pending) = rx.try_recv() {
                                match pending {
                                    Message::Log(log) => batch.push(*log),
                                    Message::Flush(other) => {
                                        flush(&mut batch, &store, &task_events);
                                        let _ = other.send(());
                                    }
                                    Message::Clear(other) => {
                                        batch.clear();
                                        let _ = other.send(store.clear_request_logs());
                                    }
                                }
                            }
                            flush(&mut batch, &store, &task_events);
                            let _ = reply.send(());
                        }
                        Some(Message::Clear(reply)) => {
                            batch.clear();
                            let _ = reply.send(store.clear_request_logs());
                        }
                    },
                    _ = ticker.tick() => {
                        flush(&mut batch, &store, &task_events);
                    }
                }
            }
        });
        Self { tx, events, dropped }
    }

    /// 记录一条日志：不阻塞；队列满了就丢弃并计数。
    pub fn try_record(&self, log: RequestLog) {
        if self.tx.try_send(Message::Log(Box::new(log))).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// 等待之前提交的日志全部落库。
    pub async fn flush(&self) {
        let (reply, wait) = oneshot::channel();
        if self.tx.send(Message::Flush(reply)).await.is_ok() {
            let _ = wait.await;
        }
    }

    /// 清空日志：缓冲里尚未落库的丢弃，数据库里的全部删除。
    pub async fn clear(&self) -> StoreResult<()> {
        let (reply, wait) = oneshot::channel();
        self.tx
            .send(Message::Clear(reply))
            .await
            .map_err(|_| StoreError::Format("日志写入任务已停止".to_owned()))?;
        wait.await.map_err(|_| StoreError::Format("日志写入任务已停止".to_owned()))?
    }

    /// 订阅实时事件（落库后的日志）。
    pub fn subscribe(&self) -> broadcast::Receiver<RequestLog> {
        self.events.subscribe()
    }

    /// 因为队列满或写库失败而丢弃的日志条数。
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl LogSink for LogWriter {
    fn record(&self, log: RequestLog) {
        self.try_record(log);
    }
}

/// 读取最近的请求日志（存储行还原成记录）。
pub fn recent_logs(store: &Store, limit: usize) -> StoreResult<Vec<RequestLog>> {
    Ok(store.list_request_logs(limit)?.into_iter().map(RequestLog::from_row).collect())
}

/// 请求日志的一页（新的在前）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogPage {
    /// 当前页的日志。
    pub items: Vec<RequestLog>,
    /// 符合筛选条件的总条数。
    pub total: usize,
    /// 未被筛选的全部日志条数。
    pub all_total: usize,
    /// 日志中出现过的厂商 id（去重、升序）。
    pub vendor_ids: Vec<String>,
}

/// 按时间倒序分页读取请求日志，可按结果与厂商筛选；`session_key` 为 `Some` 时只取该会话
/// 的请求（`Some("")` 表示未归属会话）。
pub fn recent_logs_page(
    store: &Store,
    limit: usize,
    offset: usize,
    ok: Option<bool>,
    vendor_id: Option<&str>,
) -> StoreResult<LogPage> {
    recent_logs_page_in_session(store, limit, offset, ok, vendor_id, None)
}

/// 同 [`recent_logs_page`]，附加会话范围过滤。
pub fn recent_logs_page_in_session(
    store: &Store,
    limit: usize,
    offset: usize,
    ok: Option<bool>,
    vendor_id: Option<&str>,
    session_key: Option<&str>,
) -> StoreResult<LogPage> {
    let (rows, total, all_total) =
        store.page_request_logs_in_session(limit, offset, ok, vendor_id, session_key)?;
    let vendor_ids = store.list_log_vendor_ids()?;
    Ok(LogPage {
        items: rows.into_iter().map(RequestLog::from_row).collect(),
        total,
        all_total,
        vendor_ids,
    })
}

/// 按会话分组的一页：会话汇总与符合条件的会话总数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogSessionPage {
    /// 当前页的会话（最新在前）。
    pub sessions: Vec<crate::store::SessionSummary>,
    /// 符合条件的会话总数。
    pub total: usize,
    /// 未被筛选的全部日志条数。
    pub all_total: usize,
    /// 日志中出现过的厂商 id（去重、升序）。
    pub vendor_ids: Vec<String>,
}

/// 按会话聚合分页：先按结果/厂商筛选过滤请求，再按会话分组。
pub fn log_sessions_page(
    store: &Store,
    limit: usize,
    offset: usize,
    ok: Option<bool>,
    vendor_id: Option<&str>,
) -> StoreResult<LogSessionPage> {
    let (sessions, total) = store.page_log_sessions(limit, offset, ok, vendor_id)?;
    let all_total = store.page_request_logs(1, 0, None, None)?.1;
    let vendor_ids = store.list_log_vendor_ids()?;
    Ok(LogSessionPage { sessions, total, all_total, vendor_ids })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI64;

    fn sample_log(ts: i64, model: &str) -> RequestLog {
        RequestLog {
            id: None,
            ts,
            protocol: Protocol::Messages,
            public_model: model.to_owned(),
            stream: false,
            ok: true,
            status: 200,
            cancelled: false,
            vendor_id: Some("A".to_owned()),
            upstream_model: Some(model.to_owned()),
            first_byte_ms: Some(42),
            first_token_ms: Some(60),
            total_ms: 100,
            usage: Some(Usage::new(10, 5)),
            losses: vec!["停止序列".to_owned()],
            attempts: vec![AttemptLog {
                vendor_id: "A".to_owned(),
                upstream_model: model.to_owned(),
                protocol: Protocol::Messages,
                class: None,
                status: Some(200),
                duration_ms: 99,
                first_byte_ms: Some(42),
                replayed: false,
                message: None,
                upstream_request_id: None,
                upstream_id_source: None,
                upstream_id_candidates: Vec::new(),
            }],
            error: None,
            request_id: None,
            session_key: None,
        }
    }

    fn clock_of(now: Arc<AtomicI64>) -> LogClock {
        Arc::new(move || now.load(Ordering::SeqCst))
    }

    #[tokio::test]
    async fn buffered_logs_are_flushed_and_broadcast() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let now = Arc::new(AtomicI64::new(1_000_000));
        let writer = LogWriter::spawn(Arc::clone(&store), clock_of(Arc::clone(&now)));
        let mut events = writer.subscribe();

        writer.record(sample_log(1_000_000, "m1"));
        writer.record(sample_log(1_000_001, "m2"));
        writer.flush().await;

        let logs = recent_logs(&store, 10).unwrap();
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[0].public_model, "m2", "按时间倒序");
        assert_eq!(logs[0].attempts[0].vendor_id, "A");
        assert_eq!(logs[0].losses, vec!["停止序列".to_owned()]);
        assert_eq!(logs[0].usage, Some(Usage::new(10, 5)));
        // 实时事件。
        let first = events.recv().await.expect("收到事件");
        let second = events.recv().await.expect("收到事件");
        assert_eq!((first.public_model.as_str(), second.public_model.as_str()), ("m1", "m2"));
        assert_eq!(writer.dropped(), 0);
    }

    #[tokio::test]
    async fn retention_keeps_at_most_max_rows() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let now = Arc::new(AtomicI64::new(1_000_000));
        // 默认策略就是 7 天 / 5000 条：用大条数驱动。
        let writer = LogWriter::spawn(Arc::clone(&store), clock_of(Arc::clone(&now)));
        for chunk in 0..11 {
            for index in 0..500 {
                let ts = 1_000_000 + chunk * 500 + index;
                writer.record(sample_log(ts, &format!("m-{ts}")));
            }
            writer.flush().await;
        }
        let logs = recent_logs(&store, 10_000).unwrap();
        assert_eq!(logs.len(), MAX_ROWS as usize, "最多保留 5000 条");
        assert_eq!(logs[0].public_model, "m-1005499", "最新的在最前");
        assert_eq!(logs.last().unwrap().public_model, "m-1000500", "最旧的 500 条被删掉");
        let total = store.list_request_logs(10_000).unwrap().len();
        assert_eq!(total, 5000);
    }

    #[tokio::test]
    async fn retention_drops_logs_older_than_seven_days_with_fake_clock() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let now = Arc::new(AtomicI64::new(1_000_000));
        let writer = LogWriter::spawn_with_limits(
            Arc::clone(&store),
            clock_of(Arc::clone(&now)),
            KEEP_DAYS,
            50,
        );
        writer.record(sample_log(1_000_000, "old"));
        writer.flush().await;
        assert_eq!(recent_logs(&store, 10).unwrap().len(), 1);

        // 6 天后：仍在保留期内。
        now.fetch_add(6 * 86_400, Ordering::SeqCst);
        writer.record(sample_log(1_000_000 + 6 * 86_400, "recent"));
        writer.flush().await;
        assert_eq!(recent_logs(&store, 10).unwrap().len(), 2);

        // 超过 7 天：那一条旧日志被删除。
        now.fetch_add(2 * 86_400, Ordering::SeqCst);
        writer.record(sample_log(1_000_000 + 8 * 86_400, "newest"));
        writer.flush().await;
        let models: Vec<String> =
            recent_logs(&store, 10).unwrap().into_iter().map(|log| log.public_model).collect();
        assert_eq!(
            models,
            vec!["newest".to_owned(), "recent".to_owned()],
            "超过 7 天的旧日志被删除"
        );
    }

    #[tokio::test]
    async fn clear_removes_buffered_and_stored_logs() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let writer = LogWriter::spawn(Arc::clone(&store), Arc::new(|| 1_000_000));
        writer.record(sample_log(1_000_000, "a"));
        writer.flush().await;
        // 再塞一条还没落库的。
        writer.record(sample_log(1_000_001, "b"));
        writer.clear().await.expect("清空");
        writer.flush().await;
        assert!(recent_logs(&store, 10).unwrap().is_empty(), "缓冲与已落库的全部清掉");
    }

    #[tokio::test]
    async fn recent_logs_page_returns_items_totals_and_vendor_ids() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let now = Arc::new(AtomicI64::new(1_000_000));
        let writer = LogWriter::spawn(Arc::clone(&store), clock_of(Arc::clone(&now)));
        for (index, vendor) in ["A", "B", "A", "C"].iter().enumerate() {
            let mut log = sample_log(1_000_000 + index as i64, &format!("m{index}"));
            log.vendor_id = Some((*vendor).to_owned());
            log.ok = index != 1;
            writer.record(log);
        }
        writer.flush().await;

        // 第 1 页：每页 2 条，新的在前，总数 4。
        let page = recent_logs_page(&store, 2, 0, None, None).unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.total, 4);
        assert_eq!(page.all_total, 4);
        assert_eq!(page.items[0].public_model, "m3", "新的在前");
        assert_eq!(page.vendor_ids, vec!["A".to_owned(), "B".to_owned(), "C".to_owned()]);

        // 第 2 页。
        let page = recent_logs_page(&store, 2, 2, None, None).unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].public_model, "m1");

        // 结果筛选：成功 3 条。
        let page = recent_logs_page(&store, 10, 0, Some(true), None).unwrap();
        assert_eq!(page.items.len(), 3);
        assert_eq!((page.total, page.all_total), (3, 4));

        // 厂商筛选：A 的 2 条。
        let page = recent_logs_page(&store, 10, 0, None, Some("A")).unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!((page.total, page.all_total), (2, 4));
        assert!(page.items.iter().all(|log| log.vendor_id.as_deref() == Some("A")));
    }

    #[tokio::test]
    async fn log_row_round_trip() {
        let log = sample_log(1_000_000, "m");
        let row = log.to_row();
        let back = RequestLog::from_row(row);
        assert_eq!(back, log);
    }
}
