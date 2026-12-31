// 服务状态、事件驱动的缓存更新、全局查询 hooks。
import { useEffect, useSyncExternalStore } from 'react';
import { useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query';
import { api } from '@/lib/api';
import { EVENT_NAMES, listenEvent } from '@/lib/events';
import { toCommandError } from '@/lib/shell';
import type {
  DiscoveryProgress,
  HealthIssue,
  LogPage,
  LogPageQuery,
  LogSessionPage,
  LogSessionQuery,
  ModelSpeedView,
  RequestLog,
  ServerStatus,
  ServiceErrorShape,
  StatsRange,
  StatsSummary,
} from '@/lib/types';

/** 每页日志条数：与后端默认上限保持一致。 */
export const LOG_PAGE_SIZE = 200;

export const KEYS = {
  status: ['status'] as const,
  initError: ['init-error'] as const,
  vendors: ['vendors'] as const,
  presets: ['presets'] as const,
  health: ['health'] as const,
  models: ['models'] as const,
  routes: ['routes'] as const,
  logsRoot: ['logs'] as const,
  logs: (query: LogPageQuery) =>
    [
      'logs',
      query.limit,
      query.offset,
      query.ok === null ? 'all' : query.ok ? 'ok' : 'fail',
      query.vendorId ?? 'all',
      query.sessionKey ?? 'none',
    ] as const,
  sessionsRoot: ['log-sessions'] as const,
  sessions: (query: LogSessionQuery) =>
    [
      'log-sessions',
      query.limit,
      query.offset,
      query.ok === null ? 'all' : query.ok ? 'ok' : 'fail',
      query.vendorId ?? 'all',
    ] as const,
  usage: ['usage'] as const,
  statsRoot: ['stats'] as const,
  stats: (range: StatsRange, vendorId = 'all', modelId = 'all', since: number | null = null, until: number | null = null) =>
    ['stats', range, vendorId, modelId, since, until] as const,
  modelSpeeds: ['model-speeds'] as const,
  connectInfo: ['connect-info'] as const,
  settings: ['settings'] as const,
  autostart: ['autostart'] as const,
  dataDir: ['data-dir'] as const,
};

// ---------- 模型发现进度（内存小仓库，供厂商页显示拉取中/结果） ----------

let progressMap: Record<string, DiscoveryProgress> = {};
const progressListeners = new Set<() => void>();

export function recordDiscoveryProgress(progress: DiscoveryProgress): void {
  progressMap = { ...progressMap, [progress.vendor_id]: progress };
  for (const listener of progressListeners) listener();
}

function subscribeProgress(listener: () => void): () => void {
  progressListeners.add(listener);
  return () => progressListeners.delete(listener);
}

/** 各厂商最近一次模型发现进度。 */
export function useDiscoveryProgress(): Record<string, DiscoveryProgress> {
  return useSyncExternalStore(
    subscribeProgress,
    () => progressMap,
    () => progressMap,
  );
}

// ---------- 查询 hooks ----------

export function useStatusQuery() {
  return useQuery<ServerStatus>({
    queryKey: KEYS.status,
    queryFn: api.serviceStatus,
    retry: false,
  });
}

export function useInitErrorQuery() {
  return useQuery<ServiceErrorShape | null>({
    queryKey: KEYS.initError,
    queryFn: async () => (await api.serviceInitError()) as ServiceErrorShape | null,
    retry: false,
  });
}

export function useVendorsQuery() {
  return useQuery({ queryKey: KEYS.vendors, queryFn: api.listVendors });
}

export function usePresetsQuery() {
  return useQuery({ queryKey: KEYS.presets, queryFn: api.listPresets });
}

export function useHealthIssuesQuery() {
  return useQuery({ queryKey: KEYS.health, queryFn: api.healthIssues });
}

export function useModelsQuery() {
  return useQuery({ queryKey: KEYS.models, queryFn: api.listModels });
}

export function useRouteOverviewQuery() {
  return useQuery({ queryKey: KEYS.routes, queryFn: api.routeOverview });
}

/** 分页请求日志：返回当页、筛选总数与全部日志中出现的厂商。 */
export function useLogsPageQuery(query: LogPageQuery) {
  return useQuery<LogPage>({
    queryKey: KEYS.logs(query),
    queryFn: () => api.recentLogsPage(query),
    placeholderData: (previous) => previous,
  });
}

/** 按会话聚合的日志分页：每个会话的请求数、失败数、起止时间与涉及厂商/模型。 */
export function useLogSessionsQuery(query: LogSessionQuery) {
  return useQuery<LogSessionPage>({
    queryKey: KEYS.sessions(query),
    queryFn: () => api.logSessionsPage(query),
    placeholderData: (previous) => previous,
  });
}

export function useUsageQuery() {
  return useQuery({ queryKey: KEYS.usage, queryFn: api.todayUsage });
}

/** 统计数据：停留在统计页时每 60 秒自动刷新一次，离开后停止。 */
export const STATS_REFETCH_MS = 60_000;

export function useStatsQuery(
  range: StatsRange,
  vendorId = 'all',
  modelId = 'all',
  since: number | null = null,
  until: number | null = null,
  enabled = true,
) {
  return useQuery<StatsSummary>({
    queryKey: KEYS.stats(range, vendorId, modelId, since, until),
    queryFn: () =>
      api.usageStats(
        range,
        vendorId === 'all' ? null : vendorId,
        modelId === 'all' ? null : modelId,
        since,
        until,
      ),
    retry: false,
    refetchInterval: STATS_REFETCH_MS,
    enabled:
      enabled &&
      (range !== 'custom' ||
        (since !== null && until !== null && until > since && until - since <= 366 * 86_400)),
  });
}

/** 各模型当前的实时生成速度：约每秒刷新，离开模型页后停止轮询。 */
export function useModelSpeedsQuery() {
  return useQuery<ModelSpeedView[]>({
    queryKey: KEYS.modelSpeeds,
    queryFn: api.modelSpeeds,
    refetchInterval: 1000,
    refetchIntervalInBackground: false,
    retry: false,
  });
}

export function useConnectInfoQuery() {
  return useQuery({ queryKey: KEYS.connectInfo, queryFn: api.connectInfo });
}

export function useSettingsQuery() {
  return useQuery({ queryKey: KEYS.settings, queryFn: api.getSettings });
}

export function useAutostartQuery() {
  return useQuery({ queryKey: KEYS.autostart, queryFn: api.autostartEnabled, retry: false });
}

export function useDataDirQuery() {
  return useQuery({ queryKey: KEYS.dataDir, queryFn: api.dataDir, retry: false });
}

/** 把一次失败统一成可显示的文字。 */
export function errorMessage(error: unknown): string {
  const shaped = toCommandError(error);
  return shaped.detail ? `${shaped.message}（${shaped.detail}）` : shaped.message;
}

/** 新日志是否命中某个日志列表查询的筛选条件（结果 / 厂商）。 */
function logMatchesQuery(key: readonly unknown[], log: RequestLog): boolean {
  const okKey = key[3];
  const vendorKey = key[4];
  if (okKey === 'ok' && !log.ok) return false;
  if (okKey === 'fail' && log.ok) return false;
  if (typeof vendorKey === 'string' && vendorKey !== 'all' && log.vendor_id !== vendorKey) {
    return false;
  }
  return true;
}

/** 实时追加一条请求日志：第一页直接插入并更新总数，其它页失效后按需重新拉取。 */
export function applyAppendedLog(queryClient: QueryClient, log: RequestLog): void {
  const queries = queryClient.getQueryCache().findAll({ queryKey: KEYS.logsRoot });
  for (const query of queries) {
    const key = query.queryKey;
    const limit = typeof key[1] === 'number' ? key[1] : LOG_PAGE_SIZE;
    const offset = typeof key[2] === 'number' ? key[2] : 0;
    const sessionKey = typeof key[5] === 'string' ? key[5] : 'none';
    const current = query.state.data as LogPage | undefined;
    if (!current) continue;
    const matches = logMatchesQuery(key, log);
    if (offset !== 0 || sessionKey !== 'none') {
      void queryClient.invalidateQueries({ queryKey: key, exact: true });
      continue;
    }
    const exists = log.id !== null && current.items.some((item) => item.id === log.id);
    const items =
      matches && !exists ? [log, ...current.items].slice(0, limit) : current.items;
    const vendorIds =
      log.vendor_id && !current.vendor_ids.includes(log.vendor_id)
        ? [...current.vendor_ids, log.vendor_id].sort()
        : current.vendor_ids;
    const fresh = exists ? 0 : 1;
    queryClient.setQueryData<LogPage>(key, {
      items,
      total: current.total + (matches ? fresh : 0),
      all_total: current.all_total + fresh,
      vendor_ids: vendorIds,
    });
  }
}

/** 在应用根部订阅外壳事件，把状态、健康、日志与发现进度写进查询缓存。 */
export function useGlobalEvents(): void {
  const queryClient = useQueryClient();

  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let disposed = false;
    const keep = (unlisten: () => void) => {
      if (disposed) unlisten();
      else unlisteners.push(unlisten);
    };

    const subscribe = async () => {
      keep(
        await listenEvent<ServerStatus>(EVENT_NAMES.serverStatusChanged, (status) => {
          queryClient.setQueryData(KEYS.status, status);
          queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
          queryClient.invalidateQueries({ queryKey: KEYS.usage });
          queryClient.invalidateQueries({ queryKey: KEYS.routes });
        }),
      );
      keep(
        await listenEvent<HealthIssue[]>(EVENT_NAMES.vendorHealthChanged, (issues) => {
          queryClient.setQueryData(KEYS.health, issues);
          queryClient.invalidateQueries({ queryKey: KEYS.vendors });
          queryClient.invalidateQueries({ queryKey: KEYS.routes });
        }),
      );
      keep(
        await listenEvent<RequestLog>(EVENT_NAMES.requestLogAppended, (log) => {
          applyAppendedLog(queryClient, log);
          void queryClient.invalidateQueries({ queryKey: KEYS.sessionsRoot });
          queryClient.invalidateQueries({ queryKey: KEYS.usage });
          queryClient.invalidateQueries({ queryKey: KEYS.statsRoot });
          queryClient.invalidateQueries({ queryKey: KEYS.modelSpeeds });
        }),
      );
      keep(
        await listenEvent<DiscoveryProgress>(EVENT_NAMES.modelDiscoveryProgress, (progress) => {
          recordDiscoveryProgress(progress);
          if (progress.phase === 'updated' || progress.phase === 'failed') {
            queryClient.invalidateQueries({ queryKey: KEYS.models });
            queryClient.invalidateQueries({ queryKey: KEYS.routes });
            queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
          }
        }),
      );
      keep(
        await listenEvent<ServiceErrorShape>(EVENT_NAMES.serviceInitFailed, (error) => {
          queryClient.setQueryData(KEYS.initError, error);
        }),
      );
    };
    void subscribe();

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [queryClient]);
}
