import { forwardRef, type InputHTMLAttributes, type TextareaHTMLAttributes } from 'react';
import { cn, focusRing } from '@/lib/cn';

const fieldBase = cn(
  'w-full rounded-control border material-control text-sm text-label outline-none transition-[border-color,box-shadow,background-color,color] duration-150 ease-fluid placeholder:text-label-3 disabled:cursor-not-allowed disabled:opacity-50',
  'border-separator hover:border-separator-strong focus:border-accent focus:ring-[3px] focus:ring-accent/30',
  focusRing,
);

const invalidClass = 'border-danger hover:border-danger focus:border-danger focus:ring-danger/25';

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  /** 输入无效时显示红色边框。 */
  invalid?: boolean;
}

export const Input = forwardRef<HTMLInputElement, InputProps>(
  ({ className, invalid, ...props }, ref) => (
    <input
      ref={ref}
      className={cn(fieldBase, 'h-8 px-2.5', invalid && invalidClass, className)}
      autoComplete="off"
      spellCheck={false}
      {...props}
    />
  ),
);
Input.displayName = 'Input';

export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  invalid?: boolean;
}

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaProps>(
  ({ className, invalid, ...props }, ref) => (
    <textarea
      ref={ref}
      className={cn(fieldBase, 'min-h-20 px-3 py-2 font-mono leading-relaxed', invalid && invalidClass, className)}
      autoComplete="off"
      spellCheck={false}
      {...props}
    />
  ),
);
Textarea.displayName = 'Textarea';
