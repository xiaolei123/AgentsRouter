import { cva, type VariantProps } from 'class-variance-authority';
import { forwardRef, type HTMLAttributes } from 'react';
import { cn } from '@/lib/cn';

const badgeVariants = cva(
  'inline-flex items-center gap-1 whitespace-nowrap rounded-full border px-2 py-0.5 text-xs font-medium leading-[1.35]',
  {
    variants: {
      tone: {
        neutral: 'border-separator bg-fill text-label-2',
        success: 'border-success/25 bg-success-soft text-success',
        warning: 'border-warning/25 bg-warning-soft text-warning',
        danger: 'border-danger/25 bg-danger-soft text-danger',
        info: 'border-accent/25 bg-accent-soft text-link',
      },
    },
    defaultVariants: { tone: 'neutral' },
  },
);

const badgeDotClass = {
  neutral: 'bg-label-3',
  success: 'bg-success-fill',
  warning: 'bg-warning-fill',
  danger: 'bg-danger-fill',
  info: 'bg-accent',
} as const;

export interface BadgeProps extends HTMLAttributes<HTMLSpanElement>, VariantProps<typeof badgeVariants> {
  /** 在文字前显示一个语义状态圆点。 */
  dot?: boolean;
}

export const Badge = forwardRef<HTMLSpanElement, BadgeProps>(({ className, tone, dot, children, ...props }, ref) => (
  <span ref={ref} className={cn(badgeVariants({ tone }), className)} {...props}>
    {dot ? <span className={cn('size-1.5 shrink-0 rounded-full', badgeDotClass[tone ?? 'neutral'])} aria-hidden /> : null}
    {children}
  </span>
));
Badge.displayName = 'Badge';

const cardVariants = cva('text-label', {
  variants: {
    variant: {
      /** 标准分组面板：发丝边 + 面板底，无宽阴影。 */
      panel: 'rounded-panel border border-separator bg-panel',
      /** 面板内部凹槽：填充底、无边框。 */
      inset: 'rounded-[10px] bg-fill',
      plain: 'bg-transparent',
    },
    padded: {
      true: 'p-4',
      false: '',
    },
  },
  defaultVariants: { variant: 'panel', padded: true },
});

export interface CardProps extends HTMLAttributes<HTMLDivElement>, VariantProps<typeof cardVariants> {
  padded?: boolean;
}

export const Card = forwardRef<HTMLDivElement, CardProps>(
  ({ className, padded = true, variant, ...props }, ref) => (
    <div ref={ref} className={cn(cardVariants({ variant, padded }), className)} {...props} />
  ),
);
Card.displayName = 'Card';

export function CardTitle({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return <h3 className={cn('text-sm font-semibold text-label', className)} {...props} />;
}

export function CardDescription({ className, ...props }: HTMLAttributes<HTMLParagraphElement>) {
  return <p className={cn('mt-0.5 text-xs leading-relaxed text-label-2', className)} {...props} />;
}
