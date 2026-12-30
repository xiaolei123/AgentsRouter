import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { LineChart, type LineChartProps, type LineSeries } from '@/components/charts/LineChart';

const START = 1_798_243_200;
const BUCKET_SECS = 600;
const bucketStarts = Array.from({ length: 12 }, (_, index) => START + index * BUCKET_SECS);

// 模型 A：三段数据（0–2、5–6、孤立点 8），其余为空桶；模型 B：只有一个孤立点。
const seriesA: LineSeries = {
  key: 'a',
  label: '模型 A',
  color: '#ff0000',
  values: [10, 12, 11, null, null, 20, 22, null, 5, null, null, null],
};
const seriesB: LineSeries = {
  key: 'b',
  label: '模型 B',
  color: '#00ff00',
  values: [null, null, null, null, null, 30, null, null, null, null, null, null],
};

function renderChart(overrides: Partial<LineChartProps> = {}) {
  return render(
    <LineChart
      testId="line"
      bucketStarts={bucketStarts}
      series={[seriesA, seriesB]}
      yAxis="auto"
      formatValue={(value) => value.toFixed(1)}
      formatBucket={(start) => `T+${(start - START) / 60}m`}
      ticks={[
        { index: 0, label: '00:00' },
        { index: 6, label: '01:00' },
      ]}
      ariaLabel="测试折线图"
      {...overrides}
    />,
  );
}

/** 让 SVG 的几何与 viewBox 一致，便于用 clientX 定位到具体的桶。 */
function useViewBoxGeometry() {
  const svg = screen.getByTestId('line-svg');
  svg.getBoundingClientRect = () =>
    ({ left: 0, top: 0, width: 760, height: 224, right: 760, bottom: 224, x: 0, y: 0 }) as DOMRect;
  return svg;
}

/** 第 `index` 个桶中心对应的 clientX（与组件的几何常量一致）。 */
function clientXOfBucket(index: number) {
  const slot = (760 - 48 - 14) / 12;
  return Math.round(48 + slot * (index + 0.5));
}

function pathCommands(path: SVGPathElement) {
  return path.getAttribute('d')?.split(' ').filter((token) => token.startsWith('M') || token.startsWith('L')) ?? [];
}

