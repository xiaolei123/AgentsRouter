//! 统计汇总：把请求日志聚合成界面图表需要的时间序列与分组数据。
//!
//! 纯计算、不碰存储，便于单元测试。日边界与时间标签按调用方传入的本地时区偏移
//! 计算（偏移 0 即 UTC，与 `day_start` 一致）。支持两个范围：
//!
//! - `today`：本地当天 0 点起 24 个小时桶；按模型时间线为 10 分钟一个桶（144 个）；
//! - `7d`：含当天在内的最近 7 天，每天一个桶；按模型时间线为 1 小时一个桶（168 个）。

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
const TEN_MIN_SECS: i64 = 600;

/// 统计筛选条件：厂商 id 与上游模型名；`None` 表示不限。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatsFilter {
    /// 只统计该厂商最终服务的请求。
    pub vendor_id: Option<String>,
    /// 只统计该上游模型的请求。
    pub model_id: Option<String>,
}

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
    /// 生成耗时合计（毫秒；仅符合条件的流式成功请求）。
    pub decode_ms: i64,
}

/// 某个上游模型在一个时间桶内的累计量（按模型时间线用；比率由前端按现有口径计算）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct ModelSeriesPoint {
    /// 桶起点（Unix 秒）。
    pub bucket_start: i64,
    /// 请求数。
    pub requests: i64,
    /// 输入 token。
    pub input_tokens: i64,
    /// 输出 token。
    pub output_tokens: i64,
    /// 缓存读取 token。
    pub cache_read_tokens: i64,
    /// 缓存写入 token。
    pub cache_write_tokens: i64,
    /// 生成耗时合计（毫秒；仅符合条件的流式成功请求）。
    pub decode_ms: i64,
}

/// 按上游模型分组的时间序列。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelSeries {
    /// 上游模型名。
    pub model: String,
    /// 与横轴一一对应的桶；没有请求的桶各字段为 0。
    pub points: Vec<ModelSeriesPoint>,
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
    /// 生成耗时合计（毫秒；仅符合条件的流式成功请求）。
    pub decode_ms: i64,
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
    /// 生成耗时合计（毫秒；仅符合条件的流式成功请求）。
    pub decode_ms: i64,
    /// 平均首字耗时（毫秒；优先真实首字时间，旧日志回退响应头时间；没有数据时为 `None`）。
    pub avg_first_token_ms: Option<u64>,
    /// 平均总耗时（毫秒；没有数据时为 `None`）。
    pub avg_total_ms: Option<u64>,
    /// 时间序列。
    pub timeline: Vec<StatsPoint>,
    /// 按模型时间线的桶宽（秒）：今日 600，近 7 天 3600。
    pub bucket_secs: i64,
    /// 按上游模型分组的时间线（请求量降序，同量按名字）。
    pub model_series: Vec<ModelSeries>,
    /// 按厂商汇总（请求数降序）。
    pub by_vendor: Vec<StatsBreakdown>,
    /// 按模型汇总（请求数降序）。
    pub by_model: Vec<StatsBreakdown>,
    /// 按客户端协议分布。
    pub by_protocol: Vec<ProtocolStats>,
    /// 尝试轨迹里的失败类别分布（次数降序）。
    pub failures: Vec<FailureCount>,
}

/// 把 Unix 秒格式化成 UTC 的 (年, 月, 日)；用于 7 天桶的 `MM-DD` 标签（调用方先加上时区偏移）。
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

fn local_ymdhm(ts: i64) -> (i64, i64, i64, i64, i64) {
    let (y, m, d) = utc_ymd(ts);
    let secs = ts.rem_euclid(DAY_SECS);
    (y, m, d, secs / 3_600, (secs % 3_600) / 60)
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
        decode_ms: 0,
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
    decode_ms: i64,
}

/// 有效首字时间：优先真实首字时间，旧日志回退响应头时间。
fn effective_first_token_ms(log: &RequestLog) -> Option<u64> {
    log.first_token_ms.or(log.first_byte_ms)
}

