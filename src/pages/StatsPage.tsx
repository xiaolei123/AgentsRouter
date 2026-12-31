import { useMemo, useState, type ReactNode } from 'react';
import { BarChart3, RefreshCw } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { DonutChart } from '@/components/charts/DonutChart';
import { HorizontalBarChart, type HorizontalBarItem } from '@/components/charts/HorizontalBarChart';
import {
  LineChart,
  formatPercentValue,
  type LineSeries,
  type LineTick,
} from '@/components/charts/LineChart';
import { StackedBarChart, type StackedPoint, type StackedSeries } from '@/components/charts/StackedBarChart';
import { Card, CardDescription, CardTitle } from '@/components/ui/Card';
import { Button } from '@/components/ui/Button';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { Segmented } from '@/components/ui/Segmented';
import { t } from '@/i18n/zh';
import {
  formatCompact,
  formatDuration,
  formatNumber,
  formatPercent,
  formatSpeed,
  formatTps,
} from '@/lib/format';
import { formatBucketRange, formatClockHM, formatDateMD } from '@/lib/time';
import {
  FAILURE_CLASS_LABEL,
  protocolLabel,
  type FailureClass,
  type ModelSeries,
  type ModelView,
  type Protocol,
  type StatsBreakdown,
  type StatsRange,
  type Vendor,
} from '@/lib/types';
import {
  errorMessage,
  useModelsQuery,
  useStatsQuery,
  useVendorsQuery,
} from '@/state/queries';

const EMPTY_VENDORS: Vendor[] = [];
const EMPTY_MODELS: ModelView[] = [];
const EMPTY_MODEL_SERIES: ModelSeries[] = [];
/** 调色板可用颜色数（`--ar-chart-1..9`）。 */
const SERIES_COLOR_COUNT = 9;

const chart = (index: number) => `var(--ar-chart-${index})`;
const STATUS_COLORS = { ok: chart(2), failed: chart(4), cancelled: chart(3) };

