import { useMemo, useState, type ReactNode } from 'react';
import { BarChart3, RefreshCw } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { DonutChart } from '@/components/charts/DonutChart';
import { HorizontalBarChart, type HorizontalBarItem } from '@/components/charts/HorizontalBarChart';
import { StackedBarChart, type StackedPoint, type StackedSeries } from '@/components/charts/StackedBarChart';
import { Button } from '@/components/ui/Button';
import { Card, CardDescription, CardTitle } from '@/components/ui/Card';
import { Notice } from '@/components/ui/Notice';
import { Segmented } from '@/components/ui/Segmented';
import { t } from '@/i18n/zh';
import {
  formatCompact,
  formatDuration,
  formatNumber,
  formatPercent,
} from '@/lib/format';
import {
  FAILURE_CLASS_LABEL,
  protocolLabel,
  type FailureClass,
  type Protocol,
  type StatsBreakdown,
  type StatsRange,
  type Vendor,
} from '@/lib/types';
import {
  errorMessage,
  useStatsQuery,
  useVendorsQuery,
} from '@/state/queries';

const EMPTY_VENDORS: Vendor[] = [];

const chart = (index: number) => `var(--ar-chart-${index})`;
const STATUS_COLORS = { ok: chart(2), failed: chart(4), cancelled: chart(3) };
const TOKEN_COLORS = {
  input: chart(1),
  output: chart(2),
  cache_read: chart(5),
  cache_write: chart(3),
  reasoning: chart(6),
};
const PROTOCOL_COLORS: Record<Protocol, string> = {
  messages: chart(1),
  responses: chart(7),
  chat_completions: chart(6),
};
const FAILURE_COLORS: Record<FailureClass, string> = {
  credential: chart(4),
  quota: chart(3),
  model_unavailable: chart(8),
  rate_limit: chart(5),
  transient: chart(1),
  region_blocked: chart(7),
  request_fault: chart(6),
  unknown: 'var(--ar-chart-muted)',
};

function MetricCell({
  id,
  label,
  value,
  hint,
}: {
  id: string;
  label: string;
  value: string;
  hint: string;
}) {
  return (
    <div data-testid={`metric-${id}`} className="material-panel px-4 py-3.5">
      <p className="text-xs text-label-2">{label}</p>
      <p className="mt-1 break-all text-2xl font-semibold tabular-nums leading-tight text-label">{value}</p>
      <p className="mt-1 text-xs leading-relaxed text-label-2">{hint}</p>
    </div>
  );
}

function ChartPanel({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children: ReactNode;
}) {
  return (
    <Card className="p-4">
      <CardTitle>{title}</CardTitle>
      <CardDescription>{description}</CardDescription>
      <div className="mt-3">{children}</div>
    </Card>
  );
}

function breakdownItems(
  rows: StatsBreakdown[],
  labelOf: (key: string) => string,
  otherColor: string,
): HorizontalBarItem[] {
  return rows
    .map((row) => {
      const total = row.input_tokens + row.output_tokens;
      const detail = `${t('stats.requestsUnit', { count: formatNumber(row.requests) })} · ${t('stats.switchesUnit', { count: formatNumber(row.failovers) })}`;
      return {
        id: row.key || '__unmatched__',
        label: labelOf(row.key),
        value: total,
        valueLabel: `${formatCompact(total)} tokens`,
        detail,
        color: otherColor,
        tooltip: `${labelOf(row.key)}\n${t('stats.input')}：${formatNumber(row.input_tokens)}\n${t('stats.output')}：${formatNumber(row.output_tokens)}\n${detail}`,
        segments: [
          { key: 'input', label: t('stats.input'), value: row.input_tokens, color: TOKEN_COLORS.input },
          { key: 'output', label: t('stats.output'), value: row.output_tokens, color: TOKEN_COLORS.output },
        ],
      } satisfies HorizontalBarItem;
    })
    .sort((a, b) => b.value - a.value);
}

