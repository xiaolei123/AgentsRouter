// 桌面外壳命令的类型化封装：界面只通过这里与 Rust 服务层通信。
import { callCommand } from '@/lib/shell';
import { localTzOffsetMinutes } from '@/lib/time';
import type {
  CatalogUpdate,
  Protocol,
  ConnectInfo,
  HealthIssue,
  LogPage,
  LogPageQuery,
  LogSessionPage,
  LogSessionQuery,
  ModelOverride,
  ModelSpeedView,
  ModelView,
  OutletTestResult,
  Preset,
  ProbeOutcome,
  RefreshOutcome,
  RequestLog,
  RouteOverview,
  RouteRule,
  ServerStatus,
  Settings,
  StatsRange,
  StatsSummary,
  UpstreamIdProbe,
  UsageSummary,
  Vendor,
  ModelView as Model,
} from '@/lib/types';

export const api = {
  // 服务状态与控制
  serviceStatus: () => callCommand<ServerStatus>('service_status'),
  serviceInitError: () => callCommand<{ code: string; message: string } | null>('service_init_error'),
  startServer: () => callCommand<ServerStatus>('start_server'),
  stopServer: () => callCommand<ServerStatus>('stop_server'),
  restartServer: () => callCommand<ServerStatus>('restart_server'),
  connectInfo: () => callCommand<ConnectInfo>('connect_info'),

  // 设置
  getSettings: () => callCommand<Settings>('get_settings'),
  updateSettings: (settings: Settings) => callCommand<Settings>('update_settings', { settings }),
  regenerateAccessKey: () => callCommand<Settings>('regenerate_access_key'),
  autostartEnabled: () => callCommand<boolean>('autostart_enabled'),
  setAutostart: (enabled: boolean) => callCommand<void>('set_autostart', { enabled }),

  // 厂商
  listVendors: () => callCommand<Vendor[]>('list_vendors'),
  saveVendor: (vendor: Vendor) => callCommand<Vendor>('save_vendor', { vendor }),
  deleteVendor: (id: string) => callCommand<void>('delete_vendor', { id }),
  setVendorEnabled: (id: string, enabled: boolean) => callCommand<Vendor>('set_vendor_enabled', { id, enabled }),
  reorderVendors: (ids: string[]) => callCommand<void>('reorder_vendors', { ids }),
  createVendorFromPreset: (presetId: string, apiKey: string, name?: string) =>
    callCommand<Vendor>('create_vendor_from_preset', { presetId, apiKey, name: name ?? null }),
  testVendorConnection: (vendor: Vendor) => callCommand<ProbeOutcome>('test_vendor_connection', { vendor }),
  recoverVendorHealth: (id: string) => callCommand<HealthIssue[]>('recover_vendor_health', { id }),
  healthIssues: () => callCommand<HealthIssue[]>('health_issues'),
  listPresets: () => callCommand<Preset[]>('list_presets'),

  // 模型
  refreshVendorModels: (vendorId: string) => callCommand<RefreshOutcome>('refresh_vendor_models', { vendorId }),
  listModels: () => callCommand<Model[]>('list_models'),
  setModelOverride: (vendorId: string, modelId: string, value: ModelOverride) =>
    callCommand<void>('set_model_override', { vendorId, modelId, value }),
  setVendorEnabledModels: (vendorId: string, modelIds: string[]) =>
    callCommand<void>('set_vendor_enabled_models', { vendorId, modelIds }),
  addManualModel: (vendorId: string, modelId: string) => callCommand<void>('add_manual_model', { vendorId, modelId }),
  removeModel: (vendorId: string, modelId: string) => callCommand<void>('remove_model', { vendorId, modelId }),

  // 路由
  routeOverview: () => callCommand<RouteOverview>('route_overview'),
  saveRouteRule: (rule: RouteRule) => callCommand<void>('save_route_rule', { rule }),
  deleteRouteRule: (name: string) => callCommand<void>('delete_route_rule', { name }),

  // 日志与用量（「今日」的日边界按本地时区：把本地偏移传给后端）
  recentLogs: (limit = 200) => callCommand<RequestLog[]>('recent_logs', { limit }),
  recentLogsPage: (query: LogPageQuery) =>
    callCommand<LogPage>('recent_logs_page', {
      limit: query.limit,
      offset: query.offset,
      ok: query.ok,
      vendorId: query.vendorId,
      sessionKey: query.sessionKey ?? null,
    }),
  logSessionsPage: (query: LogSessionQuery) =>
    callCommand<LogSessionPage>('log_sessions_page', {
      limit: query.limit,
      offset: query.offset,
      ok: query.ok,
      vendorId: query.vendorId,
    }),
  updateAttemptRequestId: (logId: number, attemptIndex: number, value: string | null, source: string | null) =>
    callCommand<void>('update_attempt_request_id', {
      logId,
      attemptIndex,
      value,
      source,
    }),
  setRequestIdRule: (vendorId: string, protocol: Protocol, rule: string[]) =>
    callCommand<Vendor>('set_request_id_rule', { vendorId, protocol, rule }),
  clearLogs: () => callCommand<void>('clear_logs'),
  todayUsage: () =>
    callCommand<UsageSummary>('today_usage', { tzOffsetMinutes: localTzOffsetMinutes() }),
  usageStats: (
    range: StatsRange,
    vendorId: string | null = null,
    modelId: string | null = null,
    since: number | null = null,
    until: number | null = null,
  ) =>
    callCommand<StatsSummary>('usage_stats', {
      range,
      vendorId,
      modelId,
      tzOffsetMinutes: localTzOffsetMinutes(),
      ...(range === 'custom' ? { since, until } : {}),
    }),
  probeUpstreamId: (vendorId: string, modelId: string, protocol: Protocol) =>
    callCommand<UpstreamIdProbe>('probe_upstream_id', { vendorId, modelId, protocol }),
  modelSpeeds: () => callCommand<ModelSpeedView[]>('model_speeds'),

  // 其它
  updateModelCatalog: () => callCommand<CatalogUpdate>('update_model_catalog'),
  sendOutletTest: (model: string, prompt: string) => callCommand<OutletTestResult>('send_outlet_test', { model, prompt }),
  dataDir: () => callCommand<string>('data_dir'),
  openDataDir: () => callCommand<void>('open_data_dir'),
  copyText: (text: string) => callCommand<void>('copy_text', { text }),
  readText: () => callCommand<string>('read_text'),
};

export type Api = typeof api;
export type { ModelView };