/// 可计入平均生成速度的请求的生成耗时（毫秒）。
fn decode_ms_of(log: &RequestLog) -> Option<i64> {
    if !log.ok || !log.stream {
        return None;
    }
    let output = log.usage.as_ref().map(|usage| usage.output_tokens).unwrap_or(0);
    if output == 0 {
        return None;
    }
    let first = effective_first_token_ms(log)?;
    if log.total_ms <= first {
        return None;
    }
    Some((log.total_ms - first) as i64)
}

/// 把一条日志累加到桶里，并返回它的 token 与状态分类（供其它分组复用）。
fn add_to_point(
    point: &mut StatsPoint,
    log: &RequestLog,
    failover: bool,
    decode_ms: i64,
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
    point.decode_ms += decode_ms;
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
    decode_ms: i64,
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
    entry.decode_ms += decode_ms;
}

/// 日志是否满足厂商 / 模型筛选条件。
fn matches_filter(log: &RequestLog, filter: &StatsFilter) -> bool {
    if let Some(vendor_id) = &filter.vendor_id {
        if log.vendor_id.as_deref() != Some(vendor_id.as_str()) {
            return false;
        }
    }
    if let Some(model_id) = &filter.model_id {
        if log.upstream_model.as_deref() != Some(model_id.as_str()) {
            return false;
        }
    }
    true
}

/// 计算统计总览（日边界按 UTC）。`range` 不认识时返回错误说明。
pub fn compute(logs: &[RequestLog], range: &str, now: i64) -> Result<StatsSummary, String> {
    compute_filtered(logs, range, now, &StatsFilter::default(), 0)
}

/// 按厂商 / 上游模型筛选后的统计总览；日边界与时间标签按 `tz_offset_secs`
/// （本地时区相对 UTC 的秒偏移，0 即 UTC）计算。
pub fn compute_filtered(
    logs: &[RequestLog],
    range: &str,
    now: i64,
    filter: &StatsFilter,
    tz_offset_secs: i64,
) -> Result<StatsSummary, String> {
    let (since, until) = match range {
        RANGE_TODAY => {
            let start = day_start(now, tz_offset_secs);
            (start, start + DAY_SECS)
        }
        RANGE_7D => {
            let start = day_start(now, tz_offset_secs) - 6 * DAY_SECS;
            (start, start + 7 * DAY_SECS)
        }
        other => {
            return Err(format!("不支持的统计范围: {other}（可选 today、7d 或 custom）"));
        }
    };
    compute_window(logs, range, since, until, filter, tz_offset_secs)
}

/// 自定义时间窗口：`since` / `until` 是 Unix 秒（含起点、不含终点），
/// 日边界与标签按 `tz_offset_secs` 计算。单日窗口使用小时桶，跨多日使用天桶。
pub fn compute_custom(
    logs: &[RequestLog],
    since: i64,
    until: i64,
    filter: &StatsFilter,
    tz_offset_secs: i64,
) -> Result<StatsSummary, String> {
    if until <= since {
        return Err("结束日期必须晚于开始日期".to_owned());
    }
    if until - since > 366 * DAY_SECS {
        return Err("统计时间范围最多 366 天".to_owned());
    }
    compute_window(logs, "custom", since, until, filter, tz_offset_secs)
}

