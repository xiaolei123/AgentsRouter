import {
  Children,
  isValidElement,
  type ElementRef,
  forwardRef,
  type ComponentPropsWithoutRef,
  type ReactNode,
} from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { X } from 'lucide-react';
import { cn, focusRing } from '@/lib/cn';
import { Button } from './Button';

export const Dialog = DialogPrimitive.Root;
export const DialogTrigger = DialogPrimitive.Trigger;
export const DialogClose = DialogPrimitive.Close;

const dialogSizes = {
  sm: 'w-[min(92vw,560px)]',
  md: 'w-[min(94vw,640px)]',
  lg: 'w-[min(94vw,700px)]',
} as const;

export type DialogSize = keyof typeof dialogSizes;

export interface DialogContentProps extends ComponentPropsWithoutRef<typeof DialogPrimitive.Content> {
  /** 弹窗宽度档位：确认 / 简单表单 sm，别名等多字段编辑 md，完整表单 lg。 */
  size?: DialogSize;
}

export const DialogContent = forwardRef<ElementRef<typeof DialogPrimitive.Content>, DialogContentProps>(
  ({ className, children, size = 'sm', ...props }, ref) => {
    // 内容区单独滚动，底部操作栏固定在滚动区之外，避免内容从操作栏下方透出。
    const items = Children.toArray(children);
    const footer = items.find((child) => isValidElement(child) && child.type === DialogFooter);
    const body = footer ? items.filter((child) => child !== footer) : items;

    return (
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-40 bg-black/25 backdrop-blur-[3px] data-[state=open]:animate-overlay-in" />
        <DialogPrimitive.Content
          ref={ref}
          className={cn(
            'material-sheet fixed left-1/2 top-1/2 z-50 flex max-h-[85vh] -translate-x-1/2 -translate-y-1/2 flex-col overflow-hidden rounded-sheet border border-separator p-0 text-label shadow-float outline-none data-[state=open]:animate-sheet-in',
            dialogSizes[size],
            className,
          )}
          {...props}
        >
          <div className="min-h-0 flex-1 overflow-y-auto p-5">{body}</div>
          {footer}
          <DialogPrimitive.Close
            aria-label="关闭"
            className={cn(
              'absolute right-3 top-3 flex size-7 items-center justify-center rounded-full text-label-2 transition-colors duration-150 hover:bg-fill hover:text-label',
              focusRing,
            )}
          >
            <X className="size-4" aria-hidden />
          </DialogPrimitive.Close>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    );
  },
);
DialogContent.displayName = 'DialogContent';

export interface DialogHeaderProps {
  title: string;
  description?: ReactNode;
  className?: string;
}

export function DialogHeader({ title, description, className }: DialogHeaderProps) {
  return (
    <div className={cn('mb-4 space-y-1.5 pr-8', className)}>
      <DialogPrimitive.Title className="text-lg font-semibold leading-snug text-label">{title}</DialogPrimitive.Title>
      {description ? (
        <DialogPrimitive.Description className="text-sm leading-relaxed text-label-2">
          {description}
        </DialogPrimitive.Description>
      ) : null}
    </div>
  );
}

export function DialogFooter({ children, className }: { children: ReactNode; className?: string }) {
  // 固定在内容滚动区外，保证“保存 / 取消”始终可见且不与内容重叠。
  return (
    <div
      className={cn(
        'flex shrink-0 items-center justify-end gap-2 rounded-b-sheet border-t border-separator px-5 py-3',
        className,
      )}
    >
      {children}
    </div>
  );
}

export interface ConfirmDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: ReactNode;
  confirmText?: string;
  cancelText?: string;
  destructive?: boolean;
  busy?: boolean;
  onConfirm: () => void | Promise<void>;
  children?: ReactNode;
}

/** 带确认 / 取消按钮的对话框。 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmText = '确定',
  cancelText = '取消',
  destructive = false,
  busy = false,
  onConfirm,
  children,
}: ConfirmDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader title={title} description={description} />
        {children}
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy}>
              {cancelText}
            </Button>
          </DialogClose>
          <Button variant={destructive ? 'danger' : 'primary'} loading={busy} onClick={onConfirm}>
            {confirmText}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
