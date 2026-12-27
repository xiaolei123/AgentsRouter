import type { HTMLAttributes, ReactNode } from 'react';
import { AlertTriangle, CheckCircle2, Info, ShieldAlert } from 'lucide-react';
import { cn } from '@/lib/cn';

export type NoticeTone = 'info' | 'success' | 'warning' | 'danger';

const toneClass: Record<NoticeTone, string> = {
  info: 'border-accent/25 bg-accent-soft text-label',
  success: 'border-success/25 bg-success-soft text-label',
  warning: 'border-warning/30 bg-warning-soft text-label',
  danger: 'border-danger/25 bg-danger-soft text-label',
};

const toneIconClass: Record<NoticeTone, string> = {
  info: 'text-link',
  success: 'text-success',
  warning: 'text-warning',
  danger: 'text-danger',
};

const toneIcon: Record<NoticeTone, typeof Info> = {
  info: Info,
  success: CheckCircle2,
  warning: AlertTriangle,
  danger: ShieldAlert,
};

export interface NoticeProps extends HTMLAttributes<HTMLDivElement> {
  tone?: NoticeTone;
  children: ReactNode;
  icon?: boolean;
}

/** 行内提示条：说明、成功、风险提示与错误。 */
export function Notice({ tone = 'info', children, icon = true, className, ...props }: NoticeProps) {
  const Icon = toneIcon[tone];
  return (
    <div
      className={cn(
        'flex items-start gap-2 rounded-[10px] border px-3 py-2 text-xs leading-relaxed',
        toneClass[tone],
        className,
      )}
      {...props}
    >
      {icon ? <Icon className={cn('mt-0.5 size-4 shrink-0', toneIconClass[tone])} aria-hidden /> : null}
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  );
}
