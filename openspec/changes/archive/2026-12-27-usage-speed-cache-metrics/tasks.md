# Tasks

## 1. 日志首字时间与数据库升级

- [x] 1.1 在 `crates/ar-core/src/logs.rs` 的 `RequestLog` 与 `store.rs` 的 `RequestLogRow` 增加可选 `first_token_ms`（serde default），`SCHEMA_VERSION` 升至 2 并追加 `MIGRATION_2`，同步插入 / 查询 SQL 与行映射；验证：store 单测覆盖往返与版本 1 库升级后旧日志保留且新列为空，`cargo test -p ar-core store` 通过。
- [x] 1.2 在 `failover.rs` 把 `request_started` 传入 `attempt_once` / `prime_stream`，在首个实质内容帧提交时记录 `first_token_ms` 并随 `PumpReport` 交给日志任务（非流式、提交前失败 / 取消保持为空）；验证：`tests/logging.rs` 断言流式成功含首字时间、非流式与首字前失败为空。
- [x] 1.3 在 `stats.rs` 用 `avg_first_token_ms` 替代 `avg_first_byte_ms`，按 `first_token_ms.or(first_byte_ms)` 计算并跳过两者皆无的日志；验证：stats 单测覆盖新字段优先与旧日志回退。
- [x] 1.4 同步前端 `lib/types.ts`、`test/fixtures.ts` 的 `RequestLog.first_token_ms` 与 `StatsSummary.avg_first_token_ms`，`LogsPage` 请求行「首字」使用 `first_token_ms ?? first_byte_ms`（尝试轨迹保留 `first_byte_ms`）；验证：`LogsPage.test.tsx` 与 `npm run typecheck` 通过。

## 2. 统计聚合与前端基础工具

- [x] 2.1 在 `stats.rs` 为 `StatsPoint`、`StatsBreakdown`、`StatsSummary` 增加 `decode_ms`，只对 `ok && stream && usage.output_tokens > 0` 且有效首字时间存在、`total_ms > 首字时间` 的日志累加；验证：stats 单测覆盖加权分母与排除条件。
- [x] 2.2 在 `src/lib/format.ts` 增加 `effectiveFirstTokenMs`、`logSpeed`、`formatSpeed`、`formatTps`，并新增格式化单测；验证：`npx vitest run src/lib` 与 `npm run typecheck` 通过。
- [x] 2.3 更新 `src/lib/types.ts` 与 `src/test/fixtures.ts` 的 `decode_ms`、`avg_first_token_ms` 夹具；验证：相关页面测试通过。

## 3. 统计页与日志页的命中率、平均速度展示

- [x] 3.1 统计页指标区改为 8 格（`grid-cols-2 md:grid-cols-4`），新增缓存命中率与平均生成速度，平均耗时提示改用 `avg_first_token_ms`；验证：`StatsPage.test.tsx` 断言 8 项指标、输入为 0 显示 `—` 与排布类名。
- [x] 3.2 厂商 / 模型排行明细与 tooltip 追加命中率与平均速度，日志页单条用量行显示「缓存读取 X（Y%）」与单条请求速度、当日用量汇总显示整体命中率；验证：`StatsPage.test.tsx` / `LogsPage.test.tsx` 覆盖有数据与无数据场景。
- [x] 3.3 Token 趋势图分解为未缓存输入、缓存读取、缓存写入、非推理输出与推理；验证：`StatsPage.test.tsx` 断言缓存与推理不重复且图例标签更新。

## 4. 模型当前实时速度与统计筛选

- [x] 4.1 新增 `crates/ar-core/src/live.rs`：`LiveRegistry` 登记活跃流、按已输出字符估算即时速度（2 秒滑动窗口 + 0.25 秒最短跨度）、按 `(vendor_id, upstream_model)` 在流正常结束时用真实 `output_tokens` 校准字符系数，并记录真实生成速度；验证：`live.rs` 单测覆盖等待 / 生成 / 未完成移除、完成后 3 秒线性衰减到 0、校准后估算、活跃流覆盖衰减值，`cargo test -p ar-core --lib live` 通过。
- [x] 4.2 在 `StreamTap` / `TapStep::Frames` 统计三种协议输出增量字符，`Engine::handle` 登记活跃流并随目标切换更新，`prime_stream` / `Pump` 写入字符与首字时刻，流正常结束时调用 `complete` 计算真实速度，守卫覆盖失败 / 取消 / 断开清理；验证：`cargo test -p ar-core` 通过。
- [x] 4.3 `Service` 与 `Engine` 共享 `Arc<LiveRegistry>`，`Service::model_speeds()` 返回 `LiveRegistry::model_speeds(now)`（仅 `current_tps`），Tauri 命令 `model_speeds` 注册；验证：`tests/service.rs` 流式请求后当前速度大于 0，`cargo check -p agents-router` 通过。
- [x] 4.4 在 `stats.rs` 增加 `StatsFilter { vendor_id, model_id }` 与 `compute_filtered`；`Service::usage_stats_filtered` 与 Tauri `usage_stats` 命令支持可选厂商 / 上游模型参数；验证：stats 单测覆盖按厂商、按模型与组合筛选及空结果，service 集成测试覆盖筛选统计。
- [x] 4.5 `ModelsPage` 速度列只显示「当前 X tokens/s」（无平均速度，无记录显示 `—`），`useModelSpeedsQuery` 每秒轮询且离开页面停止，`requestLogAppended` 与清空日志时失效刷新；验证：`ModelsPage.test.tsx` 断言只显示当前值且不含平均，类型检查通过。
- [x] 4.6 `StatsPage` 增加厂商与模型筛选（`Field + NativeSelect`），模型选项随厂商收窄、切换厂商重置模型，全部指标 / 趋势 / 排行 / 分布跟随筛选；历史平均速度仅在统计页展示；验证：`StatsPage.test.tsx` 断言筛选调用参数与结果更新、切换厂商重置模型。
- [x] 4.7 移除统计页「实时速度」面板与 `live_speeds` 命令；验证：`grep -rn "live_speeds\|LiveSpeedSnapshot\|live-panel" crates src src-tauri` 无残留。

## 5. 集成验证与文档

- [x] 5.1 运行仓库统一检查 `npm run check`（Rust 格式 / clippy / 测试 + 前端 lint / 类型检查 / 测试 / 构建 + 规格覆盖审计），修复全部失败与警告；验证：命令零错误退出。
- [x] 5.2 更新 `README.md`、`DESIGN.md`、`PRODUCT.md`：模型列表只展示当前实时速度（生成中估算、结束后 3 秒衰减到 0），历史平均速度在统计页，统计页支持厂商 / 模型筛选；验证：文档与实现一致、无未实现承诺。
- [x] 5.3 冒烟验证：后端验证流式生成中当前速度出现并在结束后衰减到 0，统计页平均速度与筛选正常；构建后的界面检查模型列表当前速度与统计页筛选、窄窗口无横向溢出；验证：记录实测数值与界面表现，无控制台错误。

## Workflow follow-up

- 实现与验证完成后使用 openspec-archive-change 归档本次变更，将 `observability/usage-metrics` 主规格与 `observability/request-log` 增量同步到 `openspec/specs/`。
