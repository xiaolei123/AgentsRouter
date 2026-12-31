// 测试用的示例数据与默认命令处理函数。
import type {
  ConnectInfo,
  HealthIssue,
  LogPage,
  LogSessionPage,
  ModelSeries,
  ModelSeriesPoint,
  ModelSpeedView,
  ModelView,
  OutletTestResult,
  Preset,
  RequestLog,
  RouteOverview,
  ServerStatus,
  Settings,
  StatsSummary,
  UsageSummary,
  Vendor,
} from '@/lib/types';
import { emptyVendor } from '@/lib/types';
import type { CommandHandlers } from '@/test/shellMock';

export const statusRunning: ServerStatus = {
  running: true,
  host: '127.0.0.1',
  port: 7788,
  base_url: 'http://127.0.0.1:7788',
  error: null,
};

export const statusStopped: ServerStatus = {
  running: false,
  host: '127.0.0.1',
  port: 7788,
  base_url: null,
  error: null,
};

export const settingsFixture: Settings = {
  listen_host: '127.0.0.1',
  listen_port: 7788,
  access_key: 'sk-ar-0123456789abcdef0123456789abcdef',
  require_access_key: true,
  max_attempts: 4,
  session_affinity: true,
};

export function vendorFixture(overrides: Partial<Vendor> = {}): Vendor {
  return {
    ...emptyVendor(),
    id: 'v_a',
    name: '厂商甲',
    enabled: true,
    priority: 0,
    api_key: 'sk-vendor-aaaa-1234',
    endpoints: [
      { protocol: 'chat_completions', base_url: 'https://api.a.example/v1' },
      { protocol: 'messages', base_url: 'https://api.a.example/anthropic' },
    ],
    ...overrides,
  };
}

export function vendorB(): Vendor {
  return vendorFixture({
    id: 'v_b',
    name: '厂商乙',
    priority: 1,
    api_key: 'sk-vendor-bbbb-5678',
    endpoints: [{ protocol: 'responses', base_url: 'https://api.b.example/v1' }],
  });
}

export const presetsFixture: Preset[] = [
  {
    id: 'zhipu',
    name: '智谱',
    models_dev_provider: 'zhipu',
    doc_url: 'https://docs.bigmodel.cn/',
    verified: '2026-12-20',
    endpoints: [{ protocol: 'chat_completions', base_url: 'https://open.bigmodel.cn/api/paas/v4' }],
    quirks: emptyVendor().quirks,
  },
  {
    id: 'deepseek',
    name: 'DeepSeek',
    models_dev_provider: 'deepseek',
    doc_url: 'https://api-docs.deepseek.com/',
    verified: '2026-12-20',
    endpoints: [
      { protocol: 'chat_completions', base_url: 'https://api.deepseek.com/v1' },
      { protocol: 'messages', base_url: 'https://api.deepseek.com/anthropic' },
    ],
    quirks: emptyVendor().quirks,
  },
];

export const modelsFixture: ModelView[] = [
  {
    vendor_id: 'v_a',
    vendor_name: '厂商甲',
    model_id: 'shared',
    is_chat: true,
    hidden: false,
    manual: false,
    context_window: 128000,
    max_output_tokens: 8192,
    tool_call: true,
    vision: false,
    reasoning: null,
  },
  {
    vendor_id: 'v_a',
    vendor_name: '厂商甲',
    model_id: 'text-embedding-3-small',
    is_chat: false,
    hidden: true,
    manual: false,
    context_window: null,
    max_output_tokens: null,
    tool_call: null,
    vision: null,
    reasoning: null,
  },
  {
    vendor_id: 'v_b',
    vendor_name: '厂商乙',
    model_id: 'shared',
    is_chat: true,
    hidden: false,
    manual: false,
    context_window: 64000,
    max_output_tokens: 4096,
    tool_call: true,
    vision: true,
    reasoning: true,
  },
  {
    vendor_id: 'v_b',
    vendor_name: '厂商乙',
    model_id: 'my-model',
    is_chat: true,
    hidden: false,
    manual: true,
    context_window: null,
    max_output_tokens: null,
    tool_call: null,
    vision: null,
    reasoning: null,
  },
];

