# Tasks

## 1. 本地时区：日边界与命令参数

- [x] 1.1 `crates/ar-core/src/store.rs`：`day_start` 改为 `day_start(now, tz_offset_secs)`（`local = now + off`，取 `local` 的零点再减回 `off`），更新既有用例并新增 UTC+8 用例。验证：`cargo test -p ar-core day_start` 通过
- [x] 1.2 `crates/ar-core/src/service.rs`：`today_usage` 与 `usage_stats_filtered` 接受时区偏移（分钟）并传给 `day_start`；`src-tauri/src/commands.rs` 的 `today_usage` / `usage_stats` 命令新增可选参数 `tz_offset_minutes`，缺省 0。验证：`service.rs` 测试新增 `today_usage_uses_local_day`（UTC+8、本地 07:00，本地前一天 23:50 的日志不计入）与 `usage_stats_today_starts_at_local_midnight`，`cargo test -p ar-core --test service` 通过
- [x] 1.3 `crates/ar-core/src/stats.rs`：`compute_filtered` 接受偏移，`compute` 保留为偏移 0 的包装；近 7 天标签按 `utc_ymd(start + off)`。验证：钉住 UTC 日边界的既有用例按新口径更新，并新增 `local_day_boundary_uses_tz_offset`（本地 00:00 边界）与 `labels_follow_local_time`，`cargo test -p ar-core stats::` 通过

## 2. 按模型时间线数据

- [x] 2.1 `crates/ar-core/src/stats.rs`：新增 `ModelSeriesPoint`（`bucket_start`、`requests`、`input_tokens`、`cache_read_tokens`、`cache_write_tokens`、`output_tokens`、`decode_ms`）与 `ModelSeries`（`model`、`points`）；`StatsSummary` 新增 `bucket_secs`（今日 600 / 近 7 天 3600）与 `model_series`，在同一遍遍历中按上游模型归组累积（桶序号 = `(ts − since) / bucket_secs`），跟随筛选，按请求量降序。验证：新增用例——两个 14:20–14:30 的流式请求（100 tokens / 1 s 与 300 tokens / 3 s）落入同一桶且 `output_tokens = 400`、`decode_ms = 4000`；无请求的桶各字段为 0；今日每组 144 点、近 7 天每组 168 点；筛选厂商后只含该厂商服务的模型；排序正确；`cargo test -p ar-core stats::` 通过
- [x] 2.2 序列化：`StatsSummary` 的 JSON 含 `bucket_secs` 与 `model_series`。验证：`cargo test -p ar-core` 中涉及 `StatsSummary` 的既有用例全部通过，无字段遗漏告警

## 3. 前端数据层

- [x] 3.1 `src/lib/types.ts`：新增 `ModelSeriesPoint` / `ModelSeries`，`StatsSummary` 增加 `bucket_secs` 与 `model_series`。验证：`npm run typecheck` 零错误
- [x] 3.2 `src/lib/api.ts`：`usageStats` 与 `todayUsage` 传 `tzOffsetMinutes = -new Date().getTimezoneOffset()`；`src/state/queries.ts`：`useStatsQuery` 增加 `refetchInterval: 60_000`；`src/test/fixtures.ts`：三份 StatsSummary 夹具补 `bucket_secs` 与 `model_series`（今日夹具含两个模型、其中一组留有空桶）。验证：`npx vitest run src/pages/StatsPage.test.tsx src/pages/LogsPage.test.tsx` 通过；若有 api 参数用例，补"偏移参数被透传"断言

## 4. LineChart 组件

- [x] 4.1 把 `StackedBarChart` 的 `niceAxis` 提到 `src/components/charts/axis.ts` 供两个图表共用。验证：`npx vitest run src/components` 通过，柱状图行为不变
- [x] 4.2 新增 `src/components/charts/LineChart.tsx`：固定横轴（`bucketStarts` 全量）、标签密度（今日每 2 小时、近 7 天每天 0 点）、每个系列一条折线、`null` 处断线、单点桶画点、纵轴 `auto` / `percent` 两种模式、图例。验证：新增 `LineChart.test.tsx`——每个系列一条 path；`null` 两侧的子路径互不相连且不落到基线；`percent` 纵轴刻度为 0 / 25 / 50 / 75 / 100；图例按序号列出模型
- [x] 4.3 悬停：`pointermove` 换算到最近桶序号，渲染十字线、各系列在该桶的点与跟随浮层（桶起止、各模型数值或 `—`，靠近右缘翻到左侧），`pointerleave` 清除。验证：`LineChart.test.tsx` 对 `getBoundingClientRect` 打桩后触发 `pointermove`，断言浮层内容与 `—`；`pointerleave` 后浮层消失