export function StatsPage() {
  const [range, setRange] = useState<StatsRange>('today');
  const statsQuery = useStatsQuery(range);
  const vendorsQuery = useVendorsQuery();
  const vendors = vendorsQuery.data ?? EMPTY_VENDORS;
  const summary = statsQuery.data;

  const vendorName = useMemo(() => {
    const map = new Map(vendors.map((vendor) => [vendor.id, vendor.name]));
    return (id: string) => map.get(id) ?? id;
  }, [vendors]);

  const statusSeries: StackedSeries[] = [
    { key: 'ok', label: t('stats.success'), color: STATUS_COLORS.ok },
    { key: 'failed', label: t('stats.failed'), color: STATUS_COLORS.failed },
    { key: 'cancelled', label: t('stats.cancelled'), color: STATUS_COLORS.cancelled },
  ];
  const tokenSeries: StackedSeries[] = [
    { key: 'input', label: t('stats.input'), color: TOKEN_COLORS.input },
    { key: 'output', label: t('stats.output'), color: TOKEN_COLORS.output },
    { key: 'cache_read', label: t('stats.cacheRead'), color: TOKEN_COLORS.cache_read },
    { key: 'cache_write', label: t('stats.cacheWrite'), color: TOKEN_COLORS.cache_write },
    { key: 'reasoning', label: t('stats.reasoning'), color: TOKEN_COLORS.reasoning },
  ];

  const requestPoints: StackedPoint[] = (summary?.timeline ?? []).map((point) => ({
    label: point.label,
    values: { ok: point.ok, failed: point.failed, cancelled: point.cancelled },
  }));
  const tokenPoints: StackedPoint[] = (summary?.timeline ?? []).map((point) => ({
    label: point.label,
    values: {
      input: point.input_tokens,
      output: point.output_tokens,
      cache_read: point.cache_read_tokens,
      cache_write: point.cache_write_tokens,
      reasoning: point.reasoning_tokens,
    },
  }));

  const vendorItems = breakdownItems(
    summary?.by_vendor ?? [],
    (key) => (key === '' ? t('stats.unknownVendor') : vendorName(key)),
    TOKEN_COLORS.input,
  );
  const modelItems = breakdownItems(summary?.by_model ?? [], (key) => key, TOKEN_COLORS.output);
  const failureItems: HorizontalBarItem[] = (summary?.failures ?? []).map((failure) => {
    const label = FAILURE_CLASS_LABEL[failure.class] ?? failure.class;
    return {
      id: failure.class,
      label,
      value: failure.count,
      valueLabel: `${formatNumber(failure.count)} 次`,
      color: FAILURE_COLORS[failure.class] ?? 'var(--ar-chart-muted)',
      tooltip: `${label}：${formatNumber(failure.count)} 次`,
    };
  });
  const protocolItems = (summary?.by_protocol ?? [])
    .filter((item) => item.requests > 0)
    .map((item) => ({
      key: item.protocol,
      label: protocolLabel(item.protocol),
      value: item.requests,
      color: PROTOCOL_COLORS[item.protocol],
    }));

  const unit = range === 'today' ? t('stats.unitHour') : t('stats.unitDay');
  const isEmpty = summary !== undefined && summary.requests === 0;

  return (
    <div>
      <PageHeader
        subtitle={t('stats.subtitle')}
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <Segmented
              ariaLabel="统计范围"
              value={range}
              onChange={setRange}
              options={[
                { value: 'today', label: t('stats.rangeToday') },
                { value: '7d', label: t('stats.range7d') },
              ]}
            />
            <Button
              variant="secondary"
              size="sm"
              loading={statsQuery.isFetching}
              onClick={() => void statsQuery.refetch()}
            >
              <RefreshCw aria-hidden />
              {statsQuery.isFetching ? t('stats.refreshing') : t('stats.refresh')}
            </Button>
          </div>
        }
      />

      {statsQuery.isError ? (
        <Notice tone="danger" role="alert" className="mb-4">
          {t('stats.errorTitle')}：{errorMessage(statsQuery.error)}
        </Notice>
      ) : null}

      {!summary && statsQuery.isLoading ? (
        <p className="text-sm text-label-2">{t('stats.loading')}</p>
      ) : null}

      {isEmpty ? (
        <Card className="flex flex-col items-center justify-center px-6 py-14 text-center" data-testid="stats-empty">
          <div className="flex size-12 items-center justify-center rounded-full bg-fill">
            <BarChart3 className="size-6 text-label-3" aria-hidden />
          </div>
          <p className="mt-3 text-sm font-medium text-label">{t('stats.empty')}</p>
          <p className="mt-1 text-xs text-label-2">{t('stats.emptyHint')}</p>
          <p className="mt-4 text-xs text-label-2">{t('stats.note')}</p>
        </Card>
      ) : null}

      {summary && !isEmpty ? (
        <div className="space-y-5">
          <div className="overflow-hidden rounded-panel border border-separator bg-separator">
            <div className="grid grid-cols-2 gap-px md:grid-cols-3 xl:grid-cols-6">
              <MetricCell
                id="requests"
                label={t('stats.totalRequests')}
                value={formatNumber(summary.requests)}
                hint={t('stats.hintRequests', {
                  ok: formatNumber(summary.ok),
                  failed: formatNumber(summary.failed),
                  cancelled: formatNumber(summary.cancelled),
                })}
              />
              <MetricCell
                id="success-rate"
                label={t('stats.successRate')}
                value={formatPercent(summary.ok, summary.requests)}
                hint={t('stats.hintSuccessRate')}
              />
              <MetricCell
                id="failovers"
                label={t('stats.failovers')}
                value={formatNumber(summary.failovers)}
                hint={t('stats.hintFailovers')}
              />
              <MetricCell
                id="input-tokens"
                label={t('stats.inputTokens')}
                value={formatNumber(summary.input_tokens)}
                hint={t('stats.hintInput', { value: formatNumber(summary.cache_read_tokens) })}
              />
              <MetricCell
                id="output-tokens"
                label={t('stats.outputTokens')}
                value={formatNumber(summary.output_tokens)}
                hint={t('stats.hintOutput', { value: formatNumber(summary.reasoning_tokens) })}
              />
              <MetricCell
                id="avg-latency"
                label={t('stats.avgLatency')}
                value={summary.avg_total_ms === null ? '—' : formatDuration(summary.avg_total_ms)}
                hint={t('stats.hintLatency', {
                  value:
                    summary.avg_first_byte_ms === null ? '—' : formatDuration(summary.avg_first_byte_ms),
                })}
              />
            </div>
          </div>

          <ChartPanel title={t('stats.requestsTrend')} description={t('stats.requestsTrendDesc', { unit })}>
            <StackedBarChart
              testId="chart-requests"
              points={requestPoints}
              series={statusSeries}
              ariaLabel={`${t('stats.requestsTrend')}（${unit}）`}
            />
          </ChartPanel>

          <ChartPanel title={t('stats.tokensTrend')} description={t('stats.tokensTrendDesc', { unit })}>
            <StackedBarChart
              testId="chart-tokens"
              points={tokenPoints}
              series={tokenSeries}
              ariaLabel={`${t('stats.tokensTrend')}（${unit}）`}
            />
          </ChartPanel>

          <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
            <ChartPanel title={t('stats.vendorRanking')} description={t('stats.vendorRankingDesc')}>
              <HorizontalBarChart
                testId="chart-vendors"
                items={vendorItems}
                ariaLabel={t('stats.vendorRanking')}
                emptyText={t('stats.empty')}
              />
            </ChartPanel>

            <ChartPanel title={t('stats.modelRanking')} description={t('stats.modelRankingDesc')}>
              <HorizontalBarChart
                testId="chart-models"
                items={modelItems}
                ariaLabel={t('stats.modelRanking')}
                emptyText={t('stats.empty')}
              />
            </ChartPanel>

            <ChartPanel title={t('stats.failuresTitle')} description={t('stats.failuresDesc')}>
              <HorizontalBarChart
                testId="chart-failures"
                items={failureItems}
                ariaLabel={t('stats.failuresTitle')}
                emptyText={t('stats.noFailures')}
              />
            </ChartPanel>

            <ChartPanel title={t('stats.protocolTitle')} description={t('stats.protocolDesc')}>
              <DonutChart
                testId="chart-protocols"
                items={protocolItems}
                ariaLabel={t('stats.protocolTitle')}
                emptyText={t('stats.empty')}
                centerLabel={t('stats.centerRequests')}
              />
            </ChartPanel>
          </div>

          <p className="text-xs text-label-2">{t('stats.note')}</p>
        </div>
      ) : null}
    </div>
  );
}
