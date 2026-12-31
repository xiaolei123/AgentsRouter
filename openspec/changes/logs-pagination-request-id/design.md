# Design

## Context

动机见 proposal.md「Why」。与实现相关的现状：

- 日志页数据来自 SQLite `request_logs` 表，保留 7 天 / 5000 条（`logs.rs:23-25`）。前端固定调用 `recentLogs(200)`，实时追加后 `slice(0, 200)`（`queries.ts`），导致超过 200 条看不到；后端 `recent_logs` 命令上限是 5000（`commands.rs:285`）。
- 请求日志写入路径：`Engine` 结束请求 → `LogContext.build_log`（`failover.rs:1586`）→ `LogSink::record` → `LogWriter` 后台批量 `INSERT` → 广播事件。日志表当前只有自增 `id` 作为标识，没有请求 ID 与会话标识。
- 会话标识已经存在：`session::extract_session_key(headers, body, &ir)` 在 `Engine::handle` 中计算（`failover.rs:444`），只用于会话粘性；优先级为会话头 → 请求体字段 → 系统提示 + 前两条用户消息哈希。
- 上游响应头在 `attempt_once` 里已完整拿到（`TransportResponse.headers`），目前只读 `content-type`/`retry-after`；非流式原始 JSON 在 `read_json_success`/`convert_json_response` 里仍在；流式原始 `SseEvent` 在 `prime_stream` 解码前可得。统一 `StreamEvent` 不带上游响应 id，因此抓上游 id 必须在转换前。
- 厂商 `Quirks` 以 JSON 存于 `vendors.quirks` 列，新增可选字段自动兼容旧数据；`VendorFormDialog` 已有「高级选项」区可扩展。
- `request_logs` 的 schema 版本机制在 `store.rs`：`MIGRATIONS` 数组按下标逐级升级，当前 `SCHEMA_VERSION = 2`。
- 现有测试用 `MockUpstream` 构造任意响应头/响应体，可覆盖各协议 × 流式/非流式 × 成功/失败。

## Goals / Non-Goals

**Goals:**

- 日志页按页读取（每页 200），服务端完成筛选计数与分页，前端能翻到任意页，筛选变化回到第一页。
- 本机请求 ID 全路径存在、返回响应头、写入请求日志与运行日志。
- 上游请求 ID 按「厂商规则 > 内置候选头 > 响应体 id > 流首事件 id」自动识别，带来源；未识别时留候选快照。
- 矫正与「厂商 × 协议」规则保存，保存后后续请求自动生效；规则可改可撤销。
- 请求日志保存会话标识；日志页可切「不分组 / 按会话分组」，筛选两视图一致。

**Non-Goals:**

- 不改变保留上限（5000 条 / 7 天）与现有统计口径。
- 不保存完整响应头/响应体，不回溯旧日志的请求 ID 或按新规则回填历史。
- 不做会话详情页/独立页面，只在日志页内切换分组。
- 不自动猜测上游 ID，识别不到就是空。
- 不改协议转换逻辑与 `PassThrough` 行为，只在转换前旁路读取。

## Decisions

### D1. 分页：服务端 `LIMIT/OFFSET` + 筛选计数

新增 `Store::page_request_logs(limit, offset, ok, vendor_id)`：

