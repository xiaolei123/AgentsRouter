# Design

## Context

动机见 proposal.md「Why」。与方案相关的现状：

- `stats::compute_filtered`（`crates/ar-core/src/stats.rs`）一次遍历日志：今日 = 24 个小时桶、近 7 天 = 7 个天桶，`StatsPoint` 只存求和（`input_tokens`、`cache_read_tokens`、`output_tokens`、`decode_ms` 等），比率由前端算。`decode_ms_of` 已实现"成功 + 流式 + 有输出 + 有首字时间"的筛选与 `total_ms − 首字` 的生成耗时。
- 数据源是 `recent_logs(store, MAX_ROWS)`：最近 5000 条日志在内存里聚合，`log.ts` 是请求开始时间；一次遍历里多累积一组按模型的数据没有额外 I/O。
- 日边界 `store::day_start(now)` 是 UTC 零点，调用点只有两处：`service.rs` 的 `today_usage`（日志页「当日用量」）与 stats 的 today / 7d。今日小时标签由桶序号拼出（`{hour:02}:00`），近 7 天标签用 `utc_ymd(start)`。前端直接显示 `point.label`，不做换算。
- ar-core 没有时区库；前端 `new Date().getTimezoneOffset()` 可直接给出本地偏移。
- 前端图表全部是手写 SVG（`StackedBarChart` / `HorizontalBarChart` / `DonutChart`），悬停靠原生 `<title>`；没有折线图。`useStatsQuery` 没有 `refetchInterval`。
- 调色板 `chart(1..9)`（`src/lib/theme.ts` + `index.css` 的 `--chart-1..9`）共 9 色。
- 统计筛选用上游模型（`log.upstream_model`）匹配；`by_model` 排行用公开名。新时间线按规格跟随筛选，所以归组键取上游模型。

## Goals / Non-Goals

**Goals:**

- 10 分钟（今日）/ 1 小时（近 7 天）粒度、每上游模型一条线的速度与命中率曲线，悬停有精确读数。
- 同一遍遍历顺带产出，不新增数据源与 I/O。
- 「今日」、桶边界与标签全部按本地时区，所有现有"今日"口径一起修正，页面内不出现两套时间口径。
- 不引入图表库与时区库。

**Non-Goals:**

- 不做两张曲线联动的共享十字线。
- 不做图例点击隐藏曲线、不做缩放 / 平移。
- 不改速度与命中率的定义，不改保留上限（5000 条）。

## Decisions

### D1. 后端在同一次遍历里产出 `model_series`，只给求和

`StatsSummary` 新增：

- `bucket_secs`：按模型时间线的桶宽，今日 600、近 7 天 3600；
- `model_series: Vec<ModelSeries>`：每组 `model`（上游模型名）+ `points`，`points` 与横轴一一对应（今日 144 个、近 7 天 168 个），每点存 `bucket_start`、`requests`、`input_tokens`、`cache_read_tokens`、`cache_write_tokens`、`output_tokens`、`decode_ms`。组按请求量降序、同量按名字。

前端按现有口径算比率：速度 = `output_tokens ÷ decode_ms`（`decode_ms == 0` 视为无数据），命中率 = `cache_read_tokens ÷ input_tokens`（`input_tokens == 0` 视为无数据），复用 `format.ts` 的 `formatSpeed` / `formatPercent`。

- 理由：与现有 `timeline` / `by_model` 的风格一致（后端给求和、前端算比率），`—` 的判断只需看分母。
- 备选（被否）：后端直接给 `Option<f64>` 比率。要定义浮点相等与舍入规则，且和既有结构不对称。
- 原有 24 小时 / 7 天粒度的 `timeline` 保持不变（柱状图继续用它）；两组横轴并存，`bucket_secs` 只描述 `model_series`。

### D2. 横轴固定为整个范围，而不是"从 0 点到现在"

今日横轴固定 00:00–24:00 的 144 个桶，近 7 天固定 7 × 24 个小时桶；当天尚未到来的部分没有数据、线自然止于当前。

- 理由：曲线的水平位置全天稳定，像"时刻表"；早上打开时只有两三个桶也不会被拉满整张图误导。
- 标签：今日每 2 小时一个（12 个，与 `StackedBarChart` 的标签密度一致），近 7 天每天 0 点一个（7 个）。

