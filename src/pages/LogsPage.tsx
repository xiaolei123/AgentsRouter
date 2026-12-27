import { useMemo, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { ChevronRight, ScrollText, Trash2 } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { Button } from '@/components/ui/Button';
import { Badge, Card, CardTitle, SectionTitle } from '@/components/ui/Card';
import { ConfirmDialog } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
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
  type RequestLog,
  type UsageAggregate,
} from '@/lib/types';
import type { Vendor } from '@/lib/types';
import { KEYS, errorMessage, useLogsQuery, useUsageQuery, useVendorsQuery } from '@/state/queries';

const EMPTY_LOGS: RequestLog[] = [];
const EMPTY_VENDORS: Vendor[] = [];

type ResultFilter = 'all' | 'ok' | 'fail';

function logKey(log: RequestLog, index: number): string {
  return log.id !== null ? `id-${log.id}` : `row-${log.ts}-${index}-${log.public_model}`;
}

function UsageTable({
  title,
  rows,
  nameOf,
  testId,
}: {
  title: string;
  rows: UsageAggregate[];
  nameOf: (key: string) => string;
  testId: string;
}) {
  return (
    <div data-testid={testId} className="min-w-0">
      <SectionTitle as="h3">{title}</SectionTitle>
      {rows.length === 0 ? (
        <p className="text-xs text-label-2">{t('logs.usageEmpty')}</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full min-w-[400px] text-left text-xs">
            <thead className="border-b border-separator text-label-2">
              <tr>
                <th className="py-1.5 pr-2 font-medium">{t('common.name')}</th>
                <th className="py-1.5 pr-2 text-right font-medium">{t('logs.colRequests')}</th>
                <th className="py-1.5 pr-2 text-right font-medium">{t('logs.colInput')}</th>
                <th className="py-1.5 pr-2 text-right font-medium">{t('logs.colOutput')}</th>
                <th className="py-1.5 pr-2 text-right font-medium">{t('logs.colCacheRead')}</th>
                <th className="py-1.5 pr-2 text-right font-medium">{t('logs.colCacheWrite')}</th>
                <th className="py-1.5 text-right font-medium">{t('logs.colReasoning')}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-separator">
              {rows.map((row) => (
                <tr key={row.key} className="transition-colors duration-150 hover:bg-fill/40">
                  <td className="py-1.5 pr-2 font-medium text-label">{nameOf(row.key)}</td>
                  <td className="py-1.5 pr-2 text-right tabular-nums text-label">{formatNumber(row.requests)}</td>
                  <td className="py-1.5 pr-2 text-right tabular-nums text-label">{formatNumber(row.input_tokens)}</td>
                  <td className="py-1.5 pr-2 text-right tabular-nums text-label">{formatNumber(row.output_tokens)}</td>
                  <td className="py-1.5 pr-2 text-right tabular-nums text-label">{formatNumber(row.cache_read_tokens)}</td>
                  <td className="py-1.5 pr-2 text-right tabular-nums text-label">{formatNumber(row.cache_write_tokens)}</td>
                  <td className="py-1.5 text-right tabular-nums text-label">{formatNumber(row.reasoning_tokens)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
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
        {attempt.message ? <p className="mt-1.5 select-text break-words text-danger">{attempt.message}</p> : null}
      </div>
    </li>
  );
}

export function LogsPage() {
  const queryClient = useQueryClient();
  const logsQuery = useLogsQuery();
  const usageQuery = useUsageQuery();
  const vendorsQuery = useVendorsQuery();
  const logs = logsQuery.data ?? EMPTY_LOGS;
  const usage = usageQuery.data;
  const vendors = vendorsQuery.data ?? EMPTY_VENDORS;

  const [resultFilter, setResultFilter] = useState<ResultFilter>('all');
  const [vendorFilter, setVendorFilter] = useState('all');
  const [expanded, setExpanded] = useState<string | null>(null);
  const [clearOpen, setClearOpen] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const vendorName = useMemo(() => {
    const map = new Map(vendors.map((vendor) => [vendor.id, vendor.name]));
    return (id: string) => map.get(id) ?? id;
  }, [vendors]);

  const vendorIds = useMemo(() => {
    const ids = new Set<string>(vendors.map((vendor) => vendor.id));
    for (const log of logs) {
      if (log.vendor_id) ids.add(log.vendor_id);
      for (const attempt of log.attempts) ids.add(attempt.vendor_id);
    }
    return Array.from(ids);
  }, [vendors, logs]);

  const filtered = logs.filter((log) => {
    if (resultFilter === 'ok' && !log.ok) return false;
    if (resultFilter === 'fail' && log.ok) return false;
    if (vendorFilter !== 'all' && log.vendor_id !== vendorFilter) return false;
    return true;
  });

  const usageTotals = useMemo(() => {
    const rows = usage?.by_vendor ?? [];
    if (rows.length === 0) return null;
    return rows.reduce(
      (acc, row) => ({
        input: acc.input + row.input_tokens,
        cacheRead: acc.cacheRead + row.cache_read_tokens,
      }),
      { input: 0, cacheRead: 0 },
    );
  }, [usage]);

  const confirmClear = async () => {
    setClearing(true);
    setError(null);
    try {
      await api.clearLogs();
      queryClient.setQueryData(KEYS.logs, []);
      setClearOpen(false);
      void queryClient.invalidateQueries({ queryKey: KEYS.usage });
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
            disabled={logs.length === 0}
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

      <Card className="mb-5">
        <CardTitle>{t('logs.usageTitle')}</CardTitle>
        {usageTotals ? (
          <p data-testid="usage-hit-rate" className="mt-1 text-xs tabular-nums text-label-2">
            {t('logs.overallHitRate')} {formatPercent(usageTotals.cacheRead, usageTotals.input)}（
            {t('logs.colCacheRead')} {formatNumber(usageTotals.cacheRead)} / {t('logs.colInput')}{' '}
            {formatNumber(usageTotals.input)}）
          </p>
        ) : null}
        <div className="mt-3 grid grid-cols-1 gap-5 lg:grid-cols-2 lg:divide-x lg:divide-separator">
          <UsageTable
            title={t('logs.usageByVendor')}
            rows={usage?.by_vendor ?? []}
            nameOf={vendorName}
            testId="usage-by-vendor"
          />
          <div className="min-w-0 lg:pl-5">
            <UsageTable
              title={t('logs.usageByModel')}
              rows={usage?.by_model ?? []}
              nameOf={(key) => key}
              testId="usage-by-model"
            />
          </div>
        </div>
      </Card>

      <div className="mb-4 flex flex-wrap items-end gap-3">
        <div className="w-40">
          <Field htmlFor="logs-result-filter" label={t('logs.filterResult')}>
            <NativeSelect
              id="logs-result-filter"
              value={resultFilter}
              onChange={(event) => setResultFilter(event.target.value as ResultFilter)}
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
              onChange={(event) => setVendorFilter(event.target.value)}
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
        <span className="ml-auto pb-1 text-xs tabular-nums text-label-2">
          {filtered.length} / {logs.length}
        </span>
      </div>

      {logsQuery.isLoading ? (
        <p className="text-sm text-label-2">{t('common.loading')}</p>
      ) : logs.length === 0 ? (
        <Card className="flex flex-col items-center justify-center px-6 py-12 text-center">
          <div className="flex size-12 items-center justify-center rounded-full bg-fill">
            <ScrollText className="size-6 text-label-3" aria-hidden />
          </div>
          <p className="mt-3 text-sm text-label-2">{t('logs.empty')}</p>
        </Card>
      ) : filtered.length === 0 ? (
        <Card className="px-6 py-8 text-center text-sm text-label-2">{t('logs.noMatch')}</Card>
      ) : (
        <ul
          className="material-panel overflow-hidden rounded-panel border border-separator"
          aria-label="请求日志列表"
        >
          {filtered.map((log) => {
            const key = logKey(log, logs.indexOf(log));
            const isOpen = expanded === key;
            const firstTokenMs = effectiveFirstTokenMs(log);
            const speedText =
              logSpeed(log) !== null && firstTokenMs !== null && log.usage
                ? formatSpeed(log.usage.output_tokens, log.total_ms - firstTokenMs)
                : null;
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
                  <div className="mx-3.5 mb-3.5 space-y-3 rounded-[10px] border border-separator bg-fill p-3.5 text-xs">
                    <div>
                      <h3 className="mb-2 font-semibold text-label-2">
                        {t('logs.attempts')}（{log.attempts.length}）
                      </h3>
                      {log.attempts.length === 0 ? (
                        <p className="text-label-2">{t('common.none')}</p>
                      ) : (
                        <ol>
                          {log.attempts.map((attempt, index) => (
                            <AttemptItem
                              key={index}
                              attempt={attempt}
                              index={index}
                              vendorName={vendorName}
                            />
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
                ) : null}
              </li>
            );
          })}
        </ul>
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
