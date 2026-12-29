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

interface UserAgentDataLike {
  platform?: string;
  getHighEntropyValues?: (hints: string[]) => Promise<{ platformVersion?: string }>;
}

/** 是否为 Windows 11（Chromium 在 Win11 上报告的 platformVersion 主版本 ≥ 13）。 */
async function isWindows11(): Promise<boolean> {
  const uaData = (navigator as Navigator & { userAgentData?: UserAgentDataLike }).userAgentData;
  if (!uaData || uaData.platform !== 'Windows' || !uaData.getHighEntropyValues) return false;
  try {
    const values = await uaData.getHighEntropyValues(['platformVersion']);
    const major = Number.parseInt(values.platformVersion ?? '0', 10);
    return Number.isFinite(major) && major >= 13;
  } catch {
    return false;
  }
}

/** 是否为 macOS（桌面外壳里即 WKWebView 环境）。 */
export function isMacOS(): boolean {
  return navigator.userAgent.includes('Mac');
}

/** 原生窗口毛玻璃效果种类。 */
type NativeGlassEffect = 'acrylic' | 'underWindowBackground';

/**
 * 启用/切换系统级窗口毛玻璃（Windows 11 Acrylic / macOS 窗口后方模糊）。
 *
 * 返回 true 表示已成功应用原生材质，调用方应给 <html> 加上 `native-glass`，
 * 让页面底层透明、真正透出并模糊窗口后面的画面；Windows 10、Linux 或调用
 * 失败时返回 false，界面继续使用不透明的 CSS 毛玻璃降级方案。
 *
 * followSystem 为 true 时窗口主题交还给系统；否则按用户选择的浅色 / 深色
 * 设置窗口主题，让原生材质背景跟随应用内主题。
 */
export async function enableNativeGlass(theme: 'light' | 'dark', followSystem = false): Promise<boolean> {
  if (!runningInShell()) return false;
  const windows11 = await isWindows11();
  const effect: NativeGlassEffect | null = windows11
    ? 'acrylic'
    : isMacOS()
      ? 'underWindowBackground'
      : null;
  if (!effect) return false;
  const win = await currentWindow();
  if (!win) return false;
  try {
    const { Effect } = await import('@tauri-apps/api/window');
    try {
      await win.setTheme(followSystem ? null : theme);
    } catch {
      // 无法切换窗口主题时忽略，仍尝试应用原生材质。
    }
    await win.setEffects({
      effects: [effect === 'acrylic' ? Effect.Acrylic : Effect.UnderWindowBackground],
    });
    return true;
  } catch {
    return false;
  }
}