### D3. 空桶断线

`values` 为 `Array<number | null>`；生成 SVG path 时遇到 `null` 结束当前子路径，下一个非空值 `M` 到新点，而不是 `L` 到 0。单点桶画一个 2.5px 的点以保证可见。

### D4. 新增手写 SVG `LineChart`，十字线 + 跟随浮层

`src/components/charts/LineChart.tsx`：输入 `bucketStarts`、`bucketSecs`、`series`（key / label / color / values）、纵轴模式（`auto` 复用 `StackedBarChart` 的 `niceAxis`，提到共享模块；`percent` 固定 0–100）、`formatBucket(start, end)` 与 `ariaLabel` / `testId`。

- 悬停：`pointermove` 把 `clientX` 按 `getBoundingClientRect()` 换算到 viewBox 坐标，取最近桶序号存为组件状态；渲染竖向十字线、各线在该桶的点，以及浮层（HTML 绝对定位在图表容器内，靠近右缘时翻到左侧）。
- 浮层内容：桶起止（`formatBucket`，用 `new Date(bucket_start * 1000)` 按本地时间格式化为 `HH:MM`）、图例顺序的每个模型及其数值或 `—`。
- `pointerleave` 清除。两张时间线各自持有悬停状态，不联动。
- 纵轴：命中率固定 0 / 25 / 50 / 75 / 100；速度用 `niceAxis`。
- 颜色：按组序号取 `chart(1 + i % 9)`。
- 备选（被否）：引入 recharts / visx 等图表库。项目图表全部手写，新依赖只为一张折线图不划算；悬停行为自己写也更可控。

### D5. 时区：前端传偏移，后端显式接收

- 命令 `usage_stats` 与 `today_usage` 新增可选参数 `tz_offset_minutes`；前端传 `-new Date().getTimezoneOffset()`（UTC+8 得 480）。缺省 0，与现在的 UTC 行为一致，旧调用方不受影响。
- `store::day_start` 改为 `day_start(now, tz_offset_secs)`：`let local = now + off; local - local.rem_euclid(86_400) - off`。两个调用点传入偏移。
- 今日小时标签仍由桶序号拼出，日起点换成本地零点后自然就是本地时间；近 7 天标签改为 `utc_ymd(start + off)`。
- `stats.rs` 的 `compute` 保留为偏移 0 的包装供既有用例使用，新增带偏移的入口。
- 备选（被否）：Rust 端用 `chrono::Local` / `iana-time-zone` 取本地时区。要新增 Cargo 依赖，且桌面端只有一台机器一个前端，偏移由前端提供最直接。
- 已知限制：固定偏移在夏令时切换日会让切换前的桶偏差 1 小时；中国无夏令时，记入权衡不做处理。

### D6. 统计页 60 秒定时刷新

`useStatsQuery` 增加 `refetchInterval: 60_000`；react-query 在统计页卸载后不再定时。日志页「当日用量」的查询不加速（它有自己的刷新时机）。

## Risks / Trade-offs

- [改了所有"今日"口径，依赖 UTC 的既有用例会失败] → 这是预期的行为变化：`stats.rs` / `store.rs` / `service.rs` 中钉住 UTC 的用例按新口径更新，并新增 UTC+8 偏移的用例证明日边界正确。
- [模型很多时折线难以分辨] → 颜色 9 色循环、图例按请求量排序、浮层按固定顺序列出；不在本变更做图例开关。
- [5000 条上限内，重负载用户"今日"可能不完整] → 现状即如此，提案已声明不改数据源；柱状图与曲线受同样限制，口径一致。
- [`getBoundingClientRect` 在 jsdom 下为 0] → `LineChart.test.tsx` 对 SVG 的 `getBoundingClientRect` 打桩后再触发 `pointermove`。
- [本机正式安装版正在运行] → 不得启动应用实例、不得读写其数据目录；前端用 `npm run dev` 浏览器预览与 vitest 验证，后端用 `cargo test`（临时数据目录 + 随机端口）。
- [夏令时日的 1 小时偏差] → 见 D5，接受。

## Migration Plan

无数据迁移。`tz_offset_minutes` 可选，旧客户端不传时与现状一致。回滚即回退本变更的提交。

## Open Questions

无。