- 用一组固定参数化条件 `(?1 IS NULL OR ok = ?1) AND (?2 IS NULL OR vendor_id = ?2)` 同时算 `COUNT(*)` 与分页查询；另用一条 `COUNT(*)` 给出全部日志数（界面显示 `命中 / 全部`）。
- `Store::list_log_vendor_ids()` 返回日志中出现过的厂商 id 去重排序，供筛选下拉完整列出（不依赖当前页）。
- `LogPage { items, total, all_total, vendor_ids }` 作为新命令 `recent_logs_page(limit, offset, ok, vendor_id)` 的返回值；`recent_logs` 保留不动。
- 前端 `KEYS.logs(query)` 以 `limit/offset/ok/vendorId` 为 query key；筛选变化 `setPage(0)`；`placeholderData: previous` 避免翻页时闪空。
- 实时追加事件：遍历日志查询缓存，**offset = 0 的页**按筛选条件把新日志插入并更新 `total`/`all_total`（按 `id` 去重），其他页失效后按需重拉（`queries.ts`）。
- 理由：日志上限 5000，`OFFSET` 分页开销可忽略；实现比游标分页简单，页码与总数天然可得。
- 备选（被否）：游标分页（`before_id`）。无法给出总页数，且实时插入会使游标语义复杂。
- 已知限制：翻页期间若有新请求落入前面页，offset 会轻微偏移；刷新/回到第一页即恢复，接受。

### D2. 本机请求 ID：在网关入口生成，贯穿引擎与日志

- 新增 `generate_request_id()`（复用 `protocol::common::new_id` 风格，形如 `req_<32 hex>`，用 uuid v4）。
- `gateway::dispatch` 在进入业务校验之前生成一次请求 ID，随 `Engine::handle` 传入（`handle` 增加参数或把 headers 扩展为上下文结构）；所有早退响应（401/403/404/413/415/400）与 `outcome_response` 的四种 `Outcome` 都附带 `x-agents-router-request-id` 响应头。`EXPOSE_HEADERS` 加上该头名。
- `Engine::handle` 把请求 ID 写入 `LogContext`，所有结束路径（含 `log_early`、探测回放、取消）都能拿到；`RequestLog`/`RequestLogRow` 增加 `request_id: Option<String>`。
- 同时把请求 ID 作为 `tracing` 字段写入 `failover.rs` 的四处运行日志事件与关键服务事件，便于与 `data/logs/` 对照。
- 理由：入口生成保证任何响应都有 ID，会话/上游 ID 都是可选补充。
- 备选（被否）：由客户端携带 `x-request-id` 优先。会增加“可信来源”与校验问题，本变更不采用；后续如需可再加。

### D3. 上游请求 ID：在转换前旁路提取

提取点与优先级：

1. **响应头**（`attempt_once` 拿到 `TransportResponse` 后立即读，成功/失败、流式/非流式都有）：先查该厂商该协议的已保存规则（D5），再按内置候选头顺序 `x-request-id`、`request-id`、`x-trace-id`、`apim-request-id`、`x-amzn-requestid` 查找，大小写不敏感。
2. **响应体**（非流式）：在 `convert_json_response`/`read_json_success` 读取原始 `json` 后、协议转换之前取 `id`；也检查 `request_id` 字段（若存在）。
3. **流首事件**（流式）：在 `prime_stream` 解析出原始 `SseEvent` 后、交给 `StreamTap`/解码器之前，按协议取：Messages `message_start.message.id`、Responses `response.created.response.id` / `response.completed.response.id`、Chat 首个 chunk 的 `id`。后台 `Pump` 仍可继续补充（取到即停）。
4. 都没有则为空。

记录在 `AttemptLog`（`attempts` JSON 内，`#[serde(default)]` 兼容旧日志，无需迁移）：

- `upstream_request_id: Option<String>`：最终采用的值；
- `upstream_id_source: Option<String>`：`header:<name>`、`body:<path>`、`sse:<path>`、`manual` 或 `rule:<来源>`；界面据此显示来源徽标。

值做长度上限（如 256 字符）与脱敏（走现有 `Redactor`），不进响应头、不写运行日志（运行日志只带本机请求 ID）。

理由：响应头在流开始前就能拿到，是首选；跨协议转换后输出 id 是本地重新生成的，必须在转换前抓原始值。备选（被否）：让统一 `StreamEvent` 携带上游 id。会改协议层数据模型并波及所有编码器，收益小。

### D4. 未识别时的候选快照

`AttemptLog` 增加 `upstream_id_candidates: Vec<UpstreamIdCandidate>`，每项 `{ source: String, label: String, value: String }`：

