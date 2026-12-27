//! 模型当前的实时生成速度。
//!
//! 内存态登记正在生成的流式请求：按已输出字符数估算即时 token 速度，并用真实
//! `output_tokens` 校准「厂商 × 上游模型」的字符换算系数。请求结束后用真实生成
//! 速度接续，并在 [`DECAY`] 时间内线性衰减到 0，空闲时不会停在旧值上。
//! 不保存任何响应文本或请求内容。

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;

/// 未校准时的默认换算系数（字符 / token）。
pub const DEFAULT_CHARS_PER_TOKEN: f64 = 3.0;
/// 校准系数的下限与上限，防止异常值。
const MIN_CHARS_PER_TOKEN: f64 = 0.5;
const MAX_CHARS_PER_TOKEN: f64 = 20.0;
/// 即时速度的滑动窗口。
pub const SPEED_WINDOW: Duration = Duration::from_secs(2);
/// 速度计算的最短时间跨度，避免首字刚到时除以极小耗时产生夸张数值。
const MIN_RATE_SPAN_SECS: f64 = 0.25;
/// 请求结束后当前速度从实际值线性衰减到 0 的时长。
pub const DECAY: Duration = Duration::from_secs(3);

/// 模型当前速度快照。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelSpeedView {
    /// 厂商 id。
    pub vendor_id: String,
    /// 上游模型名。
    pub model_id: String,
    /// 当前实时速度（tokens/s）；空闲衰减后为 0。
    pub current_tps: f64,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    at: Instant,
    chars: u64,
}

struct StreamEntry {
    vendor_id: String,
    upstream_model: String,
    started: Instant,
    first_token: Option<Instant>,
    chars: u64,
    samples: VecDeque<Sample>,
}

#[derive(Debug, Clone, Copy)]
struct CompletedSpeed {
    tps: f64,
    at: Instant,
}

#[derive(Default)]
struct State {
    next_id: u64,
    streams: HashMap<u64, StreamEntry>,
    ratios: HashMap<(String, String), f64>,
    completed: HashMap<(String, String), CompletedSpeed>,
}

/// 活跃流与最近完成速度的登记表；由 `Engine` 与 `Service` 共享。
#[derive(Default)]
pub struct LiveRegistry {
    state: Mutex<State>,
}

impl LiveRegistry {
    /// 新建空的登记表。
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 登记一条流式请求；返回的守卫在 `Drop` 时移除登记。
    pub fn register(
        self: &Arc<Self>,
        vendor_id: impl Into<String>,
        upstream_model: impl Into<String>,
        now: Instant,
    ) -> LiveGuard {
        let mut state = self.lock();
        state.next_id += 1;
        let id = state.next_id;
        state.streams.insert(
            id,
            StreamEntry {
                vendor_id: vendor_id.into(),
                upstream_model: upstream_model.into(),
                started: now,
                first_token: None,
                chars: 0,
                samples: VecDeque::new(),
            },
        );
        drop(state);
        LiveGuard { handle: LiveHandle { registry: Arc::clone(self), id } }
    }

    fn remove(&self, id: u64) {
        self.lock().streams.remove(&id);
    }

    fn update_target(
        &self,
        id: u64,
        vendor_id: impl Into<String>,
        upstream_model: impl Into<String>,
    ) {
        let mut state = self.lock();
        if let Some(entry) = state.streams.get_mut(&id) {
            entry.vendor_id = vendor_id.into();
            entry.upstream_model = upstream_model.into();
        }
    }

    fn mark_first_token(&self, id: u64, now: Instant) {
        let mut state = self.lock();
        let Some(entry) = state.streams.get_mut(&id) else {
            return;
        };
        if entry.first_token.is_some() {
            return;
        }
        entry.first_token = Some(now);
        if entry.samples.back().map(|sample| sample.at != now).unwrap_or(true) {
            entry.samples.push_back(Sample { at: now, chars: entry.chars });
        }
    }

    fn add_chars(&self, id: u64, chars: u64, now: Instant) {
        if chars == 0 {
            return;
        }
        let mut state = self.lock();
        let Some(entry) = state.streams.get_mut(&id) else {
            return;
        };
        entry.chars = entry.chars.saturating_add(chars);
        match entry.samples.back_mut() {
            Some(last) if last.at == now => last.chars = entry.chars,
            _ => entry.samples.push_back(Sample { at: now, chars: entry.chars }),
        }
        if let Some(window_start) = now.checked_sub(SPEED_WINDOW) {
            // 保留窗口起点之前的最后一个采样作为基线，更早的丢弃。
            while entry.samples.len() > 2 && entry.samples[1].at <= window_start {
                entry.samples.pop_front();
            }
        }
    }

