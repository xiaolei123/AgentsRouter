// 与 Rust 服务层对应的数据类型（字段名与 Rust serde 输出保持一致，使用 snake_case）。

export type Protocol = 'chat_completions' | 'responses' | 'messages';

export const PROTOCOLS: Protocol[] = ['chat_completions', 'responses', 'messages'];

export interface Endpoint {
  protocol: Protocol;
  base_url: string;
}

export type ProxyConfig =
  | { mode: 'system' }
  | { mode: 'direct' }
  | { mode: 'custom'; url: string };

export interface Timeouts {
  first_byte_ms: number;
  idle_ms: number;
  total_ms: number | null;
}

export interface Quirks {
  reasoning_style: string | null;
  developer_role: boolean;
  stream_options: boolean;
  echo_reasoning_content: boolean;
  bearer_auth: boolean;
  models_path: string | null;
  extra_headers: Record<string, string>;
  request_id_rules: Record<string, string[]>;
}

export interface Vendor {
  id: string;
  name: string;
  preset_id: string | null;
  enabled: boolean;
  priority: number;
  api_key: string;
  endpoints: Endpoint[];
  proxy: ProxyConfig;
  timeouts: Timeouts;
  quirks: Quirks;
  models_dev_provider: string | null;
}

export interface Preset {
  id: string;
  name: string;
  models_dev_provider: string | null;
  doc_url: string | null;
  verified: string | null;
  endpoints: Endpoint[];
  quirks: Quirks;
}

export interface ModelView {
  vendor_id: string;
  vendor_name: string;
  model_id: string;
  is_chat: boolean;
  hidden: boolean;
  manual: boolean;
  context_window: number | null;
  max_output_tokens: number | null;
  tool_call: boolean | null;
  vision: boolean | null;
  reasoning: boolean | null;
}

export interface ModelOverride {
  hidden: boolean | null;
  context_window: number | null;
  max_output_tokens: number | null;
  tool_call: boolean | null;
  vision: boolean | null;
  reasoning: boolean | null;
}

export interface AliasTarget {
  vendor_id: string;
  model: string;
}

export interface RouteRule {
  name: string;
  targets: AliasTarget[];
  excluded_vendors: string[];
}

export interface VendorBrief {
  id: string;
  name: string;
  priority: number;
  enabled: boolean;
}

export interface RouteTargetView {
  vendor_id: string;
  vendor_name: string;
  upstream_model: string;
  protocol: Protocol;
  healthy: boolean;
}

export interface PublicRoute {
  name: string;
  is_alias: boolean;
  excluded_vendors: string[];
  targets: RouteTargetView[];
}

export interface RouteOverview {
  vendors: VendorBrief[];
  routes: PublicRoute[];
  rules: RouteRule[];
}

export interface Usage {
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
}

export type FailureClass =
  | 'credential'
  | 'quota'
  | 'model_unavailable'
  | 'rate_limit'
  | 'transient'
  | 'region_blocked'
  | 'request_fault'
  | 'unknown';

export interface UpstreamIdCandidate {
  source: string;
  label: string;
  value: string;
}

export interface AttemptLog {
  vendor_id: string;
  upstream_model: string;
  protocol: Protocol;
  class: FailureClass | null;
  status: number | null;
  duration_ms: number;
  first_byte_ms: number | null;
  replayed: boolean;
  message: string | null;
  upstream_request_id: string | null;
  upstream_id_source: string | null;
  upstream_id_candidates: UpstreamIdCandidate[];
}

export interface RequestLog {
  id: number | null;
  ts: number;
  protocol: Protocol;
  public_model: string;
  stream: boolean;
  ok: boolean;
  status: number;
  cancelled: boolean;
  vendor_id: string | null;
  upstream_model: string | null;
  first_byte_ms: number | null;
  first_token_ms: number | null;
  total_ms: number;
  usage: Usage | null;
  losses: string[];
  attempts: AttemptLog[];
  error: string | null;
  request_id: string | null;
  session_key: string | null;
}

