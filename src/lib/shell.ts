/**
 * 与桌面外壳（Tauri）通信的类型化入口。
 *
 * 界面不直接访问本地出口服务，所有操作都经 Tauri 命令走 Rust 侧的服务层。
 * 在浏览器里开发时没有 Tauri 环境，调用会明确失败，便于尽早发现问题。
 */

import { invoke, isTauri } from '@tauri-apps/api/core';

/** 外壳命令返回的结构化错误。 */
export interface ShellCommandError {
  /** 错误码，见 Rust 侧的错误定义。 */
  code: string;
  /** 面向用户的中文说明。 */
  message: string;
  /** 可选的补充细节。 */
  detail?: string;
}

/** 当前是否运行在 Tauri 外壳里。 */
export function runningInShell(): boolean {
  return isTauri();
}

/** 是否为外壳命令返回的结构化错误。 */
export function isCommandError(error: unknown): error is ShellCommandError {
  return (
    typeof error === 'object' &&
    error !== null &&
    !(error instanceof Error) &&
    'code' in error &&
    'message' in error
  );
}

/** 把命令失败的原始返回值统一成 `ShellCommandError`。 */
export function toCommandError(raw: unknown): ShellCommandError {
  if (isCommandError(raw)) {
    return {
      code: String(raw.code),
      message: String(raw.message),
      detail: 'detail' in raw && typeof raw.detail === 'string' ? raw.detail : undefined,
    };
  }
  return { code: 'unknown', message: raw instanceof Error ? raw.message : String(raw) };
}

/** 调用一个外壳命令，失败时抛出 `ShellCommandError`。 */
export async function callCommand<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!runningInShell()) {
    throw { code: 'not_in_shell', message: '当前不在 AgentsRouter 桌面应用里运行，无法调用外壳命令' } satisfies ShellCommandError;
  }
  try {
    return (await invoke(command, args)) as T;
  } catch (raw) {
    throw toCommandError(raw);
  }
}