    /// 流正常结束：用真实输出 token 校准字符系数，并记录真实生成速度供空闲衰减。
    fn complete(&self, id: u64, output_tokens: u64, now: Instant) {
        let mut state = self.lock();
        let Some((key, ratio, actual)) = state.streams.get(&id).map(|entry| {
            let key = (entry.vendor_id.clone(), entry.upstream_model.clone());
            let ratio = (output_tokens > 0 && entry.chars > 0).then(|| {
                (entry.chars as f64 / output_tokens as f64)
                    .clamp(MIN_CHARS_PER_TOKEN, MAX_CHARS_PER_TOKEN)
            });
            let actual = if output_tokens > 0 {
                entry.first_token.and_then(|first| {
                    let elapsed = now.saturating_duration_since(first).as_secs_f64();
                    (elapsed >= 0.02).then_some(output_tokens as f64 / elapsed)
                })
            } else {
                None
            };
            (key, ratio, actual)
        }) else {
            return;
        };
        if let Some(ratio) = ratio {
            state.ratios.insert(key.clone(), ratio);
        }
        if let Some(tps) = actual {
            state.completed.insert(key, CompletedSpeed { tps, at: now });
        }
    }

    /// 各模型的当前实时速度：活跃流用即时估算；完成后按真实速度线性衰减到 0。
    pub fn model_speeds(&self, now: Instant) -> Vec<ModelSpeedView> {
        let state = self.lock();
        let mut speeds: BTreeMap<(String, String), f64> = BTreeMap::new();
        let mut keys: BTreeSet<(String, String)> = BTreeSet::new();

        for entry in state.streams.values() {
            let key = (entry.vendor_id.clone(), entry.upstream_model.clone());
            keys.insert(key.clone());
            if entry.first_token.is_some() {
                let ratio = state.ratios.get(&key).copied().unwrap_or(DEFAULT_CHARS_PER_TOKEN);
                let rate = instant_rate(entry, ratio, now);
                *speeds.entry(key).or_insert(0.0) += rate;
            }
        }
        for (key, completed) in &state.completed {
            keys.insert(key.clone());
            if speeds.contains_key(key) {
                continue;
            }
            let elapsed = now.saturating_duration_since(completed.at).as_secs_f64();
            let factor = (1.0 - elapsed / DECAY.as_secs_f64()).max(0.0);
            speeds.insert(key.clone(), completed.tps * factor);
        }
        keys.into_iter()
            .map(|(vendor_id, model_id)| {
                let current_tps =
                    speeds.get(&(vendor_id.clone(), model_id.clone())).copied().unwrap_or(0.0);
                ModelSpeedView { vendor_id, model_id, current_tps }
            })
            .collect()
    }
}

/// 最近约 2 秒窗口的即时速度；最近一次输出超过窗口则归零。
fn instant_rate(entry: &StreamEntry, ratio: f64, now: Instant) -> f64 {
    let Some(last) = entry.samples.back() else {
        return 0.0;
    };
    if now.saturating_duration_since(last.at) >= SPEED_WINDOW {
        return 0.0;
    }
    let window_start = now.checked_sub(SPEED_WINDOW).unwrap_or(entry.started);

    // 找窗口起点之前（含）的最后一个采样作为基线。
    let mut baseline: Option<Sample> = None;
    for sample in &entry.samples {
        if sample.at <= window_start {
            baseline = Some(*sample);
        } else {
            break;
        }
    }
    let (base_chars, base_at) = match baseline {
        Some(sample) => (sample.chars, window_start),
        None => {
            let start = entry.first_token.filter(|first| *first > window_start);
            (0, start.unwrap_or(window_start))
        }
    };
    let span = now.saturating_duration_since(base_at).as_secs_f64().max(MIN_RATE_SPAN_SECS);
    let delta_chars = entry.chars.saturating_sub(base_chars) as f64;
    (delta_chars / ratio) / span
}

/// 更新活跃流用的可克隆句柄。
#[derive(Clone)]
pub struct LiveHandle {
    registry: Arc<LiveRegistry>,
    id: u64,
}

impl LiveHandle {
    /// 活跃流编号。
    pub fn id(&self) -> u64 {
        self.id
    }

    /// 切换目标时更新厂商与上游模型。
    pub fn update_target(&self, vendor_id: impl Into<String>, upstream_model: impl Into<String>) {
        self.registry.update_target(self.id, vendor_id, upstream_model);
    }

    /// 标记收到首个实质内容。
    pub fn mark_first_token(&self, now: Instant) {
        self.registry.mark_first_token(self.id, now);
    }

    /// 累加已输出字符数。
    pub fn add_chars(&self, chars: u64, now: Instant) {
        self.registry.add_chars(self.id, chars, now);
    }

    /// 流正常结束：校准系数并记录真实生成速度。
    pub fn complete(&self, output_tokens: u64, now: Instant) {
        self.registry.complete(self.id, output_tokens, now);
    }
}

/// 活跃流守卫：离开作用域时移除登记。
pub struct LiveGuard {
    handle: LiveHandle,
}

impl LiveGuard {
    /// 可克隆的更新句柄。
    pub fn handle(&self) -> LiveHandle {
        self.handle.clone()
    }

    /// 活跃流编号。
    pub fn id(&self) -> u64 {
        self.handle.id
    }

