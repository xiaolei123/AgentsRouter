//! 统计汇总：把请求日志聚合成界面图表需要的时间序列与分组数据。
//!
//! 纯计算、不碰存储，便于单元测试。时间按 UTC 自然日 / 小时分桶（与 `day_start`
//! 和「当日用量」保持一致）。支持两个范围：
//!
//! - `today`：当天 0 点起 24 个小时桶；
//! - `7d`：含当天在内的最近 7 天，每天一个桶。

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::failure::FailureClass;
use crate::logs::RequestLog;
use crate::protocol::Protocol;
use crate::store::day_start;

/// 统计范围：今日。
pub const RANGE_TODAY: &str = "today";
/// 统计范围：近 7 天（含今日）。
pub const RANGE_7D: &str = "7d";

const DAY_SECS: i64 = 86_400;
const HOUR_SECS: i64 = 3_600;

/// 时间序列上的一个桶。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatsPoint {
    /// 显示名（今日为 `HH:00`，近 7 天为 `MM-DD`）。
    pub label: String,
    /// 桶起点（Unix 秒）。
    pub bucket_start: i64,
    /// 请求数。
    pub requests: i64,
    /// 成功数。
    pub ok: i64,
    /// 失败数（不含客户端取消）。
    pub failed: i64,
    /// 客户端取消数。
    pub cancelled: i64,
    /// 发生多次尝试（切换）的请求数。
    pub failovers: i64,
    /// 输入 token。
    pub input_tokens: i64,
    /// 输出 token。
    pub output_tokens: i64,
    /// 缓存读取 token。
    pub cache_read_tokens: i64,
    /// 缓存写入 token。
    pub cache_write_tokens: i64,
    /// 推理 token。
    pub reasoning_tokens: i64,
}

/// 按某个维度（厂商 / 模型）的汇总。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct StatsBreakdown {
    /// 分组键：厂商 id 或公开模型名。
    pub key: String,
    /// 请求数。
    pub requests: i64,
    /// 成功数。
    pub ok: i64,
    /// 失败数（不含客户端取消）。
    pub failed: i64,
    /// 发生多次尝试（切换）的请求数。
    pub failovers: i64,
    /// 输入 token。
    pub input_tokens: i64,
    /// 输出 token。
    pub output_tokens: i64,
    /// 缓存读取 token。
    pub cache_read_tokens: i64,
    /// 缓存写入 token。
    pub cache_write_tokens: i64,
    /// 推理 token。
    pub reasoning_tokens: i64,
}

/// 失败类别计数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailureCount {
    /// 失败类别。
    pub class: FailureClass,
    /// 出现的尝试次数。
    pub count: i64,
}

/// 按客户端协议的请求分布。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProtocolStats {
    /// 协议。
    pub protocol: Protocol,
    /// 请求数。
    pub requests: i64,
    /// 输入 + 输出 token 合计。
    pub tokens: i64,
}

/// 统计总览。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatsSummary {
    /// 范围标识：`today` 或 `7d`。
    pub range: String,
    /// 统计窗口起点（含，Unix 秒）。
    pub since: i64,
    /// 统计窗口终点（不含，Unix 秒）。
    pub until: i64,
    /// 请求总数。
    pub requests: i64,
    /// 成功数。
    pub ok: i64,
    /// 失败数（不含客户端取消）。
    pub failed: i64,
    /// 客户端取消数。
    pub cancelled: i64,
    /// 发生多次尝试（切换）的请求数。
    pub failovers: i64,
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
    /// 平均首字耗时（毫秒；没有数据时为 `None`）。
    pub avg_first_byte_ms: Option<u64>,
    /// 平均总耗时（毫秒；没有数据时为 `None`）。
    pub avg_total_ms: Option<u64>,
    /// 时间序列。
    pub timeline: Vec<StatsPoint>,
    /// 按厂商汇总（请求数降序）。
    pub by_vendor: Vec<StatsBreakdown>,
    /// 按模型汇总（请求数降序）。
    pub by_model: Vec<StatsBreakdown>,
    /// 按客户端协议分布。
    pub by_protocol: Vec<ProtocolStats>,
    /// 尝试轨迹里的失败类别分布（次数降序）。
    pub failures: Vec<FailureCount>,
}

