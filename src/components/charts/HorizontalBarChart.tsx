import { formatNumber } from '@/lib/format';

export interface BarSegment {
  key: string;
  label: string;
  value: number;
  color: string;
}

export interface HorizontalBarItem {
  id: string;
  label: string;
  /** 条形长度对应的数值（应为非负数）。 */
  value: number;
  /** 右侧显示的数值文本。 */
  valueLabel: string;
  /** 条形下方的补充说明。 */
  detail?: string;
  /** 不分段时的条形颜色。 */
  color?: string;
  /** 可选分段（例如输入 / 输出 token 堆叠）。 */
  segments?: BarSegment[];
  /** 条形悬停提示；默认使用 label 与 valueLabel。 */
  tooltip?: string;
}

export interface HorizontalBarChartProps {
  items: HorizontalBarItem[];
  ariaLabel: string;
  emptyText: string;
  testId?: string;
}

/** 横向条形图：适合排行（厂商、模型、失败类别），长名称自动截断。 */
export function HorizontalBarChart({ items, ariaLabel, emptyText, testId }: HorizontalBarChartProps) {
  const visible = items.filter((item) => item.value > 0);
  if (visible.length === 0) {
    return (
      <p className="py-6 text-center text-xs text-label-2" data-testid={testId}>
        {emptyText}
      </p>
    );
  }
  const max = Math.max(1, ...visible.map((item) => item.value));
  return (
    <div role="img" aria-label={ariaLabel} data-testid={testId} className="space-y-3">
      <ul className="space-y-3.5">
        {visible.map((item) => {
          const width = Math.max(2, (item.value / max) * 100);
          const segments = (item.segments ?? []).filter((segment) => segment.value > 0);
          const useSegments = segments.length > 0 && item.value > 0;
          return (
            <li key={item.id} data-testid={testId ? `${testId}-item-${item.id}` : undefined}>
              <div className="flex items-baseline justify-between gap-3 text-xs">
                <span className="min-w-0 truncate font-medium text-label" title={item.label}>
                  {item.label}
                </span>
                <span className="shrink-0 tabular-nums text-label-2">{item.valueLabel}</span>
              </div>
              <div
                className="mt-1.5 h-2.5 w-full overflow-hidden rounded-full bg-fill"
                title={item.tooltip ?? `${item.label}：${item.valueLabel}`}
              >
                <div
                  className="flex h-full overflow-hidden rounded-full"
                  style={{ width: `${width}%` }}
                  data-testid={testId ? `${testId}-bar-${item.id}` : undefined}
                >
                  {useSegments ? (
                    segments.map((segment) => (
                      <div
                        key={segment.key}
                        style={{
                          width: `${(segment.value / item.value) * 100}%`,
                          background: segment.color,
                        }}
                        title={`${segment.label}：${formatNumber(segment.value)}`}
                      />
                    ))
                  ) : (
                    <div className="h-full w-full" style={{ background: item.color ?? 'var(--ar-chart-1)' }} />
                  )}
                </div>
              </div>
              {item.detail ? <p className="mt-1 text-xs text-label-2">{item.detail}</p> : null}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
