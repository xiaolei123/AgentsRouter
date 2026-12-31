import { describe, expect, it } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { KEYS, LOG_PAGE_SIZE, applyAppendedLog } from '@/state/queries';
import type { LogPage, RequestLog } from '@/lib/types';

function log(overrides: Partial<RequestLog> = {}): RequestLog {
  return {
    id: 1,
    ts: 1_700_000_000,
    protocol: 'messages',
    public_model: 'shared',
    stream: true,
    ok: true,
    status: 200,
    cancelled: false,
    vendor_id: 'v_a',
    upstream_model: 'shared',
    first_byte_ms: 100,
    first_token_ms: 120,
    total_ms: 500,
    usage: null,
    losses: [],
    attempts: [],
    error: null,
    request_id: null,
    session_key: null,
    ...overrides,
  };
}

function page(items: RequestLog[], extra: Partial<LogPage> = {}): LogPage {
  return {
    items,
    total: items.length,
    all_total: items.length,
    vendor_ids: Array.from(new Set(items.map((item) => item.vendor_id).filter((id): id is string => id !== null))),
    ...extra,
  };
}

function query(offset = 0, ok: boolean | null = null, vendorId: string | null = null) {
  return { limit: LOG_PAGE_SIZE, offset, ok, vendorId };
}

describe('applyAppendedLog', () => {
  it('第一页命中筛选时插入顶部并更新总数', () => {
    const client = new QueryClient();
    const key = KEYS.logs(query());
    client.setQueryData(key, page([log({ id: 2, vendor_id: 'v_a' })], { total: 2, all_total: 3 }));

    applyAppendedLog(client, log({ id: 3, vendor_id: 'v_b' }));

    const next = client.getQueryData<LogPage>(key)!;
    expect(next.items.map((item) => item.id)).toEqual([3, 2]);
    expect(next.total).toBe(3);
    expect(next.all_total).toBe(4);
    expect(next.vendor_ids).toEqual(['v_a', 'v_b']);
  });

  it('不命中结果筛选时只更新全部总数', () => {
    const client = new QueryClient();
    const key = KEYS.logs(query(0, true));
    client.setQueryData(key, page([log({ id: 2, ok: true })], { total: 1, all_total: 2 }));

    applyAppendedLog(client, log({ id: 3, ok: false }));

    const next = client.getQueryData<LogPage>(key)!;
    expect(next.items.map((item) => item.id)).toEqual([2]);
    expect(next.total).toBe(1);
    expect(next.all_total).toBe(3);
  });

  it('不命中厂商筛选时不插入', () => {
    const client = new QueryClient();
    const key = KEYS.logs(query(0, null, 'v_a'));
    client.setQueryData(key, page([log({ id: 2, vendor_id: 'v_a' })]));

    applyAppendedLog(client, log({ id: 3, vendor_id: 'v_b' }));

    const next = client.getQueryData<LogPage>(key)!;
    expect(next.items.map((item) => item.id)).toEqual([2]);
    expect(next.total).toBe(1);
    expect(next.all_total).toBe(2);
  });

  it('重复推送同一条日志不重复插入也不重复计数', () => {
    const client = new QueryClient();
    const key = KEYS.logs(query());
    client.setQueryData(key, page([log({ id: 2 })]));

    applyAppendedLog(client, log({ id: 3 }));
    applyAppendedLog(client, log({ id: 3 }));

    const next = client.getQueryData<LogPage>(key)!;
    expect(next.items.map((item) => item.id)).toEqual([3, 2]);
    expect(next.total).toBe(2);
    expect(next.all_total).toBe(2);
  });

  it('第一页超出每页条数时截断', () => {
    const client = new QueryClient();
    const key = KEYS.logs(query());
    const items = Array.from({ length: LOG_PAGE_SIZE }, (_, index) => log({ id: 1000 - index }));
    client.setQueryData(key, page(items));

    applyAppendedLog(client, log({ id: 2000 }));

    const next = client.getQueryData<LogPage>(key)!;
    expect(next.items).toHaveLength(LOG_PAGE_SIZE);
    expect(next.items[0]?.id).toBe(2000);
    expect(next.items.at(-1)?.id).toBe(1000 - LOG_PAGE_SIZE + 2);
    expect(next.total).toBe(LOG_PAGE_SIZE + 1);
  });

  it('非第一页只被标记为失效，不直接改数据', () => {
    const client = new QueryClient();
    const key = KEYS.logs(query(LOG_PAGE_SIZE));
    const initial = page([log({ id: 500 })]);
    client.setQueryData(key, initial);

    applyAppendedLog(client, log({ id: 999 }));

    expect(client.getQueryData<LogPage>(key)).toEqual(initial);
    expect(client.getQueryState(key)?.isInvalidated).toBe(true);
  });
});