/// 把 Unix 秒格式化成 UTC 的 (年, 月, 日)；用于 7 天桶的 `MM-DD` 标签。
fn utc_ymd(ts: i64) -> (i64, i64, i64) {
    // Howard Hinnant 的 civil_from_days，对正负时间都成立。
    let days = ts.div_euclid(DAY_SECS);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn new_point(label: String, bucket_start: i64) -> StatsPoint {
    StatsPoint {
        label,
        bucket_start,
        requests: 0,
        ok: 0,
        failed: 0,
        cancelled: 0,
        failovers: 0,
        input_tokens: 0,
        output_tokens: 0,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
    }
}

#[derive(Default)]
struct Accum {
    requests: i64,
    ok: i64,
    failed: i64,
    failovers: i64,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
    reasoning: i64,
}

/// 把一条日志累加到桶里，并返回它的 token 与状态分类（供其它分组复用）。
fn add_to_point(
    point: &mut StatsPoint,
    log: &RequestLog,
    failover: bool,
) -> (i64, i64, i64, i64, i64) {
    let (input, output, cache_read, cache_write, reasoning) = token_parts(log);
    point.requests += 1;
    if log.ok {
        point.ok += 1;
    } else if log.cancelled {
        point.cancelled += 1;
    } else {
        point.failed += 1;
    }
    if failover {
        point.failovers += 1;
    }
    point.input_tokens += input;
    point.output_tokens += output;
    point.cache_read_tokens += cache_read;
    point.cache_write_tokens += cache_write;
    point.reasoning_tokens += reasoning;
    (input, output, cache_read, cache_write, reasoning)
}

fn token_parts(log: &RequestLog) -> (i64, i64, i64, i64, i64) {
    match &log.usage {
        Some(usage) => (
            usage.input_tokens as i64,
            usage.output_tokens as i64,
            usage.cache_read_tokens as i64,
            usage.cache_write_tokens as i64,
            usage.reasoning_tokens as i64,
        ),
        None => (0, 0, 0, 0, 0),
    }
}

fn add_to_breakdown(
    map: &mut BTreeMap<String, StatsBreakdown>,
    key: &str,
    log: &RequestLog,
    failover: bool,
    tokens: (i64, i64, i64, i64, i64),
) {
    let entry = map
        .entry(key.to_owned())
        .or_insert_with(|| StatsBreakdown { key: key.to_owned(), ..StatsBreakdown::default() });
    entry.requests += 1;
    if log.ok {
        entry.ok += 1;
    } else if !log.cancelled {
        entry.failed += 1;
    }
    if failover {
        entry.failovers += 1;
    }
    entry.input_tokens += tokens.0;
    entry.output_tokens += tokens.1;
    entry.cache_read_tokens += tokens.2;
    entry.cache_write_tokens += tokens.3;
    entry.reasoning_tokens += tokens.4;
}

/// 计算统计总览。`range` 不认识时返回错误说明。
pub fn compute(logs: &[RequestLog], range: &str, now: i64) -> Result<StatsSummary, String> {
    let (since, until, hourly) = match range {
        RANGE_TODAY => {
            let start = day_start(now);
            (start, start + DAY_SECS, true)
        }
        RANGE_7D => {
            let start = day_start(now) - 6 * DAY_SECS;
            (start, start + 7 * DAY_SECS, false)
        }
        other => {
            return Err(format!("不支持的统计范围: {other}（可选 today、7d）"));
        }
    };

    let mut timeline: Vec<StatsPoint> = if hourly {
        (0..24).map(|hour| new_point(format!("{hour:02}:00"), since + hour * HOUR_SECS)).collect()
    } else {
        (0..7)
            .map(|day| {
                let start = since + day * DAY_SECS;
                let (_, month, date) = utc_ymd(start);
                new_point(format!("{month:02}-{date:02}"), start)
            })
            .collect()
    };

    let mut total = Accum::default();
    let mut cancelled_count: i64 = 0;
    let mut first_sum: i64 = 0;
    let mut first_count: i64 = 0;
    let mut total_sum: i64 = 0;
    let mut total_count: i64 = 0;
    let mut by_vendor: BTreeMap<String, StatsBreakdown> = BTreeMap::new();
    let mut by_model: BTreeMap<String, StatsBreakdown> = BTreeMap::new();
    let mut by_protocol: HashMap<Protocol, ProtocolStats> = HashMap::new();
    let mut failures: HashMap<FailureClass, i64> = HashMap::new();

    for log in logs {
        if log.ts < since || log.ts >= until {
            continue;
        }
        let failover = log.attempts.len() > 1;
        let index = if hourly {
            ((log.ts - since) / HOUR_SECS).clamp(0, 23) as usize
        } else {
            ((log.ts - since) / DAY_SECS).clamp(0, 6) as usize
        };
        let tokens = add_to_point(&mut timeline[index], log, failover);

        total.requests += 1;
        if log.ok {
            total.ok += 1;
        } else if log.cancelled {
            // 取消单独统计，不计入失败。
            cancelled_count += 1;
        } else {
            total.failed += 1;
        }
        if failover {
            total.failovers += 1;
        }
        total.input += tokens.0;
        total.output += tokens.1;
        total.cache_read += tokens.2;
        total.cache_write += tokens.3;
        total.reasoning += tokens.4;

        if let Some(first) = log.first_byte_ms {
            first_sum += first as i64;
            first_count += 1;
        }
        total_sum += log.total_ms as i64;
        total_count += 1;

        let vendor_key = log.vendor_id.as_deref().unwrap_or("");
        add_to_breakdown(&mut by_vendor, vendor_key, log, failover, tokens);
        add_to_breakdown(&mut by_model, &log.public_model, log, failover, tokens);

        let protocol = by_protocol.entry(log.protocol).or_insert(ProtocolStats {
            protocol: log.protocol,
            requests: 0,
            tokens: 0,
        });
        protocol.requests += 1;
        protocol.tokens += tokens.0 + tokens.1;

        for attempt in &log.attempts {
            if let Some(class) = attempt.class {
                *failures.entry(class).or_insert(0) += 1;
            }
        }
    }

    let mut by_vendor: Vec<StatsBreakdown> = by_vendor.into_values().collect();
    by_vendor.sort_by(|a, b| b.requests.cmp(&a.requests).then_with(|| a.key.cmp(&b.key)));
    let mut by_model: Vec<StatsBreakdown> = by_model.into_values().collect();
    by_model.sort_by(|a, b| b.requests.cmp(&a.requests).then_with(|| a.key.cmp(&b.key)));
    let by_protocol: Vec<ProtocolStats> =
        Protocol::ALL.into_iter().filter_map(|protocol| by_protocol.remove(&protocol)).collect();
    let mut failures: Vec<FailureCount> =
        failures.into_iter().map(|(class, count)| FailureCount { class, count }).collect();
    failures
        .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.class.as_str().cmp(b.class.as_str())));

    Ok(StatsSummary {
        range: range.to_owned(),
        since,
        until,
        requests: total.requests,
        ok: total.ok,
        failed: total.failed,
        cancelled: cancelled_count,
        failovers: total.failovers,
        input_tokens: total.input,
        output_tokens: total.output,
        cache_read_tokens: total.cache_read,
        cache_write_tokens: total.cache_write,
        reasoning_tokens: total.reasoning,
        avg_first_byte_ms: (first_count > 0).then(|| (first_sum / first_count) as u64),
        avg_total_ms: (total_count > 0).then(|| (total_sum / total_count) as u64),
        timeline,
        by_vendor,
        by_model,
        by_protocol,
        failures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Usage;
    use crate::logs::AttemptLog;

    #[allow(clippy::too_many_arguments)]
    fn log(
        ts: i64,
        protocol: Protocol,
        model: &str,
        ok: bool,
        vendor: Option<&str>,
        usage: Option<(u64, u64)>,
        attempts: Vec<(Option<FailureClass>, Option<u16>)>,
        cancelled: bool,
    ) -> RequestLog {
        let attempts = attempts
            .into_iter()
            .enumerate()
            .map(|(index, (class, status))| AttemptLog {
                vendor_id: vendor.unwrap_or("v").to_owned(),
                upstream_model: model.to_owned(),
                protocol,
                class,
                status,
                duration_ms: 100 + index as u64,
                first_byte_ms: Some(50),
                replayed: false,
                message: None,
            })
            .collect();
        RequestLog {
            id: None,
            ts,
            protocol,
            public_model: model.to_owned(),
            stream: false,
            ok,
            status: if ok { 200 } else { 502 },
            cancelled,
            vendor_id: vendor.map(str::to_owned),
            upstream_model: vendor.map(|_| model.to_owned()),
            first_byte_ms: (!cancelled).then_some(100),
            total_ms: 300,
            usage: usage.map(|(input, output)| Usage::new(input, output)),
            losses: Vec::new(),
            attempts,
            error: None,
        }
    }

    #[test]
    fn today_aggregates_metrics_breakdowns_and_hourly_buckets() {
        let now = 1_766_800_000;
        let start = day_start(now);
        let logs = vec![
            log(
                start + 60,
                Protocol::Messages,
                "m1",
                true,
                Some("A"),
                Some((10, 5)),
                vec![(None, Some(200))],
                false,
            ),
            log(
                start + 2 * HOUR_SECS + 5,
                Protocol::ChatCompletions,
                "m2",
                true,
                Some("B"),
                Some((20, 10)),
                vec![(Some(FailureClass::Transient), Some(503)), (None, Some(200))],
                false,
            ),
            log(
                start + 2 * HOUR_SECS + 30,
                Protocol::Responses,
                "m1",
                false,
                None,
                None,
                vec![],
                false,
            ),
            log(
                start + 23 * HOUR_SECS,
                Protocol::Messages,
                "m2",
                false,
                Some("C"),
                Some((1, 1)),
                vec![(Some(FailureClass::Transient), Some(503))],
                true,
            ),
        ];
        // 低于窗口与超出窗口的日志都不计入。
        let mut extra = logs.clone();
        extra.push(log(
            start - 1,
            Protocol::Messages,
            "old",
            true,
            Some("A"),
            Some((99, 99)),
            vec![(None, Some(200))],
            false,
        ));
        extra.push(log(
            start + DAY_SECS,
            Protocol::Messages,
            "future",
            true,
            Some("A"),
            Some((99, 99)),
            vec![(None, Some(200))],
            false,
        ));

        let stats = compute(&extra, RANGE_TODAY, now).expect("today");
        assert_eq!(stats.range, "today");
        assert_eq!(stats.since, start);
        assert_eq!(stats.until, start + DAY_SECS);
        assert_eq!(stats.requests, 4);
        assert_eq!(stats.ok, 2);
        assert_eq!(stats.failed, 1, "未知模型的失败算失败");
        assert_eq!(stats.cancelled, 1, "取消单独统计，不计入失败");
        assert_eq!(stats.failovers, 1, "只有两次尝试的那条算发生切换");
        assert_eq!(stats.input_tokens, 31);
        assert_eq!(stats.output_tokens, 16);
        assert_eq!(stats.cache_read_tokens, 0);
        assert_eq!(stats.avg_first_byte_ms, Some(100));
        assert_eq!(stats.avg_total_ms, Some(300));

        assert_eq!(stats.timeline.len(), 24);
        assert_eq!(stats.timeline[0].label, "00:00");
        assert_eq!(stats.timeline[23].label, "23:00");
        assert_eq!(stats.timeline[0].requests, 1);
        assert_eq!(stats.timeline[0].input_tokens, 10);
        assert_eq!(stats.timeline[2].requests, 2);
        assert_eq!(stats.timeline[2].ok, 1);
        assert_eq!(stats.timeline[2].failed, 1);
        assert_eq!(stats.timeline[2].failovers, 1);
        assert_eq!(stats.timeline[2].input_tokens, 20);
        assert_eq!(stats.timeline[23].cancelled, 1);
        assert_eq!(stats.timeline[5].requests, 0);

        assert_eq!(stats.by_vendor.len(), 4);
        let vendor_a = stats.by_vendor.iter().find(|item| item.key == "A").expect("A");
        assert_eq!(vendor_a.requests, 1);
        assert_eq!(vendor_a.input_tokens, 10);
        let vendor_b = stats.by_vendor.iter().find(|item| item.key == "B").expect("B");
        assert_eq!(vendor_b.failovers, 1);
        assert_eq!(vendor_b.ok, 1);
        let unmatched = stats.by_vendor.iter().find(|item| item.key.is_empty()).expect("未匹配");
        assert_eq!(unmatched.failed, 1);
        assert!(
            stats.by_vendor.windows(2).all(|pair| pair[0].requests >= pair[1].requests),
            "按请求数降序"
        );

        let model_m1 = stats.by_model.iter().find(|item| item.key == "m1").expect("m1");
        assert_eq!(model_m1.requests, 2);
        assert_eq!(model_m1.ok, 1);
        assert_eq!(model_m1.failed, 1);
        assert_eq!(model_m1.input_tokens, 10);

        let messages = stats
            .by_protocol
            .iter()
            .find(|item| item.protocol == Protocol::Messages)
            .expect("messages");
        assert_eq!(messages.requests, 2);
        assert_eq!(messages.tokens, 17);
        let chat = stats
            .by_protocol
            .iter()
            .find(|item| item.protocol == Protocol::ChatCompletions)
            .expect("chat");
        assert_eq!(chat.requests, 1);
        assert_eq!(chat.tokens, 30);
        let responses = stats
            .by_protocol
            .iter()
            .find(|item| item.protocol == Protocol::Responses)
            .expect("responses");
        assert_eq!(responses.requests, 1);
        assert_eq!(responses.tokens, 0);

        assert_eq!(stats.failures.len(), 1);
        assert_eq!(stats.failures[0].class, FailureClass::Transient);
        assert_eq!(stats.failures[0].count, 2, "两次尝试轨迹里的失败都计入");
    }

    #[test]
    fn seven_day_range_uses_daily_buckets_and_boundaries() {
        let now = 1_766_800_000;
        let today = day_start(now);
        let logs = vec![
            log(
                today + 10,
                Protocol::Messages,
                "today",
                true,
                Some("A"),
                Some((5, 2)),
                vec![(None, Some(200))],
                false,
            ),
            log(
                today - DAY_SECS + 10,
                Protocol::Messages,
                "yesterday",
                true,
                Some("A"),
                Some((3, 1)),
                vec![(None, Some(200))],
                false,
            ),
            log(
                today - 6 * DAY_SECS,
                Protocol::Messages,
                "first-day",
                true,
                Some("A"),
                Some((1, 1)),
                vec![(None, Some(200))],
                false,
            ),
            log(
                today - 7 * DAY_SECS,
                Protocol::Messages,
                "too-old",
                true,
                Some("A"),
                Some((99, 99)),
                vec![(None, Some(200))],
                false,
            ),
            log(
                today + DAY_SECS,
                Protocol::Messages,
                "future",
                true,
                Some("A"),
                Some((99, 99)),
                vec![(None, Some(200))],
                false,
            ),
        ];
        let stats = compute(&logs, RANGE_7D, now).expect("7d");
        assert_eq!(stats.range, "7d");
        assert_eq!(stats.since, today - 6 * DAY_SECS);
        assert_eq!(stats.until, today + DAY_SECS);
        assert_eq!(stats.requests, 3);
        assert_eq!(stats.input_tokens, 9);
        assert_eq!(stats.timeline.len(), 7);
        assert_eq!(stats.timeline[0].requests, 1, "最早一天（6 天前）");
        assert!(
            stats.timeline[0].label.contains('-'),
            "日期标签 MM-DD: {}",
            stats.timeline[0].label
        );
        assert_eq!(stats.timeline[5].requests, 1, "昨天");
        assert_eq!(stats.timeline[6].requests, 1, "今天");
        assert_eq!(stats.timeline[0].bucket_start, stats.since);
        assert_eq!(stats.timeline[6].bucket_start, today);
        assert!(stats.timeline[1..5].iter().all(|point| point.requests == 0));
    }

    #[test]
    fn unknown_range_and_empty_logs() {
        assert!(compute(&[], "30d", 1).is_err());
        let stats = compute(&[], RANGE_TODAY, 1_766_800_000).expect("空数据也能算");
        assert_eq!(stats.requests, 0);
        assert_eq!(stats.avg_first_byte_ms, None);
        assert_eq!(stats.avg_total_ms, None);
        assert!(stats.by_vendor.is_empty());
        assert!(stats.failures.is_empty());
        assert_eq!(stats.timeline.len(), 24);
    }

    #[test]
    fn utc_label_formatting_is_correct() {
        assert_eq!(utc_ymd(0), (1970, 1, 1));
        // 2026-12-26 00:00:00 UTC
        let ts = 1_798_243_200;
        assert_eq!(utc_ymd(ts), (2026, 12, 26));
        assert_eq!(utc_ymd(ts - 1), (2026, 12, 25));
        assert_eq!(utc_ymd(-1), (1969, 12, 31));
    }
}
