import type { ReactNode } from 'react';
import { cn } from '@/lib/cn';

export interface PageHeaderProps {
  /** 页面导语：一句话说明这一页能做什么。 */
  subtitle?: string;
  /** 页面级操作按钮。 */
  actions?: ReactNode;
  className?: string;
}

/**
 * 每个页签的导语行：左侧说明 + 右侧操作按钮。
 * 页面一级标题（h1）统一由顶栏 `WindowToolbar` 渲染，这里不再重复。
 */
export function PageHeader({ subtitle, actions, className }: PageHeaderProps) {
  return (
    <div className={cn('mb-5 flex flex-wrap items-start justify-between gap-3', className)}>
      {subtitle ? (
        <p className="min-w-0 flex-1 basis-64 text-sm leading-relaxed text-label-2">{subtitle}</p>
      ) : (
        <div className="flex-1" />
      )}
      {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
    </div>
  );
}
