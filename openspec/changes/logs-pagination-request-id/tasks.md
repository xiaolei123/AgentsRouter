# Tasks

## 1. 日志分页（服务端 + 日志页）

- [x] 1.1 `store.rs`：新增 `page_request_logs(limit, offset, ok, vendor_id)` 与 `list_log_vendor_ids()`，抽出 `row_to_request_log`；在 `store.rs` 测试中断言筛选计数、全部计数、翻页边界与厂商列表
- [x] 1.2 `logs.rs` / `service.rs`：新增 `LogPage` 与 `recent_logs_page`；`service.rs` 暴露 `recent_logs_page`；`commands.rs` / `lib.rs` 注册 `recent_logs_page` 命令（`recent_logs` 保留）；在 `service.rs` 或 `store.rs` 测试验证分页返回结构
- [x] 1.3 前端 `types.ts` / `api.ts` / `queries.ts`：新增 `LogPage`、`LogPageQuery` 类型与 `recentLogsPage`、`useLogsPageQuery`、`KEYS.logs(query)`、`KEYS.logsRoot`；实时追加改为更新第一页（按筛选与去重）并使其他页失效；单测覆盖 `applyAppendedLog` 行为
- [x] 1.4 `LogsPage.tsx` / `i18n/zh.ts`：分页控件（上一页 / 下一页 / 页码 / `命中 / 全部`）、筛选变化回第一页、翻页收起展开、仅一页时不显示翻页；更新 `LogsPage.test.tsx`（现有用例改走 `recent_logs_page` 模拟 + 新增翻页与筛选重置用例 + 单页隐藏控件用例）
- [x] 1.5 `test/fixtures.ts`：提供 `logPageResponse` 分页模拟并加入 `defaultHandlers`；验证 `LogsPage.test.tsx` 全部通过

## 2. 本机请求 ID

- [x] 2.1 `failover.rs` / `gateway.rs`：在网关入口生成 `req_<hex>` 请求 ID，传入 `Engine::handle`，所有响应（成功/失败/早退/401/403/404/413/415/400 及 `Outcome` 四种）附带 `x-agents-router-request-id` 并把该头加入 `EXPOSE_HEADERS`；在 `tests/gateway_http.rs` 覆盖成功与早退响应头断言
- [x] 2.2 `logs.rs` / `failover.rs`：`RequestLog`、`RequestLogRow` 增加 `request_id`，`LogContext` 携带并落到所有结束路径（含 `log_early`、探测回放、取消、流式后台任务）；`failover.rs` 四处运行日志事件带 `request_id` 字段；在 `tests/logging.rs` 断言日志 `request_id` 与响应头一致、流式与失败路径都有值
- [x] 2.3 `store.rs`：`MIGRATION_3` 增加 `request_id` 可空列与 `session_key` 可空列、索引 `idx_request_logs_session`，`SCHEMA_VERSION = 3`；在 `store.rs` 测试覆盖旧库迁移（旧行为 NULL、可写入新值）与版本升级

## 3. 上游请求 ID 提取与候选快照

- [x] 3.1 `config.rs`：`Quirks` 增加 `request_id_rules: BTreeMap<String, Vec<String>>`（按协议映射字段路径列表），`validate_vendor` 校验头名/路径格式、数量与长度；在 `config.rs` 测试覆盖规则解析与校验
- [x] 3.2 `failover.rs`：在 `attempt_once` 读响应头、`read_json_success`/`convert_json_response` 读原始 JSON、`prime_stream` 读原始 `SseEvent` 三处按「规则 > 候选头 > 响应体 id > 流首事件 id」提取上游 ID 并记来源；`AttemptLog` 增加 `upstream_request_id` 与 `upstream_id_source`（`#[serde(default)]`）；未识别时生成脱敏截断、最多 10 条的候选快照 `upstream_id_candidates`（排除敏感头，不存完整响应）；在 `tests/logging.rs` 用 `MockUpstream` 覆盖响应头命中、仅响应体命中、流首事件命中、失败切换各记各的、无响应留空、跨协议仍取原始值
- [x] 3.3 候选安全单测：敏感响应头被过滤、值截断并脱敏、已识别时不保存候选、超过 10 条截断；在 `failover.rs` 或 `tests/logging.rs` 验证

