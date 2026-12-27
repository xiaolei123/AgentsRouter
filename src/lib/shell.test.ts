import { describe, expect, it } from 'vitest';
import { callCommand, isCommandError, runningInShell, toCommandError } from './shell';

describe('shell', () => {
  it('浏览器环境里明确报错而不是静默失败', async () => {
    expect(runningInShell()).toBe(false);
    const error = await callCommand('list_vendors').catch((e: unknown) => e);
    expect(isCommandError(error)).toBe(true);
    if (isCommandError(error)) {
      expect(error.code).toBe('not_in_shell');
      expect(error.message).toContain('桌面应用');
    }
  });

  it('把 Rust 侧的结构化错误整理成统一形状', () => {
    expect(toCommandError({ code: 'port_in_use', message: '端口被占用', detail: '7788' })).toEqual({
      code: 'port_in_use',
      message: '端口被占用',
      detail: '7788',
    });
    expect(toCommandError(new Error('boom'))).toEqual({ code: 'unknown', message: 'boom' });
    expect(toCommandError('plain')).toEqual({ code: 'unknown', message: 'plain' });
  });
});
