/** 图表纵轴的刻度。 */
export interface AxisScale {
  /** 纵轴最大值。 */
  max: number;
  /** 刻度值（含 0）。 */
  ticks: number[];
}

/** 选一个"整"的纵轴：4 个等分刻度，步长取 1 / 2 / 5 × 10^n，刻度保持整数。 */
export function niceAxis(rawMax: number): AxisScale {
  if (rawMax <= 4) {
    return { max: 4, ticks: [0, 1, 2, 3, 4] };
  }
  const rawStep = rawMax / 4;
  const magnitude = 10 ** Math.floor(Math.log10(rawStep));
  const normalized = rawStep / magnitude;
  const factor = normalized <= 1 ? 1 : normalized <= 2 ? 2 : normalized <= 5 ? 5 : 10;
  const step = factor * magnitude;
  return { max: step * 4, ticks: [0, step, step * 2, step * 3, step * 4] };
}

/** 百分比纵轴：固定 0–100。 */
export const PERCENT_AXIS: AxisScale = { max: 100, ticks: [0, 25, 50, 75, 100] };