/** 请求日志分页查询的参数。 */
export interface LogPageQuery {
  limit: number;
  offset: number;
  /** 结果筛选：true 成功、false 失败、null 全部。 */
  ok: boolean | null;
  /** 厂商 id；null 表示全部厂商。 */
  vendorId: string | null;
  /** 会话标识；null 表示不按会话限定，空串表示未归属会话。 */
  sessionKey?: string | null;
}

/** 按会话聚合的一条汇总。 */
export interface SessionSummary {
  session_key: string | null;
  requests: number;
  failed: number;
  first_ts: number;
  last_ts: number;
  last_id: number;
  vendor_ids: string[];
  models: string[];
}

/** 按会话分组的一页。 */
export interface LogSessionPage {
  sessions: SessionSummary[];
  total: number;
  all_total: number;
  vendor_ids: string[];
}

/** 会话分页查询参数。 */
export interface LogSessionQuery {
  limit: number;
  offset: number;
  ok: boolean | null;
  vendorId: string | null;
}

/** 请求日志的一页。 */
export interface LogPage {
  /** 当前页的日志（新的在前）。 */
  items: RequestLog[];
  /** 符合筛选条件的总数。 */
  total: number;
  /** 未被筛选的全部日志数。 */
  all_total: number;
  /** 日志中出现过的厂商 id（供下拉框列出全部选项，不受当前页影响）。 */
  vendor_ids: string[];
}

export interface UsageAggregate {
  key: string;
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
}

export interface UsageSummary {
  by_vendor: UsageAggregate[];
  by_model: UsageAggregate[];
}

export interface Settings {
  listen_host: string;
  listen_port: number;
  access_key: string;
  require_access_key: boolean;
  max_attempts: number;
  session_affinity: boolean;
}

export interface ServerStatus {
  running: boolean;
  host: string;
  port: number;
  base_url: string | null;
  error: string | null;
}

export interface ConnectInfo {
  base_url: string;
  access_key: string;
  require_access_key: boolean;
  models: string[];
}

export interface HealthIssue {
  vendor_id: string;
  protocol: Protocol | null;
  model: string | null;
  state: 'normal' | 'cooling' | 'breaker_open' | 'half_open';
  reason: FailureClass | null;
  message: string | null;
  until_ms: number | null;
  consecutive_transient: number;
}

export type ProbeOutcome =
  | { outcome: 'ok'; elapsed_ms: number; models: number | null }
  | { outcome: 'invalid_key'; status: number; detail: string }
  | { outcome: 'proxy_failed'; detail: string }
  | { outcome: 'unreachable'; detail: string }
  | { outcome: 'other'; status: number | null; detail: string };

export interface DiscoveryProgress {
  vendor_id: string;
  phase: 'started' | 'updated' | 'failed' | 'skipped';
  fetched: number | null;
  skipped: number | null;
  error: string | null;
}

export interface OutletTestResult {
  ok: boolean;
  status: number;
  model: string;
  reply: string | null;
  error: string | null;
  upstream: string | null;
  elapsed_ms: number;
  attempts: string[];
}

export type StatsRange = 'today' | '7d' | 'custom';

export interface StatsPoint {
  label: string;
  bucket_start: number;
  requests: number;
  ok: number;
  failed: number;
  cancelled: number;
  failovers: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
  decode_ms: number;
}

export interface StatsBreakdown {
  key: string;
  requests: number;
  ok: number;
  failed: number;
  failovers: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
  decode_ms: number;
}

export interface FailureCount {
  class: FailureClass;
  count: number;
}

export interface ProtocolStats {
  protocol: Protocol;
  requests: number;
  tokens: number;
}

/** 某个上游模型在一个时间桶内的累计量（按模型时间线；比率由前端按现有口径计算）。 */
export interface ModelSeriesPoint {
  /** 桶起点（Unix 秒）。 */
  bucket_start: number;
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  /** 生成耗时合计（毫秒；仅符合条件的流式成功请求）。 */
  decode_ms: number;
}

