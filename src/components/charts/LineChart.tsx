import { useState, type MouseEvent } from 'react';
import { PERCENT_AXIS, niceAxis, type AxisScale } from '@/components/charts/axis';

export interface LineSeries {
  /** 系列键（上游模型名）。 */
  key: string;
  /** 图例显示名。 */
  label: string;
  /** 线与点的颜色。 */
  color: string;
  /** 与横轴一一对应的值；`null` 表示该桶没有可计算的数据（断线）。 */
  values: Array<number | null>;
}

/** 横轴上的一个标签。 */
export interface LineTick {
  /** 标签所在的桶序号。 */
  index: number;
  label: string;
}

export interface LineChartProps {
  /** 每个桶的起点（Unix 秒），固定横轴：今日 144 个、近 7 天 168 个。 */
  bucketStarts: number[];
  series: LineSeries[];
  /** 纵轴：`auto` 按数据取整刻度；`percent` 固定 0–100。 */
  yAxis: 'auto' | 'percent';
  /** 纵轴刻度与浮层数值的显示。 */
  formatValue: (value: number) => string;
  /** 纵轴刻度的显示（省略时与 `formatValue` 相同）；通常用不带单位的紧凑写法。 */
  formatTick?: (value: number) => string;
  /** 横轴标签。 */
  ticks: LineTick[];
  /** 悬停时该桶起止的显示，例如 `14:20–14:30`。 */
  formatBucket: (bucketStart: number) => string;
  /** 无障碍名称（读屏用）。 */
  ariaLabel: string;
  testId?: string;
  height?: number;
}

const WIDTH = 760;
const PADDING = { left: 48, right: 14, top: 14, bottom: 26 };
const POINT_RADIUS = 2.5;

/** 一段连续（中间没有 `null`）的点：`[桶序号, 值]`。 */
type Segment = Array<[number, number]>;

/** 把一串带 `null` 的值切成若干段连续子路径。 */
function segments(values: Array<number | null>): Segment[] {
  const result: Segment[] = [];
  let current: Segment = [];
  values.forEach((value, index) => {
    if (value === null || !Number.isFinite(value)) {
      if (current.length > 0) result.push(current);
      current = [];
      return;
    }
    current.push([index, value]);
  });
  if (current.length > 0) result.push(current);
  return result;
}

/** 百分比纵轴刻度的显示：整数加 `%`。 */
export function formatPercentValue(value: number): string {
  return `${Math.round(value)}%`;
}

/**
 * 折线图：固定横轴，每个系列一条线，`null` 处断线；
 * 鼠标移动时定位到指针所在的时间桶，显示十字线与浮层（桶起止 + 各系列的值或 `—`）。
 */