export const routeOverviewFixture: RouteOverview = {
  vendors: [
    { id: 'v_a', name: '厂商甲', priority: 0, enabled: true },
    { id: 'v_b', name: '厂商乙', priority: 1, enabled: true },
  ],
  routes: [
    {
      name: 'shared',
      is_alias: false,
      excluded_vendors: [],
      targets: [
        {
          vendor_id: 'v_a',
          vendor_name: '厂商甲',
          upstream_model: 'shared',
          protocol: 'messages',
          healthy: true,
        },
        {
          vendor_id: 'v_b',
          vendor_name: '厂商乙',
          upstream_model: 'shared',
          protocol: 'responses',
          healthy: true,
        },
      ],
    },
    {
      name: 'coding',
      is_alias: true,
      excluded_vendors: [],
      targets: [
        {
          vendor_id: 'v_b',
          vendor_name: '厂商乙',
          upstream_model: 'shared',
          protocol: 'responses',
          healthy: true,
        },
      ],
    },
  ],
  rules: [
    {
      name: 'coding',
      targets: [{ vendor_id: 'v_b', model: 'shared' }],
      excluded_vendors: [],
    },
  ],
};

export function logPageResponse(
  logs: RequestLog[],
  args: Record<string, unknown> | undefined,
): LogPage {
  const limit = typeof args?.limit === 'number' ? args.limit : 200;
  const offset = typeof args?.offset === 'number' ? args.offset : 0;
  const ok = typeof args?.ok === 'boolean' ? args.ok : null;
  const vendorId = typeof args?.vendorId === 'string' ? args.vendorId : null;
  const sessionKey = typeof args?.sessionKey === 'string' ? args.sessionKey : null;
  const matched = logs.filter((log) => {
    if (ok !== null && log.ok !== ok) return false;
    if (vendorId !== null && log.vendor_id !== vendorId) return false;
    if (sessionKey !== null && (log.session_key ?? '') !== sessionKey) return false;
    return true;
  });
  const vendorIds = Array.from(
    new Set(logs.map((log) => log.vendor_id).filter((id): id is string => Boolean(id))),
  ).sort();
  return {
    items: matched.slice(offset, offset + limit),
    total: matched.length,
    all_total: logs.length,
    vendor_ids: vendorIds,
  };
}

export function logSessionPageResponse(
  logs: RequestLog[],
  args: Record<string, unknown> | undefined,
): LogSessionPage {
  const limit = typeof args?.limit === 'number' ? args.limit : 200;
  const offset = typeof args?.offset === 'number' ? args.offset : 0;
  const ok = typeof args?.ok === 'boolean' ? args.ok : null;
  const vendorId = typeof args?.vendorId === 'string' ? args.vendorId : null;
  const matched = logs.filter((log) => {
    if (ok !== null && log.ok !== ok) return false;
    if (vendorId !== null && log.vendor_id !== vendorId) return false;
    return true;
  });
  const groups = new Map<string, RequestLog[]>();
  for (const log of matched) {
    const key = log.session_key ?? '';
    const list = groups.get(key) ?? [];
    list.push(log);
    groups.set(key, list);
  }
  const sessions = Array.from(groups.entries())
    .map(([key, list]) => {
      const sorted = [...list].sort((a, b) => (b.id ?? 0) - (a.id ?? 0));
      return {
        session_key: key === '' ? null : key,
        requests: list.length,
        failed: list.filter((log) => !log.ok && !log.cancelled).length,
        first_ts: Math.min(...list.map((log) => log.ts)),
        last_ts: Math.max(...list.map((log) => log.ts)),
        last_id: Math.max(...list.map((log) => log.id ?? 0)),
        vendor_ids: Array.from(new Set(list.map((log) => log.vendor_id).filter((id): id is string => Boolean(id)))).sort(),
        models: Array.from(new Set(list.map((log) => log.public_model))).sort(),
        _sorted: sorted,
      };
    })
    .sort((a, b) => b.last_id - a.last_id);
  const vendorIds = Array.from(
    new Set(logs.map((log) => log.vendor_id).filter((id): id is string => Boolean(id))),
  ).sort();
  return {
    sessions: sessions.slice(offset, offset + limit).map(({ _sorted: _sorted, ...summary }) => summary),
    total: sessions.length,
    all_total: logs.length,
    vendor_ids: vendorIds,
  };
}