/** 按上游模型分组的时间序列；`points` 与横轴一一对应，没有请求的桶各字段为 0。 */
export interface ModelSeries {
  /** 上游模型名。 */
  model: string;
  points: ModelSeriesPoint[];
}

export interface StatsSummary {
  range: string;
  since: number;
  until: number;
  requests: number;
  ok: number;
  failed: number;
  cancelled: number;
  failovers: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
  decode_ms: number;
  avg_first_token_ms: number | null;
  avg_total_ms: number | null;
  timeline: StatsPoint[];
  /** 按模型时间线的桶宽（秒）：今日 600，近 7 天 3600。 */
  bucket_secs: number;
  /** 按上游模型分组的时间线（请求量降序）。 */
  model_series: ModelSeries[];
  by_vendor: StatsBreakdown[];
  by_model: StatsBreakdown[];
  by_protocol: ProtocolStats[];
  failures: FailureCount[];
}

export interface ModelSpeedView {
  vendor_id: string;
  model_id: string;
  /** 当前实时速度（tokens/s）；空闲时为 0。 */
  current_tps: number;
}

export interface UpstreamIdProbe {
  protocol: Protocol;
  method: string;
  url: string;
  request_headers: Array<[string, string]>;
  request_body: string;
  status: number;
  response_headers: Array<[string, string]>;
  response_body: string;
  response_body_truncated: boolean;
  detected_upstream_request_id: string | null;
  upstream_id_source: string | null;
  candidates: UpstreamIdCandidate[];
  rule: string[];
  error: string | null;
}

export interface CatalogUpdate {
  models: number;
  fetched_at: string | null;
}

export type RefreshOutcome =
  | { Updated: { fetched: number; skipped: number } }
  | { Failed: { error: string } }
  | 'SkippedBackoff'
  | 'SkippedFresh';

export interface ServiceErrorShape {
  code: string;
  message: string;
  detail?: string | null;
}

/** 一个新厂商的空白草稿。 */
export function emptyVendor(): Vendor {
  return {
    id: '',
    name: '',
    preset_id: null,
    enabled: true,
    priority: 0,
    api_key: '',
    endpoints: [],
    proxy: { mode: 'system' },
    timeouts: { first_byte_ms: 90_000, idle_ms: 300_000, total_ms: null },
    quirks: {
      reasoning_style: null,
      developer_role: false,
      stream_options: true,
      echo_reasoning_content: false,
      bearer_auth: false,
      models_path: null,
      extra_headers: {},
      request_id_rules: {},
    },
    models_dev_provider: null,
  };
}

export function emptyOverride(): ModelOverride {
  return {
    hidden: null,
    context_window: null,
    max_output_tokens: null,
    tool_call: null,
    vision: null,
    reasoning: null,
  };
}

export function protocolLabel(protocol: Protocol): string {
  switch (protocol) {
    case 'chat_completions':
      return 'Chat Completions';
    case 'responses':
      return 'Responses';
    case 'messages':
      return 'Messages';
  }
}

export const PROTOCOL_HEADER_HINT: Record<Protocol, string> = {
  chat_completions: '/chat/completions',
  responses: '/responses',
  messages: '/messages',
};

export const FAILURE_CLASS_LABEL: Record<FailureClass, string> = {
  credential: '密钥无效',
  quota: '额度耗尽',
  model_unavailable: '模型不可用',
  rate_limit: '限流',
  transient: '瞬时故障',
  region_blocked: '地区受限',
  request_fault: '请求问题',
  unknown: '未识别',
};

export const HEALTH_STATE_LABEL: Record<HealthIssue['state'], string> = {
  normal: '正常',
  cooling: '冷却中',
  breaker_open: '熔断中',
  half_open: '半开（探测中）',
};
