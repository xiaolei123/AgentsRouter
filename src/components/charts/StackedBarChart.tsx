import { formatCompact, formatNumber } from '@/lib/format';

export interface StackedSeries {
  key: string;
  label: string;
  color: string;
}

export interface StackedPoint {
  /** 横轴标签，例如 `14:00` 或 `12-26`。 */
  label: string;
  /** 各系列的数值（缺失按 0 处理）。 */
  values: Record<string, number>;
}

export interface StackedBarChartProps {
  points: StackedPoint[];
  series: StackedSeries[];
  /** 无障碍名称（读屏用）。 */
  ariaLabel: string;
  testId?: string;
  height?: number;
}

/** 选一个"整"的纵轴：4 个等分刻度，步长取 1 / 2 / 5 × 10^n，刻度保持整数。 */
function niceAxis(rawMax: number): { max: number; ticks: number[] } {
  if (rawMax <= 4) {
    return { max: 4, ticks: [0, 1, 2, 3, 4] };
  }
  const rawStep = rawMax / 4;
  const magnitude = 10 ** Math.floor(Math.log10(rawStep));
  const normalized = rawStep / magnitude;
  const factor = normalized <= 1 ? 1 : normalized <= 2 ? 2 : normalized <= 5 ? 5 : 10;
  const step = factor * magnitude;
  return { max: step * 4, ticks: [0, step, step * 2, step * 3, step * 4] };
}

const WIDTH = 760;
const WIDGET_PADDING = { left: 48, right: 14, top: 14, bottom: 26 };

/** 堆叠柱状图：一个横轴点一根柱子，按系列分段堆叠，悬停显示明细。 */
export function StackedBarChart({ points, series, ariaLabel, testId, height = 224 }: StackedBarChartProps) {
  const { left, right, top, bottom } = WIDGET_PADDING;
  const plotWidth = WIDTH - left - right;
  const plotHeight = height - top - bottom;
  const totals = points.map((point) =>
    series.reduce((sum, item) => sum + Math.max(0, point.values[item.key] ?? 0), 0),
  );
  const axis = niceAxis(Math.max(1, ...totals));
  const maxTotal = axis.max;
  const slot = plotWidth / Math.max(1, points.length);
  const barWidth = Math.min(32, Math.max(4, slot * 0.56));
  const labelStep = points.length <= 12 ? 1 : Math.ceil(points.length / 12);

  return (
    <div data-testid={testId}>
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
      >
        {axis.ticks.map((tick) => {
          const y = top + plotHeight * (1 - tick / maxTotal);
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
                {formatCompact(tick)}
              </text>
            </g>
          );
        })}

        {points.map((point, index) => {
          const center = left + slot * (index + 0.5);
          const x = center - barWidth / 2;
          let cursor = top + plotHeight;
          const pieces = series
            .map((item) => ({ ...item, value: Math.max(0, point.values[item.key] ?? 0) }))
            .filter((item) => item.value > 0);
          return (
            <g key={`${point.label}-${index}`} data-testid={testId ? `${testId}-bar-${index}` : undefined}>
              <title>{`${point.label}\n${pieces
                .map((piece) => `${piece.label}：${formatNumber(piece.value)}`)
                .join('\n') || '无数据'}`}</title>
              {pieces.map((piece) => {
                const segmentHeight = (piece.value / maxTotal) * plotHeight;
                cursor -= segmentHeight;
                return (
                  <rect
                    key={piece.key}
                    x={x}
                    y={cursor}
                    width={barWidth}
                    height={Math.max(segmentHeight, 0.5)}
                    fill={piece.color}
                    rx={2.5}
                  />
                );
              })}
              {index % labelStep === 0 ? (
                <text
                  x={center}
                  y={height - 8}
                  textAnchor="middle"
                  fontSize={11}
                  className="fill-label-3 tabular-nums"
                >
                  {point.label}
                </text>
              ) : null}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