export const logsFixture: RequestLog[] = [
  {
    id: 2,
    ts: 1_766_800_100,
    protocol: 'messages',
    public_model: 'shared',
    stream: true,
    ok: true,
    status: 200,
    cancelled: false,
    vendor_id: 'v_b',
    upstream_model: 'shared',
    first_byte_ms: 320,
    first_token_ms: 400,
    total_ms: 2100,
    usage: {
      input_tokens: 120,
      output_tokens: 45,
      cache_read_tokens: 30,
      cache_write_tokens: 0,
      reasoning_tokens: 10,
    },
    losses: ['停止序列'],
    attempts: [
      {
        vendor_id: 'v_a',
        upstream_model: 'shared',
        protocol: 'messages',
        class: 'quota',
        status: 429,
        duration_ms: 180,
        first_byte_ms: 180,
        replayed: false,
        message: '余额不足',
        upstream_request_id: 'req-a-1',
        upstream_id_source: 'header:x-request-id',
        upstream_id_candidates: [],
      },
      {
        vendor_id: 'v_b',
        upstream_model: 'shared',
        protocol: 'responses',
        class: null,
        status: 200,
        duration_ms: 2100,
        first_byte_ms: 320,
        replayed: false,
        message: null,
        upstream_request_id: null,
        upstream_id_source: null,
        upstream_id_candidates: [
          { source: 'header:request-id', label: 'request-id', value: 'r-2' },
        ],
      },
    ],
    error: null,
    request_id: 'req_local_2',
    session_key: 'sess-a',
  },
  {
    id: 1,
    ts: 1_766_800_000,
    protocol: 'chat_completions',
    public_model: 'nope',
    stream: false,
    ok: false,
    status: 404,
    cancelled: false,
    vendor_id: null,
    upstream_model: null,
    first_byte_ms: null,
    first_token_ms: null,
    total_ms: 5,
    usage: null,
    losses: [],
    attempts: [],
    error: '未知模型: nope',
    request_id: 'req_local_1',
    session_key: 'sess-b',
  },
];

export const usageFixture: UsageSummary = {
  by_vendor: [
    {
      key: 'v_b',
      requests: 3,
      input_tokens: 300,
      output_tokens: 150,
      cache_read_tokens: 40,
      cache_write_tokens: 0,
      reasoning_tokens: 12,
    },
  ],
  by_model: [
    {
      key: 'shared',
      requests: 3,
      input_tokens: 300,
      output_tokens: 150,
      cache_read_tokens: 40,
      cache_write_tokens: 0,
      reasoning_tokens: 12,
    },
  ],
};

export const connectInfoFixture: ConnectInfo = {
  base_url: 'http://127.0.0.1:7788',
  access_key: 'sk-ar-0123456789abcdef0123456789abcdef',
  require_access_key: true,
  models: ['coding', 'shared'],
};

export const outletOkFixture: OutletTestResult = {
  ok: true,
  status: 200,
  model: 'shared',
  reply: 'OK',
  error: null,
  upstream: 'v_a/shared',
  elapsed_ms: 456,
  attempts: ['v_a:ok'],
};

export const outletFailFixture: OutletTestResult = {
  ok: false,
  status: 429,
  model: 'shared',
  reply: null,
  error: '所有目标都失败：余额不足',
  upstream: null,
  elapsed_ms: 789,
  attempts: ['v_a:quota', 'v_b:transient(replay)'],
};

export const healthIssueFixture: HealthIssue = {
  vendor_id: 'v_a',
  protocol: null,
  model: null,
  state: 'cooling',
  reason: 'quota',
  message: '余额不足',
  until_ms: 1_766_802_000_000,
  consecutive_transient: 0,
};


