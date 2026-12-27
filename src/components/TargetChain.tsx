import { cn } from '@/lib/cn';

export interface TargetChainItem {
  key: string;
  vendorName: string;
  model?: string;
  protocol?: string;
  /** 有值时显示健康状态点；undefined 表示不适用（例如别名目标）。 */
  healthy?: boolean;
  /** 健康 / 异常的文字说明，用于 title、aria-label 与异常时的可见文字。 */
  statusLabel?: string;
}

export interface TargetChainProps {
  items: TargetChainItem[];
  className?: string;
}

/**
 * 路由链：按尝试顺序展示目标胶囊（健康点 + 厂商 + 上游模型 + 协议）。
 * 目标之间用箭头连接；异常目标使用警示色并带可见文字，不只用颜色表达。
 */
export function TargetChain({ items, className }: TargetChainProps) {
  return (
    <ol className={cn('flex flex-wrap items-center gap-x-1.5 gap-y-1.5 text-xs', className)}>
      {items.map((item, index) => {
        const unhealthy = item.healthy === false;
        return (
          <li key={item.key} className="flex min-w-0 items-center gap-1.5">
            {index > 0 ? (
              <span className="shrink-0 text-label-3" aria-hidden>
                →
              </span>
            ) : null}
            <span
              className={cn(
                'inline-flex min-w-0 max-w-full flex-wrap items-center gap-x-1.5 gap-y-0.5 rounded-[8px] border px-2 py-1',
                unhealthy ? 'border-warning/30 bg-warning-soft' : 'material-control border-separator',
              )}
            >
              {item.healthy !== undefined ? (
                <span
                  role="img"
                  aria-label={item.statusLabel}
                  title={item.statusLabel}
                  className={cn(
                    'size-1.5 shrink-0 rounded-full',
                    item.healthy ? 'bg-success-fill' : 'bg-warning-fill',
                  )}
                />
              ) : null}
              <span className="font-medium text-label">{item.vendorName}</span>
              {item.model ? <span className="font-mono text-label-2">{item.model}</span> : null}
              {item.protocol ? <span className="text-label-2">{item.protocol}</span> : null}
              {unhealthy && item.statusLabel ? (
                <span className="font-medium text-warning">{item.statusLabel}</span>
              ) : null}
            </span>
          </li>
        );
      })}
    </ol>
  );
}