## 4. 上游请求 ID 矫正与厂商规则

- [x] 4.1 `store.rs`：新增 `update_attempt_request_id(log_id, attempt_index, value, source)` 重写该行 `attempts` JSON；在 `store.rs` 测试覆盖仅改目标尝试、越界安全返回错误
- [x] 4.2 `service.rs` / `commands.rs` / `lib.rs`：新增命令 `update_attempt_request_id`、`set_request_id_rule(vendor_id, protocol, rule)`（写 `Quirks` 并持久化/重载，空规则恢复自动）；在 `tests/service.rs` 覆盖保存规则后新请求自动按规则命中、清空后恢复自动、当前条按新规则刷新
- [x] 4.3 前端：日志展开尝试行显示上游请求 ID、来源徽标、未识别候选数；统一面板（候选单选、手动输入 `header:`/`body:`/`sse:`、仅本次 / 保存为「厂商 × 协议」规则）；api/类型/缓存失效；更新 `LogsPage.test.tsx` 覆盖矫正保存、仅本次、手动输入与未识别展示
- [x] 4.4 厂商编辑 `VendorFormDialog.tsx`：高级选项区显示与清除上游请求 ID 规则（或“自动识别”状态）；更新对应页面测试（`VendorsPage.test.tsx` 若涉及）

## 5. 会话标识落库与按会话分组

- [x] 5.1 `failover.rs` / `logs.rs`：`LogContext`/`RequestLog`/`RequestLogRow` 增加 `session_key`，从 `Engine::handle` 既有 `extract_session_key` 结果传入（无视 `session_affinity` 开关都记录）；在 `tests/logging.rs` 断言会话头、请求体字段、哈希三种来源写入正确
- [x] 5.2 `store.rs`：新增 `page_log_sessions(limit, offset, ok, vendor_id)`（先按筛选过滤再按 `session_key` 聚合，`NULL` 归未归属，返回请求数/失败数/起止时间/厂商与模型、按最新时间倒序与总数）与会话内请求分页复用；在 `store.rs` 测试覆盖聚合、筛选、分页与 NULL 分组
- [x] 5.3 `service.rs` / `commands.rs` / `lib.rs`：新增 `log_sessions_page`、`log_session_logs_page` 命令；在 `tests/service.rs` 覆盖同一会话跨请求聚合与旧日志未归属
- [x] 5.4 `LogsPage.tsx` / `api.ts` / `types.ts` / `queries.ts` / `i18n/zh.ts`：新增「分组方式：不分组 / 按会话分组」切换、会话卡片列表（请求数/失败数/时间范围/厂商·模型/分页）、展开查看会话内请求（复用日志行组件与会话内分页）、筛选在两视图一致、会话标识截断可复制、未归属展示；在 `LogsPage.test.tsx` 覆盖切换分组、同会话聚合、展开、筛选后分组与切回不分组

## 6. 集成校验与文档

- [ ] 6.1 `docs/spec-coverage.md` 补充新规格场景的覆盖映射并通过 `scripts/check-spec-coverage.mjs`
- [ ] 6.2 运行 `npm run check`（Rust fmt/clippy/test、前端 lint/typecheck/test/build）全部通过
- [x] 6.3 文档同步：`README.md` / `README.en.md`（日志页分页、请求 ID 响应头、会话分组）、`docs/acceptance.md` 日志验收项；确认与实现一致

## Workflow follow-up

- 归档该变更（`/opsx:archive`），将增量规格合并进主规格。
- 用真实 GLM 请求核对响应头名，确认后补充内置候选头或预置规则并回归。
