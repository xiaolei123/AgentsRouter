// 主题偏好：浅色 / 深色 / 跟随系统。偏好保存在本机 localStorage，解析结果写入 <html data-theme>。
import { useEffect, useState, useSyncExternalStore } from 'react';

export type Theme = 'light' | 'dark';
export type ThemePreference = 'system' | Theme;

const STORAGE_KEY = 'agentsrouter.theme';
const SYSTEM_QUERY = '(prefers-color-scheme: dark)';

const listeners = new Set<() => void>();
let cachedPreference: ThemePreference | null = null;

function isThemePreference(value: string | null): value is ThemePreference {
  return value === 'system' || value === 'light' || value === 'dark';
}

/** 当前系统浅色 / 深色。 */
export function systemTheme(): Theme {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return 'light';
  return window.matchMedia(SYSTEM_QUERY).matches ? 'dark' : 'light';
}

/** 读取已保存的主题偏好（默认跟随系统）。 */
export function readThemePreference(): ThemePreference {
  if (cachedPreference) return cachedPreference;
  if (typeof window === 'undefined') return 'system';
  try {
    const stored = window.localStorage.getItem(STORAGE_KEY);
    cachedPreference = isThemePreference(stored) ? stored : 'system';
  } catch {
    cachedPreference = 'system';
  }
  return cachedPreference;
}

/** 把偏好解析为实际主题。 */
export function resolveTheme(preference: ThemePreference, currentSystem: Theme = systemTheme()): Theme {
  return preference === 'system' ? currentSystem : preference;
}

function applyThemeAttribute(preference: ThemePreference): void {
  if (typeof document !== 'undefined') {
    document.documentElement.dataset.theme = resolveTheme(preference);
  }
}

/** 启动时在首帧前应用已保存的主题，避免闪一下默认浅色。 */
export function applyStoredTheme(): void {
  applyThemeAttribute(readThemePreference());
}

function emit(): void {
  for (const listener of listeners) listener();
}

/** 修改并持久化主题偏好；所有使用 useThemePreference 的组件会同步更新。 */
export function setThemePreference(next: ThemePreference): void {
  cachedPreference = next;
  try {
    window.localStorage.setItem(STORAGE_KEY, next);
  } catch {
    // 存储不可用时仅在本次运行生效。
  }
  applyThemeAttribute(next);
  emit();
}

function subscribe(callback: () => void): () => void {
  listeners.add(callback);
  return () => {
    listeners.delete(callback);
  };
}

/** 读取并订阅主题偏好（浅色 / 深色 / 跟随系统）。 */
export function useThemePreference(): ThemePreference {
  return useSyncExternalStore(subscribe, readThemePreference, () => 'system');
}

/** 当前系统主题，并在系统外观变化时更新（供“跟随系统”模式使用）。 */
export function useSystemTheme(): Theme {
  const [theme, setTheme] = useState<Theme>(systemTheme);

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const media = window.matchMedia(SYSTEM_QUERY);
    const apply = () => setTheme(media.matches ? 'dark' : 'light');
    apply();
    media.addEventListener?.('change', apply);
    return () => media.removeEventListener?.('change', apply);
  }, []);

  return theme;
}
