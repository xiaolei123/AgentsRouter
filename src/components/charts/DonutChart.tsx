import { formatCompact, formatNumber, formatPercent } from '@/lib/format';

export interface DonutItem {
  key: string;
  label: string;
  value: number;
  color: string;
}

export interface DonutChartProps {
  items: DonutItem[];
  ariaLabel: string;
  emptyText: string;
  centerLabel: string;
  testId?: string;
}

const SIZE = 132;
const RADIUS = 46;
const STROKE = 18;
const CIRCUMFERENCE = 2 * Math.PI * RADIUS;

/** 环形图：显示分类占比，中心是总量，右侧是图例与百分比。 */
export function DonutChart({ items, ariaLabel, emptyText, centerLabel, testId }: DonutChartProps) {
  const visible = items.filter((item) => item.value > 0);
  const total = visible.reduce((sum, item) => sum + item.value, 0);
  if (total <= 0) {
    return (
      <p className="py-6 text-center text-xs text-label-2" data-testid={testId}>
        {emptyText}
      </p>
    );
  }
  let offset = 0;
  const arcs = visible.map((item) => {
    const fraction = item.value / total;
    const length = Math.max(fraction * CIRCUMFERENCE - 2, 0.5);
    const arc = { ...item, fraction, length, offset };
    offset += fraction * CIRCUMFERENCE;
    return arc;
  });

  return (
    <div role="img" aria-label={ariaLabel} data-testid={testId} className="flex flex-wrap items-center gap-5">
      <div className="text-label">
        <svg viewBox={`0 0 ${SIZE} ${SIZE}`} className="size-36 shrink-0" aria-hidden>
          <circle
            cx={SIZE / 2}
            cy={SIZE / 2}
            r={RADIUS}
            fill="none"
            stroke="currentColor"
            strokeWidth={STROKE}
            className="text-fill"
          />
          <g transform={`rotate(-90 ${SIZE / 2} ${SIZE / 2})`}>
            {arcs.map((arc) => (
              <circle
                key={arc.key}
                cx={SIZE / 2}
                cy={SIZE / 2}
                r={RADIUS}
                fill="none"
                stroke={arc.color}
                strokeWidth={STROKE}
                strokeDasharray={`${arc.length} ${CIRCUMFERENCE - arc.length}`}
                strokeDashoffset={-arc.offset}
                data-testid={testId ? `${testId}-arc-${arc.key}` : undefined}
              >
                <title>{`${arc.label}：${formatNumber(arc.value)}（${formatPercent(arc.value, total)}）`}</title>
              </circle>
            ))}
          </g>
          <text
            x={SIZE / 2}
            y={SIZE / 2 - 2}
            textAnchor="middle"
            fontSize={22}
            fontWeight={600}
            className="fill-label tabular-nums"
          >
            {formatCompact(total)}
          </text>
          <text x={SIZE / 2} y={SIZE / 2 + 16} textAnchor="middle" fontSize={11} className="fill-label-3">
            {centerLabel}
          </text>
        </svg>
      </div>
      <ul className="min-w-0 flex-1 space-y-2">
        {arcs.map((arc) => (
          <li key={arc.key} className="flex items-center justify-between gap-3 text-xs">
            <span className="flex min-w-0 items-center gap-2">
              <span className="size-2 shrink-0 rounded-full" style={{ background: arc.color }} />
              <span className="truncate text-label">{arc.label}</span>
            </span>
            <span className="shrink-0 tabular-nums text-label-2">
              {formatNumber(arc.value)} · {formatPercent(arc.value, total)}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}
