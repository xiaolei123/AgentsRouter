import { describe, expect, it } from 'vitest';
import {
  effectiveFirstTokenMs,
  formatSpeed,
  formatTps,
  logSpeed,
} from '@/lib/format';
import type { RequestLog } from '@/lib/types';

function log(overrides: Partial<RequestLog> = {}): RequestLog {
  return {
    id: 1,
    ts: 1_700_000_000,
    protocol: 'messages',
    public_model: 'coding',
    stream: true,
    ok: true,
    status: 200,
    cancelled: false,
    vendor_id: 'v_a',
    upstream_model: 'deepseek-flash',
    first_byte_ms: 300,
    first_token_ms: 400,
    total_ms: 2_400,
    usage: {
      input_tokens: 1000,
      output_tokens: 200,
      cache_read_tokens: 800,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
    },
    losses: [],
    attempts: [],
    error: null,
    request_id: null,
    session_key: null,
    ...overrides,
  };
}

describe('format 速度工具', () => {
  it('有效首字时间优先真实首字时间，旧日志回退响应头时间', () => {
    expect(effectiveFirstTokenMs({ first_token_ms: 400, first_byte_ms: 300 })).toBe(400);
    expect(effectiveFirstTokenMs({ first_token_ms: null, first_byte_ms: 300 })).toBe(300);
    expect(effectiveFirstTokenMs({ first_token_ms: null, first_byte_ms: null })).toBeNull();
  });

  it('formatSpeed 按 tokens/s 保留 1 位小数，无数据返回 —', () => {
    expect(formatSpeed(200, 2_000)).toBe('100.0 tokens/s');
    expect(formatSpeed(619, 3_219)).toBe('192.3 tokens/s');
    expect(formatSpeed(0, 1_000)).toBe('—');
    expect(formatSpeed(100, 0)).toBe('—');
    expect(formatSpeed(100, -10)).toBe('—');
  });

  it('logSpeed 只统计流式成功且有输出的请求', () => {
    expect(logSpeed(log())).toBe(100);
    // 旧日志回退响应头时间：200 / ((2400 - 300) / 1000)。
    expect(logSpeed(log({ first_token_ms: null }))).toBeCloseTo(95.24, 2);
    expect(logSpeed(log({ stream: false }))).toBeNull();
    expect(logSpeed(log({ ok: false }))).toBeNull();
    expect(logSpeed(log({ usage: null }))).toBeNull();
    expect(
      logSpeed(
        log({
          usage: {
            input_tokens: 10,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
          },
        }),
      ),
    ).toBeNull();
    // 生成耗时不为正。
    expect(logSpeed(log({ total_ms: 400 }))).toBeNull();
    expect(logSpeed(log({ first_token_ms: null, first_byte_ms: null }))).toBeNull();
  });

  it('formatTps 显示一位小数，无数据返回 —', () => {
    expect(formatTps(250)).toBe('250.0 tokens/s');
    expect(formatTps(0)).toBe('0.0 tokens/s');
    expect(formatTps(null)).toBe('—');
    expect(formatTps(undefined)).toBe('—');
    expect(formatTps(Number.NaN)).toBe('—');
  });
});