describe('LineChart 折线图', () => {
  it('每个系列一条折线，图例按顺序列出模型，横轴标签按给定位置显示', () => {
    renderChart();
    const groupA = screen.getByTestId('line-series-a');
    expect(groupA.querySelector('path')).not.toBeNull();
    const legend = screen.getByTestId('line').querySelector('ul');
    if (!legend) throw new Error('缺少图例');
    expect(Array.from(legend.querySelectorAll('li')).map((item) => item.textContent)).toEqual([
      '模型 A',
      '模型 B',
    ]);
    const svg = screen.getByTestId('line-svg');
    expect(svg).toHaveAttribute('aria-label', '测试折线图');
    expect(svg).toHaveTextContent('00:00');
    expect(svg).toHaveTextContent('01:00');
  });

  it('空桶处断线：null 两侧的子路径互不相连，不落到基线；孤立点画成点', () => {
    renderChart();
    const groupA = screen.getByTestId('line-series-a');
    // 两段连续数据 → 两条独立子路径（各以 M 开头），互不相连；索引 8 的孤立点画成圆点而不是线段。
    const paths = Array.from(groupA.querySelectorAll('path'));
    expect(paths).toHaveLength(2);
    const commands = paths.flatMap(pathCommands);
    expect(commands.filter((token) => token.startsWith('M'))).toHaveLength(2);
    expect(commands).toHaveLength(5); // M + L + L + M + L
    // 纵轴基线（值 0）在 y = 224 - 26 = 198；所有点都必须在基线上方。
    const ys = paths.flatMap((path) =>
      Array.from(path.getAttribute('d')!.matchAll(/[ML][\d.]+,([\d.]+)/g)).map((match) =>
        Number(match[1]),
      ),
    );
    expect(ys).toHaveLength(5);
    expect(ys.every((y) => y < 198)).toBe(true);
    expect(screen.getByTestId('line-point-a-8')).toBeInTheDocument();
    // 模型 B 只有一个点：没有折线，只有圆点。
    const groupB = screen.getByTestId('line-series-b');
    expect(groupB.querySelector('path')).toBeNull();
    expect(screen.getByTestId('line-point-b-5')).toBeInTheDocument();
    expect(screen.queryByTestId('line-tooltip')).not.toBeInTheDocument();
  });

  it('百分比纵轴刻度为 0 / 25 / 50 / 75 / 100', () => {
    renderChart({ yAxis: 'percent', formatValue: (value) => `${Math.round(value)}%` });
    const svg = screen.getByTestId('line-svg');
    for (const tick of ['0%', '25%', '50%', '75%', '100%']) {
      expect(svg).toHaveTextContent(tick);
    }
  });

  it('自动纵轴按数据取整刻度', () => {
    // 最大值 30 → 步长 10，刻度 0 / 10 / 20 / 30 / 40。
    renderChart();
    const svg = screen.getByTestId('line-svg');
    const labels = Array.from(svg.querySelectorAll('text[text-anchor="end"]')).map((node) =>
      node.textContent,
    );
    expect(labels).toEqual(['0.0', '10.0', '20.0', '30.0', '40.0']);
  });

  it('鼠标移动到某位置时显示该桶的十字线与浮层，无数据的模型显示 —', () => {
    renderChart();
    const svg = useViewBoxGeometry();

    fireEvent.mouseMove(svg, { clientX: clientXOfBucket(1) });
    const tooltip = screen.getByTestId('line-tooltip');
    expect(screen.getByTestId('line-crosshair')).toBeInTheDocument();
    expect(tooltip).toHaveTextContent('T+10m');
    const rows = within(tooltip).getAllByRole('listitem');
    expect(rows.map((row) => row.textContent)).toEqual(['模型 A12.0', '模型 B—']);

    // 桶 5：两个模型都有数据。
    fireEvent.mouseMove(svg, { clientX: clientXOfBucket(5) });
    expect(tooltip).toHaveTextContent('T+50m');
    expect(within(tooltip).getAllByRole('listitem').map((row) => row.textContent)).toEqual([
      '模型 A20.0',
      '模型 B30.0',
    ]);

    // 桶 3：两个模型都没有数据。
    fireEvent.mouseMove(svg, { clientX: clientXOfBucket(3) });
    expect(tooltip).toHaveTextContent('T+30m');
    expect(within(tooltip).getAllByRole('listitem').map((row) => row.textContent)).toEqual([
      '模型 A—',
      '模型 B—',
    ]);

    fireEvent.mouseLeave(svg);
    expect(screen.queryByTestId('line-tooltip')).not.toBeInTheDocument();
    expect(screen.queryByTestId('line-crosshair')).not.toBeInTheDocument();
  });

  it('指针在右半边时浮层翻到十字线左侧，避免溢出', () => {
    renderChart();
    const svg = useViewBoxGeometry();

    fireEvent.mouseMove(svg, { clientX: clientXOfBucket(1) });
    expect(screen.getByTestId('line-tooltip').style.transform).toBe('translateX(10px)');

    fireEvent.mouseMove(svg, { clientX: clientXOfBucket(10) });
    expect(screen.getByTestId('line-tooltip').style.transform).toBe(
      'translateX(calc(-100% - 10px))',
    );
  });

  it('超出横轴范围的指针位置被钳制到首尾桶', () => {
    renderChart();
    const svg = useViewBoxGeometry();

    fireEvent.mouseMove(svg, { clientX: 0 });
    expect(screen.getByTestId('line-tooltip')).toHaveTextContent('T+0m');

    fireEvent.mouseMove(svg, { clientX: 760 });
    expect(screen.getByTestId('line-tooltip')).toHaveTextContent('T+110m');
  });
});
