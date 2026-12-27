# Design: usage-speed-cache-metrics

## Context

动机与目标见 proposal.md，行为契约见 `specs/observability/usage-metrics/spec.md` 与 `specs/observability/request-log/spec.md`。这里只记录影响实现方式的现状与约束：

- **用量数据现状**：三种协议解析出的 `Usage { input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens }` 中，`input_tokens` 已包含缓存读写、`reasoning_tokens` 已包含在 `output_tokens` 中（`crates/ar-core/src/ir/usage.rs`）。日志结构 `RequestLog` 已保存 `vendor_id`、`upstream_model`、`public_model`、`stream`、`ok`、`first_byte_ms`、`total_ms` 与 `usage`；`stats.rs` 是按时间范围聚合的纯函数，返回 `StatsSummary / StatsPoint / StatsBreakdown`。
- **计时现状**：`first_byte_ms` 是 `attempt_once` 中 `transport::send` 返回响应头的时刻相对该次尝试起点的耗时，而日志 `total_ms` 从 `Engine::handle` 的 `request_started` 起算；流式请求的真正首字时间只在 `prime_stream` 提交首个实质内容帧时可确定。
- **流式链路**：`Engine::handle` → `attempt_once` → `prime_stream`（读上游事件直到首个实质内容提交）→ `Pump::run`（后台转发帧，`StreamTap` 累计 `Usage` 与输出字符）→ `PumpReport` 经 oneshot 送回日志任务 → `LogContext::record_final_labels` 写日志 → `LogWriter` 批量落库并广播 `ServiceEvent::LogAppended`。
- **前端现状**：`ModelsPage` 通过 `useModelsQuery` 展示 `ModelView`；`StatsPage` 通过 `useStatsQuery(range)` 拉取 `usage_stats`，指标区为 8 格响应式分组面板，Token 趋势按互斥分段堆叠，排行使用 `HorizontalBarChart`；`LogsPage` 显示单条命中率 / 速度与当日整体命中率；`format.ts` 已有 `formatPercent`、`formatSpeed`、`formatTps`。TanStack Query 负责查询与事件驱动失效。
- **测试约束**：`stats.rs`、`store.rs`、`failover.rs`、`tests/*.rs`、`StatsPage.test.tsx`、`ModelsPage.test.tsx`、`LogsPage.test.tsx`、`fixtures.ts` 与 `shellMock.ts` 依赖现有字段与 `data-testid`。SQLite 迁移通过 `Store::migrate` 的 `user_version` + `MIGRATIONS` 数组逐级执行（当前 `SCHEMA_VERSION = 2`）。

## Goals / Non-Goals

**Goals:**

- 用现有日志与用量数据派生缓存命中率、平均生成速度（token 加权，范围与统计页一致），并修正 Token 趋势重复计数。
- 让模型列表看到每个厂商模型的**当前实时速度**（生成中按字符估算，结束后按真实速度在 3 秒内线性衰减到 0，空闲时不会停在旧值上）；历史平均速度只在统计页展示。
- 让统计页可按厂商与上游模型筛选，全部指标、趋势、排行与分布跟随筛选结果，并继续提供整体 / 厂商 / 模型的平均生成速度（token 加权）。
- 记录与总耗时同起点的真实首字时间，修正「首字」与生成速度的时间口径；数据库只做可空列的向后兼容升级。

**Non-Goals:**

- 不在统计页做独立的实时速度面板（当前实时速度只在模型列表展示）。
- 不在模型列表展示历史平均速度（历史平均速度只在统计页展示）。
- 不做本地响应缓存或请求去重。
- 不做跨重启的独立速度持久化表；历史平均速度由请求日志派生，受日志保留策略（最多 7 天或 5000 条）约束；当前实时速度只存在于进程内存。
- 不为非流式请求估算生成速度，也不记录尝试级的真实首字时间。
- 不改动 `StatsSummary` 现有 token 合计、成功率、失败分布等既有口径，不新增 npm / Cargo 依赖。

## Decisions

### D1. 首字时间 `first_token_ms` 与生成耗时

- **计时起点**：`first_token_ms` 从 `Engine::handle` 的 `request_started` 起算，与 `total_ms` 同一起点，使 `生成耗时 = total_ms − first_token_ms` 直接可比。`request_started` 传入 `attempt_once` / `prime_stream`，在 `prime_stream` 或 `Pump` 看到首个 `TapStep::Frames { substantive: true, .. }` 时记录，并随 `PumpReport` 送回日志任务。
- **取值规则**：仅流式请求、且提交后才会有值；首个实质内容前失败、取消或全部尝试失败时为空；非流式请求为空。故障转移只在提交前发生，因此首个实质内容必然属于最终服务的厂商。
- **存储**：`RequestLog` / `RequestLogRow` 新增 `first_token_ms: Option<u64>`（serde `default`，前端类型 `number | null`）；`SCHEMA_VERSION = 2` + `MIGRATION_2` 追加可空列 `first_token_ms`；旧日志读出 `NULL`。
- **展示与统计口径**：`LogsPage` 请求行的「首字」与统计页平均首字使用 `first_token_ms ?? first_byte_ms`；`stats.rs` 的 `effective_first_token_ms` 统一回退逻辑；`avg_first_token_ms` 更名替代 `avg_first_byte_ms`。尝试轨迹继续显示各自的 `first_byte_ms`（响应头耗时）。

