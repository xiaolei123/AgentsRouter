// 显示用的格式化工具：时间、耗时、密钥掩码、探测结果说明等。
import type { ProbeOutcome, RefreshOutcome, RequestLog } from '@/lib/types';
import { FAILURE_CLASS_LABEL, protocolLabel } from '@/lib/types';

/** 把毫秒数格式化为易读的耗时。 */
export function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return '—';
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  const minutes = Math.floor(ms / 60_000);
  const seconds = Math.round((ms % 60_000) / 1000);
  return `${minutes} 分 ${seconds} 秒`;
}

/** Unix 秒 → 本地时间字符串 `YYYY-MM-DD HH:mm:ss`。 */
export function formatTimestamp(tsSeconds: number): string {
  const date = new Date(tsSeconds * 1000);
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

/** Unix 秒 → 本地时间 `HH:mm:ss`。 */
export function formatClock(tsSeconds: number): string {
  const date = new Date(tsSeconds * 1000);
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

/** 毫秒时间戳 → 本地时间 `HH:mm:ss`。 */
export function formatUntil(untilMs: number | null | undefined): string {
  if (untilMs === null || untilMs === undefined) return '—';
  return formatClock(untilMs / 1000);
}

/** 端点地址的展示形式：去掉原样使用标记 `#`（编辑表单里仍保留标记）。 */
export function displayBaseUrl(baseUrl: string): string {
  return baseUrl.endsWith('#') ? baseUrl.slice(0, -1) : baseUrl;
}

/** 密钥掩码：只显示末 4 位。 */
export function maskKey(key: string): string {
  const trimmed = key.trim();
  if (!trimmed) return '未设置';
  if (trimmed.length <= 4) return '••••';
  return `••••${trimmed.slice(-4)}`;
}

/** 数字千分位。 */
export function formatNumber(value: number | null | undefined): string {
  if (value === null || value === undefined) return '—';
  return value.toLocaleString('zh-CN');
}

/** 上下文窗口等数值的紧凑显示（例如 128000 → 128K）。 */
export function formatTokens(value: number | null | undefined): string {
  if (value === null || value === undefined) return '—';
  if (value >= 1_000_000) return `${trimZero(value / 1_000_000)}M`;
  if (value >= 1000) return `${trimZero(value / 1000)}K`;
  return String(value);
}

function trimZero(value: number): string {
  return value.toFixed(1).replace(/\.0$/, '');
}

/** 紧凑数字（用于图表坐标轴与条形图数值）：1234 → 1.2K，1200000 → 1.2M。 */
export function formatCompact(value: number | null | undefined): string {
  if (value === null || value === undefined) return '0';
  const abs = Math.abs(value);
  if (abs >= 1_000_000_000) return `${trimZero(value / 1_000_000_000)}B`;
  if (abs >= 1_000_000) return `${trimZero(value / 1_000_000)}M`;
  if (abs >= 1000) return `${trimZero(value / 1000)}K`;
  return String(Math.round(value));
}

/** 百分比显示（保留 1 位小数）。 */
export function formatPercent(part: number, total: number): string {
  if (total <= 0) return '—';
  return `${((part / total) * 100).toFixed(1)}%`;
}

/** 有效首字时间：优先真实首字时间，旧日志回退响应头时间。 */
export function effectiveFirstTokenMs(
  log: Pick<RequestLog, 'first_token_ms' | 'first_byte_ms'>,
): number | null {
  return log.first_token_ms ?? log.first_byte_ms;
}

/** 生成速度（tokens/s）；输出或耗时不合法时返回 null。 */
function speedOf(tokens: number, ms: number): number | null {
  if (tokens <= 0 || ms <= 0) return null;
  return tokens / (ms / 1000);
}

/** 单条请求的生成速度（tokens/s）：仅成功、流式、有输出且生成耗时为正值时返回数值。 */
export function logSpeed(
  log: Pick<
    RequestLog,
    'ok' | 'stream' | 'usage' | 'first_token_ms' | 'first_byte_ms' | 'total_ms'
  >,
): number | null {
  if (!log.ok || !log.stream || !log.usage || log.usage.output_tokens <= 0) return null;
  const first = effectiveFirstTokenMs(log);
  if (first === null) return null;
  return speedOf(log.usage.output_tokens, log.total_ms - first);
}

/** 生成速度显示（保留 1 位小数）：`100.0 tokens/s`；无数据为 `—`。 */
export function formatSpeed(tokens: number, ms: number): string {
  const speed = speedOf(tokens, ms);
  if (speed === null) return '—';
  return `${speed.toFixed(1)} tokens/s`;
}

/** 速度数值显示（保留 1 位小数）：`250.0 tokens/s`；无数据为 `—`。 */
export function formatTps(tps: number | null | undefined): string {
  if (tps === null || tps === undefined || !Number.isFinite(tps)) return '—';
  return `${tps.toFixed(1)} tokens/s`;
}

export interface ProbeSummary {
  tone: 'success' | 'danger' | 'warning';
  text: string;
}

/** 连通性测试结果的中文说明。 */
export function describeProbe(outcome: ProbeOutcome): ProbeSummary {
  switch (outcome.outcome) {
    case 'ok': {
      const models = outcome.models === null ? '' : `，发现 ${outcome.models} 个模型`;
      return { tone: 'success', text: `成功，耗时 ${formatDuration(outcome.elapsed_ms)}${models}` };
    }
    case 'invalid_key':
      return { tone: 'danger', text: `密钥无效（HTTP ${outcome.status}）` };
    case 'proxy_failed':
      return { tone: 'danger', text: `代理连接失败：${outcome.detail}` };
    case 'unreachable':
      return { tone: 'danger', text: `地址不可达：${outcome.detail}` };
    case 'other': {
      const status = outcome.status === null ? '' : `HTTP ${outcome.status}：`;
      return { tone: 'warning', text: `请求失败（${status}${outcome.detail}）` };
    }
  }
}

/** 手动刷新模型列表结果的中文说明。 */
export function describeRefresh(outcome: RefreshOutcome): ProbeSummary {
  if (typeof outcome !== 'string') {
    if ('Updated' in outcome) {
      const skipped = outcome.Updated.skipped > 0 ? `，跳过 ${outcome.Updated.skipped} 个异常条目` : '';
      return { tone: 'success', text: `已更新 ${outcome.Updated.fetched} 个模型${skipped}` };
    }
    return { tone: 'danger', text: `刷新失败：${outcome.Failed.error}` };
  }
  if (outcome === 'SkippedBackoff') {
    return { tone: 'warning', text: '最近刚失败过，处于 5 分钟退避期，未重新拉取' };
  }
  return { tone: 'warning', text: '模型列表仍然新鲜，已跳过刷新' };
}

/** 解析 `x-agents-router-attempts` 的条目，例如 `v_a:quota(replay)`。 */
export function describeAttemptSummary(item: string, vendorName: (id: string) => string): string {
  const [vendorId = '', rest = 'unknown'] = item.split(':', 2);
  const replayed = rest.includes('(replay)');
  const rawClass = rest.replace('(replay)', '');
  const classLabel =
    rawClass === 'ok'
      ? '成功'
      : rawClass in FAILURE_CLASS_LABEL
        ? FAILURE_CLASS_LABEL[rawClass as keyof typeof FAILURE_CLASS_LABEL]
        : rawClass;
  return `${vendorName(vendorId)}（${classLabel}${replayed ? '，探测回放' : ''}）`;
}

/** 协议的中文/英文短名。 */
export function protocolText(protocol: 'chat_completions' | 'responses' | 'messages'): string {
  return protocolLabel(protocol);
}