## 5. 统计页接入

- [x] 5.1 `src/pages/StatsPage.tsx`：在 token 趋势之后新增两张面板——「生成速度（按模型）」（`auto` 纵轴）与「缓存命中率（按模型）」（`percent` 纵轴）；把 `model_series` 映射为系列（速度 = 输出 ÷ `decode_ms`、命中率 = 缓存读取 ÷ 输入，分母为 0 记 `null`）；`formatBucket` 用本地时间格式化 `HH:MM–HH:MM`；颜色 `chart(1 + i % 9)`；无系列时显示空状态文案；`src/i18n/zh.ts` 补面板标题、说明与粒度文案。验证：`StatsPage.test.tsx` 新增用例——两张面板渲染且图例含模型名；筛选到单个模型后只剩一条线；空夹具显示空状态；描述文案随范围切换 10 分钟 / 1 小时
- [x] 5.2 `DESIGN.md` 统计章节补充：「今日」与时间轴按本地时区（前端传偏移）、按模型时间线的桶宽与加权口径、统计页 60 秒定时刷新。验证：DESIGN.md 出现对应说明

## 6. 集成检查

- [ ] 6.1 全量前端检查：`npm run check`（lint + typecheck + test）。验证：命令零失败

  实施记录（2026-12-30，本机 Node v26 / macOS）：本变更相关检查全部通过——前端 lint、typecheck、build 零错误；vitest 110/111（唯一失败 `SettingsPage`「外观主题」在 HEAD 基线同样失败：Node 26 自带 `localStorage` 全局，vitest 3.2.7 不再拷贝 jsdom 实现，与本变更无关）；`cargo fmt` / `cargo clippy --workspace --all-targets` 零代码告警；`cargo test -p ar-core` 中 `tests/failover.rs` 有 3 个墙钟敏感用例在本机基线即失败（与本变更无关）。另：`scripts/check-spec-coverage.mjs` 在基线即缺少 25 条 `desktop-app/interface` 场景映射；本变更新增场景已按「预置映射」惯例补进 `docs/spec-coverage.md`。故未勾选，待需求方决定既有问题的处理方式。
- [ ] 6.2 Rust 全量：`cargo test -p ar-core` 与 `cargo clippy --workspace`（workspace lints：unwrap_used / print_* 零告警）。验证：命令零失败；测试只用临时数据目录与随机端口

  实施记录（2026-12-30，本机 Node v26 / macOS）：本变更相关检查全部通过——前端 lint、typecheck、build 零错误；vitest 110/111（唯一失败 `SettingsPage`「外观主题」在 HEAD 基线同样失败：Node 26 自带 `localStorage` 全局，vitest 3.2.7 不再拷贝 jsdom 实现，与本变更无关）；`cargo fmt` / `cargo clippy --workspace --all-targets` 零代码告警；`cargo test -p ar-core` 中 `tests/failover.rs` 有 3 个墙钟敏感用例在本机基线即失败（与本变更无关）。另：`scripts/check-spec-coverage.mjs` 在基线即缺少 25 条 `desktop-app/interface` 场景映射；本变更新增场景已按「预置映射」惯例补进 `docs/spec-coverage.md`。故未勾选，待需求方决定既有问题的处理方式。
- [x] 6.3 浏览器预览走查（仅 `npm run dev`，不起 Tauri 外壳、不启动应用实例、不触碰本机运行实例的数据目录）：两张曲线有图例、空桶断线；鼠标移到任一位置显示该桶起止与各模型数值；时间标签与系统本地时间一致；切换今日 / 近 7 天后粒度文案随之变化。验证：对照 `specs/observability/usage-metrics/spec.md` 的场景逐条走查并在本任务勾选时附截图结论
  走查结论（2026-12-30，Vite 预览 + 页面内 IPC 桩，夹具数据）：两张曲线均有图例 `shared` / `coding`；空桶处断线、孤立点画圆点；悬停命中率图 18:00–18:10 显示 `shared 24.0%` / `coding —`，悬停速度图 19:00–19:10 显示 `shared 400.0 tokens/s` / `coding —`，右半边浮层翻到十字线左侧；横轴标签为本地时间（东八区）；切「近 7 天」后为小时桶、日期标签 12-20…12-26，文案变为「每 1 小时一个时间桶」。截图：~/.zcode/cli/artifacts/sess_78e269e9-2b47-41d5-97b5-5a3ced7a3058/ 下 call_7353cabc…、call_85d49d12…、call_a6f56349…、call_ed4a921f… 四张。
