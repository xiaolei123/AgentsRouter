# Proposal: logs-pagination-request-id

## Why

日志页现在固定只显示最近 200 条：前端写死 `recentLogs(200)`、实时追加也截断到 200，而数据库实际保留 5000 条，且日志本身没有请求级标识，排查时既翻不到更早的记录，也无法把一条日志和上游厂商的请求对账。这次把三件事一起解决：日志分页翻到任意一页、为每条请求记录一个可靠的请求 ID（本机请求 ID 必选、上游请求 ID 自动识别并可按厂商规则矫正）、按会话分组查看日志。

## What Changes

- **日志分页**：日志页按每页 200 条读取，提供上一页 / 下一页；筛选（结果、厂商）变化时回到第一页；实时追加只更新第一页缓存。分页查询在数据库侧按筛选条件统计总数、按 `id` 倒序 `LIMIT/OFFSET`，并返回日志中出现过的厂商 id 供筛选下拉完整列出。
- **本机请求 ID**：每次客户端请求生成一个本机请求 ID（如 `req_<hex>`），所有模型、所有协议、流式/非流式、失败/取消/未知模型/网关早退响应都携带；通过响应头返回客户端，并写入请求日志与运行日志。
- **上游请求 ID（自动识别）**：每次尝试尽力提取上游厂商的请求 ID：优先厂商规则（可配置的响应头名），否则按候选响应头顺序探测，再兜底到响应体/流首事件的 id 字段；记录 ID 值与来源（如 `header:x-request-id`、`body:$id`、`sse:message_start:$message.id`）。抓不到时不猜测，留空并保存本次响应中“像 ID 的候选字段”快照（脱敏、截断、最多 10 条）。
- **上游请求 ID 的矫正与规则**：日志展开的尝试轨迹里，用户可对识别出的上游请求 ID 点「矫正」，或对未识别的点「选择字段」；统一面板列出本次候选字段并支持手动输入字段路径。可只改当前这一条，或保存为「厂商 × 协议」规则；保存后该厂商/协议之后的所有请求自动按新规则提取。厂商编辑里可查看、修改或恢复为自动识别。规则变更只对新请求生效（当前这一条可顺带按新规则刷新，若该值仍可取得）。
- **按会话记录与分组查看**：每次请求在入口计算出的会话标识（会话粘性使用的同一 K 值）写入请求日志的 `session_key` 列；日志页新增「分组方式：不分组 / 按会话分组」。按会话分组时展示会话列表（请求数、失败数、起止时间、涉及厂商/模型、最新时间），可展开查看该会话下的请求（该会话内仍分页）；结果/厂商筛选在两种视图下都生效。
- **明确不做**：不改保留上限（仍为 7 天 / 5000 条）；不请求或存储完整响应体/对话内容；不回溯旧日志的请求 ID（旧日志缺字段按空处理）；不对历史日志按新规则回填；不做报告。
- **BREAKING**：无（新增数据库迁移 v3 增加可空列，旧数据自动兼容；`recent_logs` 命令保留，新增 `recent_logs_page`）。

## Capabilities

### New Capabilities

- `observability/request-id`：请求 ID 体系——本机请求 ID 的生成、返回与记录，上游请求 ID 的自动识别（响应头 / 响应体 / 流首事件）、来源标记、候选快照，以及识别错误或未识别时的矫正与「厂商 × 协议」提取规则（保存后全面生效、可恢复自动）。
- `observability/session-log`：按会话记录与查看请求日志——会话标识写入日志，日志页可切换「不分组 / 按会话分组」，会话列表聚合与展开到会话内请求分页，筛选在两种视图下一致。

### Modified Capabilities

- `observability/request-log`：原「查看与筛选日志」扩展为分页读取（每页 200、上一页/下一页、筛选重置页码、实时追加只影响第一页）；「记录每次请求」补充记录本机请求 ID 与会话标识；明确日志记录不因分页或分组丢失；保留策略与敏感内容约束不变。

## Impact

- **`crates/ar-core/src/store.rs`**：`SCHEMA_VERSION` 升级到 3，新增 `MIGRATION_3`（`request_logs` 加 `session_key`、`request_id` 可空列与索引）；新增 `page_request_logs`、`list_log_vendor_ids`、会话聚合分页查询；`RequestLogRow` 增加字段。
- **`crates/ar-core/src/logs.rs`**：`RequestLog` / `LogWriter` 增加 `request_id`、`session_key`；新增 `LogPage` 与分页读取函数；`MAX_ROWS`、保留策略不变。
- **`crates/ar-core/src/failover.rs` / `gateway.rs`**：请求入口生成/透传本机请求 ID、会话标识入日志；在 `attempt_once` 响应头、`read_json_success` 原响应、`prime_stream` 的 SSE 事件处提取上游请求 ID 与候选；保存规则后的读取与矫正入口。
- **`crates/ar-core/src/config.rs` / `snapshot.rs` / `service.rs`**：厂商 `Quirks` 增加上游请求 ID 规则字段（JSON 兼容）；服务层新增分页、会话聚合、上游 ID 矫正/保存规则等方法。
- **`src-tauri/src/commands.rs` / `lib.rs`**：注册 `recent_logs_page`、会话相关命令、矫正/规则命令。
- **`src/lib/api.ts` / `types.ts` / `state/queries.ts` / `pages/LogsPage.tsx` / `i18n/zh.ts`**：分页控件与筛选计数；请求 ID 展示/复制/来源标记；矫正/选择字段面板；分组模式切换与会话视图；厂商编辑区增加上游请求 ID 规则。
- **文档**：`openspec/specs/observability/request-log`、新增两个能力规格；`docs/spec-coverage.md`、README、`docs/acceptance.md` 的日志说明同步。
- **兼容性**：旧数据库升级后 `request_id`/`session_key` 为空，界面归为“未记录/未归属会话”；`recent_logs` 命令保留不变；不改变统计与当日用量的聚合口径。