### D2. 平均生成速度的统计与展示

- **资格**：`log.ok && log.stream && usage.output_tokens > 0`，且有效首字时间存在、`total_ms > 首字时间`。非流式、失败、无 usage、无首字时间的日志既不计入分子也不计入分母。
- **汇总方式**：`stats.rs` 的 `decode_ms_of(log)` 返回单条生成耗时（毫秒）；`StatsPoint`、`StatsBreakdown`、`StatsSummary` 累加 `decode_ms`。前端用 `Σ output_tokens ÷ (decode_ms / 1000)` 计算，保留 1 位小数，`decode_ms <= 0` 或 `output_tokens <= 0` 显示 `—`。
- **为何后端只存原始耗时**：token 加权速度需要分子分母的合计，前端与成功率一样在展示层做一次除法与格式化；`stats.rs` 保持纯聚合职责。
- **展示范围**：统计页指标卡（整体平均生成速度）、厂商排行与模型排行的明细 / 悬浮提示（对应分组的平均速度），并跟随筛选与今日 / 近 7 天范围；日志页用 `logSpeed` 显示单条请求速度。
- **模型列表不展示平均**：模型列表只展示当前实时速度（见 D5），历史平均速度留在统计页。

### D3. 缓存命中率的派生位置

- **公式**：`cache_read_tokens ÷ input_tokens`，token 加权（直接使用各层已有合计，不做逐请求平均）。`input_tokens` 已含缓存读写；`input_tokens = 0` 复用 `formatPercent` 返回 `—`。
- **展示**：统计页指标卡、厂商 / 模型排行的 `detail` 与 `tooltip`、日志单条用量行、日志页当日用量汇总整体行。当日用量整体合计由 `UsageSummary.by_vendor` 各行求和。
- **不新增后端字段**：涉及 DTO 已同时带有 `input_tokens` 与 `cache_read_tokens`，前端纯派生即可。缓存写入计入分母但不计为命中。

### D4. Token 趋势图的互斥分段

- 在 `StatsPage.tsx` 组装 `tokenPoints` 时分解：`uncached_input = max(input − cache_read − cache_write, 0)`、`non_reasoning_output = max(output − reasoning, 0)`；堆叠系列为未缓存输入、缓存读取、缓存写入、非推理输出、推理，合计恒等于 `input + output`。
- 新增 i18n 文案 `stats.uncachedInput`、`stats.nonReasoningOutput`；保留既有系列色与 `chart-tokens` test id。

### D5. 模型当前实时速度

- **内存登记表**：新增 `crates/ar-core/src/live.rs` 的 `LiveRegistry`（`Arc` 共享，由 `Service::start` 创建并同时注入 `Engine::with_live` 与 `Service`）。只保存计数与标识，不保存任何响应文本。
- **活跃流登记**：`Engine::handle` 对流式请求在发往第一个目标前登记 `(vendor_id, upstream_model)`，切换目标时更新；`StreamTap` 为三种协议统计输出增量字符（转换路径取 IR 事件，透传路径按协议提取 delta 文本；`prime_stream` 初始缓冲帧也计入），`Pump` / `prime_stream` 把字符数与首字时刻写入 `LiveHandle`；RAII 守卫在正常结束、失败、取消或断开时移除登记。
- **实时估算**：默认 3.0 字符/token，按 `(vendor_id, upstream_model)` 在流正常结束时用真实 `output_tokens` 校准（钳制 `[0.5, 20]`）；即时速度用最近 2 秒滑动窗口（最短时间跨度 0.25 秒，避免首字瞬间的夸张数值），最近 2 秒无新输出则为 0。
- **结束后的真实速度与衰减**：流正常结束（`report.ok && report.error.is_none()`）且 `output_tokens > 0` 时，用 `output_tokens ÷ (now − first_token)` 计算真实生成速度并记录完成时间；快照时若无活跃生成流，则当前速度按 `tps × max(0, 1 − elapsed / 3s)` 线性衰减到 0，条目保留显示 `0.0 tokens/s`。失败 / 取消不写入完成速度（沿用之前的衰减值继续下降）；等待首字且无完成记录时为 `0.0`；从未登记过的模型由前端显示 `—`。
- **服务与命令**：`Service::model_speeds()` 返回 `LiveRegistry::model_speeds(Instant::now())`（`Vec<ModelSpeedView { vendor_id, model_id, current_tps }>`）；Tauri 命令 `model_speeds` 注册；历史平均速度仍由统计页的 `decode_ms` 派生（见 D2）。
- **前端**：`useModelSpeedsQuery()` 设置 `refetchInterval: 1000`、`refetchIntervalInBackground: false`、`retry: false`，仅在模型页挂载时轮询，离开页面即停止；`requestLogAppended` 事件仍触发失效以即时刷新。`ModelsPage` 只显示「当前 X tokens/s」（无记录显示 `—`，悬浮提示说明估算与 3 秒衰减，历史平均在统计页查看）。
- **备选**：取最近一次日志的生成速度（被否：空闲时停在旧值不下降、且跨请求可能持续走高）；只按请求日志做最近时间窗吞吐（被否：无法反映正在生成中的实时速度）。