function point(label: string, bucketStart: number, partial: Partial<StatsSummary['timeline'][number]> = {}) {
  return {
    label,
    bucket_start: bucketStart,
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
    ...partial,
  };
}

const todayStart = 1_798_243_200;

function seriesPoint(bucketStart: number, partial: Partial<ModelSeriesPoint> = {}): ModelSeriesPoint {
  return {
    bucket_start: bucketStart,
    requests: 0,
    input_tokens: 0,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    decode_ms: 0,
    ...partial,
  };
}

/** 今日（10 分钟桶，144 个）的按模型时间线：`shared` 三段、中间留空桶；`coding` 只有一个点。 */
function todayModelSeries(): ModelSeries[] {
  const points = (marks: Record<number, Partial<ModelSeriesPoint>>) =>
    Array.from({ length: 144 }, (_, index) => seriesPoint(todayStart + index * 600, marks[index]));
  return [
    {
      model: 'shared',
      points: points({
        60: { requests: 2, input_tokens: 500, output_tokens: 120, cache_read_tokens: 120, decode_ms: 1200 },
        61: { requests: 1, input_tokens: 300, output_tokens: 80, decode_ms: 800 },
        66: { requests: 1, input_tokens: 200, output_tokens: 100, decode_ms: 250 },
      }),
    },
    {
      model: 'coding',
      points: points({ 68: { requests: 1, input_tokens: 200, output_tokens: 40, decode_ms: 250 } }),
    },
  ];
}

/** 近 7 天（小时桶，168 个）的按模型时间线。 */
function weekModelSeries(): ModelSeries[] {
  const weekStart = todayStart - 6 * 86_400;
  const points = (marks: Record<number, Partial<ModelSeriesPoint>>) =>
    Array.from({ length: 168 }, (_, index) => seriesPoint(weekStart + index * 3600, marks[index]));
  return [
    {
      model: 'shared',
      points: points({
        24: { requests: 1, input_tokens: 200, output_tokens: 50, decode_ms: 500 },
        72: { requests: 2, input_tokens: 400, output_tokens: 100, decode_ms: 1000 },
        144: { requests: 3, input_tokens: 1000, output_tokens: 250, cache_read_tokens: 200, decode_ms: 3000 },
      }),
    },
    { model: 'coding', points: points({ 150: { requests: 1, input_tokens: 200, output_tokens: 40, decode_ms: 250 } }) },
  ];
}

export const statsFixtureToday: StatsSummary = {
  range: 'today',
  since: todayStart,
  until: todayStart + 86_400,
  requests: 5,
  ok: 4,
  failed: 1,
  cancelled: 0,
  failovers: 1,
  input_tokens: 1200,
  output_tokens: 340,
  cache_read_tokens: 120,
  cache_write_tokens: 0,
  reasoning_tokens: 40,
  decode_ms: 2500,
  avg_first_token_ms: 220,
  avg_total_ms: 980,
  timeline: Array.from({ length: 24 }, (_, hour) => {
    if (hour === 10) {
      return point('10:00', todayStart + hour * 3600, {
        requests: 3,
        ok: 3,
        input_tokens: 800,
        output_tokens: 200,
        cache_read_tokens: 120,
        reasoning_tokens: 40,
        decode_ms: 2000,
      });
    }
    if (hour === 11) {
      return point('11:00', todayStart + hour * 3600, {
        requests: 2,
        ok: 1,
        failed: 1,
        failovers: 1,
        input_tokens: 400,
        output_tokens: 140,
        decode_ms: 500,
      });
    }
    return point(`${String(hour).padStart(2, '0')}:00`, todayStart + hour * 3600);
  }),
  bucket_secs: 600,
  model_series: todayModelSeries(),
  by_vendor: [
    {
      key: 'v_a',
      requests: 3,
      ok: 3,
      failed: 0,
      failovers: 0,
      input_tokens: 800,
      output_tokens: 200,
      cache_read_tokens: 120,
      cache_write_tokens: 0,
      reasoning_tokens: 40,
      decode_ms: 2000,
    },
    {
      key: 'v_b',
      requests: 2,
      ok: 1,
      failed: 1,
      failovers: 1,
      input_tokens: 400,
      output_tokens: 140,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      decode_ms: 500,
    },
  ],
  by_model: [
    {
      key: 'shared',
      requests: 4,
      ok: 3,
      failed: 1,
      failovers: 1,
      input_tokens: 1000,
      output_tokens: 300,
      cache_read_tokens: 120,
      cache_write_tokens: 0,
      reasoning_tokens: 40,
      decode_ms: 2250,
    },
    {
      key: 'coding',
      requests: 1,
      ok: 1,
      failed: 0,
      failovers: 0,
      input_tokens: 200,
      output_tokens: 40,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      decode_ms: 250,
    },
  ],
  by_protocol: [
    { protocol: 'chat_completions', requests: 3, tokens: 1000 },
    { protocol: 'responses', requests: 0, tokens: 0 },
    { protocol: 'messages', requests: 2, tokens: 540 },
  ],
  failures: [
    { class: 'transient', count: 2 },
    { class: 'quota', count: 1 },
  ],
};