export function LineChart({
  bucketStarts,
  series,
  yAxis,
  formatValue,
  formatTick,
  ticks,
  formatBucket,
  ariaLabel,
  testId,
  height = 224,
}: LineChartProps) {
  const [hoverIndex, setHoverIndex] = useState<number | null>(null);
  const tickText = formatTick ?? formatValue;
  const { left, right, top, bottom } = PADDING;
  const plotWidth = WIDTH - left - right;
  const plotHeight = height - top - bottom;
  const count = Math.max(1, bucketStarts.length);
  const slot = plotWidth / count;

  const rawMax = Math.max(
    0,
    ...series.flatMap((item) => item.values.filter((value): value is number => value !== null)),
  );
  const axis: AxisScale = yAxis === 'percent' ? PERCENT_AXIS : niceAxis(rawMax);

  const xOf = (index: number) => left + slot * (index + 0.5);
  const yOf = (value: number) => top + plotHeight * (1 - value / axis.max);

  const onMouseMove = (event: MouseEvent<SVGSVGElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return;
    const x = ((event.clientX - rect.left) / rect.width) * WIDTH;
    const plotX = Math.min(Math.max(x - left, 0), plotWidth - 1e-6);
    setHoverIndex(Math.min(count - 1, Math.floor(plotX / slot)));
  };

  const activeIndex = hoverIndex !== null && hoverIndex < bucketStarts.length ? hoverIndex : null;
  const activeStart = activeIndex === null ? 0 : (bucketStarts[activeIndex] ?? 0);
  const activeX = activeIndex === null ? 0 : xOf(activeIndex);
  // 浮层跟随十字线；指针在右半边时翻到左侧，避免溢出图表。
  const tooltipFlips = activeIndex !== null && activeIndex >= count / 2;
  const valueAt = (item: LineSeries, index: number): number | null => {
    const value = item.values[index];
    return value === undefined || value === null || !Number.isFinite(value) ? null : value;
  };

  return (
    <div data-testid={testId} className="relative">
      <ul className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-label-2" aria-hidden>
        {series.map((item) => (
          <li key={item.key} className="flex items-center gap-1.5">
            <span className="size-2 rounded-full" style={{ background: item.color }} />
            {item.label}
          </li>
        ))}
      </ul>
      <svg
        role="img"
        aria-label={ariaLabel}
        viewBox={`0 0 ${WIDTH} ${height}`}
        className="h-auto w-full select-none"
        data-testid={testId ? `${testId}-svg` : undefined}
        onMouseMove={onMouseMove}
        onMouseLeave={() => setHoverIndex(null)}
      >
        {axis.ticks.map((tick) => {
          const y = yOf(tick);
          return (
            <g key={tick}>
              <line
                x1={left}
                x2={WIDTH - right}
                y1={y}
                y2={y}
                stroke="currentColor"
                strokeWidth={1}
                strokeDasharray={tick === 0 ? undefined : '3 3'}
                className="text-separator"
              />
              <text
                x={left - 8}
                y={y + 3}
                textAnchor="end"
                fontSize={11}
                className="fill-label-3 tabular-nums"
              >
                {tickText(tick)}
              </text>
            </g>
          );
        })}

        {ticks.map((tick) => (
          <text
            key={tick.index}
            x={xOf(tick.index)}
            y={height - 8}
            textAnchor="middle"
            fontSize={11}
            className="fill-label-3 tabular-nums"
          >
            {tick.label}
          </text>
        ))}

        {series.map((item) => (
          <g key={item.key} data-testid={testId ? `${testId}-series-${item.key}` : undefined}>
            {segments(item.values).map((part, partIndex) => {
              const [only] = part;
              return part.length === 1 && only ? (
                <circle
                  key={partIndex}
                  cx={xOf(only[0])}
                  cy={yOf(only[1])}
                  r={POINT_RADIUS}
                  fill={item.color}
                  data-testid={testId ? `${testId}-point-${item.key}-${only[0]}` : undefined}
                />
              ) : (
                <path
                  key={partIndex}
                  d={part
                    .map(
                      ([index, value], pointIndex) =>
                        `${pointIndex === 0 ? 'M' : 'L'}${xOf(index)},${yOf(value)}`,
                    )
                    .join(' ')}
                  fill="none"
                  stroke={item.color}
                  strokeWidth={1.75}
                  strokeLinejoin="round"
                  strokeLinecap="round"
                  vectorEffect="non-scaling-stroke"
                />
              );
            })}
          </g>
        ))}

        {activeIndex !== null ? (
          <g data-testid={testId ? `${testId}-crosshair` : undefined}>
            <line
              x1={activeX}
              x2={activeX}
              y1={top}
              y2={top + plotHeight}
              stroke="currentColor"
              strokeWidth={1}
              strokeDasharray="3 3"
              className="text-label-3"
            />
            {series.map((item) => {
              const value = valueAt(item, activeIndex);
              if (value === null) return null;
              return (
                <circle
                  key={item.key}
                  cx={activeX}
                  cy={yOf(value)}
                  r={3.5}
                  fill={item.color}
                  stroke="var(--ar-panel)"
                  strokeWidth={1.5}
                />
              );
            })}
          </g>
        ) : null}
      </svg>

      {activeIndex !== null ? (
        <div
          role="tooltip"
          data-testid={testId ? `${testId}-tooltip` : undefined}
          className="material-float pointer-events-none absolute top-0 z-10 min-w-[10rem] rounded-[10px] border border-separator px-3 py-2 text-xs text-label shadow-float"
          style={{
            left: `${(activeX / WIDTH) * 100}%`,
            transform: tooltipFlips ? 'translateX(calc(-100% - 10px))' : 'translateX(10px)',
          }}
        >
          <p className="tabular-nums text-label-2">{formatBucket(activeStart)}</p>
          <ul className="mt-1 space-y-0.5">
            {series.map((item) => {
              const value = valueAt(item, activeIndex);
              return (
                <li key={item.key} className="flex items-center justify-between gap-4">
                  <span className="flex min-w-0 items-center gap-1.5">
                    <span
                      className="size-2 shrink-0 rounded-full"
                      style={{ background: item.color }}
                    />
                    <span className="truncate">{item.label}</span>
                  </span>
                  <span className="tabular-nums text-label">
                    {value === null ? '—' : formatValue(value)}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
