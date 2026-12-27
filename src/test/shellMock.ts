// 测试用：模拟 Tauri 外壳（invoke 命令路由 + 事件分发）。
//
// 每个测试文件顶部需要先 mock 模块：
//   vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
//   vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
// 然后在 beforeEach 里调用 `shell.install(handlers)`。
import { vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export type CommandArgs = Record<string, unknown> | undefined;
export type CommandHandler = (args: CommandArgs) => unknown;
export type CommandHandlers = Record<string, CommandHandler>;

type RawEventHandler = (event: { payload: unknown }) => void;
const eventHandlers = new Map<string, Set<RawEventHandler>>();

export const shell = {
  handlers: {} as CommandHandlers,
  calls: [] as Array<{ cmd: string; args: CommandArgs }>,

  install(handlers: CommandHandlers = {}): void {
    this.handlers = { ...handlers };
    this.calls = [];
    eventHandlers.clear();
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      const typed = args as CommandArgs;
      this.calls.push({ cmd, args: typed });
      const handler = this.handlers[cmd];
      if (!handler) {
        throw { code: 'unhandled', message: `未模拟命令: ${cmd}` };
      }
      return await handler(typed);
    });
    vi.mocked(listen).mockImplementation(async (name: string, handler: unknown) => {
      const set = eventHandlers.get(name) ?? new Set<RawEventHandler>();
      set.add(handler as RawEventHandler);
      eventHandlers.set(name, set);
      return () => {
        set.delete(handler as RawEventHandler);
      };
    });
  },

  /** 覆盖某个命令的处理函数。 */
  set(cmd: string, handler: CommandHandler): void {
    this.handlers[cmd] = handler;
  },

  /** 某个命令被调用时传的参数列表。 */
  callsOf(cmd: string): CommandArgs[] {
    return this.calls.filter((call) => call.cmd === cmd).map((call) => call.args);
  },

  /** 模拟外壳推送一个事件。 */
  emit(name: string, payload: unknown): void {
    for (const handler of [...(eventHandlers.get(name) ?? [])]) {
      handler({ payload });
    }
  },

  /** 当前已注册的事件名（测试用）。 */
  subscribedEvents(): string[] {
    return [...eventHandlers.keys()];
  },
};
