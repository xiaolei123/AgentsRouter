import {
  type ElementRef, forwardRef, type ComponentPropsWithoutRef, type ReactNode } from 'react';
import * as LabelPrimitive from '@radix-ui/react-label';
import { cn } from '@/lib/cn';

export const Label = forwardRef<ElementRef<typeof LabelPrimitive.Root>, ComponentPropsWithoutRef<typeof LabelPrimitive.Root>>(
  ({ className, ...props }, ref) => (
    <LabelPrimitive.Root
      ref={ref}
      className={cn('text-xs font-medium text-label-2 data-[disabled]:opacity-50', className)}
      {...props}
    />
  ),
);
Label.displayName = 'Label';

export interface FieldProps {
  /** 字段名，同时作为 `htmlFor`。 */
  htmlFor: string;
  label: ReactNode;
  /** 字段下方的说明或错误；错误优先显示。 */
  hint?: ReactNode;
  error?: string;
  /** 是否必填的视觉标记。 */
  required?: boolean;
  /** 标签右侧的附加操作。 */
  trailing?: ReactNode;
  children: ReactNode;
  className?: string;
}

/** 表单字段的外壳：标签、控件、说明与错误。 */
export function Field({ htmlFor, label, hint, error, required, trailing, children, className }: FieldProps) {
  return (
    <div className={cn('space-y-1.5', className)}>
      <div className="flex items-center justify-between gap-2">
        <Label htmlFor={htmlFor}>
          {label}
          {required ? <span className="ml-0.5 text-danger">*</span> : null}
        </Label>
        {trailing}
      </div>
      {children}
      {error ? (
        <p role="alert" className="text-xs leading-relaxed text-danger">
          {error}
        </p>
      ) : hint ? (
        <p className="text-xs leading-relaxed text-label-2">{hint}</p>
      ) : null}
    </div>
  );
}