export const statsFixture7d: StatsSummary = {
  ...statsFixtureToday,
  range: '7d',
  since: todayStart - 6 * 86_400,
  until: todayStart + 86_400,
  requests: 9,
  ok: 8,
  failed: 1,
  input_tokens: 2400,
  output_tokens: 640,
  cache_read_tokens: 200,
  reasoning_tokens: 70,
  decode_ms: 5000,
  avg_first_token_ms: 240,
  avg_total_ms: 1020,
  timeline: [
    point('12-20', todayStart - 6 * 86_400, { requests: 1, ok: 1, input_tokens: 200, output_tokens: 50, decode_ms: 500 }),
    point('12-21', todayStart - 5 * 86_400),
    point('12-22', todayStart - 4 * 86_400, { requests: 2, ok: 2, input_tokens: 400, output_tokens: 100, decode_ms: 1000 }),
    point('12-23', todayStart - 3 * 86_400),
    point('12-24', todayStart - 2 * 86_400, { requests: 1, ok: 1, input_tokens: 200, output_tokens: 50, decode_ms: 500 }),
    point('12-25', todayStart - 86_400),
    point(
      '12-26',
      todayStart,
      {
        requests: 5,
        ok: 4,
        failed: 1,
        failovers: 1,
        input_tokens: 1600,
        output_tokens: 440,
        cache_read_tokens: 200,
        reasoning_tokens: 70,
        decode_ms: 3000,
      },
    ),
  ],
  bucket_secs: 3600,
  model_series: weekModelSeries(),
  by_vendor: [
    { ...statsFixtureToday.by_vendor[0]!, requests: 6, ok: 6, decode_ms: 4000 },
    { ...statsFixtureToday.by_vendor[1]!, requests: 3, ok: 2, failed: 1, decode_ms: 1000 },
  ],
  by_model: [
    { ...statsFixtureToday.by_model[0]!, requests: 6, ok: 5, failed: 1, decode_ms: 4500 },
    { ...statsFixtureToday.by_model[1]!, requests: 3, ok: 3, decode_ms: 500 },
  ],
  by_protocol: [
    { protocol: 'chat_completions', requests: 6, tokens: 1800 },
    { protocol: 'responses', requests: 0, tokens: 0 },
    { protocol: 'messages', requests: 3, tokens: 800 },
  ],
};

export const emptyStatsFixture: StatsSummary = (() => {
  const base = statsFixtureToday;
  return {
    ...base,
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
    avg_first_token_ms: null,
    avg_total_ms: null,
    timeline: base.timeline.map((row) => point(row.label, row.bucket_start)),
    bucket_secs: 600,
    model_series: [],
    by_vendor: [],
    by_model: [],
    by_protocol: base.by_protocol.map((row) => ({ ...row, requests: 0, tokens: 0 })),
    failures: [],
  };
})();