/** 本地日期输入框的值（YYYY-MM-DD）。 */
function dateInputValue(seconds: number): string {
  const date = new Date(seconds * 1000);
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** 本地日期（YYYY-MM-DD）当天零点的 Unix 秒；解析失败返回 null。 */
function localDateStart(value: string): number | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const date = new Date(year, month - 1, day);
  if (Number.isNaN(date.getTime())) return null;
  if (date.getFullYear() !== year || date.getMonth() !== month - 1 || date.getDate() !== day) {
    return null;
  }
  return Math.floor(date.getTime() / 1000);
}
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
      const parts = [
        t('stats.requestsUnit', { count: formatNumber(row.requests) }),
        t('stats.switchesUnit', { count: formatNumber(row.failovers) }),
      ];
      if (row.input_tokens > 0) {
        parts.push(t('stats.rankHitRate', { value: formatPercent(row.cache_read_tokens, row.input_tokens) }));
      }
      if (row.output_tokens > 0 && row.decode_ms > 0) {
        parts.push(t('stats.rankAvgSpeed', { value: formatSpeed(row.output_tokens, row.decode_ms) }));
      }
      const detail = parts.join(' · ');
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
  const today = dateInputValue(Math.floor(Date.now() / 1000));
  const [range, setRange] = useState<StatsRange>('today');
  const [startDate, setStartDate] = useState(today);
  const [endDate, setEndDate] = useState(today);
  const [dateError, setDateError] = useState<string | null>(null);
  const [vendorFilter, setVendorFilter] = useState('all');
  const [modelFilter, setModelFilter] = useState('all');
  const since = range === 'custom' ? localDateStart(startDate) : null;
  const until =
    range === 'custom'
      ? (() => {
          const end = localDateStart(endDate);
          return end === null ? null : end + 86_400;
        })()
      : null;
  const customValid =
    range !== 'custom' ||
    (since !== null && until !== null && until > since && until - since <= 366 * 86_400);
  const statsQuery = useStatsQuery(range, vendorFilter, modelFilter, since, until, customValid);
  const vendorsQuery = useVendorsQuery();
  const modelsQuery = useModelsQuery();
  const vendors = vendorsQuery.data ?? EMPTY_VENDORS;
  const models = modelsQuery.data ?? EMPTY_MODELS;
  const summary = statsQuery.data;

  const vendorName = useMemo(() => {
    const map = new Map(vendors.map((vendor) => [vendor.id, vendor.name]));
    return (id: string) => map.get(id) ?? id;
  }, [vendors]);

  const modelOptions = useMemo(() => {
    const ids = new Set<string>();
    for (const model of models) {
      if (vendorFilter !== 'all' && model.vendor_id !== vendorFilter) continue;
      ids.add(model.model_id);
    }
    return Array.from(ids).sort();
  }, [models, vendorFilter]);

  // 按模型时间线：固定横轴（今日 144 个 10 分钟桶 / 近 7 天 168 个小时桶），每个上游模型一条线。
  // 比率沿用现有口径：速度 = 输出 ÷ 生成耗时（只计符合条件的流式成功请求），命中率 = 缓存读取 ÷ 输入。
  const seriesUnit =
    (summary?.bucket_secs ?? (range === 'today' ? 600 : 3600)) === 600
      ? t('stats.seriesUnit10m')
      : t('stats.seriesUnit1h');
  const modelSeriesData = useMemo(() => {
    const bucketSecs = summary?.bucket_secs ?? (range === 'today' ? 600 : 3600);
    const since = summary?.since ?? 0;
    const count = summary ? Math.max(0, Math.round((summary.until - summary.since) / bucketSecs)) : 0;
    const bucketStarts = Array.from({ length: count }, (_, index) => since + index * bucketSecs);
    const source = summary?.model_series ?? EMPTY_MODEL_SERIES;
    const colorOf = (index: number) => chart(1 + (index % SERIES_COLOR_COUNT));
    const speedSeries: LineSeries[] = source.map((item, index) => ({
      key: item.model,
      label: item.model,
      color: colorOf(index),
      values: item.points.map((point) =>
        point.decode_ms > 0 && point.output_tokens > 0
          ? point.output_tokens / (point.decode_ms / 1000)
          : null,
      ),
    }));
    const hitSeries: LineSeries[] = source.map((item, index) => ({
      key: item.model,
      label: item.model,
      color: colorOf(index),
      values: item.points.map((point) =>
        point.input_tokens > 0 ? (point.cache_read_tokens / point.input_tokens) * 100 : null,
      ),
    }));
    // 横轴标签：今日每 2 小时一个，近 7 天每天 0 点一个（本地时间）。
    const tickEvery = bucketSecs === 600 ? 12 : 24;
    const ticks: LineTick[] = bucketStarts
      .map((bucketStart, index) => ({ bucketStart, index }))
      .filter(({ index }) => index % tickEvery === 0)
      .map(({ bucketStart, index }) => ({
        index,
        label: bucketSecs === 600 ? formatClockHM(bucketStart) : formatDateMD(bucketStart),
      }));
    return { bucketStarts, bucketSecs, speedSeries, hitSeries, ticks };
  }, [summary, range]);

  const statusSeries: StackedSeries[] = [
    { key: 'ok', label: t('stats.success'), color: STATUS_COLORS.ok },
    { key: 'failed', label: t('stats.failed'), color: STATUS_COLORS.failed },
    { key: 'cancelled', label: t('stats.cancelled'), color: STATUS_COLORS.cancelled },
  ];
  const tokenSeries: StackedSeries[] = [
    { key: 'uncached_input', label: t('stats.uncachedInput'), color: TOKEN_COLORS.input },
    { key: 'cache_read', label: t('stats.cacheRead'), color: TOKEN_COLORS.cache_read },
    { key: 'cache_write', label: t('stats.cacheWrite'), color: TOKEN_COLORS.cache_write },
    { key: 'non_reasoning_output', label: t('stats.nonReasoningOutput'), color: TOKEN_COLORS.output },
    { key: 'reasoning', label: t('stats.reasoning'), color: TOKEN_COLORS.reasoning },
  ];

  const requestPoints: StackedPoint[] = (summary?.timeline ?? []).map((point) => ({
    label: point.label,
    values: { ok: point.ok, failed: point.failed, cancelled: point.cancelled },
  }));
  const tokenPoints: StackedPoint[] = (summary?.timeline ?? []).map((point) => ({
    label: point.label,
    values: {
      uncached_input: Math.max(
        point.input_tokens - point.cache_read_tokens - point.cache_write_tokens,
        0,
      ),
      cache_read: point.cache_read_tokens,
      cache_write: point.cache_write_tokens,
      non_reasoning_output: Math.max(point.output_tokens - point.reasoning_tokens, 0),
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

  const isHourly = summary ? summary.timeline.length <= 24 : range === 'today';
  const unit = isHourly ? t('stats.unitHour') : t('stats.unitDay');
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
              onChange={(value) => {
                setDateError(null);
                setRange(value);
              }}
              options={[
                { value: 'today', label: t('stats.rangeToday') },
                { value: '7d', label: t('stats.range7d') },
                { value: 'custom', label: t('stats.rangeCustom') },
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

      <div className="mb-4 flex flex-wrap items-end gap-3">
        {range === 'custom' ? (
          <>
            <div className="w-40">
              <Field htmlFor="stats-start-date" label={t('stats.startDate')}>
                <Input
                  id="stats-start-date"
                  type="date"
                  value={startDate}
                  max={endDate}
                  onChange={(event) => {
                    setDateError(null);
                    setStartDate(event.target.value);
                  }}
                />
              </Field>
            </div>
            <div className="w-40">
              <Field htmlFor="stats-end-date" label={t('stats.endDate')}>
                <Input
                  id="stats-end-date"
                  type="date"
                  value={endDate}
                  min={startDate}
                  onChange={(event) => {
                    setDateError(null);
                    setEndDate(event.target.value);
                  }}
                />
              </Field>
            </div>
          </>
        ) : null}
        <div className="w-44">
          <Field htmlFor="stats-vendor-filter" label={t('stats.filterVendor')}>
            <NativeSelect
              id="stats-vendor-filter"
              value={vendorFilter}
              onChange={(event) => {
                setVendorFilter(event.target.value);
                setModelFilter('all');
              }}
            >
              <option value="all">{t('stats.vendorAll')}</option>
              {vendors.map((vendor) => (
                <option key={vendor.id} value={vendor.id}>
                  {vendor.name}
                </option>
              ))}
            </NativeSelect>
          </Field>
        </div>
        <div className="w-52">
          <Field htmlFor="stats-model-filter" label={t('stats.filterModel')}>
            <NativeSelect
              id="stats-model-filter"
              value={modelFilter}
              onChange={(event) => setModelFilter(event.target.value)}
            >
              <option value="all">{t('stats.modelAll')}</option>
              {modelOptions.map((id) => (
                <option key={id} value={id}>
                  {id}
                </option>
              ))}
            </NativeSelect>
          </Field>
        </div>
      </div>

      {range === 'custom' && !customValid ? (
        <Notice tone="danger" role="alert" className="mb-4" data-testid="stats-date-error">
          {t('stats.dateInvalid')}
        </Notice>
      ) : null}

      {dateError ? (
        <Notice tone="danger" role="alert" className="mb-4">
          {dateError}
        </Notice>
      ) : null}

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
            <div className="grid grid-cols-2 gap-px md:grid-cols-4">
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
                id="cache-hit-rate"
                label={t('stats.cacheHitRate')}
                value={formatPercent(summary.cache_read_tokens, summary.input_tokens)}
                hint={t('stats.hintCacheHitRate', {
                  cacheRead: formatNumber(summary.cache_read_tokens),
                  input: formatNumber(summary.input_tokens),
                })}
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
                id="avg-speed"
                label={t('stats.avgSpeed')}
                value={formatSpeed(summary.output_tokens, summary.decode_ms)}
                hint={t('stats.hintAvgSpeed')}
              />
              <MetricCell
                id="avg-latency"
                label={t('stats.avgLatency')}
                value={summary.avg_total_ms === null ? '—' : formatDuration(summary.avg_total_ms)}
                hint={t('stats.hintLatency', {
                  value:
                    summary.avg_first_token_ms === null ? '—' : formatDuration(summary.avg_first_token_ms),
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

          <ChartPanel
            title={t('stats.speedSeries')}
            description={t('stats.speedSeriesDesc', { unit: seriesUnit })}
          >
            {modelSeriesData.speedSeries.length === 0 ? (
              <p className="text-xs text-label-2">{t('stats.seriesEmpty')}</p>
            ) : (
              <LineChart
                testId="chart-speed-series"
                bucketStarts={modelSeriesData.bucketStarts}
                series={modelSeriesData.speedSeries}
                yAxis="auto"
                formatValue={formatTps}
                formatTick={formatCompact}
                ticks={modelSeriesData.ticks}
                formatBucket={(bucketStart) =>
                  formatBucketRange(bucketStart, modelSeriesData.bucketSecs)
                }
                ariaLabel={t('stats.speedSeries')}
              />
            )}
          </ChartPanel>

          <ChartPanel
            title={t('stats.hitRateSeries')}
            description={t('stats.hitRateSeriesDesc', { unit: seriesUnit })}
          >
            {modelSeriesData.hitSeries.length === 0 ? (
              <p className="text-xs text-label-2">{t('stats.seriesEmpty')}</p>
            ) : (
              <LineChart
                testId="chart-hit-series"
                bucketStarts={modelSeriesData.bucketStarts}
                series={modelSeriesData.hitSeries}
                yAxis="percent"
                formatValue={(value) => `${value.toFixed(1)}%`}
                formatTick={formatPercentValue}
                ticks={modelSeriesData.ticks}
                formatBucket={(bucketStart) =>
                  formatBucketRange(bucketStart, modelSeriesData.bucketSecs)
                }
                ariaLabel={t('stats.hitRateSeries')}
              />
            )}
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