### D6. 统计页按厂商与上游模型筛选

- **筛选定义**：`stats::StatsFilter { vendor_id: Option<String>, model_id: Option<String> }`。`model_id` 匹配 `RequestLog.upstream_model`，`vendor_id` 匹配 `RequestLog.vendor_id`（最终服务厂商）；两条件为 AND，`None` 表示不限。`compute` 保留原签名并委托 `compute_filtered(logs, range, now, &StatsFilter::default())`。
- **服务与命令**：`Service::usage_stats_filtered(range, vendor_id, model_id)` 空字符串视为 `None`；`Service::usage_stats(range)` 委托给无筛选版本。Tauri `usage_stats` 增加可选参数 `vendor_id` / `model_id`；前端 `api.usageStats(range, vendorId, modelId)` 固定传 `{ range, vendorId, modelId }`（未选为 `null`）。
- **前端状态与查询**：`StatsPage` 维护 `vendorFilter` / `modelFilter`（`'all'` 或具体值）；`useStatsQuery(range, vendorId, modelId)` 的 query key 为 `['stats', range, vendorId, modelId]`，`statsRoot: ['stats']` 前缀失效仍能覆盖所有筛选组合。模型选项来自 `useModelsQuery()` 并按所选厂商收窄、去重排序；切换厂商时把 `modelFilter` 重置为 `'all'`。筛选条位于页首导语下方，使用 `Field + NativeSelect`（标签「厂商」「模型」）。
- **结果一致性**：过滤发生在 `stats::compute_filtered` 的日志循环入口，指标卡、时间趋势、厂商 / 模型排行、失败类别与协议分布全部自动跟随筛选；筛选结果为空时 `requests = 0` 走既有空状态。

### D7. 数据库升级与回滚

- `Store::migrate` 的逐级事务自动执行 `MIGRATION_2`；`ALTER TABLE ... ADD COLUMN first_token_ms INTEGER` 为纯增量，不重写既有行，旧日志读出 `NULL`。
- 版本高于程序的数据库仍被 `NewerSchema` 拒绝；回滚到旧版程序前需保留升级前的数据库备份（或等待日志 7 天自然轮换），本次不引入备份机制。
- 不修改配置、厂商、路由数据。

## Risks / Trade-offs

- **历史平均窗口受日志保留限制** → 明确标注平均基于保留日志（最多 7 天或 5000 条）；如需更长周期需另建聚合表（本次不做）。
- **实时估算精度与衰减** → 生成中的当前速度按字符估算并标注为近似值，结束后替换为真实速度；3 秒线性衰减让空闲时数值自然归零，避免停在旧值或持续走高；历史平均速度仍在统计页按所选范围计算。
- **`first_token_ms` 计时偏差** → 与 `total_ms` 共用 `request_started`；`saturating_sub` 防止时钟异常导致负数。
- **筛选依赖上游模型名** → 筛选标签明确写「模型」并列出配置的模型名；筛选不匹配时显示空状态而不是旧数据。
- **既有测试与夹具耦合** → 更新 `StatsPage.test.tsx` / `ModelsPage.test.tsx` / `fixtures.ts` 的 `usage_stats` 调用参数与速度字段；保留既有 `data-testid` 与文案，新增 `model-speed-*`。

## Migration Plan

1. 升级数据库：应用启动打开 `agents-router.db` 时自动执行 `MIGRATION_2`（版本 1 → 2），新增可空列；既有日志、配置、厂商与路由数据保持不变。
2. 旧日志的 `first_token_ms` 为空，界面与平均速度自动回退到 `first_byte_ms`；新的流式请求开始写入真实首字时间。
3. 回滚：旧版程序会以 `NewerSchema` 拒绝版本 2 的数据库；需要回滚时先恢复升级前的数据库备份。本次不自动备份。
4. 无配置迁移、无新增依赖、无外部服务变更。