export const upstreamIdProbeFixture = {
  protocol: 'chat_completions' as const,
  method: 'POST',
  url: 'https://api.a.example/v1/chat/completions',
  request_headers: [
    ['content-type', 'application/json'],
    ['authorization', 'Bearer ****1234'],
  ] as Array<[string, string]>,
  request_body: '{\n  "model": "shared",\n  "messages": []\n}',
  status: 200,
  response_headers: [
    ['content-type', 'application/json'],
    ['x-request-id', 'up-req-1'],
  ] as Array<[string, string]>,
  response_body: '{\n  "id": "chatcmpl-1"\n}',
  response_body_truncated: false,
  detected_upstream_request_id: 'up-req-1',
  upstream_id_source: 'header:x-request-id',
  candidates: [],
  rule: [],
  error: null,
};

export const modelSpeedsFixture: ModelSpeedView[] = [
  { vendor_id: 'v_a', model_id: 'shared', current_tps: 192.3 },
  { vendor_id: 'v_b', model_id: 'shared', current_tps: 120 },
  { vendor_id: 'v_b', model_id: 'my-model', current_tps: 250 },
];

/** 所有命令的默认模拟实现；测试可以按需覆盖。 */
export function defaultHandlers(overrides: CommandHandlers = {}): CommandHandlers {
  const vendors = [vendorFixture(), vendorB()];
  return {
    service_status: () => statusRunning,
    service_init_error: () => null,
    start_server: () => statusRunning,
    stop_server: () => statusStopped,
    restart_server: () => statusRunning,
    get_settings: () => settingsFixture,
    update_settings: (args) => args?.settings ?? settingsFixture,
    regenerate_access_key: () => ({ ...settingsFixture, access_key: 'sk-ar-ffffffffffffffffffffffffffffffff' }),
    autostart_enabled: () => false,
    set_autostart: () => null,
    connect_info: () => connectInfoFixture,
    list_vendors: () => vendors,
    save_vendor: (args) => args?.vendor ?? vendors[0],
    delete_vendor: () => null,
    set_vendor_enabled: (args) => ({ ...vendors[0], enabled: Boolean(args?.enabled) }),
    reorder_vendors: () => null,
    create_vendor_from_preset: (args) =>
      vendorFixture({ id: 'v_new', name: args?.name ? String(args.name) : '新厂商', preset_id: String(args?.presetId) }),
    test_vendor_connection: () => ({ outcome: 'ok', elapsed_ms: 123, models: 5 }),
    recover_vendor_health: () => [],
    health_issues: () => [],
    list_presets: () => presetsFixture,
    refresh_vendor_models: () => ({ Updated: { fetched: 3, skipped: 0 } }),
    list_models: () => modelsFixture,
    set_model_override: () => null,
    set_vendor_enabled_models: () => null,
    add_manual_model: () => null,
    remove_model: () => null,
    route_overview: () => routeOverviewFixture,
    save_route_rule: () => null,
    delete_route_rule: () => null,
    recent_logs: () => logsFixture,
    recent_logs_page: (args) => logPageResponse(logsFixture, args),
    log_sessions_page: (args) => logSessionPageResponse(logsFixture, args),
    update_attempt_request_id: () => null,
    probe_upstream_id: () => upstreamIdProbeFixture,
    set_request_id_rule: (args) =>
      vendorFixture({ id: String(args?.vendorId ?? 'v_a'), quirks: { ...vendorFixture().quirks, request_id_rules: { [String(args?.protocol ?? 'messages')]: (args?.rule as string[]) ?? [] } } }),
    clear_logs: () => null,
    today_usage: () => usageFixture,
    usage_stats: (args) => (args?.range === '7d' ? statsFixture7d : statsFixtureToday),
    model_speeds: () => modelSpeedsFixture,
    update_model_catalog: () => ({ models: 701, fetched_at: '2026-12-20' }),
    send_outlet_test: () => outletOkFixture,
    data_dir: () => 'C:\\Users\\tester\\AppData\\Roaming\\com.agentsrouter.desktop',
    open_data_dir: () => null,
    copy_text: () => null,
    read_text: () => '',
    ...overrides,
  };
}
