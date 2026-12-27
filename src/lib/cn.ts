import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';

/** 合并 Tailwind 类名，后面的同名工具类覆盖前面的。 */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

/** 全站统一的键盘焦点环（3px 系统蓝，35% 不透明度）。 */
export const focusRing = 'outline-none focus-visible:ring-[3px] focus-visible:ring-accent/35';