    /// 流正常结束：校准系数并记录真实生成速度。
    pub fn complete(&self, output_tokens: u64, now: Instant) {
        self.handle.complete(output_tokens, now);
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.handle.registry.remove(self.handle.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Arc<LiveRegistry> {
        Arc::new(LiveRegistry::new())
    }

    #[test]
    fn waiting_then_generating_then_removed_without_completion() {
        let live = registry();
        let t0 = Instant::now();
        let guard = live.register("v_a", "deepseek-flash", t0);

        // 等待首字：登记存在但还没有速度。
        let waiting = live.model_speeds(t0 + Duration::from_millis(500));
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].current_tps, 0.0);

        // 首字后 1 秒输出 300 字符（默认 3 字符/token → 100 tokens，100 tok/s）。
        let handle = guard.handle();
        handle.mark_first_token(t0 + Duration::from_secs(1));
        handle.add_chars(300, t0 + Duration::from_secs(2));
        let generating = live.model_speeds(t0 + Duration::from_secs(2));
        assert!((generating[0].current_tps - 100.0).abs() < 0.01);

        // 未正常结束（被取消 / 丢弃）时不记录完成速度，守卫移除后不再返回。
        drop(guard);
        assert!(live.model_speeds(t0 + Duration::from_secs(2)).is_empty());
    }

    #[test]
    fn completed_speed_decays_to_zero_when_idle() {
        let live = registry();
        let t0 = Instant::now();
        let guard = live.register("v_a", "m1", t0);
        guard.handle().mark_first_token(t0);
        guard.handle().add_chars(350, t0 + Duration::from_secs(1));
        guard.complete(100, t0 + Duration::from_secs(1)); // 100 tokens / 1s = 100 tok/s，系数 3.5。
        drop(guard);

        // 完成后立即是真实速度。
        let at0 = live.model_speeds(t0 + Duration::from_secs(1));
        assert_eq!(at0.len(), 1);
        assert!((at0[0].current_tps - 100.0).abs() < 0.01);

        // 1.5 秒后线性衰减到一半。
        let half = live.model_speeds(t0 + Duration::from_millis(2_500));
        assert!((half[0].current_tps - 50.0).abs() < 0.01, "{:?}", half[0].current_tps);

        // 超过衰减窗口（3 秒）后归零，但条目保留（界面显示 0.0）。
        let idle = live.model_speeds(t0 + Duration::from_secs(4));
        assert_eq!(idle.len(), 1);
        assert_eq!(idle[0].current_tps, 0.0);

        // 校准后的 3.5 字符/token 对后续实时估算生效：350 字符 / 1 秒 → 100 tokens/s。
        let t1 = t0 + Duration::from_secs(20);
        let second = live.register("v_a", "m1", t1);
        second.handle().mark_first_token(t1);
        second.handle().add_chars(350, t1 + Duration::from_secs(1));
        let snapshot = live.model_speeds(t1 + Duration::from_secs(1));
        assert!((snapshot[0].current_tps - 100.0).abs() < 0.01, "{:?}", snapshot[0].current_tps);
    }

    #[test]
    fn active_stream_takes_over_from_decayed_completed_speed() {
        let live = registry();
        let t0 = Instant::now();
        let first = live.register("v_a", "m1", t0);
        first.handle().mark_first_token(t0);
        first.handle().add_chars(300, t0 + Duration::from_secs(1));
        first.complete(100, t0 + Duration::from_secs(1));
        drop(first);

        // 完成 1.5 秒后（衰减到 50%）开始新请求：等待首字期间沿用衰减中的值。
        let t1 = t0 + Duration::from_millis(2_500);
        let second = live.register("v_a", "m1", t1);
        let waiting = live.model_speeds(t1);
        assert!((waiting[0].current_tps - 50.0).abs() < 0.01, "{:?}", waiting[0].current_tps);

        // 生成中：用实时估算值覆盖。
        second.handle().mark_first_token(t1);
        second.handle().add_chars(300, t1 + Duration::from_secs(1));
        let generating = live.model_speeds(t1 + Duration::from_secs(1));
        assert!((generating[0].current_tps - 100.0).abs() < 0.01);
    }

    #[test]
    fn switching_target_updates_vendor_and_model() {
        let live = registry();
        let t0 = Instant::now();
        let guard = live.register("v_a", "model-a", t0);
        guard.handle().update_target("v_b", "model-b");
        let snapshot = live.model_speeds(t0);
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].vendor_id, "v_b");
        assert_eq!(snapshot[0].model_id, "model-b");
        assert_eq!(snapshot[0].current_tps, 0.0);
    }

    #[test]
    fn tiny_first_interval_is_smoothed_by_a_minimum_span() {
        let live = registry();
        let t0 = Instant::now();
        let guard = live.register("v_a", "m", t0);
        guard.handle().mark_first_token(t0);
        guard.handle().add_chars(300, t0 + Duration::from_millis(1));
        let snapshot = live.model_speeds(t0 + Duration::from_millis(1));
        // 100 tokens 在 1ms 内到达：按 0.25s 的最短跨度计算，而不是夸张的十万级数值。
        assert!((snapshot[0].current_tps - 400.0).abs() < 0.01, "{:?}", snapshot[0].current_tps);
    }
}
