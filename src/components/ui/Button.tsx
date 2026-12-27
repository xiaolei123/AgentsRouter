import { cva, type VariantProps } from 'class-variance-authority';
import { Loader2 } from 'lucide-react';
import { forwardRef, type ButtonHTMLAttributes } from 'react';
import { cn, focusRing } from '@/lib/cn';

const buttonVariants = cva(
  cn(
    'inline-flex shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-control text-sm font-medium outline-none',
    'transition-[transform,background-color,border-color,color,box-shadow] duration-150 ease-fluid',
    'active:scale-[0.97] active:duration-100',
    'disabled:pointer-events-none disabled:opacity-50',
    '[&_svg]:size-4 [&_svg]:shrink-0',
    focusRing,
  ),
  {
    variants: {
      variant: {
        primary:
          'bg-accent-solid text-white shadow-[inset_0_1px_0_rgba(255,255,255,0.18),var(--ar-shadow-control)] hover:bg-accent-solid-hover',
        secondary:
          'border border-separator material-control text-label shadow-control hover:border-separator-strong hover:bg-fill/60',
        ghost: 'text-label hover:bg-fill',
        danger: 'border border-danger/25 material-control text-danger hover:bg-danger-soft',
        link: 'text-link underline-offset-4 hover:underline',
      },
      size: {
        sm: 'h-7 px-2.5 text-xs [&_svg]:size-3.5',
        md: 'h-8 px-3',
        lg: 'h-9 px-4',
        icon: 'size-8',
      },
    },
    defaultVariants: { variant: 'secondary', size: 'md' },
  },
);

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement>, VariantProps<typeof buttonVariants> {
  /** 进行中：禁用并显示转圈。 */
  loading?: boolean;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, type = 'button', loading = false, disabled, children, ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      className={cn(buttonVariants({ variant, size }), className)}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      {...props}
    >
      {loading ? <Loader2 className="animate-spin" aria-hidden /> : null}
      {children}
    </button>
  ),
);
Button.displayName = 'Button';

export { buttonVariants };
