import { forwardRef, type SelectHTMLAttributes } from 'react';
import { cn, focusRing } from '@/lib/cn';

export interface NativeSelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  invalid?: boolean;
}

/** 原生下拉选择：样式与 Input 一致，键盘与表单行为由浏览器保证。 */
export const NativeSelect = forwardRef<HTMLSelectElement, NativeSelectProps>(
  ({ className, invalid, children, ...props }, ref) => (
    <select
      ref={ref}
      className={cn(
        'native-select-arrow h-8 w-full appearance-none rounded-control border material-control pl-2.5 pr-8 text-sm text-label outline-none',
        'transition-[border-color,box-shadow,background-color,color] duration-150 ease-fluid disabled:cursor-not-allowed disabled:opacity-50',
        invalid
          ? 'border-danger hover:border-danger focus:border-danger focus:ring-danger/25'
          : 'border-separator hover:border-separator-strong focus:border-accent focus:ring-accent/30',
        'focus:ring-[3px]',
        focusRing,
        className,
      )}
      {...props}
    >
      {children}
    </select>
  ),
);
NativeSelect.displayName = 'NativeSelect';
