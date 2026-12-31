import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { App } from '@/App';
import { EVENT_NAMES } from '@/lib/events';
import { formatBucketRange, formatDateMD, formatClockHM, localTzOffsetMinutes } from '@/lib/time';
import { StatsPage } from '@/pages/StatsPage';
import {
  defaultHandlers,
  emptyStatsFixture,
  logsFixture,
  statsFixtureToday,
} from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';

describe('StatsPage 统计图表', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示指标卡、请求/Token 趋势、厂商/模型排行、失败类别与协议分布', async () => {
    renderWithProviders(<StatsPage />);

    const requests = await screen.findByTestId('metric-requests');
    expect(requests).toHaveTextContent('5');
    expect(requests).toHaveTextContent('4 成功 · 1 失败 · 0 取消');
    expect(screen.getByTestId('metric-success-rate')).toHaveTextContent('80.0%');
    expect(screen.getByTestId('metric-failovers')).toHaveTextContent('1');
    const cacheHit = screen.getByTestId('metric-cache-hit-rate');
    expect(cacheHit).toHaveTextContent('缓存命中率');
    expect(cacheHit).toHaveTextContent('10.0%');
    expect(cacheHit).toHaveTextContent('缓存读取 120 / 输入 1,200');
    const input = screen.getByTestId('metric-input-tokens');
    expect(input).toHaveTextContent('1,200');
    expect(input).toHaveTextContent('缓存读取 120');
    const output = screen.getByTestId('metric-output-tokens');
    expect(output).toHaveTextContent('340');
    expect(output).toHaveTextContent('推理 40');
    const avgSpeed = screen.getByTestId('metric-avg-speed');
    expect(avgSpeed).toHaveTextContent('平均生成速度');
    expect(avgSpeed).toHaveTextContent('136.0 tokens/s');
    expect(avgSpeed).toHaveTextContent('流式请求 · 按 token 加权');
    const latency = screen.getByTestId('metric-avg-latency');
    expect(latency).toHaveTextContent('980 ms');
    expect(latency).toHaveTextContent('首字 220 ms');

    // 指标区 8 格，宽窗口 4 列、窄窗口 2 列。
    for (const id of [
      'requests',
      'success-rate',
      'failovers',
      'cache-hit-rate',
      'input-tokens',
      'output-tokens',
      'avg-speed',
      'avg-latency',
    ]) {
      expect(screen.getByTestId(`metric-${id}`)).toBeInTheDocument();
    }
    const grid = screen.getByTestId('metric-requests').parentElement;
    expect(grid?.className).toContain('grid-cols-2');
    expect(grid?.className).toContain('md:grid-cols-4');

    // 请求趋势：24 个小时桶，10 点与 11 点有数据。
    const requestSvg = screen.getByTestId('chart-requests-svg');
    expect(requestSvg).toHaveAttribute('role', 'img');
    expect(requestSvg).toHaveTextContent('10:00');
    expect(screen.getByTestId('chart-requests-bar-10').textContent).toContain('成功：3');
    expect(screen.getByTestId('chart-requests-bar-11').textContent).toContain('成功：1');
    expect(screen.getByTestId('chart-requests-bar-11').textContent).toContain('失败：1');

    // Token 趋势：互斥分段，缓存与推理不重复计入。
    const tokenSvg = screen.getByTestId('chart-tokens-svg');
    expect(tokenSvg).toHaveAccessibleName(/Token 用量趋势/);
    const tokenChart = screen.getByTestId('chart-tokens');
    expect(within(tokenChart).getByText('未缓存输入')).toBeInTheDocument();
    expect(within(tokenChart).getByText('非推理输出')).toBeInTheDocument();
    const bar10 = screen.getByTestId('chart-tokens-bar-10').textContent ?? '';
    expect(bar10).toContain('未缓存输入：680');
    expect(bar10).toContain('缓存读取：120');
    expect(bar10).toContain('非推理输出：160');
    expect(bar10).toContain('推理：40');
    expect(bar10).not.toContain('输入：800');
    expect(bar10).not.toContain('输出：200');
    const bar11 = screen.getByTestId('chart-tokens-bar-11').textContent ?? '';
    expect(bar11).toContain('未缓存输入：400');
    expect(bar11).toContain('非推理输出：140');

    // 厂商排行：映射成显示名，按 Token 总量排序（厂商甲 1000 > 厂商乙 540），附命中率与平均速度。
    const vendors = screen.getByTestId('chart-vendors');
    expect(within(vendors).getByText('厂商甲')).toBeInTheDocument();
    expect(within(vendors).getByText('厂商乙')).toBeInTheDocument();
    expect(within(vendors).getByText('1K tokens')).toBeInTheDocument();
    expect(within(vendors).getByText('540 tokens')).toBeInTheDocument();
    expect(
      within(vendors).getByText('3 次请求 · 0 次切换 · 命中 15.0% · 平均 100.0 tokens/s'),
    ).toBeInTheDocument();
    expect(
      within(vendors).getByText('2 次请求 · 1 次切换 · 命中 0.0% · 平均 280.0 tokens/s'),
    ).toBeInTheDocument();
    expect(screen.getByTestId('chart-vendors-bar-v_a')).toHaveStyle({ width: '100%' });
    expect(screen.getByTestId('chart-vendors-bar-v_b')).toHaveStyle({ width: '54%' });

    // 模型排行。
    const models = screen.getByTestId('chart-models');
    expect(within(models).getByText('shared')).toBeInTheDocument();
    expect(within(models).getByText('coding')).toBeInTheDocument();
    expect(
      within(models).getByText('4 次请求 · 1 次切换 · 命中 12.0% · 平均 133.3 tokens/s'),
    ).toBeInTheDocument();

    // 失败类别分布。
    const failures = screen.getByTestId('chart-failures');
    expect(within(failures).getByText('瞬时故障')).toBeInTheDocument();
    expect(within(failures).getByText('额度耗尽')).toBeInTheDocument();
    expect(within(failures).getByText('2 次')).toBeInTheDocument();
    expect(within(failures).getByText('1 次')).toBeInTheDocument();

    // 协议分布环形图：只列有请求的协议。
    const protocols = screen.getByTestId('chart-protocols');
    expect(within(protocols).getByText('Chat Completions')).toBeInTheDocument();
    expect(within(protocols).getByText('Messages')).toBeInTheDocument();
    expect(within(protocols).queryByText('Responses')).not.toBeInTheDocument();
    expect(within(protocols).getByText('3 · 60.0%')).toBeInTheDocument();
    expect(within(protocols).getByText('2 · 40.0%')).toBeInTheDocument();
    expect(screen.getByTestId('chart-protocols-arc-chat_completions')).toBeInTheDocument();
  });

  it('切换今日 / 近 7 天与刷新会重新取数', async () => {
    const user = userEvent.setup();
    renderWithProviders(<StatsPage />);
    await screen.findByTestId('metric-requests');
    expect(shell.callsOf('usage_stats')).toEqual([
      { range: 'today', vendorId: null, modelId: null, tzOffsetMinutes: localTzOffsetMinutes() },
    ]);

    await user.click(screen.getByRole('button', { name: '近 7 天' }));
    await waitFor(() =>
      expect(shell.callsOf('usage_stats')).toContainEqual({
        range: '7d',
        vendorId: null,
        modelId: null,
        tzOffsetMinutes: localTzOffsetMinutes(),
      }),
    );
    await waitFor(() => expect(screen.getByTestId('metric-requests')).toHaveTextContent('9'));
    expect(screen.getByRole('button', { name: '近 7 天' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('chart-requests-svg')).toHaveTextContent('12-20');
    expect(screen.getByTestId('chart-requests-svg')).toHaveTextContent('12-26');

    await user.click(screen.getByRole('button', { name: '今日' }));
    await waitFor(() => expect(screen.getByTestId('metric-requests')).toHaveTextContent('5'));

    const before = shell.callsOf('usage_stats').length;
    await user.click(screen.getByRole('button', { name: '刷新' }));
    await waitFor(() => expect(shell.callsOf('usage_stats').length).toBeGreaterThan(before));
    expect(shell.callsOf('usage_stats').at(-1)).toEqual({
      range: 'today',
      vendorId: null,
      modelId: null,
      tzOffsetMinutes: localTzOffsetMinutes(),
    });
  });

  it('按厂商与模型筛选统计，结果跟随筛选变化', async () => {
    const user = userEvent.setup();
    const filtered = {
      ...statsFixtureToday,
      requests: 1,
      ok: 1,
      failed: 0,
      failovers: 0,
      input_tokens: 800,
      output_tokens: 200,
      cache_read_tokens: 120,
      reasoning_tokens: 40,
      decode_ms: 2_000,
      by_vendor: [statsFixtureToday.by_vendor[0]!],
      by_model: [statsFixtureToday.by_model[1]!],
    };
    shell.set('usage_stats', (args) => {
      if (args?.vendorId === 'v_a' && args?.modelId === 'shared') return filtered;
      return statsFixtureToday;
    });
    renderWithProviders(<StatsPage />);
    await screen.findByTestId('metric-requests');
    expect(screen.getByTestId('metric-requests')).toHaveTextContent('5');

    await user.selectOptions(screen.getByLabelText('厂商'), 'v_a');
    await waitFor(() =>
      expect(shell.callsOf('usage_stats')).toContainEqual({
        range: 'today',
        vendorId: 'v_a',
        modelId: null,
        tzOffsetMinutes: localTzOffsetMinutes(),
      }),
    );
    const modelSelect = screen.getByLabelText('模型') as HTMLSelectElement;
    await waitFor(() =>
      expect(Array.from(modelSelect.options).map((option) => option.value)).toEqual([
        'all',
        'shared',
        'text-embedding-3-small',
      ]),
    );

    await user.selectOptions(modelSelect, 'shared');
    await waitFor(() =>
      expect(shell.callsOf('usage_stats')).toContainEqual({
        range: 'today',
        vendorId: 'v_a',
        modelId: 'shared',
        tzOffsetMinutes: localTzOffsetMinutes(),
      }),
    );
    await waitFor(() => expect(screen.getByTestId('metric-requests')).toHaveTextContent('1'));

    // 切换厂商时模型筛选重置为全部模型。
    await user.selectOptions(screen.getByLabelText('厂商'), 'v_b');
    await waitFor(() =>
      expect(shell.callsOf('usage_stats')).toContainEqual({
        range: 'today',
        vendorId: 'v_b',
        modelId: null,
        tzOffsetMinutes: localTzOffsetMinutes(),
      }),
    );
    expect(modelSelect.value).toBe('all');
  });

  it('输入为 0 时命中率显示 —，没有符合条件的流式请求时平均速度显示 —', async () => {
    shell.set('usage_stats', () => ({
      ...statsFixtureToday,
      input_tokens: 0,
      output_tokens: 0,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      decode_ms: 0,
    }));
    renderWithProviders(<StatsPage />);
    const cacheHit = await screen.findByTestId('metric-cache-hit-rate');
    expect(cacheHit).toHaveTextContent('缓存命中率');
    expect(within(cacheHit).getByText('—')).toBeInTheDocument();
    const avgSpeed = screen.getByTestId('metric-avg-speed');
    expect(within(avgSpeed).getByText('—')).toBeInTheDocument();
  });

  it('没有请求时显示空状态；加载失败显示错误原因', async () => {
    shell.set('usage_stats', () => emptyStatsFixture);
    const { unmount } = renderWithProviders(<StatsPage />);
    const empty = await screen.findByTestId('stats-empty');
    expect(empty).toHaveTextContent('所选时间范围内还没有请求记录。');
    expect(screen.queryByTestId('metric-requests')).not.toBeInTheDocument();
    expect(screen.queryByTestId('chart-requests-svg')).not.toBeInTheDocument();
    unmount();

    shell.set('usage_stats', () => {
      throw { code: 'store', message: '读取请求日志失败' };
    });
    renderWithProviders(<StatsPage />);
    expect(await screen.findByRole('alert')).toHaveTextContent('统计数据加载失败：读取请求日志失败');
    expect(screen.queryByTestId('metric-requests')).not.toBeInTheDocument();
  });

  it('停留在统计页时，新请求日志事件会触发自动刷新', async () => {
    renderWithProviders(<App initialPage="stats" />);
    await screen.findByTestId('metric-requests');
    const before = shell.callsOf('usage_stats').length;
    const log = logsFixture[0];
    if (!log) throw new Error('缺少日志示例数据');
    act(() => {
      shell.emit(EVENT_NAMES.requestLogAppended, log);
    });
    await waitFor(() => expect(shell.callsOf('usage_stats').length).toBeGreaterThan(before));
    expect(shell.callsOf('usage_stats').at(-1)).toEqual({
      range: statsFixtureToday.range,
      vendorId: null,
      modelId: null,
      tzOffsetMinutes: localTzOffsetMinutes(),
    });
  });

  it('停留在统计页时每 60 秒自动重新取数，离开后停止', async () => {
    // 假时钟随真实时间推进，便于等待异步渲染；手动快进 60 秒触发定时刷新。
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { unmount } = renderWithProviders(<StatsPage />);
      await screen.findByTestId('metric-requests');
      const before = shell.callsOf('usage_stats').length;
      await act(async () => {
        vi.advanceTimersByTime(60_000);
      });
      await waitFor(() => expect(shell.callsOf('usage_stats').length).toBe(before + 1));
      expect(shell.callsOf('usage_stats').at(-1)).toEqual({
        range: 'today',
        vendorId: null,
        modelId: null,
        tzOffsetMinutes: localTzOffsetMinutes(),
      });

      unmount();
      const afterUnmount = shell.callsOf('usage_stats').length;
      await act(async () => {
        vi.advanceTimersByTime(180_000);
      });
      expect(shell.callsOf('usage_stats').length).toBe(afterUnmount);
    } finally {
      vi.useRealTimers();
    }
  });

  describe('按模型时间线', () => {
    const todayStart = 1_798_243_200;
    const seriesKeys = (testId: string) =>
      Array.from(screen.getByTestId(testId).querySelectorAll('[data-testid^="chart-speed-series-series-"]')).map(
        (node) => node.getAttribute('data-testid'),
      );
    const legendOf = (testId: string) =>
      Array.from(screen.getByTestId(testId).querySelectorAll('ul li')).map((item) => item.textContent);

    it('每个上游模型一条线并带图例；今日为 10 分钟桶、标签为本地时间', async () => {
      renderWithProviders(<StatsPage />);
      await screen.findByTestId('metric-requests');
      expect(legendOf('chart-speed-series')).toEqual(['shared', 'coding']);
      expect(legendOf('chart-hit-series')).toEqual(['shared', 'coding']);
      expect(screen.getByTestId('chart-speed-series-series-shared')).toBeInTheDocument();
      expect(screen.getByTestId('chart-speed-series-series-coding')).toBeInTheDocument();
      expect(screen.getByTestId('chart-hit-series-series-shared')).toBeInTheDocument();
      // 横轴标签每 2 小时一个：00 点对应的本地时刻与 2 小时后的时刻。
      const svg = screen.getByTestId('chart-speed-series-svg');
      expect(svg).toHaveTextContent(formatClockHM(todayStart));
      expect(svg).toHaveTextContent(formatClockHM(todayStart + 2 * 3600));
      expect(screen.getAllByText(/每 10 分钟一个时间桶/)).toHaveLength(2);
    });

    it('切换近 7 天后按 1 小时桶、标签为本地日期', async () => {
      const user = userEvent.setup();
      renderWithProviders(<StatsPage />);
      await screen.findByTestId('metric-requests');
      await user.click(screen.getByRole('button', { name: '近 7 天' }));
      await waitFor(() => expect(screen.getByTestId('metric-requests')).toHaveTextContent('9'));
      expect(screen.getAllByText(/每 1 小时一个时间桶/)).toHaveLength(2);
      expect(screen.getByTestId('chart-hit-series-svg')).toHaveTextContent(
        formatDateMD(todayStart - 6 * 86_400),
      );
      expect(screen.getByTestId('chart-hit-series-svg')).toHaveTextContent(formatDateMD(todayStart));
    });

    it('鼠标移到时间线上显示该桶起止与各模型数值，无数据的模型显示 —', async () => {
      renderWithProviders(<StatsPage />);
      await screen.findByTestId('metric-requests');
      const svg = screen.getByTestId('chart-hit-series-svg');
      svg.getBoundingClientRect = () =>
        ({ left: 0, top: 0, width: 760, height: 224, right: 760, bottom: 224, x: 0, y: 0 }) as DOMRect;
      const slot = (760 - 48 - 14) / 144;
      // 夹具里 shared 在第 60、61 桶有数据（缓存读取 120 / 输入 500 → 24.0%），coding 在第 68 桶。
      fireEvent.mouseMove(svg, { clientX: Math.round(48 + slot * 60.5) });
      const tooltip = screen.getByTestId('chart-hit-series-tooltip');
      expect(tooltip).toHaveTextContent(formatBucketRange(todayStart + 60 * 600, 600));
      expect(within(tooltip).getAllByRole('listitem').map((row) => row.textContent)).toEqual([
        'shared24.0%',
        'coding—',
      ]);
      // 速度图：第 60 桶 shared 输出 120 tokens、生成耗时 1200 ms → 100.0 tokens/s。
      const speedSvg = screen.getByTestId('chart-speed-series-svg');
      speedSvg.getBoundingClientRect = () =>
        ({ left: 0, top: 0, width: 760, height: 224, right: 760, bottom: 224, x: 0, y: 0 }) as DOMRect;
      fireEvent.mouseMove(speedSvg, { clientX: Math.round(48 + slot * 60.5) });
      const speedTooltip = screen.getByTestId('chart-speed-series-tooltip');
      expect(within(speedTooltip).getAllByRole('listitem').map((row) => row.textContent)).toEqual([
        'shared100.0 tokens/s',
        'coding—',
      ]);
    });

    it('筛选到单个模型后只剩一条线', async () => {
      const user = userEvent.setup();
      const onlyShared = { ...statsFixtureToday, requests: 1, model_series: [statsFixtureToday.model_series[0]!] };
      shell.set('usage_stats', (args) => (args?.modelId === 'shared' ? onlyShared : statsFixtureToday));
      renderWithProviders(<StatsPage />);
      await screen.findByTestId('metric-requests');
      expect(seriesKeys('chart-speed-series')).toEqual([
        'chart-speed-series-series-shared',
        'chart-speed-series-series-coding',
      ]);
      await user.selectOptions(screen.getByLabelText('厂商'), 'v_a');
      await user.selectOptions(screen.getByLabelText('模型'), 'shared');
      await waitFor(() => expect(screen.getByTestId('metric-requests')).toHaveTextContent('1'));
      expect(seriesKeys('chart-speed-series')).toEqual(['chart-speed-series-series-shared']);
    });

    it('范围内没有可按模型统计的请求时，两张时间线显示空状态', async () => {
      shell.set('usage_stats', () => ({ ...statsFixtureToday, model_series: [] }));
      renderWithProviders(<StatsPage />);
      await screen.findByTestId('metric-requests');
      expect(screen.getAllByText('所选范围内没有可按模型统计的请求。')).toHaveLength(2);
      expect(screen.queryByTestId('chart-speed-series-svg')).not.toBeInTheDocument();
    });
  });
});

