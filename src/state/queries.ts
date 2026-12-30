// 服务状态、事件驱动的缓存更新、全局查询 hooks。
import { useEffect, useSyncExternalStore } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '@/lib/api';
import { EVENT_NAMES, listenEvent } from '@/lib/events';
import { toCommandError } from '@/lib/shell';
import type {
  DiscoveryProgress,
  HealthIssue,
  ModelSpeedView,
  RequestLog,
  ServerStatus,
  ServiceErrorShape,
  StatsRange,
  StatsSummary,
} from '@/lib/types';

export const KEYS = {
  status: ['status'] as const,
  initError: ['init-error'] as const,
  vendors: ['vendors'] as const,
  presets: ['presets'] as const,
  health: ['health'] as const,
  models: ['models'] as const,
  routes: ['routes'] as const,
  logs: ['logs', 200] as const,
  usage: ['usage'] as const,
  statsRoot: ['stats'] as const,
  stats: (range: StatsRange, vendorId = 'all', modelId = 'all') =>
    ['stats', range, vendorId, modelId] as const,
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

export function useLogsQuery() {
  return useQuery({ queryKey: KEYS.logs, queryFn: () => api.recentLogs(200) });
}

export function useUsageQuery() {
  return useQuery({ queryKey: KEYS.usage, queryFn: api.todayUsage });
}

/** 统计数据：停留在统计页时每 60 秒自动刷新一次，离开后停止。 */
export const STATS_REFETCH_MS = 60_000;

export function useStatsQuery(range: StatsRange, vendorId = 'all', modelId = 'all') {
  return useQuery<StatsSummary>({
    queryKey: KEYS.stats(range, vendorId, modelId),
    queryFn: () =>
      api.usageStats(
        range,
        vendorId === 'all' ? null : vendorId,
        modelId === 'all' ? null : modelId,
      ),
    retry: false,
    refetchInterval: STATS_REFETCH_MS,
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
          queryClient.setQueryData<RequestLog[]>(KEYS.logs, (previous) => {
            const list = previous ?? [];
            if (log.id !== null && list.some((item) => item.id === log.id)) return list;
            return [log, ...list].slice(0, 200);
          });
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
