// 桌面外壳推给界面的事件订阅。不在 Tauri 环境里时静默忽略。
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { runningInShell } from '@/lib/shell';

export const EVENT_NAMES = {
  serverStatusChanged: 'server-status-changed',
  vendorHealthChanged: 'vendor-health-changed',
  requestLogAppended: 'request-log-appended',
  modelDiscoveryProgress: 'model-discovery-progress',
  serviceInitFailed: 'service-init-failed',
} as const;

/** 订阅一个外壳事件；返回取消订阅函数。失败时返回空函数，不让界面崩溃。 */
export async function listenEvent<T>(
  name: string,
  handler: (payload: T) => void,
): Promise<UnlistenFn> {
  if (!runningInShell()) return () => {};
  try {
    return await listen<T>(name, (event) => handler(event.payload));
  } catch {
    return () => {};
  }
}