- 仅在本次尝试**未识别**上游 ID 时生成，最多 10 条。
- 响应头：只取 non-sensitive 头（排除 `set-cookie`、`authorization`、`x-api-key` 等），名字小写，值脱敏并截断到 128 字符。
- 响应体/流首事件：只取一层或常见路径的标量 id 字段（如 `$.id`、`$.request_id`、`$.message.id`、`$.response.id`），不保存完整 JSON。
- 已识别时不存候选，控制日志体积。

### D5. 矫正与规则：规则存 `Quirks`，按「厂商 × 协议」

- `Quirks` 新增可选字段 `request_id_rules: BTreeMap<String, Vec<String>>`（键是协议字符串 `chat_completions`/`responses`/`messages`，值是字段路径列表，按优先级）。值格式：`header:<name>` / `body:<json 路径>` / `sse:<json 路径>`；保存前在 `validate_vendor` 校验格式与长度（头名合法、路径非空、数量上限如 8）。
- 提取时先看厂商该协议规则，命中即用；否则内置逻辑（D3）。空规则 = 自动识别。
- 矫正入口（日志展开 → 尝试轨迹）：
  - **仅本次**：把当前日志该尝试的 `upstream_request_id` 改成选定/输入的值、`upstream_id_source = "manual"`，并写入存储（`Store::update_attempt_request_id(log_id, attempt_index, value, source)` 重写该行 `attempts` JSON），不修改规则，不影响其他日志。
  - **保存为规则**：写回厂商 `Quirks.request_id_rules[protocol]` 并持久化、重载快照；同时按新规则重新读取本次尝试的候选/已捕获值刷新当前这条（能取到才刷新，否则留空）。
  - 手动输入：接受 `header:<name>`、`body:<path>`、`sse:<path>` 文本，校验格式后保存。
- 界面同步：厂商编辑「高级选项」新增「上游请求 ID 提取规则」只读/可编辑列表，支持改字段或清空恢复自动。
- 理由：复用 `Quirks` JSON 无需迁移，旧厂商配置天然兼容；粒度到协议能覆盖同一厂商 OpenAI/Anthropic 端点字段不同的情况。
- 备选（被否）：新建 `vendor_request_id_rules` 表。要迁移且 `Quirks` 已有同类“厂商方言”职责。

### D6. 会话标识：复用 `extract_session_key`，落列 + 分组聚合

- `RequestLog`/`RequestLogRow` 增加 `session_key: Option<String>`；`LogContext` 从 `Engine::handle` 已算出的会话 key 传入（即使 `session_affinity` 关闭也计算并记录，保证分组可用）。
- 存储：`MIGRATION_3` 增加 `session_key TEXT`、`request_id TEXT` 可空列与索引 `idx_request_logs_session ON request_logs(session_key, id DESC)`；`SCHEMA_VERSION = 3`。
- 分组查询 `Store::page_log_sessions(limit, offset, ok, vendor_id)`：
  - 先按现有筛选条件过滤请求日志，再 `GROUP BY session_key`（`NULL` 归为未归属，用显式空串或哨兵键在 Rust 侧映射）。
  - 每组返回：会话标识、请求数、失败数、起止时间、涉及厂商 id 列表、涉及模型列表、最新日志 id / 时间；按最新时间倒序分页，返回会话总数。
  - 会话内请求复用 `page_request_logs` 并加 `session_key` 过滤条件（同一筛选参数）。
- 前端：日志页加「分组方式」切换（不分组 / 按会话分组）。分组视图显示会话卡片列表（含汇总与分页），点击展开加载该会话的请求列表（会话内分页）；会话标识截断显示、可复制；`null` 显示「未归属会话」。结果/厂商筛选在两种视图共用同一组状态。
- 理由：会话 key 已存在且经过测试；新增一列 + 聚合查询即可，不改变粘性逻辑。
- 备选（被否）：用 `attempts`/模型字段拼临时会话。不可靠且无法跨重启稳定。
- 已知限制：哈希兜底会话把“前缀相同的不同对话”合并；客户端传 `metadata.user_id` 时是用户级粒度。这是既有会话粘性口径，界面显示会话标识供用户辨认。

