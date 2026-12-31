import { useEffect, useMemo, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { ChevronLeft, ChevronRight, ScrollText, Trash2 } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { Button } from '@/components/ui/Button';
import { CopyButton } from '@/components/CopyButton';
import { Badge, Card } from '@/components/ui/Card';
import { ConfirmDialog } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { Segmented } from '@/components/ui/Segmented';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { cn } from '@/lib/cn';
import {
  effectiveFirstTokenMs,
  formatClock,
  formatDuration,
  formatNumber,
  formatPercent,
  formatSpeed,
  formatTimestamp,
  logSpeed,
} from '@/lib/format';
import {
  FAILURE_CLASS_LABEL,
  protocolLabel,
  type AttemptLog,
  type LogPage,
  type RequestLog,
  type SessionSummary,
} from '@/lib/types';
import type { Vendor } from '@/lib/types';
import {
  KEYS,
  LOG_PAGE_SIZE,
  errorMessage,
  useLogsPageQuery,
  useLogSessionsQuery,
  useVendorsQuery,
} from '@/state/queries';

const EMPTY_LOGS: RequestLog[] = [];
const EMPTY_VENDORS: Vendor[] = [];
const EMPTY_PAGE: LogPage = { items: EMPTY_LOGS, total: 0, all_total: 0, vendor_ids: [] };
const EMPTY_SESSIONS: SessionSummary[] = [];

type GroupMode = 'flat' | 'session';

type ResultFilter = 'all' | 'ok' | 'fail';

function logKey(log: RequestLog, index: number): string {
  return log.id !== null ? `id-${log.id}` : `row-${log.ts}-${index}-${log.public_model}`;
}

function AttemptItem({
  attempt,
  index,
  vendorName,
}: {
  attempt: AttemptLog;
  index: number;
  vendorName: (id: string) => string;
}) {
  const failed = attempt.class !== null;
  return (
    <li className="flex gap-2.5 pb-2.5 last:pb-0">
      <div className="flex shrink-0 flex-col items-center">
        <span
          className={cn(
            'flex size-5 items-center justify-center rounded-full border text-xs font-medium tabular-nums',
            failed
              ? 'border-danger/30 bg-danger-soft text-danger'
              : 'border-success/30 bg-success-soft text-success',
          )}
        >
          {index + 1}
        </span>
        <span className="mt-1 w-px flex-1 bg-separator" aria-hidden />
      </div>
      <div className="min-w-0 flex-1 rounded-[8px] border border-separator material-control px-2.5 py-2">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="font-medium text-label">{vendorName(attempt.vendor_id)}</span>
          <span className="font-mono text-label-2">{attempt.upstream_model}</span>
          <Badge tone="neutral">{protocolLabel(attempt.protocol)}</Badge>
          {attempt.class === null ? (
            <Badge tone="success">{t('logs.success')}</Badge>
          ) : (
            <Badge tone="danger">{FAILURE_CLASS_LABEL[attempt.class]}</Badge>
          )}
          {attempt.replayed ? <Badge tone="info">{t('logs.replayed')}</Badge> : null}
          {attempt.status !== null ? (
            <span className="text-label-2">HTTP {attempt.status}</span>
          ) : null}
          <span className="text-label-2">
            {t('logs.total')} {formatDuration(attempt.duration_ms)}
          </span>
          {attempt.first_byte_ms !== null ? (
            <span className="text-label-2">
              {t('logs.firstByte')} {formatDuration(attempt.first_byte_ms)}
            </span>
          ) : null}
        </div>
        <div className="mt-1.5 flex flex-wrap items-center gap-1.5" data-testid="attempt-upstream-id">
          <span className="text-label-2">{t('logs.upstreamId')}：</span>
          {attempt.upstream_request_id ? (
            <>
              <span className="break-all font-mono text-label select-text">{attempt.upstream_request_id}</span>
              {attempt.upstream_id_source ? (
                <Badge tone="info">{attempt.upstream_id_source}</Badge>
              ) : null}
            </>
          ) : (
            <span className="text-label-2">
              {t('logs.upstreamIdUnrecognized')}
              {attempt.upstream_id_candidates.length > 0
                ? ` · ${t('logs.upstreamIdCandidateCount', { count: attempt.upstream_id_candidates.length })}`
                : ''}
            </span>
          )}
        </div>
        {attempt.message ? <p className="mt-1.5 select-text break-words text-danger">{attempt.message}</p> : null}
      </div>
    </li>
  );
}

function LogDetail({
  log,
  vendorName,
}: {
  log: RequestLog;
  vendorName: (id: string) => string;
}) {
  const firstTokenMs = effectiveFirstTokenMs(log);
  const speedText =
    logSpeed(log) !== null && firstTokenMs !== null && log.usage
      ? formatSpeed(log.usage.output_tokens, log.total_ms - firstTokenMs)
      : null;
  return (
    <div className="space-y-3 rounded-[10px] border border-separator bg-fill p-3.5 text-xs">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5" data-testid="log-ids">
        <span className="flex items-center gap-1.5">
          <span className="text-label-2">{t('logs.localRequestId')}：</span>
          {log.request_id ? (
            <>
              <span className="font-mono select-text text-label">{log.request_id}</span>
              <CopyButton text={log.request_id} label={t('logs.copyRequestId')} />
            </>
          ) : (
            <span className="text-label-2">{t('logs.notRecorded')}</span>
          )}
        </span>
        <span className="flex items-center gap-1.5">
          <span className="text-label-2">{t('logs.sessionKey')}：</span>
          {log.session_key ? (
            <>
              <span
                className="max-w-[220px] truncate font-mono select-text text-label"
                title={log.session_key}
              >
                {log.session_key}
              </span>
              <CopyButton text={log.session_key} label={t('logs.copySessionKey')} />
            </>
          ) : (
            <span className="text-label-2">{t('logs.sessionUnassigned')}</span>
          )}
        </span>
      </div>

      <div>
        <h3 className="mb-2 font-semibold text-label-2">
          {t('logs.attempts')}（{log.attempts.length}）
        </h3>
        {log.attempts.length === 0 ? (
          <p className="text-label-2">{t('common.none')}</p>
        ) : (
          <ol>
            {log.attempts.map((attempt, index) => (
              <AttemptItem key={index} attempt={attempt} index={index} vendorName={vendorName} />
            ))}
          </ol>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-1.5">
        <span className="font-semibold text-label-2">{t('logs.losses')}：</span>
        {log.losses.length === 0 ? (
          <span className="text-label-2">{t('logs.noLosses')}</span>
        ) : (
          log.losses.map((loss, index) => (
            <Badge key={index} tone="warning">
              {loss}
            </Badge>
          ))
        )}
      </div>

      {log.usage ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1" data-testid="log-usage">
          <span className="font-semibold text-label-2">{t('logs.usage')}：</span>
          <span className="tabular-nums text-label">
            {t('logs.colInput')} {formatNumber(log.usage.input_tokens)}
          </span>
          <span className="tabular-nums text-label">
            {t('logs.colOutput')} {formatNumber(log.usage.output_tokens)}
          </span>
          <span className="tabular-nums text-label">
            {t('logs.colCacheRead')} {formatNumber(log.usage.cache_read_tokens)}（
            {formatPercent(log.usage.cache_read_tokens, log.usage.input_tokens)}）
          </span>
          <span className="tabular-nums text-label">
            {t('logs.colCacheWrite')} {formatNumber(log.usage.cache_write_tokens)}
          </span>
          <span className="tabular-nums text-label">
            {t('logs.colReasoning')} {formatNumber(log.usage.reasoning_tokens)}
          </span>
          {speedText ? (
            <span className="tabular-nums text-label" data-testid="log-speed">
              {t('logs.speed')} {speedText}
            </span>
          ) : null}
        </div>
      ) : null}

      {log.error ? (
        <Notice tone="danger" className="select-text">
          <span className="font-semibold">{t('logs.error')}：</span>
          <span className="break-words">{log.error}</span>
        </Notice>
      ) : null}
    </div>
  );
}

export function LogsPage() {
  const queryClient = useQueryClient();
  const [resultFilter, setResultFilter] = useState<ResultFilter>('all');
  const [vendorFilter, setVendorFilter] = useState('all');
  const [groupMode, setGroupMode] = useState<GroupMode>('flat');
  const [page, setPage] = useState(0);
  const [sessionPage, setSessionPage] = useState(0);
  // 会话标识用空串表示「未归属会话」，与后端/查询参数保持一致。
  const [openSession, setOpenSession] = useState<{ key: string; page: number } | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [clearOpen, setClearOpen] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const okFilter = resultFilter === 'all' ? null : resultFilter === 'ok';
  const vendorValue = vendorFilter === 'all' ? null : vendorFilter;

  const logsQuery = useLogsPageQuery({
    limit: LOG_PAGE_SIZE,
    offset: page * LOG_PAGE_SIZE,
    ok: okFilter,
    vendorId: vendorValue,
  });
  const sessionsQuery = useLogSessionsQuery({
    limit: LOG_PAGE_SIZE,
    offset: sessionPage * LOG_PAGE_SIZE,
    ok: okFilter,
    vendorId: vendorValue,
  });
  // 展开的会话内的请求列表（会话内分页）。
  const sessionLogsQuery = useLogsPageQuery({
    limit: LOG_PAGE_SIZE,
    offset: (openSession?.page ?? 0) * LOG_PAGE_SIZE,
    ok: okFilter,
    vendorId: vendorValue,
    sessionKey: openSession ? openSession.key : null,
  });
  const vendorsQuery = useVendorsQuery();
  const data = logsQuery.data ?? EMPTY_PAGE;
  const logs = data.items;
  const sessionsData = sessionsQuery.data;
  const sessions = sessionsData?.sessions ?? EMPTY_SESSIONS;
  const sessionTotal = sessionsData?.total ?? 0;
  const sessionPageCount = Math.max(1, Math.ceil(sessionTotal / LOG_PAGE_SIZE));
  const sessionLogs = sessionLogsQuery.data?.items ?? EMPTY_LOGS;
  const sessionLogTotal = sessionLogsQuery.data?.total ?? 0;
  const sessionLogPageCount = Math.max(1, Math.ceil(sessionLogTotal / LOG_PAGE_SIZE));
  const vendors = vendorsQuery.data ?? EMPTY_VENDORS;
  const total = data.total;
  const allTotal = data.all_total;
  const pageCount = Math.max(1, Math.ceil(total / LOG_PAGE_SIZE));

  // 筛选或删除让当前页超出范围时，回到最后一页（或第一页）。
  useEffect(() => {
    if (page > 0 && page >= pageCount) setPage(pageCount - 1);
  }, [page, pageCount]);

  useEffect(() => {
    if (sessionPage > 0 && sessionPage >= sessionPageCount) setSessionPage(sessionPageCount - 1);
  }, [sessionPage, sessionPageCount]);

  // 关闭当前打开的会话时，避免误保留超范围的会话内页码。
  useEffect(() => {
    if (openSession && openSession.page > 0 && openSession.page >= sessionLogPageCount) {
      setOpenSession({ ...openSession, page: sessionLogPageCount - 1 });
    }
  }, [openSession, sessionLogPageCount]);

  const vendorName = useMemo(() => {
    const map = new Map(vendors.map((vendor) => [vendor.id, vendor.name]));
    return (id: string) => map.get(id) ?? id;
  }, [vendors]);

  const vendorIds = useMemo(() => {
    const ids = new Set<string>(vendors.map((vendor) => vendor.id));
    for (const id of data.vendor_ids) ids.add(id);
    for (const id of sessionsData?.vendor_ids ?? []) ids.add(id);
    return Array.from(ids);
  }, [vendors, data.vendor_ids, sessionsData?.vendor_ids]);

  const confirmClear = async () => {
    setClearing(true);
    setError(null);
    try {
      await api.clearLogs();
      queryClient.removeQueries({ queryKey: KEYS.logsRoot });
      queryClient.removeQueries({ queryKey: KEYS.sessionsRoot });
      setPage(0);
      setSessionPage(0);
      setOpenSession(null);
      setClearOpen(false);
      void queryClient.invalidateQueries({ queryKey: KEYS.statsRoot });
      void queryClient.invalidateQueries({ queryKey: KEYS.modelSpeeds });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setClearing(false);
    }
  };

  return (
    <div>
      <PageHeader
        subtitle={t('logs.subtitle')}
        actions={
          <Button
            variant="danger"
            size="sm"
            disabled={allTotal === 0}
            onClick={() => setClearOpen(true)}
          >
            <Trash2 aria-hidden />
            {t('logs.clear')}
          </Button>
        }
      />

      {error ? (
        <Notice tone="danger" role="alert" className="mb-4">
          {error}
        </Notice>
      ) : null}

      <div className="mb-4 flex flex-wrap items-end gap-3">
        <div className="w-40">
          <Field htmlFor="logs-result-filter" label={t('logs.filterResult')}>
            <NativeSelect
              id="logs-result-filter"
              value={resultFilter}
              onChange={(event) => {
                setResultFilter(event.target.value as ResultFilter);
                setPage(0);
                setSessionPage(0);
                setOpenSession(null);
                setExpanded(null);
              }}
            >
              <option value="all">{t('logs.resultAll')}</option>
              <option value="ok">{t('logs.resultOk')}</option>
              <option value="fail">{t('logs.resultFail')}</option>
            </NativeSelect>
          </Field>
        </div>
        <div className="w-52">
          <Field htmlFor="logs-vendor-filter" label={t('logs.filterVendor')}>
            <NativeSelect
              id="logs-vendor-filter"
              value={vendorFilter}
              onChange={(event) => {
                setVendorFilter(event.target.value);
                setPage(0);
                setSessionPage(0);
                setOpenSession(null);
                setExpanded(null);
              }}
            >
              <option value="all">{t('logs.vendorAll')}</option>
              {vendorIds.map((id) => (
                <option key={id} value={id}>
                  {vendorName(id)}
                </option>
              ))}
            </NativeSelect>
          </Field>
        </div>
        <div className="flex items-center gap-2 pb-0.5">
          <span className="text-xs text-label-2">{t('logs.groupBy')}</span>
          <Segmented
            ariaLabel={t('logs.groupBy')}
            options={[
              { value: 'flat', label: t('logs.groupFlat') },
              { value: 'session', label: t('logs.groupSession') },
            ]}
            value={groupMode}
            onChange={(value) => {
              setGroupMode(value);
              setExpanded(null);
              setOpenSession(null);
            }}
          />
        </div>
        {groupMode === 'flat' && pageCount > 1 ? (
          <span
            className="ml-auto pb-1 text-xs tabular-nums text-label-2"
            data-testid="logs-page-of"
          >
            {t('logs.pageOf', { page: page + 1, pages: pageCount })}
          </span>
        ) : null}
        {groupMode === 'session' && sessionPageCount > 1 ? (
          <span
            className="ml-auto pb-1 text-xs tabular-nums text-label-2"
            data-testid="logs-session-page-of"
          >
            {t('logs.pageOf', { page: sessionPage + 1, pages: sessionPageCount })}
          </span>
        ) : null}
      </div>

{groupMode === 'session' ? (
        sessionsQuery.isLoading ? (
          <p className="text-sm text-label-2">{t('common.loading')}</p>
        ) : allTotal === 0 ? (
          <Card className="flex flex-col items-center justify-center px-6 py-12 text-center">
            <div className="flex size-12 items-center justify-center rounded-full bg-fill">
              <ScrollText className="size-6 text-label-3" aria-hidden />
            </div>
            <p className="mt-3 text-sm text-label-2">{t('logs.empty')}</p>
          </Card>
        ) : sessions.length === 0 ? (
          <Card className="px-6 py-8 text-center text-sm text-label-2">{t('logs.noMatch')}</Card>
        ) : (
          <>
            <ul
              className="material-panel overflow-hidden rounded-panel border border-separator"
              aria-label={t('logs.sessionList')}
              data-testid="logs-session-list"
            >
              {sessions.map((session) => {
                const key = session.session_key ?? '';
                const isOpen = openSession?.key === key;
                return (
                  <li key={key || '__unassigned__'} className="border-b border-separator last:border-b-0" data-testid={`session-row-${key || 'unassigned'}`}>
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      aria-label={`${isOpen ? t('logs.sessionCollapse') : t('logs.sessionExpand')} ${session.session_key ?? t('logs.sessionUnassignedTitle')}`}
                      onClick={() => {
                        setOpenSession(isOpen ? null : { key, page: 0 });
                        setExpanded(null);
                      }}
                      className="flex w-full flex-wrap items-center gap-x-3 gap-y-1.5 px-3.5 py-3 text-left text-xs outline-none transition-colors duration-150 hover:bg-fill/40 focus-visible:ring-[3px] focus-visible:ring-accent/35 focus-visible:ring-inset"
                    >
                      <ChevronRight
                        className={cn(
                          'size-3.5 shrink-0 text-label-3 transition-transform duration-150 ease-fluid',
                          isOpen && 'rotate-90',
                        )}
                        aria-hidden
                      />
                      {session.session_key ? (
                        <span className="max-w-[240px] truncate font-mono font-medium text-label" title={session.session_key}>
                          {session.session_key}
                        </span>
                      ) : (
                        <span className="font-medium text-label">{t('logs.sessionUnassignedTitle')}</span>
                      )}
                      <Badge tone="neutral">{t('logs.sessionCount', { count: session.requests })}</Badge>
                      {session.failed > 0 ? (
                        <Badge tone="danger">{t('logs.sessionFailed', { count: session.failed })}</Badge>
                      ) : null}
                      <span className="text-label-2">
                        {formatClock(session.first_ts)} – {formatClock(session.last_ts)}
                      </span>
                      <span className="text-label-2">
                        {t('logs.sessionVendors')}：{session.vendor_ids.length > 0 ? session.vendor_ids.map(vendorName).join('、') : '—'}
                      </span>
                      <span className="text-label-2">
                        {t('logs.sessionModels')}：{session.models.length > 0 ? session.models.join('、') : '—'}
                      </span>
                    </button>
                    {isOpen ? (
                      <div className="mx-3.5 mb-3.5 rounded-[10px] border border-separator bg-fill p-3 text-xs" data-testid="session-logs">
                        {sessionLogsQuery.isLoading ? (
                          <p className="text-label-2">{t('common.loading')}</p>
                        ) : sessionLogs.length === 0 ? (
                          <p className="text-label-2">{t('logs.sessionEmpty')}</p>
                        ) : (
                          <ul className="divide-y divide-separator" aria-label={t('logs.sessionLogs')}>
                            {sessionLogs.map((log) => {
                              const rowKey = logKey(log, log.id ?? 0);
                              const rowOpen = expanded === rowKey;
                              const firstTokenMs = effectiveFirstTokenMs(log);
                              return (
                                <li key={rowKey} data-testid={`session-log-${log.id ?? 'row'}`}>
                                  <button
                                    type="button"
                                    aria-expanded={rowOpen}
                                    aria-label={`${rowOpen ? t('logs.collapse') : t('logs.expand')} ${log.public_model}`}
                                    onClick={() => setExpanded(rowOpen ? null : rowKey)}
                                    className="flex w-full flex-wrap items-center gap-x-3 gap-y-1 py-2 text-left text-xs outline-none transition-colors duration-150 hover:bg-fill/40 focus-visible:ring-[3px] focus-visible:ring-accent/35 focus-visible:ring-inset"
                                  >
                                    <ChevronRight
                                      className={cn(
                                        'size-3.5 shrink-0 text-label-3 transition-transform duration-150 ease-fluid',
                                        rowOpen && 'rotate-90',
                                      )}
                                      aria-hidden
                                    />
                                    <span className="font-mono tabular-nums text-label-2" title={formatTimestamp(log.ts)}>
                                      {formatClock(log.ts)}
                                    </span>
                                    <Badge tone="neutral">{protocolLabel(log.protocol)}</Badge>
                                    <span className="font-mono font-medium text-label">{log.public_model}</span>
                                    {log.cancelled ? (
                                      <Badge tone="warning">{t('logs.cancelled')}</Badge>
                                    ) : log.ok ? (
                                      <Badge tone="success">{t('logs.success')}</Badge>
                                    ) : (
                                      <Badge tone="danger">{t('logs.failure')}</Badge>
                                    )}
                                    {log.vendor_id ? <span className="text-label">{vendorName(log.vendor_id)}</span> : null}
                                    <span className="ml-auto tabular-nums text-label-2">
                                      {t('logs.total')} {formatDuration(log.total_ms)}
                                      {firstTokenMs !== null ? (
                                        <span className="ml-2">
                                          {t('logs.firstByte')} {formatDuration(firstTokenMs)}
                                        </span>
                                      ) : null}
                                    </span>
                                  </button>
                                  {rowOpen ? (
                                    <div className="mb-2">
                                      <LogDetail log={log} vendorName={vendorName} />
                                    </div>
                                  ) : null}
                                </li>
                              );
                            })}
                          </ul>
                        )}
                        {sessionLogPageCount > 1 ? (
                          <div className="mt-2 flex items-center justify-center gap-2">
                            <Button
                              variant="secondary"
                              size="sm"
                              aria-label={t('logs.prevPage')}
                              disabled={(openSession?.page ?? 0) === 0 || sessionLogsQuery.isFetching}
                              onClick={() => setOpenSession(openSession ? { ...openSession, page: Math.max(0, openSession.page - 1) } : null)}
                            >
                              <ChevronLeft aria-hidden />
                              {t('logs.prevPage')}
                            </Button>
                            <span className="text-xs tabular-nums text-label-2">
                              {(openSession?.page ?? 0) + 1} / {sessionLogPageCount}
                            </span>
                            <Button
                              variant="secondary"
                              size="sm"
                              aria-label={t('logs.nextPage')}
                              disabled={(openSession?.page ?? 0) + 1 >= sessionLogPageCount || sessionLogsQuery.isFetching}
                              onClick={() => setOpenSession(openSession ? { ...openSession, page: Math.min(sessionLogPageCount - 1, openSession.page + 1) } : null)}
                            >
                              {t('logs.nextPage')}
                              <ChevronRight aria-hidden />
                            </Button>
                          </div>
                        ) : null}
                      </div>
                    ) : null}
                  </li>
                );
              })}
            </ul>
            {sessionPageCount > 1 ? (
              <div className="mt-4 flex items-center justify-center gap-2" data-testid="sessions-pagination">
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('logs.prevPage')}
                  disabled={sessionPage === 0 || sessionsQuery.isFetching}
                  onClick={() => {
                    setSessionPage((value) => Math.max(0, value - 1));
                    setOpenSession(null);
                  }}
                >
                  <ChevronLeft aria-hidden />
                  {t('logs.prevPage')}
                </Button>
                <span className="min-w-[72px] text-center text-xs tabular-nums text-label-2">
                  {sessionPage + 1} / {sessionPageCount}
                </span>
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={t('logs.nextPage')}
                  disabled={sessionPage + 1 >= sessionPageCount || sessionsQuery.isFetching}
                  onClick={() => {
                    setSessionPage((value) => Math.min(sessionPageCount - 1, value + 1));
                    setOpenSession(null);
                  }}
                >
                  {t('logs.nextPage')}
                  <ChevronRight aria-hidden />
                </Button>
              </div>
            ) : null}
          </>
        )
      ) : (
        logsQuery.isLoading ? (
        <p className="text-sm text-label-2">{t('common.loading')}</p>
      ) : allTotal === 0 ? (
        <Card className="flex flex-col items-center justify-center px-6 py-12 text-center">
          <div className="flex size-12 items-center justify-center rounded-full bg-fill">
            <ScrollText className="size-6 text-label-3" aria-hidden />
          </div>
          <p className="mt-3 text-sm text-label-2">{t('logs.empty')}</p>
        </Card>
      ) : logs.length === 0 ? (
        <Card className="px-6 py-8 text-center text-sm text-label-2">{t('logs.noMatch')}</Card>
      ) : (
        <>
          <ul
            className="material-panel overflow-hidden rounded-panel border border-separator"
            aria-label="请求日志列表"
          >
            {logs.map((log) => {
            const key = logKey(log, logs.indexOf(log));
            const isOpen = expanded === key;
            const firstTokenMs = effectiveFirstTokenMs(log);
            const resultBadge = log.cancelled ? (
              <Badge tone="warning">{t('logs.cancelled')}</Badge>
            ) : log.ok ? (
              <Badge tone="success">{t('logs.success')}</Badge>
            ) : (
              <Badge tone="danger">{t('logs.failure')}</Badge>
            );
            return (
              <li
                key={key}
                data-testid={`log-row-${log.id ?? key}`}
                className="border-b border-separator last:border-b-0"
              >
                <button
                  type="button"
                  aria-expanded={isOpen}
                  aria-label={`${isOpen ? t('logs.collapse') : t('logs.expand')} ${log.public_model}`}
                  onClick={() => setExpanded(isOpen ? null : key)}
                  className="flex w-full flex-wrap items-center gap-x-3 gap-y-1.5 px-3.5 py-3 text-left text-xs outline-none transition-colors duration-150 hover:bg-fill/40 focus-visible:ring-[3px] focus-visible:ring-accent/35 focus-visible:ring-inset"
                >
                  <ChevronRight
                    className={cn(
                      'size-3.5 shrink-0 text-label-3 transition-transform duration-150 ease-fluid',
                      isOpen && 'rotate-90',
                    )}
                    aria-hidden
                  />
                  <span className="font-mono tabular-nums text-label-2" title={formatTimestamp(log.ts)}>
                    {formatClock(log.ts)}
                  </span>
                  <Badge tone="neutral">{protocolLabel(log.protocol)}</Badge>
                  <span className="font-mono font-medium text-label">{log.public_model}</span>
                  <span className="text-label-2">{log.stream ? t('logs.stream') : t('logs.nonStream')}</span>
                  {resultBadge}
                  <span className="text-label-2">HTTP {log.status}</span>
                  {log.vendor_id ? (
                    <span className="text-label">
                      {vendorName(log.vendor_id)}
                      {log.upstream_model && log.upstream_model !== log.public_model ? (
                        <span className="ml-1 font-mono text-label-2">/ {log.upstream_model}</span>
                      ) : null}
                    </span>
                  ) : null}
                  <span className="ml-auto tabular-nums text-label-2">
                    {t('logs.total')} {formatDuration(log.total_ms)}
                    {firstTokenMs !== null ? (
                      <span className="ml-2">
                        {t('logs.firstByte')} {formatDuration(firstTokenMs)}
                      </span>
                    ) : null}
                  </span>
                </button>

                {isOpen ? (
                  <div className="mx-3.5 mb-3.5">
                    <LogDetail log={log} vendorName={vendorName} />
                  </div>
                ) : null}
              </li>
            );
          })}
          </ul>
          {pageCount > 1 ? (
            <div className="mt-4 flex items-center justify-center gap-2" data-testid="logs-pagination">
              <Button
                variant="secondary"
                size="sm"
                aria-label={t('logs.prevPage')}
                disabled={page === 0 || logsQuery.isFetching}
                onClick={() => {
                  setPage((value) => Math.max(0, value - 1));
                  setExpanded(null);
                }}
              >
                <ChevronLeft aria-hidden />
                {t('logs.prevPage')}
              </Button>
              <span className="min-w-[72px] text-center text-xs tabular-nums text-label-2">
                {page + 1} / {pageCount}
              </span>
              <Button
                variant="secondary"
                size="sm"
                aria-label={t('logs.nextPage')}
                disabled={page + 1 >= pageCount || logsQuery.isFetching}
                onClick={() => {
                  setPage((value) => Math.min(pageCount - 1, value + 1));
                  setExpanded(null);
                }}
              >
                {t('logs.nextPage')}
                <ChevronRight aria-hidden />
              </Button>
            </div>
          ) : null}
        </>
      )
      )}

      <ConfirmDialog
        open={clearOpen}
        onOpenChange={setClearOpen}
        title={t('logs.clearTitle')}
        description={t('logs.clearDesc')}
        confirmText={t('logs.clear')}
        destructive
        busy={clearing}
        onConfirm={() => void confirmClear()}
      />

    </div>
  );
}