fn compute_window(
    logs: &[RequestLog],
    range: &str,
    since: i64,
    until: i64,
    filter: &StatsFilter,
    tz_offset_secs: i64,
) -> Result<StatsSummary, String> {
    let hourly = until - since <= DAY_SECS;
    // 按模型时间线的桶宽：单日 10 分钟，多日 1 小时。
    let bucket_secs = if hourly { TEN_MIN_SECS } else { HOUR_SECS };
    let series_len = ((until - since) / bucket_secs).max(1) as usize;

    let mut timeline: Vec<StatsPoint> = if hourly {
        let hours = ((until - since) / HOUR_SECS).max(1) as usize;
        (0..hours)
            .map(|hour| {
                let start = since + hour as i64 * HOUR_SECS;
                let (_, _, _, h, m) = local_ymdhm(start + tz_offset_secs);
                new_point(format!("{h:02}:{m:02}"), start)
            })
            .collect()
    } else {
        let days = ((until - since) / DAY_SECS).max(1) as usize;
        (0..days)
            .map(|day| {
                let start = since + day as i64 * DAY_SECS;
                let (_, month, date) = utc_ymd(start + tz_offset_secs);
                new_point(format!("{month:02}-{date:02}"), start)
            })
            .collect()
    };

    let mut model_series: BTreeMap<String, Vec<ModelSeriesPoint>> = BTreeMap::new();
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
        if !matches_filter(log, filter) {
            continue;
        }
        if log.ts < since || log.ts >= until {
            continue;
        }
        let failover = log.attempts.len() > 1;
        let index = if hourly {
            ((log.ts - since) / HOUR_SECS).clamp(0, timeline.len() as i64 - 1) as usize
        } else {
            ((log.ts - since) / DAY_SECS).clamp(0, timeline.len() as i64 - 1) as usize
        };
        let decode_ms = decode_ms_of(log).unwrap_or(0);
        let tokens = add_to_point(&mut timeline[index], log, failover, decode_ms);

        // 按模型时间线：归组到最终服务的上游模型，桶序号按同一日边界计算。
        if let Some(model) = log.upstream_model.as_deref() {
            let series_index =
                ((log.ts - since) / bucket_secs).clamp(0, series_len as i64 - 1) as usize;
            let points = model_series.entry(model.to_owned()).or_insert_with(|| {
                (0..series_len)
                    .map(|i| ModelSeriesPoint {
                        bucket_start: since + i as i64 * bucket_secs,
                        ..ModelSeriesPoint::default()
                    })
                    .collect()
            });
            let point = &mut points[series_index];
            point.requests += 1;
            point.input_tokens += tokens.0;
            point.output_tokens += tokens.1;
            point.cache_read_tokens += tokens.2;
            point.cache_write_tokens += tokens.3;
            point.decode_ms += decode_ms;
        }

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
        total.decode_ms += decode_ms;

        if let Some(first) = effective_first_token_ms(log) {
            first_sum += first as i64;
            first_count += 1;
        }
        total_sum += log.total_ms as i64;
        total_count += 1;

        let vendor_key = log.vendor_id.as_deref().unwrap_or("");
        add_to_breakdown(&mut by_vendor, vendor_key, log, failover, tokens, decode_ms);
        add_to_breakdown(&mut by_model, &log.public_model, log, failover, tokens, decode_ms);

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

    // 按模型时间线：请求量降序，同量按名字。
    let mut model_series: Vec<(String, Vec<ModelSeriesPoint>, i64)> = model_series
        .into_iter()
        .map(|(model, points)| {
            let requests = points.iter().map(|point| point.requests).sum();
            (model, points, requests)
        })
        .collect();
    model_series.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let model_series: Vec<ModelSeries> =
        model_series.into_iter().map(|(model, points, _)| ModelSeries { model, points }).collect();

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
        decode_ms: total.decode_ms,
        avg_first_token_ms: (first_count > 0).then(|| (first_sum / first_count) as u64),
        avg_total_ms: (total_count > 0).then(|| (total_sum / total_count) as u64),
        timeline,
        bucket_secs,
        model_series,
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
                upstream_request_id: None,
                upstream_id_source: None,
                upstream_id_candidates: Vec::new(),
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
            first_token_ms: None,
            total_ms: 300,
            usage: usage.map(|(input, output)| Usage::new(input, output)),
            losses: Vec::new(),
            attempts,
            error: None,
            request_id: None,
            session_key: None,
        }
    }

    #[test]
    fn today_aggregates_metrics_breakdowns_and_hourly_buckets() {
        let now = 1_766_800_000;
        let start = day_start(now, 0);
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
        assert_eq!(stats.avg_first_token_ms, Some(100));
        assert_eq!(stats.avg_total_ms, Some(300));
        assert_eq!(stats.decode_ms, 0, "测试夹具都是非流式，不计入生成耗时");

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
        let today = day_start(now, 0);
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
    fn custom_window_supports_single_day_hours_and_multi_day_buckets() {
        let day = 1_766_800_000 - (1_766_800_000 % DAY_SECS);
        // 单日窗口（某一天的 0 点起 24 小时）：小时桶、标签按本地时区。
        let logs = vec![
            log(
                day + 3_600 + 10,
                Protocol::Messages,
                "m1",
                true,
                Some("A"),
                Some((10, 5)),
                vec![(None, Some(200))],
                false,
            ),
            log(
                day + 5 * 3_600 + 10,
                Protocol::Messages,
                "m1",
                false,
                Some("A"),
                None,
                vec![],
                false,
            ),
            // 窗口外。
            log(
                day - 10,
                Protocol::Messages,
                "m1",
                true,
                Some("A"),
                Some((99, 99)),
                vec![(None, Some(200))],
                false,
            ),
        ];
        let stats = compute_custom(&logs, day, day + DAY_SECS, &StatsFilter::default(), 0).unwrap();
        assert_eq!(stats.range, "custom");
        assert_eq!((stats.since, stats.until), (day, day + DAY_SECS));
        assert_eq!(stats.timeline.len(), 24);
        assert_eq!(stats.timeline[1].requests, 1);
        assert_eq!(stats.timeline[5].requests, 1);
        assert_eq!(stats.timeline[5].failed, 1);
        assert_eq!(stats.requests, 2);
        assert_eq!(stats.input_tokens, 10);

        // 多日窗口（1 号到 3 号，共 3 天）：天桶。
        let stats =
            compute_custom(&logs, day, day + 3 * DAY_SECS, &StatsFilter::default(), 8 * 3_600)
                .unwrap();
        assert_eq!(stats.timeline.len(), 3);
        assert_eq!(stats.timeline[0].requests, 2);
        let labels: Vec<&str> = stats.timeline.iter().map(|p| p.label.as_str()).collect();
        let (_, m, d) = utc_ymd(day + 8 * 3_600);
        assert_eq!(labels[0], format!("{m:02}-{d:02}"));
        assert_eq!(stats.bucket_secs, HOUR_SECS);

        // 参数校验：终点不晚于起点、超过 366 天被拒绝。
        assert!(compute_custom(&logs, day, day, &StatsFilter::default(), 0).is_err());
        assert!(
            compute_custom(&logs, day, day + 367 * DAY_SECS, &StatsFilter::default(), 0).is_err()
        );
    }

    #[test]
    fn unknown_range_and_empty_logs() {
        assert!(compute(&[], "30d", 1).is_err());
        let stats = compute(&[], RANGE_TODAY, 1_766_800_000).expect("空数据也能算");
        assert_eq!(stats.requests, 0);
        assert_eq!(stats.avg_first_token_ms, None);
        assert_eq!(stats.avg_total_ms, None);
        assert_eq!(stats.decode_ms, 0);
        assert!(stats.by_vendor.is_empty());
        assert!(stats.failures.is_empty());
        assert_eq!(stats.timeline.len(), 24);
    }

    #[test]
    fn first_token_time_is_preferred_and_decode_ms_only_counts_eligible_streams() {
        let now = 1_766_800_000;
        let start = day_start(now, 0);

        // 1) 流式成功、显式首字时间：decode = 2400 - 400 = 2000 ms。
        let mut first = log(
            start + 10,
            Protocol::Messages,
            "m1",
            true,
            Some("A"),
            Some((10, 100)),
            vec![(None, Some(200))],
            false,
        );
        first.stream = true;
        first.first_byte_ms = Some(100);
        first.first_token_ms = Some(400);
        first.total_ms = 2_400;

        // 2) 流式成功、首字较晚：decode = 1900 - 900 = 1000 ms。
        let mut second = log(
            start + 20,
            Protocol::Messages,
            "m1",
            true,
            Some("A"),
            Some((20, 300)),
            vec![(None, Some(200))],
            false,
        );
        second.stream = true;
        second.first_byte_ms = Some(200);
        second.first_token_ms = Some(900);
        second.total_ms = 1_900;

        // 3) 非流式成功：不计 decode，但计入平均首字（回退响应头时间）。
        let mut non_stream = log(
            start + 30,
            Protocol::Messages,
            "m2",
            true,
            Some("B"),
            Some((30, 999)),
            vec![(None, Some(200))],
            false,
        );
        non_stream.first_byte_ms = Some(100);
        non_stream.total_ms = 500;

        // 4) 失败的流式请求：即使有 usage 与首字时间也不计 decode。
        let mut failed = log(
            start + 40,
            Protocol::Messages,
            "m3",
            false,
            Some("C"),
            Some((5, 10)),
            vec![(Some(FailureClass::Transient), Some(503))],
            false,
        );
        failed.stream = true;
        failed.first_byte_ms = Some(100);
        failed.first_token_ms = Some(300);
        failed.total_ms = 1_000;

        // 5) 没有 usage 的流式成功：不计 decode。
        let mut no_usage = log(
            start + 50,
            Protocol::Messages,
            "m4",
            true,
            Some("D"),
            None,
            vec![(None, Some(200))],
            false,
        );
        no_usage.stream = true;
        no_usage.first_byte_ms = Some(150);
        no_usage.first_token_ms = Some(350);
        no_usage.total_ms = 1_000;

        // 6) 输出为 0 的流式成功：不计 decode。
        let mut zero_output = log(
            start + 60,
            Protocol::Messages,
            "m5",
            true,
            Some("E"),
            Some((40, 0)),
            vec![(None, Some(200))],
            false,
        );
        zero_output.stream = true;
        zero_output.first_byte_ms = Some(100);
        zero_output.first_token_ms = Some(200);
        zero_output.total_ms = 800;

        // 7) 旧日志没有 first_token_ms：回退响应头时间 120，decode = 1320 - 120 = 1200 ms。
        let mut old = log(
            start + 70,
            Protocol::Messages,
            "m1",
            true,
            Some("A"),
            Some((5, 50)),
            vec![(None, Some(200))],
            false,
        );
        old.stream = true;
        old.first_byte_ms = Some(120);
        old.first_token_ms = None;
        old.total_ms = 1_320;

        // 8) 取消的日志两者皆无：不计入平均首字。
        let cancelled =
            log(start + 80, Protocol::Messages, "m6", false, Some("F"), None, vec![], true);

        let stats = compute(
            &[first, second, non_stream, failed, no_usage, zero_output, old, cancelled],
            RANGE_TODAY,
            now,
        )
        .expect("today");
        assert_eq!(stats.decode_ms, 4_200, "2000 + 1000 + 1200");
        assert_eq!(stats.avg_first_token_ms, Some(338), "(400+900+100+300+350+200+120)/7");
        assert_eq!(stats.timeline[0].decode_ms, 4_200);
        let vendor_a = stats.by_vendor.iter().find(|item| item.key == "A").expect("A");
        assert_eq!(vendor_a.decode_ms, 4_200);
        let model_m1 = stats.by_model.iter().find(|item| item.key == "m1").expect("m1");
        assert_eq!(model_m1.decode_ms, 4_200);
        let model_m2 = stats.by_model.iter().find(|item| item.key == "m2").expect("m2");
        assert_eq!(model_m2.decode_ms, 0, "非流式不计入");
    }

    #[test]
    fn compute_filtered_narrows_to_vendor_and_upstream_model() {
        let now = 1_766_800_000;
        let start = day_start(now, 0);
        let make = |ts: i64, vendor: Option<&str>, upstream: &str, public: &str, ok: bool| {
            let mut item = log(
                ts,
                Protocol::Messages,
                public,
                ok,
                vendor,
                if ok { Some((10, 5)) } else { None },
                vec![(None, Some(200))],
                false,
            );
            item.upstream_model = Some(upstream.to_owned());
            item
        };
        let logs = vec![
            make(start + 10, Some("A"), "m1", "alias1", true),
            make(start + 20, Some("A"), "m2", "alias2", true),
            make(start + 30, Some("B"), "m1", "alias1", true),
            make(start + 40, None, "m1", "alias1", false),
        ];

        let by_vendor = compute_filtered(
            &logs,
            RANGE_TODAY,
            now,
            &StatsFilter { vendor_id: Some("A".to_owned()), model_id: None },
            0,
        )
        .expect("按厂商");
        assert_eq!(by_vendor.requests, 2);
        assert_eq!(by_vendor.by_vendor.len(), 1);
        assert_eq!(by_vendor.by_vendor[0].key, "A");

        let by_model = compute_filtered(
            &logs,
            RANGE_TODAY,
            now,
            &StatsFilter { vendor_id: None, model_id: Some("m1".to_owned()) },
            0,
        )
        .expect("按模型");
        assert_eq!(by_model.requests, 3, "只统计上游模型 m1 的成功与失败（失败无厂商）");
        assert_eq!(by_model.ok, 2);
        assert_eq!(by_model.failed, 1);

        let pair = compute_filtered(
            &logs,
            RANGE_TODAY,
            now,
            &StatsFilter { vendor_id: Some("A".to_owned()), model_id: Some("m1".to_owned()) },
            0,
        )
        .expect("厂商 + 模型");
        assert_eq!(pair.requests, 1);
        assert_eq!(pair.ok, 1);
        assert_eq!(pair.input_tokens, 10);
        assert_eq!(pair.by_model[0].key, "alias1");

        let empty = compute_filtered(
            &logs,
            RANGE_TODAY,
            now,
            &StatsFilter { vendor_id: Some("B".to_owned()), model_id: Some("m2".to_owned()) },
            0,
        )
        .expect("空结果");
        assert_eq!(empty.requests, 0);
        assert!(empty.by_vendor.is_empty());
    }

    /// 流式成功日志：首字与响应头同为 `first_ms`、总耗时 `total_ms`，便于构造生成耗时。
    fn stream_log(
        ts: i64,
        model: &str,
        vendor: &str,
        input: u64,
        output: u64,
        first_ms: u64,
        total_ms: u64,
    ) -> RequestLog {
        let mut entry = log(
            ts,
            Protocol::Messages,
            model,
            true,
            Some(vendor),
            Some((input, output)),
            vec![(None, Some(200))],
            false,
        );
        entry.stream = true;
        entry.first_byte_ms = Some(first_ms);
        entry.first_token_ms = Some(first_ms);
        entry.total_ms = total_ms;
        entry
    }

    #[test]
    fn local_day_boundary_uses_tz_offset() {
        // 2026-12-29T16:00Z 即 UTC+8 的 2026-12-30 00:00。
        let local_midnight = 1_798_560_000;
        let now = local_midnight + 7 * 3_600;
        let before = log(
            local_midnight - 10,
            Protocol::Messages,
            "m",
            true,
            Some("A"),
            Some((1, 1)),
            vec![(None, Some(200))],
            false,
        );
        let after = log(
            local_midnight + 10,
            Protocol::Messages,
            "m",
            true,
            Some("A"),
            Some((1, 1)),
            vec![(None, Some(200))],
            false,
        );
        let filter = StatsFilter::default();
        let stats =
            compute_filtered(&[before.clone(), after.clone()], RANGE_TODAY, now, &filter, 28_800)
                .expect("today");
        assert_eq!(stats.since, local_midnight);
        assert_eq!(stats.until, local_midnight + DAY_SECS);
        assert_eq!(stats.requests, 1, "本地前一天 23:59:50 的请求不计入今日");
        // 偏移 0（UTC）时同一时刻仍算 UTC 的 12-29，日起点为 12-29T00:00Z（= 本地 12-29 08:00）。
        let utc = compute(&[before, after], RANGE_TODAY, now).expect("utc");
        assert_eq!(utc.since, local_midnight - 16 * 3_600);
        assert_eq!(utc.requests, 2);
    }

    #[test]
    fn labels_follow_local_time() {
        // 本地 14:25（UTC+8）= 06:25Z，应落在标签 14:00 的小时桶与 14:20–14:30 的 10 分钟桶。
        let local_midnight = 1_798_560_000;
        let ts = local_midnight + 14 * 3_600 + 25 * 60;
        let entry = log(
            ts,
            Protocol::Messages,
            "m",
            true,
            Some("A"),
            Some((1, 1)),
            vec![(None, Some(200))],
            false,
        );
        let filter = StatsFilter::default();
        let stats =
            compute_filtered(&[entry], RANGE_TODAY, ts + 60, &filter, 28_800).expect("today");
        assert_eq!(stats.timeline[14].label, "14:00");
        assert_eq!(stats.timeline[14].requests, 1);
        assert_eq!(stats.bucket_secs, 600);
        let series = &stats.model_series[0];
        let index = 14 * 6 + 2;
        assert_eq!(series.points[index].bucket_start, local_midnight + (14 * 60 + 20) * 60);
        assert_eq!(series.points[index].requests, 1);
        assert_eq!(series.points[index - 1].requests, 0);
        assert_eq!(series.points[index + 1].requests, 0);
    }

    #[test]
    fn seven_day_labels_follow_local_time() {
        // UTC+8 的 2026-12-30 07:00 = 2026-12-29T23:00Z；近 7 天从本地 12-24 00:00 起。
        let now = 1_798_585_200;
        let filter = StatsFilter::default();
        let stats = compute_filtered(&[], RANGE_7D, now, &filter, 28_800).expect("7d");
        let labels: Vec<&str> = stats.timeline.iter().map(|point| point.label.as_str()).collect();
        assert_eq!(labels, ["12-24", "12-25", "12-26", "12-27", "12-28", "12-29", "12-30"]);
        assert_eq!(stats.since, 1_798_560_000 - 6 * DAY_SECS);
    }

    #[test]
    fn model_series_uses_ten_minute_buckets_and_token_weighted_sums() {
        let local_midnight = 1_798_560_000;
        let now = local_midnight + 15 * 3_600;
        let bucket = local_midnight + (14 * 60 + 20) * 60;
        // 同一个 10 分钟桶内的两个流式请求：生成耗时分别为 1000 ms 与 3000 ms。
        let first = stream_log(bucket + 30, "m", "A", 1_000, 100, 500, 1_500);
        let second = stream_log(bucket + 120, "m", "A", 2_000, 300, 500, 3_500);
        // 前一个桶（14:10–14:20）里的请求。
        let earlier = stream_log(bucket - 60, "m", "A", 500, 50, 500, 1_000);
        let filter = StatsFilter::default();
        let stats = compute_filtered(&[first, second, earlier], RANGE_TODAY, now, &filter, 28_800)
            .expect("today");
        assert_eq!(stats.bucket_secs, 600);
        assert_eq!(stats.model_series.len(), 1);
        let series = &stats.model_series[0];
        assert_eq!(series.model, "m");
        assert_eq!(series.points.len(), 144);
        assert_eq!(series.points[0].bucket_start, local_midnight);
        assert_eq!(series.points[143].bucket_start, local_midnight + 143 * 600);
        let point = &series.points[14 * 6 + 2];
        assert_eq!(point.bucket_start, bucket);
        assert_eq!(point.requests, 2);
        assert_eq!(point.input_tokens, 3_000);
        assert_eq!(point.output_tokens, 400);
        assert_eq!(point.decode_ms, 4_000, "前端按 400 / 4.0 得 100.0 tokens/s");
        let previous = &series.points[14 * 6 + 1];
        assert_eq!(previous.requests, 1);
        assert_eq!(previous.decode_ms, 500);
        assert_eq!(series.points[0].requests, 0, "没有请求的桶各字段为 0");
        assert_eq!(series.points[0].decode_ms, 0);
    }

    #[test]
    fn model_series_follows_filter_and_sorts_by_requests() {
        let start = day_start(1_766_800_000, 0);
        let now = 1_766_800_000;
        let alpha = |ts| {
            log(
                ts,
                Protocol::Messages,
                "alpha",
                true,
                Some("A"),
                Some((1, 1)),
                vec![(None, Some(200))],
                false,
            )
        };
        let beta = log(
            start + 30,
            Protocol::Messages,
            "beta",
            true,
            Some("B"),
            Some((1, 1)),
            vec![(None, Some(200))],
            false,
        );
        // 失败且没有服务厂商的日志：没有上游模型，不进时间线。
        let orphan = log(
            start + 40,
            Protocol::Messages,
            "gamma",
            false,
            None,
            None,
            vec![(Some(FailureClass::Transient), Some(503))],
            false,
        );
        let logs = vec![alpha(start + 10), alpha(start + 20), beta.clone(), orphan];
        let stats = compute(&logs, RANGE_TODAY, now).expect("today");
        let models: Vec<&str> =
            stats.model_series.iter().map(|series| series.model.as_str()).collect();
        assert_eq!(models, ["alpha", "beta"], "按请求量降序，alpha 两个请求在前");
        // 同量时按名字排序。
        let tie = compute(&[alpha(start + 10), beta.clone()], RANGE_TODAY, now).expect("today");
        let models: Vec<&str> =
            tie.model_series.iter().map(|series| series.model.as_str()).collect();
        assert_eq!(models, ["alpha", "beta"]);
        // 筛选厂商 B 只剩 beta。
        let filter = StatsFilter { vendor_id: Some("B".to_owned()), model_id: None };
        let filtered = compute_filtered(&logs, RANGE_TODAY, now, &filter, 0).expect("筛选");
        let models: Vec<&str> =
            filtered.model_series.iter().map(|series| series.model.as_str()).collect();
        assert_eq!(models, ["beta"]);
    }

    #[test]
    fn seven_day_model_series_uses_hourly_buckets() {
        // 近 7 天的最后一天就是今天；今天 15:02 的请求落在第 6 × 24 + 15 个小时桶。
        let start = day_start(1_766_800_000, 0);
        let entry = log(
            start + 15 * 3_600 + 120,
            Protocol::Messages,
            "m",
            true,
            Some("A"),
            Some((1, 1)),
            vec![(None, Some(200))],
            false,
        );
        let stats = compute(&[entry], RANGE_7D, 1_766_800_000).expect("7d");
        assert_eq!(stats.bucket_secs, 3_600);
        let series = &stats.model_series[0];
        assert_eq!(series.points.len(), 168, "7 × 24 个小时桶");
        let index = 6 * 24 + 15;
        assert_eq!(series.points[index].bucket_start, start + 15 * 3_600);
        assert_eq!(series.points[index].requests, 1);
        assert_eq!(series.points[index - 1].requests, 0);
    }

    #[test]
    fn model_series_serializes_bucket_secs_and_points() {
        let start = day_start(1_766_800_000, 0);
        let entry = log(
            start + 10,
            Protocol::Messages,
            "m",
            true,
            Some("A"),
            Some((10, 5)),
            vec![(None, Some(200))],
            false,
        );
        let stats = compute(&[entry], RANGE_TODAY, 1_766_800_000).expect("today");
        let value = serde_json::to_value(&stats).expect("序列化");
        assert_eq!(value["bucket_secs"], 600);
        let point = &value["model_series"][0]["points"][0];
        assert_eq!(value["model_series"][0]["model"], "m");
        assert_eq!(point["bucket_start"], start);
        assert_eq!(point["requests"], 1);
        assert_eq!(point["input_tokens"], 10);
        assert_eq!(point["output_tokens"], 5);
        assert_eq!(point["cache_read_tokens"], 0);
        assert_eq!(point["cache_write_tokens"], 0);
        assert_eq!(point["decode_ms"], 0);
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
