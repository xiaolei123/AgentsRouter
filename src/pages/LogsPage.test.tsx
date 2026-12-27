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
  logsFixture,
  usageFixture,
} from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';
import type { RequestLog, UsageSummary } from '@/lib/types';

describe('LogsPage（10.5）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示当日用量汇总与日志列表', async () => {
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
    const hitRate = screen.getByTestId('usage-hit-rate');
    expect(hitRate).toHaveTextContent('整体缓存命中率 13.3%');
    expect(hitRate).toHaveTextContent('缓存读取 40 / 输入 300');

    const row1 = screen.getByTestId('log-row-1');
    expect(within(row1).getByText('Chat Completions')).toBeInTheDocument();
    expect(within(row1).getByText('nope')).toBeInTheDocument();
    expect(within(row1).getByText('非流式')).toBeInTheDocument();
    expect(within(row1).getByText('失败')).toBeInTheDocument();
    expect(within(row1).getByText('HTTP 404')).toBeInTheDocument();

    const usageVendor = screen.getByTestId('usage-by-vendor');
    expect(within(usageVendor).getByText('厂商乙')).toBeInTheDocument();
    expect(within(usageVendor).getByText('3')).toBeInTheDocument();
    expect(within(usageVendor).getByText('300')).toBeInTheDocument();
    expect(within(usageVendor).getByText('150')).toBeInTheDocument();
    expect(within(usageVendor).getByText('40')).toBeInTheDocument();
    expect(within(usageVendor).getByText('12')).toBeInTheDocument();

    const usageModel = screen.getByTestId('usage-by-model');
    expect(within(usageModel).getByText('shared')).toBeInTheDocument();
    expect(within(usageModel).getByText('3')).toBeInTheDocument();
  });

  it('按结果与厂商筛选日志', async () => {
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    await screen.findByTestId('log-row-2');

    await user.selectOptions(screen.getByLabelText('结果'), 'fail');
    expect(screen.getByTestId('log-row-1')).toBeInTheDocument();
    expect(screen.queryByTestId('log-row-2')).not.toBeInTheDocument();
    expect(screen.getByText('1 / 2')).toBeInTheDocument();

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
    shell.set('recent_logs', () => [{ ...baseLog, first_token_ms: null, first_byte_ms: 320 }]);
    const user = userEvent.setup();
    renderWithProviders(<LogsPage />);
    const row = await screen.findByTestId('log-row-2');
    expect(row).toHaveTextContent('首字 320 ms');
    await user.click(within(row).getByRole('button', { name: /展开详情/ }));
    // 45 tokens / (2100 - 320) ms = 25.3 tokens/s。
    expect(within(row).getByTestId('log-speed')).toHaveTextContent('25.3 tokens/s');
  });

  it('实时追加新请求到列表顶部并刷新当日用量', async () => {
    renderWithProviders(<App initialPage="logs" />);
    await screen.findByTestId('log-row-2');
    const list = screen.getByRole('list', { name: '请求日志列表' });
    expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('data-testid', 'log-row-2');
    const usageCallsBefore = shell.callsOf('today_usage').length;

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
    await waitFor(() =>
      expect(shell.callsOf('today_usage').length).toBeGreaterThan(usageCallsBefore),
    );
  });

  it('清空日志需确认，确认后列表清空且当日用量归零', async () => {
    let logs = [...logsFixture];
    let usage: UsageSummary = usageFixture;
    shell.set('recent_logs', () => logs);
    shell.set('today_usage', () => usage);
    shell.set('clear_logs', () => {
      logs = [];
      usage = { by_vendor: [], by_model: [] };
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
    await waitFor(() =>
      expect(screen.getAllByText('当日还没有成功请求。').length).toBeGreaterThanOrEqual(1),
    );
    expect(screen.getByRole('button', { name: '清空日志' })).toBeDisabled();
  });
});