### D7. 界面与交互

- **分页**：列表底部「上一页 / 下一页 + 页码」，顶部显示 `命中 / 全部` 与 `第 n / m 页`；只有一页时不显示翻页控件；翻页时收起已展开行。
- **请求 ID**：日志摘要行/展开详情显示本机请求 ID（可复制）；尝试轨迹每条显示上游请求 ID 与来源徽标；未识别显示「未识别」+ 候选数 + 选择入口；有值显示「矫正」入口。统一面板：候选单选项、手动输入、`仅本次` / `保存为该厂商该协议规则` 两个动作。
- **分组**：切换控件与现有筛选栏同行；会话卡片显示 `请求数 / 失败数 / 时间范围 / 厂商·模型`；展开后复用现有日志行组件。
- 文案加入 `src/i18n/zh.ts`；遵循现有按钮、Badge、面板样式与 `select-text` 白名单（ID 可复制）。

### D8. 兼容性与升级

- `MIGRATION_3` 只加可空列与索引，旧行自动为 `NULL`；旧日志请求 ID 显示为空、会话归「未归属会话」；旧 `AttemptLog` 无新字段由 `#[serde(default)]` 兼容。
- `recent_logs` 命令保留（兼容既有调用/测试）；新命令 `recent_logs_page`、`log_sessions_page`、`log_session_logs_page`、`update_attempt_request_id`、`set_request_id_rule`。
- 实时事件 `request-log-appended` 结构只增字段，前端旧逻辑兼容。

## Risks / Trade-offs

- [offset 分页在实时插入时页码漂移] → 计数与当前页可能相差少量记录；第一页实时更新保持稳定，翻页后失效重拉即可恢复；可接受。
- [候选快照可能含敏感头或过长值] → 头名黑名单 + 值脱敏截断 + 条数上限；只存“像 ID 的字段”，不存完整响应。
- [会话哈希把不同对话合并] → 复用现有粘性口径并在界面显示会话标识；不改变提取规则，避免两套口径。
- [上游完全不返回 ID 或响应头名特殊] → 自动留空并保存候选，用户点选/手输后保存规则；连接失败等无响应场景无法提供候选，只能留空。
- [规则保存后改变该厂商全部请求的提取方式] → 保存前在界面明确提示作用范围（厂商 × 协议）；规则可随时改为自动。
- [旧日志无法矫正/选字段] → 无候选快照，界面只显示未记录；不报错。规则变更不回填历史。
- [新增列与聚合查询的性能] → 日志上限 5000 条，`GROUP BY session_key` 在此规模下开销可接受；索引 `(session_key, id DESC)` 支持会话内翻页。
- [运行日志包含本机请求 ID 后与既有脱敏测试冲突] → 请求 ID 非敏感，测试只断言不含密钥；需确保现有 `run_logs` 测试继续通过。

## Migration Plan

- 启动时自动执行 `MIGRATION_3`，旧库升级到 3；回滚到旧版本程序会因 `user_version=3 > SCHEMA_VERSION=2` 被拒绝打开——这是现有版本保护机制，回滚需先备份或降级 DB；本变更不提供自动降级。
- 回滚代码即回退提交；已生成的 `request_id`/`session_key` 列留在库中不影响旧逻辑（旧程序拒绝打开新库版本，需注意）。
- 文档同步：`openspec/specs/observability/request-log`、新增两个能力规格、`docs/spec-coverage.md`、README、`docs/acceptance.md`。

## Open Questions

- GLM 响应头实际是否返回 `request-id`/`x-request-id` 需一次真实请求确认后写入内置候选或预置规则；不阻塞实现——未确认时走候选快照，由用户点选即可。
