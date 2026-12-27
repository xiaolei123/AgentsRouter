/**
 * 桌面窗口操作封装。
 *
 * 动态导入 `@tauri-apps/api/window`，在浏览器预览与 Vitest/jsdom 下安全降级：
 * 不在桌面外壳里时所有操作静默为空操作，不会让界面崩溃。
 */
import type { Window } from '@tauri-apps/api/window';
import { runningInShell } from './shell';

async function currentWindow(): Promise<Window | null> {
  if (!runningInShell()) return null;
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    return getCurrentWindow();
  } catch {
    return null;
  }
}

async function safely(action: (win: Window) => Promise<unknown>): Promise<void> {
  const win = await currentWindow();
  if (!win) return;
  try {
    await action(win);
  } catch {
    // 浏览器预览、窗口已销毁或权限不足时忽略，不影响界面使用。
  }
}

/** 最小化主窗口。 */
export async function minimizeWindow(): Promise<void> {
  await safely((win) => win.minimize());
}

/** 在最大化与还原之间切换主窗口。 */
export async function toggleMaximizeWindow(): Promise<void> {
  await safely((win) => win.toggleMaximize());
}

/** 关闭主窗口（由外壳的 CloseRequested 拦截并隐藏到托盘）。 */
export async function closeWindow(): Promise<void> {
  await safely((win) => win.close());
}

/** 当前窗口是否处于最大化状态。 */
export async function isWindowMaximized(): Promise<boolean> {
  const win = await currentWindow();
  if (!win) return false;
  try {
    return await win.isMaximized();
  } catch {
    return false;
  }
}

/** 监听窗口尺寸变化；返回取消监听函数（环境不支持时返回空函数）。 */
export async function onWindowResized(handler: () => void): Promise<() => void> {
  const win = await currentWindow();
  if (!win) return () => {};
  try {
    const unlisten = await win.onResized(() => handler());
    return typeof unlisten === 'function' ? unlisten : () => {};
  } catch {
    return () => {};
  }
}