describe('StatsPage 自定义日期范围', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('选择自定义后按日期查询，并把本地日期的起止秒传给后端', async () => {
    const user = userEvent.setup();
    renderWithProviders(<StatsPage />);
    await screen.findByTestId('metric-requests');

    await user.click(screen.getByRole('button', { name: '自定义' }));
    const startInput = await screen.findByLabelText('开始日期');
    const endInput = screen.getByLabelText('结束日期');
    // 默认是今天；改成 12-01 到 12-08（本地日期）。
    await user.clear(startInput);
    await user.type(startInput, '2026-12-01');
    await user.clear(endInput);
    await user.type(endInput, '2026-12-08');

    await waitFor(() => {
      const calls = shell.callsOf('usage_stats');
      const last = calls.at(-1) as Record<string, unknown> | undefined;
      expect(last).toMatchObject({ range: 'custom', vendorId: null, modelId: null });
      expect(typeof last?.since).toBe('number');
      expect(typeof last?.until).toBe('number');
    });
    const call = shell.callsOf('usage_stats').at(-1) as Record<string, unknown>;
    const since = Number(call.since);
    const until = Number(call.until);
    expect(new Date(since * 1000).getFullYear()).toBe(2026);
    expect(new Date(since * 1000).getMonth()).toBe(11);
    expect(new Date(since * 1000).getDate()).toBe(1);
    expect(new Date((until - 1) * 1000).getMonth()).toBe(11);
    expect(new Date((until - 1) * 1000).getDate()).toBe(8);
    expect(until - since).toBe(8 * 86_400);
  });

  it('结束日期早于开始日期时提示且不查询', async () => {
    const user = userEvent.setup();
    renderWithProviders(<StatsPage />);
    await screen.findByTestId('metric-requests');
    await user.click(screen.getByRole('button', { name: '自定义' }));
    const startInput = await screen.findByLabelText('开始日期');
    const endInput = screen.getByLabelText('结束日期');
    await user.clear(startInput);
    await user.type(startInput, '2026-12-08');
    await user.clear(endInput);
    await user.type(endInput, '2026-12-01');
    expect(await screen.findByTestId('stats-date-error')).toHaveTextContent('结束日期必须晚于或等于开始日期');
    // 非法范围内不再发起新的查询。
    const before = shell.callsOf('usage_stats').length;
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(shell.callsOf('usage_stats').length).toBe(before);
  });
});
