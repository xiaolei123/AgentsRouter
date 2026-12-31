import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { App } from '@/App';
import { EVENT_NAMES } from '@/lib/events';
import { LogsPage } from '@/pages/LogsPage';
import {
  defaultHandlers,
  logPageResponse,
  logSessionPageResponse,
  logsFixture,
} from '@/test/fixtures';
import { LOG_PAGE_SIZE } from '@/state/queries';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';
import type { RequestLog } from '@/lib/types';

describe('LogsPage（10.5）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示日志列表', async () => {
    renderWithProviders(<LogsPage />);

    const row2 = await screen.findByTestId('log-row-2');
    expect(within(row2).getByText('Messages')).toBeInTheDocument();
    expect(within(row2).getAllByText('shared').length).toBeGreaterThan(0);
    expect(within(row2).getByText('流式')).toBeInTheDocument();
    expect(within(row2).getByText('成功')).toBeInTheDocument();
    expect(within(row2).getByText('HTTP 200')).toBeInTheDocument();
    expect(within(row2).getByText('厂商乙')).toBeInTheDocument();
    expect(within(row2).getByText(/2\.1 s/)).toBeInTheDocument();
    expect(row2).toHaveTextContent('首字 400 ms');
    const row1 = screen.getByTestId('log-row-1');
    expect(within(row1).getByText('Chat Completions')).toBeInTheDocument();
    expect(within(row1).getByText('nope')).toBeInTheDocument();
    expect(within(row1).getByText('非流式')).toBeInTheDocument();
    expect(within(row1).getByText('失败')).toBeInTheDocument();
    expect(within(row1).getByText('HTTP 404')).toBeInTheDocument();


  });

  it('按结果与厂商筛选日志', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    await screen.findByTestId('log-row-2');

    await user.selectOptions(screen.getByLabelText('结果'), 'fail');
    expect(screen.getByTestId('log-row-1')).toBeInTheDocument();
    expect(screen.queryByTestId('log-row-2')).not.toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('结果'), 'ok');
    expect(screen.getByTestId('log-row-2')).toBeInTheDocument();
    expect(screen.queryByTestId('log-row-1')).not.toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('结果'), 'all');
    await user.selectOptions(screen.getByLabelText('厂商'), 'v_b');
    expect(screen.getByTestId('log-row-2')).toBeInTheDocument();
    expect(screen.queryByTestId('log-row-1')).not.toBeInTheDocument();
  });

  it('展开详情显示尝试轨迹、转换损失、用量与错误', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    const row2 = await screen.findByTestId('log-row-2');

    const toggle = within(row2).getByRole('button', { name: /展开详情/ });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggle);
    expect(within(row2).getByRole('button', { name: /收起详情/ })).toHaveAttribute('aria-expanded', 'true');

    expect(within(row2).getByText('尝试轨迹（2）')).toBeInTheDocument();
    expect(within(row2).getByText('余额不足')).toBeInTheDocument();
    expect(within(row2).getByText('余额不足')).toHaveClass('select-text');
    expect(within(row2).getByText('HTTP 429')).toBeInTheDocument();
    expect(within(row2).getByText('厂商甲')).toBeInTheDocument();
    // 摘要行与成功尝试各出现一次“厂商乙”。
    expect(within(row2).getAllByText('厂商乙').length).toBeGreaterThanOrEqual(2);
    expect(within(row2).getByText('停止序列')).toBeInTheDocument();
    const usage = within(row2).getByTestId('log-usage');
    expect(usage).toHaveTextContent('输入 120');
    expect(usage).toHaveTextContent('输出 45');
    expect(usage).toHaveTextContent('缓存读取 30（25.0%）');
    expect(usage).toHaveTextContent('推理 10');
    // 45 tokens / (2100 - 400) ms = 26.5 tokens/s。
    expect(within(row2).getByTestId('log-speed')).toHaveTextContent('生成速度 26.5 tokens/s');

    // 失败请求的错误信息。
    const row1 = screen.getByTestId('log-row-1');
    await user.click(within(row1).getByRole('button', { name: /展开详情/ }));
    expect(row1).toHaveTextContent('未知模型: nope');
    expect(within(row1).getByText('未知模型: nope').closest('.select-text')).not.toBeNull();
    expect(within(row1).getAllByText('无').length).toBeGreaterThanOrEqual(1);

    // 再次点击收起。
    await user.click(within(row1).getByRole('button', { name: /收起详情/ }));
    expect(row1).not.toHaveTextContent('未知模型: nope');
  });

  it('旧日志没有真实首字时间时回退响应头时间计算首字与速度', async () => {
    const baseLog = logsFixture[0];
    if (!baseLog) throw new Error('缺少日志示例数据');
    shell.set('recent_logs_page', (args) =>
      logPageResponse([{ ...baseLog, first_token_ms: null, first_byte_ms: 320 }], args),
    );
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    const row = await screen.findByTestId('log-row-2');
    expect(row).toHaveTextContent('首字 320 ms');
    await user.click(within(row).getByRole('button', { name: /展开详情/ }));
    // 45 tokens / (2100 - 320) ms = 25.3 tokens/s。
    expect(within(row).getByTestId('log-speed')).toHaveTextContent('25.3 tokens/s');
  });

  it('实时追加新请求到列表顶部', async () => {
    renderWithProviders(<App initialPage="logs" />);
    await screen.findByTestId('log-row-2');
    const list = screen.getByRole('list', { name: '请求日志列表' });
    expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('data-testid', 'log-row-2');

    const baseLog = logsFixture[0];
    if (!baseLog) throw new Error('缺少日志示例数据');
    const appended: RequestLog = {
      ...baseLog,
      id: 3,
      ts: 1_766_800_200,
      public_model: 'coding',
      protocol: 'responses',
    };
    act(() => {
      shell.emit(EVENT_NAMES.requestLogAppended, appended);
      shell.emit(EVENT_NAMES.requestLogAppended, appended);
    });

    const row3 = await screen.findByTestId('log-row-3');
    expect(row3).toHaveTextContent('coding');
    expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('data-testid', 'log-row-3');
    // 同一条日志重复推送不会重复出现。
    expect(screen.getAllByTestId('log-row-3')).toHaveLength(1);
  });

  it('超过一页时按页读取并可翻页；筛选重置到第一页', async () => {
    const many: RequestLog[] = Array.from({ length: LOG_PAGE_SIZE * 2 + 3 }, (_, index) => ({
      ...logsFixture[0]!,
      id: 1000 - index,
      ts: 1_766_800_000 - index,
      public_model: index % 2 === 0 ? 'even' : 'odd',
      ok: index % 3 !== 0,
      vendor_id: index % 2 === 0 ? 'v_b' : 'v_a',
    }));
    const calls: Array<Record<string, unknown> | undefined> = [];
    shell.set('recent_logs_page', (args) => {
      calls.push(args);
      return logPageResponse(many, args);
    });
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    await screen.findByTestId('log-row-1000');

    expect(screen.getByTestId('logs-page-of')).toHaveTextContent('第 1 / 3 页');
    expect(screen.getAllByRole('listitem')).toHaveLength(LOG_PAGE_SIZE);
    expect(screen.getByRole('button', { name: '上一页' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '下一页' }));
    await screen.findByTestId('log-row-800');
    expect(screen.getByTestId('logs-page-of')).toHaveTextContent('第 2 / 3 页');
    expect(calls.at(-1)).toMatchObject({ limit: LOG_PAGE_SIZE, offset: LOG_PAGE_SIZE, ok: null, vendorId: null });
    expect(screen.queryByTestId('log-row-1000')).not.toBeInTheDocument();
    expect(screen.getByTestId('log-row-800')).toHaveTextContent('even');

    // 跳到最后一页：只含剩余的 3 条。
    await user.click(screen.getByRole('button', { name: '下一页' }));
    await screen.findByTestId('log-row-600');
    expect(screen.getByTestId('logs-page-of')).toHaveTextContent('第 3 / 3 页');
    expect(screen.getAllByRole('listitem')).toHaveLength(3);
    expect(screen.getByRole('button', { name: '下一页' })).toBeDisabled();

    // 筛选变化回到第一页并带上筛选参数。
    await user.selectOptions(screen.getByLabelText('结果'), 'fail');
    await waitFor(() => expect(screen.queryByTestId('logs-pagination')).not.toBeInTheDocument());
    expect(calls.at(-1)).toMatchObject({ offset: 0, ok: false, vendorId: null });
    expect(screen.queryByTestId('logs-page-of')).not.toBeInTheDocument();
    // 筛选后只剩一页：按设计隐藏翻页控件。
    expect(screen.queryByTestId('logs-pagination')).not.toBeInTheDocument();
  });

  it('展开日志显示本机请求 ID 与会话标识；尝试轨迹显示上游请求 ID 与矫正入口', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    const row2 = await screen.findByTestId('log-row-2');
    await user.click(within(row2).getByRole('button', { name: /展开详情/ }));

    const ids = within(row2).getByTestId('log-ids');
    expect(ids).toHaveTextContent('req_local_2');
    expect(ids).toHaveTextContent('sess-a');
    // 第一次尝试识别到上游 ID 与来源；第二次未识别但有候选。
    const upstreamIds = within(row2).getAllByTestId('attempt-upstream-id');
    const first = upstreamIds[0]!;
    const second = upstreamIds[1]!;
    expect(first).toHaveTextContent('req-a-1');
    expect(first).toHaveTextContent('header:x-request-id');
    expect(second).toHaveTextContent('未识别');
    expect(second).toHaveTextContent('1 个候选');
    // 日志页只展示识别结果，不再提供矫正入口（矫正移到模型页）。
    expect(within(first).queryByRole('button', { name: '矫正' })).not.toBeInTheDocument();
    expect(within(second).queryByRole('button', { name: '选择字段' })).not.toBeInTheDocument();
  });

  it('按会话分组展示会话列表、展开会话并按筛选生效', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    await screen.findByTestId('log-row-2');

    await user.click(screen.getByRole('button', { name: '按会话分组' }));
    const sessionList = await screen.findByTestId('logs-session-list');
    expect(sessionList).toHaveTextContent('sess-a');
    expect(sessionList).toHaveTextContent('sess-b');

    // 展开 sess-a 会话看请求列表。
    const sessionRow = screen.getByTestId('session-row-sess-a');
    await user.click(within(sessionRow).getByRole('button', { name: /展开会话/ }));
    const sessionLogs = await screen.findByTestId('session-logs');
    expect(sessionLogs).toHaveTextContent('shared');
    expect(within(sessionLogs).getByTestId('session-log-2')).toBeInTheDocument();
    // 会话内请求可展开查看详情（请求 ID、尝试轨迹、用量等）。
    await user.click(within(within(sessionLogs).getByTestId('session-log-2')).getByRole('button', { name: /展开详情/ }));
    expect(within(within(sessionLogs).getByTestId('session-log-2')).getByTestId('log-ids')).toHaveTextContent('req_local_2');
    expect(within(within(sessionLogs).getByTestId('session-log-2')).getByText('尝试轨迹（2）')).toBeInTheDocument();

    // 按结果筛选失败：会话列表只剩 sess-b（失败请求所在）。
    await user.selectOptions(screen.getByLabelText('结果'), 'fail');
    expect(screen.queryByTestId('session-row-sess-a')).not.toBeInTheDocument();
    expect(screen.getByTestId('session-row-sess-b')).toBeInTheDocument();

    // 切回不分组恢复平铺列表。
    await user.click(screen.getByRole('button', { name: '不分组' }));
    await waitFor(() => expect(screen.getByTestId('log-row-1')).toBeInTheDocument());
  });

  it('旧日志没有请求 ID 与会话标识时显示未记录与未归属会话', async () => {
    const base = logsFixture[1]!;
    shell.set('recent_logs_page', (args) =>
      logPageResponse([{ ...base, request_id: null, session_key: null }], args),
    );
    shell.set('log_sessions_page', (args) =>
      logSessionPageResponse([{ ...base, request_id: null, session_key: null }], args),
    );
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    const row = await screen.findByTestId('log-row-1');
    await user.click(within(row).getByRole('button', { name: /展开详情/ }));
    expect(within(row).getByTestId('log-ids')).toHaveTextContent('未记录');
    expect(within(row).getByTestId('log-ids')).toHaveTextContent('未归属会话');

    await user.click(screen.getByRole('button', { name: '按会话分组' }));
    const unassigned = await screen.findByTestId('session-row-unassigned');
    expect(unassigned).toHaveTextContent('未归属会话');
    // 未归属会话也可以展开并看到其中的请求。
    await user.click(within(unassigned).getByRole('button', { name: /展开会话/ }));
    const sessionLogs = await screen.findByTestId('session-logs');
    expect(sessionLogs).toHaveTextContent('nope');
  });

  it('只有一页时不显示翻页控件', async () => {
    renderWithProviders(<LogsPage />);
    await screen.findByTestId('log-row-2');
    expect(screen.queryByTestId('logs-pagination')).not.toBeInTheDocument();
  });

  it('清空日志需确认，确认后列表清空且当日用量归零', async () => {
    let logs = [...logsFixture];
    shell.set('recent_logs_page', (args) => logPageResponse(logs, args));
    shell.set('clear_logs', () => {
      logs = [];
      return null;
    });
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    await screen.findByTestId('log-row-2');

    await user.click(screen.getByRole('button', { name: '清空日志' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '清空请求日志' })).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(shell.callsOf('clear_logs')).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: '清空日志' }));
    const confirm = await screen.findByRole('dialog');
    await user.click(within(confirm).getByRole('button', { name: '清空日志' }));

    await waitFor(() => expect(shell.callsOf('clear_logs')).toHaveLength(1));
    await waitFor(() => expect(screen.getByText('还没有请求日志。')).toBeInTheDocument());
    expect(screen.getByRole('button', { name: '清空日志' })).toBeDisabled();
  });
});
