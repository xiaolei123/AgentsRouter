# 规格场景覆盖审计

本表对照 `openspec/specs/` 下的主规格（含从 `local-ai-router-mvp`、`usage-speed-cache-metrics` 归档的主规格，以及 `desktop-app/window-behavior` 的预置映射），把每个 Requirement 的每个 Scenario 对应到自动化测试或验收项。

- 覆盖总数：12 份主规格 / 135 条需求 / 243 个场景，另含待归档 `desktop-app/window-behavior` 的 4 条需求 / 19 个场景；本表逐条列出，无遗漏（由 `scripts/check-spec-coverage.mjs` 在 `npm run check` 中自动校验）。
- **Rust 单元测试**（`crates/ar-core/src/...` 内的 `#[test]`）与 **Rust 集成测试**（`crates/ar-core/tests/*.rs`，表中写 `Rust IT`）由 `cargo test --workspace` 执行。
- **前端测试**（`src/**/*.test.tsx`）由 `npm run test` 执行。
- **真机 A-x**：已在当前 Windows 机器上以 `npm run tauri dev` / 发布版可执行文件 + 本地模拟上游实际走查通过的项，记录见 [acceptance.md](acceptance.md) 的「真机走查记录」。
- **手工 M-x**：仍需人工在真实客户端 / 真实厂商密钥 / 干净 Windows 环境验证的验收项，清单见 [acceptance.md](acceptance.md) 的「待人工验证清单」。

> 说明：Rust 测试名前的模块路径与源码一致，例如 `config::normalizes_missing_v1` 在 `crates/ar-core/src/config.rs`，`failover::primary_fails_secondary_succeeds_non_stream` 在 `crates/ar-core/tests/failover.rs`。为了简洁，表中 `Rust` 前缀指单元测试，`Rust IT` 前缀指集成测试。

## 1. 客户端接入指引（desktop-app/connect-guides）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 提供可复制的接入信息 | 复制地址 | 前端 ConnectPage.test「展示带 /v1 与不带 /v1 两种地址、掩码密钥并支持一键复制」 |
| 提供可复制的接入信息 | 复制密钥 | 前端 ConnectPage.test「展示带 /v1 与不带 /v1 两种地址、掩码密钥并支持一键复制」 |
| 分客户端的接入指引 | Codex 指引 | 前端 ConnectPage.test「四份客户端指引包含协议、地址、密钥填法与当前模型名」；guides.test 快照；手工 M-8（真实 Codex） |
| 分客户端的接入指引 | Claude Code 指引 | 前端 ConnectPage.test「四份客户端指引…」；guides.test 快照；手工 M-9（真实 Claude Code） |
| 分客户端的接入指引 | ZCode 指引 | 前端 ConnectPage.test「四份客户端指引…」；guides.test 快照；手工 M-10（真实 ZCode 4.2.1） |
| 分客户端的接入指引 | 通用 OpenAI 兼容客户端指引 | 前端 ConnectPage.test「四份客户端指引…」；guides.test 快照；真机 A-2（按 Chat Completions 用 curl 通过出口） |
| 指引内容经过验证 | 按指引接入成功 | 手工 M-8 / M-9 / M-10（真实客户端版本验证）；自动化部分见前端 ConnectPage.test 与真机 A-2 |
| 地址随端口设置变化 | 修改端口后 | 前端 ConnectPage.test「指引中的地址跟随当前端口设置变化」；真机 A-1（设置页修改端口） |
| 推荐可用的模型名 | 列出模型 | 前端 ConnectPage.test「四份客户端指引…」 |
| 密钥校验关闭时的说明 | 关闭校验后的指引 | 前端 ConnectPage.test「关闭密钥校验后显示提示，并说明密钥栏可填任意非空内容」；guides.test「关闭密钥校验后每份指引…」 |
| 通过出口发送测试请求 | 测试成功 | 前端 ConnectPage.test「通过出口发送测试：成功显示厂商与耗时…」；Rust IT service::connection_test_outlet_test_logs_usage_and_events；真机 A-2 |
| 通过出口发送测试请求 | 测试失败 | 前端 ConnectPage.test「…失败显示原因与每次尝试的厂商」；Rust IT failover::all_failed_returns_primary_error_and_attempts_header |

## 2. 桌面外壳（desktop-app/shell）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 随应用启动服务 | 启动即可用 | 真机 A-1（启动应用自动起服务并显示地址）；Rust IT service::first_run_generates_access_key_and_writes_stay_in_data_dir |
| 服务启动失败时应用仍可用 | 端口冲突 | 前端 App.test「启动失败时显示原因，并可修改端口后恢复运行」；Rust IT service::update_settings_recovers_from_start_failure_and_keeps_stopped_state；真机 A-1（占用 7791 实测） |
| 关闭窗口不退出 | 关闭窗口 | 真机 A-1（WM_CLOSE 后窗口隐藏、进程存活、7788 仍监听）；手工 M-2 |
| 单实例运行 | 重复启动 | 真机 A-1（第二实例退出 0、仅一个进程、原窗口唤出）；手工 M-3 |
| 开机自启选项 | 开启自启 | 前端 SettingsPage.test「开机自启开关、打开数据目录与更新模型资料」；手工 M-4（需真实登录验证） |
| 开机自启选项 | 默认关闭 | 前端 SettingsPage.test「开机自启开关…」（默认未勾选）；手工 M-4 |
| 退出时停止服务 | 退出 | Rust IT gateway_http::starts_on_loopback_serves_and_stops（停止释放端口）；手工 M-5（托盘退出） |
| 不改写其他应用的配置 | 全程不触碰客户端配置 | 手工 M-6（真机比对客户端配置开关前后哈希） |
| 托盘菜单 | 复制地址 | 手工 M-5（托盘菜单「复制地址」） |
| 托盘菜单 | 托盘显示服务状态 | 手工 M-5（托盘菜单状态项与提示文字，实现见 src-tauri/src/lib.rs update_tray） |
| 数据存放位置 | 查看数据位置 | 前端 SettingsPage.test「展示服务状态、掩码密钥与数据目录，并可查看密钥」；Rust IT service::first_run_generates_access_key_and_writes_stay_in_data_dir |
| 运行日志文件 | 日志文件存在 | Rust IT run_logs::run_log_file_is_created_and_never_contains_plaintext_keys；真机 A-1 / A-2（logs 目录与脱敏检查） |
| 服务状态可见 | 显示运行中 | 前端 App.test「渲染布局、六个页签与服务运行状态」；真机 A-1 |
| 服务状态可见 | 显示未启动 | 前端 App.test「启动失败时显示原因，并可修改端口后恢复运行」「服务层初始化失败时界面仍打开并显示原因」；真机 A-1 |

## 3. 本地出口服务（gateway/local-endpoint）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 只在配置的本地地址监听 | 默认只监听回环地址 | Rust IT gateway_http::starts_on_loopback_serves_and_stops；Rust config::settings_validation |
| 只在配置的本地地址监听 | 用户修改端口 | Rust IT service::settings_update_rotates_key_without_restart_and_restarts_on_port_change；gateway_http::restart_binds_configured_new_port；前端 SettingsPage.test「保存监听地址、端口…」；真机 A-1 |
| 端口被占用时明确报错 | 端口冲突 | Rust IT gateway_http::port_in_use_fails_with_explicit_error_and_never_falls_back；service::update_settings_recovers_from_start_failure_and_keeps_stopped_state；前端 App.test；真机 A-1 |
| 提供 Chat Completions 端点 | Chat Completions 非流式 | Rust IT gateway_http::three_protocols_non_stream_and_stream_end_to_end；doc_examples::every_curl_example_in_the_docs_executes |
| 提供 Chat Completions 端点 | Chat Completions 流式 | Rust IT gateway_http::three_protocols_non_stream_and_stream_end_to_end；protocol_matrix::nine_combinations_stream_response |
| 提供 Responses 端点 | Responses 非流式 | Rust IT gateway_http::three_protocols_non_stream_and_stream_end_to_end；protocol_matrix::nine_combinations_request_and_non_stream_response |
| 提供 Responses 端点 | Responses 流式 | Rust IT gateway_http::three_protocols_non_stream_and_stream_end_to_end；protocol_matrix::nine_combinations_stream_response |
| 提供 Messages 端点 | Messages 非流式 | Rust IT gateway_http::three_protocols_non_stream_and_stream_end_to_end；protocol_matrix::nine_combinations_request_and_non_stream_response |
| 提供 Messages 端点 | Messages 流式 | Rust IT gateway_http::three_protocols_non_stream_and_stream_end_to_end；protocol_matrix::nine_combinations_stream_response |
| 路径规范化 | 客户端基地址带 /v1 | Rust IT gateway_http::three_path_forms_all_work；gateway::route_normalization_accepts_three_path_forms |
| 路径规范化 | 客户端基地址不带 /v1 | Rust IT gateway_http::three_path_forms_all_work；gateway::route_normalization_accepts_three_path_forms |
| 路径规范化 | 带自定义前缀 | Rust IT gateway_http::three_path_forms_all_work；protocol::path_matching_accepts_prefixes_but_not_subpaths |
| 出口访问密钥默认开启 | 首次运行自动生成 | Rust IT service::first_run_generates_access_key_and_writes_stay_in_data_dir；config::access_key_shape_and_constant_time_eq |
| 出口访问密钥默认开启 | 未携带密钥 | Rust IT gateway_http::access_key_rules |
| 出口访问密钥默认开启 | 两种鉴权头均可 | Rust IT gateway_http::access_key_rules；gateway::access_key_extraction |
| 允许关闭密钥校验 | 关闭校验 | Rust IT gateway_http::access_key_rules；前端 SettingsPage.test「关闭密钥校验时显示风险提示并提交保存」 |
| 校验 Host 头 | 非本机 Host | Rust IT gateway_http::host_header_must_be_loopback；gateway::host_check_accepts_loopback_only |
| 只接受 JSON 请求体 | Content-Type 不是 JSON | Rust IT gateway_http::json_content_type_and_valid_body_required |
| 只接受 JSON 请求体 | JSON 格式错误 | Rust IT gateway_http::json_content_type_and_valid_body_required |
| 支持跨源访问 | 预检请求 | Rust IT gateway_http::cors_preflight_and_cross_origin_requests_are_allowed |
| 支持跨源访问 | 浏览器内客户端跨源调用 | Rust IT gateway_http::cors_preflight_and_cross_origin_requests_are_allowed |
| 提供模型列表端点 | OpenAI 客户端读取 | Rust IT gateway_http::models_endpoint_supports_both_client_formats_and_single_lookup |
| 提供模型列表端点 | Anthropic 客户端读取 | Rust IT gateway_http::models_endpoint_supports_both_client_formats_and_single_lookup |
| 提供模型列表端点 | 查询单个模型 | Rust IT gateway_http::models_endpoint_supports_both_client_formats_and_single_lookup |
| 提供 token 估算端点 | 估算 token | Rust IT gateway_http::count_tokens_estimates_without_calling_upstream；gateway::token_estimation_is_positive_and_grows_with_input |
| 客户端断开时取消上游请求 | 流式响应中断开 | Rust IT failover::dropping_stream_receiver_ends_pump_without_switching；logging::client_disconnect_during_stream_logs_cancelled_and_keeps_health |
| 请求体大小限制 | 请求体超限 | Rust IT gateway_http::body_over_64_mib_is_rejected_with_413_and_never_sent_upstream |

## 4. 请求日志（observability/request-log）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 记录每次请求 | 成功请求 | Rust IT logging::successful_request_logs_losses_usage_first_byte_and_attempts；前端 LogsPage.test「展示当日用量汇总与日志列表」 |
| 记录每次请求 | 未通过鉴权的请求 | Rust IT logging::gateway_logs_only_authenticated_requests_and_redacts_client_error_body |
| 记录每次请求 | 日志带本机请求 ID 与会话标识 | Rust IT logging::logs_carry_local_request_id_and_session_key_and_upstream_id；logging::logs_keep_request_id_on_failure_cancel_unknown_and_stream；service::update_attempt_request_id_edits_only_target_log_and_session_grouping_works |
| 记录尝试轨迹 | 发生切换 | Rust IT logging::failover_logs_each_attempt_with_failure_class；前端 LogsPage.test「展开详情显示尝试轨迹、转换损失、用量与错误」 |
| 记录转换损失 | 损失可见 | Rust IT logging::successful_request_logs_losses_usage_first_byte_and_attempts；前端 LogsPage.test「展开详情…」 |
| 记录 token 用量 | 用量写入日志 | Rust IT logging::successful_request_logs_losses_usage_first_byte_and_attempts；service::connection_test_outlet_test_logs_usage_and_events；前端 LogsPage.test「展开详情…」 |
| 不记录敏感内容 | 错误信息脱敏 | Rust IT logging::failed_request_logs_error_redacted_and_truncated；redact::replaces_all_configured_secrets |
| 不记录敏感内容 | 错误信息截断 | Rust IT logging::long_error_message_is_truncated_to_500_chars；redact::truncates_to_500_chars_after_redaction |
| 日志保留策略 | 超出条数 | Rust logs::retention_keeps_at_most_max_rows；store::request_logs_round_trip_and_prune |
| 日志保留策略 | 超出天数 | Rust logs::retention_drops_logs_older_than_seven_days_with_fake_clock |
| 查看与筛选日志 | 筛选失败请求 | 前端 LogsPage.test「按结果与厂商筛选日志」；Rust store::request_logs_page_filters_counts_and_vendor_ids |
| 查看与筛选日志 | 实时追加 | 前端 LogsPage.test「实时追加新请求到列表顶部并刷新当日用量」；src/state/queries.test.ts「第一页命中筛选时插入顶部并更新总数」；Rust IT logging::broadcast_receiver_gets_new_logs_in_order；真机 A-2 |
| 查看与筛选日志 | 超过一页时分页 | 前端 LogsPage.test「超过一页时按页读取并可翻页；筛选重置到第一页」；Rust logs::recent_logs_page_returns_items_totals_and_vendor_ids |
| 查看与筛选日志 | 翻页读取对应记录 | 前端 LogsPage.test「超过一页时按页读取并可翻页；筛选重置到第一页」；Rust store::request_logs_page_filters_counts_and_vendor_ids |
| 查看与筛选日志 | 筛选变化回到第一页 | 前端 LogsPage.test「超过一页时按页读取并可翻页；筛选重置到第一页」 |
| 查看与筛选日志 | 筛选下拉列出全部厂商 | Rust store::request_logs_page_filters_counts_and_vendor_ids；logs::recent_logs_page_returns_items_totals_and_vendor_ids；logs::log_sessions_page_returns_sessions_and_totals |
| 当日用量汇总 | 按厂商汇总 | Rust store::usage_aggregation_groups_by_vendor_and_model_within_day；前端 LogsPage.test「展示当日用量汇总与日志列表」；真机 A-2 |
| 当日用量汇总 | 当日按本地时区 | Rust store::day_start_honors_timezone_offset；Rust IT service::today_usage_and_stats_follow_local_day |
| 可以清空日志 | 清空 | Rust logs::clear_removes_buffered_and_stored_logs；前端 LogsPage.test「清空日志需确认，确认后列表清空且当日用量归零」 |
| 记录真实首字时间 | 流式请求记录首字时间 | Rust IT logging::streaming_logs_first_token_time_and_other_cases_leave_it_empty |
| 记录真实首字时间 | 首字前失败或取消为空 | Rust IT logging::streaming_logs_first_token_time_and_other_cases_leave_it_empty |
| 记录真实首字时间 | 非流式为空 | Rust IT logging::streaming_logs_first_token_time_and_other_cases_leave_it_empty |
| 记录真实首字时间 | 旧日志回退 | Rust stats::first_token_time_is_preferred_and_decode_ms_only_counts_eligible_streams；前端 LogsPage.test「旧日志没有真实首字时间时回退响应头时间计算首字与速度」；format.test「有效首字时间优先真实首字时间，旧日志回退响应头时间」 |
| 记录真实首字时间 | 升级保留旧日志 | Rust store::migrating_from_v1_keeps_old_logs_and_adds_null_first_token_ms |

## 4.1 请求 ID（observability/request-id）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 生成并返回本机请求 ID | 成功请求带本机请求 ID | Rust IT gateway_http::every_response_carries_local_request_id；stream_response_carries_request_id |
| 生成并返回本机请求 ID | 失败与早退也带本机请求 ID | Rust IT gateway_http::every_response_carries_local_request_id |
| 生成并返回本机请求 ID | 浏览器客户端读取 | Rust IT gateway_http::every_response_carries_local_request_id |
| 本机请求 ID 写入请求日志与运行日志 | 请求日志包含本机请求 ID | Rust IT logging::logs_carry_local_request_id_and_session_key_and_upstream_id；logging::logs_keep_request_id_on_failure_cancel_unknown_and_stream |
| 本机请求 ID 写入请求日志与运行日志 | 流式请求先返回后落库 | Rust IT logging::logs_keep_request_id_on_failure_cancel_unknown_and_stream；logging::upstream_id_extraction_from_body_and_stream_first_event |
| 本机请求 ID 写入请求日志与运行日志 | 运行日志可按请求 ID 搜索 | Rust IT run_logs::run_log_file_is_created_and_never_contains_plaintext_keys；failover.rs 四处 tracing 事件带 request_id 字段 |
| 自动识别上游请求 ID | 从响应头识别 | Rust upstream_id::builtin_header_is_recognized；IT logging::logs_carry_local_request_id_and_session_key_and_upstream_id |
| 自动识别上游请求 ID | 从响应体兜底 | Rust upstream_id::body_fallback_and_rule_priority；IT logging::upstream_id_extraction_from_body_and_stream_first_event |
| 自动识别上游请求 ID | 从流首事件兜底 | Rust upstream_id::sse_first_event_ids_by_protocol；IT logging::upstream_id_extraction_from_body_and_stream_first_event |
| 自动识别上游请求 ID | 每次尝试分别记录 | Rust upstream_id 单测与 failover 尝试轨迹（AttemptTrace 携带各自结果）；IT logging::failover_logs_each_attempt_with_failure_class |
| 自动识别上游请求 ID | 没有可用响应时不伪造 | Rust IT logging::logs_keep_request_id_on_failure_cancel_unknown_and_stream |
| 自动识别上游请求 ID | 跨协议转换仍保留上游 ID | Rust IT logging::successful_request_logs_losses_usage_first_byte_and_attempts（跨协议）；upstream_id::sse_first_event_ids_by_protocol |
| 记录未识别时的候选字段 | 未识别时生成候选 | Rust upstream_id::header_candidates_exclude_sensitive_and_truncate；IT logging 流式/失败用例；前端 LogsPage.test「展开日志显示本机请求 ID 与会话标识…」 |
| 记录未识别时的候选字段 | 已识别时不保存候选 | Rust upstream_id::builtin_header_is_recognized；IT logging::logs_carry_local_request_id_and_session_key_and_upstream_id |
| 记录未识别时的候选字段 | 候选不含敏感与完整内容 | Rust upstream_id::header_candidates_exclude_sensitive_and_truncate；candidates_are_capped_at_ten |
| 矫正与选择提取规则 | 从候选矫正并保存为规则 | Rust IT service::request_id_rule_applies_to_future_requests_and_reset_restores_auto；前端 LogsPage.test「矫正上游请求 ID：仅本次与保存为规则」 |
| 矫正与选择提取规则 | 只改当前这一条 | Rust store::update_attempt_request_id_only_touches_target_attempt；IT service::update_attempt_request_id_edits_only_target_log_and_session_grouping_works；前端 LogsPage.test「矫正上游请求 ID…」 |
| 矫正与选择提取规则 | 手动输入字段路径 | Rust config::request_id_rules_round_trip_and_validate；前端 LogsPage.test「矫正上游请求 ID…」 |
| 矫正与选择提取规则 | 旧日志无候选不能矫正 | 前端 LogsPage.test「旧日志没有请求 ID 与会话标识时显示未记录与未归属会话」（无候选仍可手动输入，不报错） |
| 规则作用范围与优先级 | 保存规则后后续请求自动命中 | Rust IT service::request_id_rule_applies_to_future_requests_and_reset_restores_auto；upstream_id::header_fallback_wins_over_builtin_body_but_loses_to_rule_body |
| 规则作用范围与优先级 | 规则只影响对应协议 | Rust IT service::request_id_rule_applies_to_future_requests_and_reset_restores_auto（按 chat_completions 生效，不涉及其他协议） |
| 规则作用范围与优先级 | 恢复自动识别 | Rust IT service::request_id_rule_applies_to_future_requests_and_reset_restores_auto；前端 VendorsPage.test「厂商编辑的高级选项显示并清除上游请求 ID 规则」 |
| 规则作用范围与优先级 | 规则变更不回溯 | Rust store::update_attempt_request_id_only_touches_target_attempt；规则变更只影响后续请求 |

## 4.2 会话日志（observability/session-log）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 日志记录会话标识 | 请求带会话头 | Rust IT logging::logs_carry_local_request_id_and_session_key_and_upstream_id |
| 日志记录会话标识 | 请求体提供会话标识 | Rust session::body_fields_then_conversation_hash；IT logging 会话标识写入链路 |
| 日志记录会话标识 | 无会话信息时使用会话哈希 | Rust IT logging::logs_keep_request_id_on_failure_cancel_unknown_and_stream；session::body_fields_then_conversation_hash |
| 日志记录会话标识 | 旧日志归为未归属 | Rust store::migrating_to_v3_keeps_old_logs_with_null_request_id_and_session_key；page_log_sessions_groups_filters_and_isolates_unnamed；前端 LogsPage.test「旧日志没有请求 ID 与会话标识…」 |
| 日志按会话分组查看 | 切换到按会话分组 | 前端 LogsPage.test「按会话分组展示会话列表、展开会话并按筛选生效」 |
| 日志按会话分组查看 | 同一会话聚合 | Rust store::page_log_sessions_groups_filters_and_isolates_unnamed；IT service::update_attempt_request_id_edits_only_target_log_and_session_grouping_works；前端 LogsPage.test「按会话分组…」 |
| 日志按会话分组查看 | 会话列表分页 | Rust store::page_log_sessions_groups_filters_and_isolates_unnamed；logs::log_sessions_page_returns_sessions_and_totals |
| 日志按会话分组查看 | 展开会话查看请求 | 前端 LogsPage.test「按会话分组展示会话列表、展开会话并按筛选生效」；Rust store::page_request_logs_in_session |
| 日志按会话分组查看 | 切回不分组 | 前端 LogsPage.test「按会话分组展示会话列表、展开会话并按筛选生效」 |
| 分组视图沿用现有筛选 | 按结果筛选后分组 | Rust store::page_log_sessions_groups_filters_and_isolates_unnamed；前端 LogsPage.test「按会话分组…」 |
| 分组视图沿用现有筛选 | 按厂商筛选后分组 | Rust store::page_log_sessions_groups_filters_and_isolates_unnamed |

## 5. 协议转换（protocol/conversion）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 三种协议任意组合 | Messages 客户端使用其他协议的厂商 | Rust IT protocol_matrix::nine_combinations_request_and_non_stream_response；nine_combinations_stream_response |
| 三种协议任意组合 | Responses 客户端使用其他协议的厂商 | Rust IT protocol_matrix::nine_combinations_request_and_non_stream_response；nine_combinations_stream_response |
| 三种协议任意组合 | Chat Completions 客户端使用其他协议的厂商 | Rust IT protocol_matrix::nine_combinations_request_and_non_stream_response；nine_combinations_stream_response |
| 同协议透传 | 未知字段被保留 | Rust passthrough_tests::chat_request_only_model_changes_and_unknown_fields_survive_verbatim |
| 同协议透传 | 响应内容不被改写 | Rust passthrough_tests::non_stream_response_edits_only_model_and_opaque_state |
| 响应中的模型名回写 | 别名请求 | Rust IT protocol_matrix::nine_combinations_request_and_non_stream_response（响应 model 写回 client-alias）；failover::primary_fails_secondary_succeeds_non_stream |
| 文本与提示词 | 系统提示词跨协议 | Rust messages_tests::builds_request_for_messages_upstream；chat_completions_tests::developer_role_quirk；responses_tests::builds_request_for_responses_upstream |
| 图片输入 | base64 图片 | Rust chat_completions_tests::parses_images_including_data_url；messages_tests::parses_images_documents_and_tool_result_blocks；responses_tests::parses_text_format_and_images |
| 图片输入 | URL 图片 | Rust chat_completions_tests::parses_images_including_data_url；ir::request::url_media_type_guess |
| 工具定义与工具选择 | 工具定义 | Rust chat_completions_tests::builds_request_from_tool_history；messages_tests::builds_request_for_messages_upstream；responses_tests::builds_request_for_responses_upstream |
| 工具定义与工具选择 | 指定工具 | Rust chat_completions_tests::named_tool_choice_maps_to_function_object；messages_tests::named_tool_choice_and_temperature_clamp；responses_tests::named_tool_choice_distinguishes_custom_tools |
| 自由文本工具的降级与还原 | 工具定义降级 | Rust chat_completions_tests::custom_tool_is_downgraded_to_single_string_function；messages_tests::custom_tool_is_downgraded_for_messages_upstream |
| 自由文本工具的降级与还原 | 调用还原 | Rust responses_tests::custom_tool_call_is_restored_for_responses_client；responses_tests::custom_tool_call_stream_uses_custom_events |
| 工具调用历史 | Chat 历史发往 Responses 上游 | Rust chat_completions_tests::builds_request_from_tool_history；responses_tests::builds_request_for_responses_upstream |
| 工具调用历史 | Responses 历史发往 Messages 上游 | Rust messages_tests::builds_request_for_messages_upstream；responses_tests::parses_codex_shaped_request |
| 输出长度上限 | 未指定上限发往 Messages 上游 | Rust messages_tests::max_tokens_default_follows_model_limit |
| 停止序列 | 停止序列发往 Responses 上游 | Rust responses_tests::drops_stop_and_penalties_with_losses |
| 推理控制 | 推理强度发往 Messages 上游 | Rust messages_tests::effort_becomes_thinking_budget；ir::params::budget_and_effort_are_consistent |
| 推理控制 | 厂商专用思考参数 | Rust chat_completions_tests::reasoning_styles |
| 结构化输出 | JSON Schema 跨协议 | Rust responses_tests::json_schema_maps_to_text_format；chat_completions_tests::structured_output_and_stop_are_written |
| 结构化输出 | 目标不支持结构化输出 | Rust messages_tests::structured_output_is_downgraded_into_system_prompt |
| 流式内容映射 | Messages 上游的文本流发往 Chat 客户端 | Rust IT protocol_matrix::nine_combinations_stream_response；messages_tests::reads_text_stream；chat_completions_tests::writes_stream_frames_in_chat_shape |
| 流式内容映射 | Chat 上游的工具调用流发往 Responses 客户端 | Rust IT protocol_matrix::nine_combinations_stream_response；chat_completions_tests::reads_tool_stream；responses_tests::tool_call_completion_has_completed_status |
| 流式内容映射 | Messages 上游的思考流发往 Responses 客户端 | Rust messages_tests::reads_thinking_stream_with_signature_and_redacted；responses_tests::reasoning_stream_carries_envelope_in_item_done |
| 结束原因映射 | 上游因工具调用结束 | Rust chat_completions_tests::finish_reason_mapping；messages_tests::stop_reason_mapping；responses_tests::tool_call_completion_has_completed_status |
| 结束原因映射 | 上游达到长度上限 | Rust responses_tests::incomplete_response_maps_to_length；responses_tests::length_completion_is_incomplete；messages_tests::stop_reason_mapping |
| 用量映射 | 用量字段 | Rust chat_completions_tests::writes_usage_with_cache_details；ir::usage::uncached_input_subtracts_cache；IT protocol_matrix::nine_combinations_request_and_non_stream_response |
| 同厂商多轮工具调用的推理状态保留 | Responses 上游要求回放推理项 | Rust responses_tests::reasoning_item_with_envelope_restores_opaque_state；passthrough_tests::responses_request_restores_or_drops_reasoning_items |
| 同厂商多轮工具调用的推理状态保留 | Messages 上游要求回放思考块 | Rust messages_tests::signed_thinking_block_restores_opaque_state；messages_tests::thinking_stream_emits_envelope_signature；passthrough_tests::messages_stream_replaces_signature_deltas_with_one_envelope |
| 跨厂商的推理状态不转发 | 切换到另一家 Messages 上游 | Rust messages_tests::redacted_thinking_replays_only_for_issuing_vendor；passthrough_tests::messages_request_other_vendor_drops_thinking；ir::opaque::issuer_mismatch_is_rejected |
| 跨厂商的推理状态不转发 | 切换到另一家 Responses 上游 | Rust responses_tests::opaque_reasoning_replays_only_for_issuing_vendor；passthrough_tests::responses_request_restores_or_drops_reasoning_items |
| 上游拒绝可选参数时修正重试 | 不支持 temperature | Rust IT failover::rejected_param_is_retried_without_it_then_remembered；classify::rejected_optional_param_is_detected_but_invalid_value_is_not |
| 上游拒绝可选参数时修正重试 | 取值不合法不属于此类 | Rust IT failover::invalid_value_is_not_retried_and_request_fault_returns_to_client；classify::rejected_optional_param_is_detected_but_invalid_value_is_not |
| Messages 上游续接工具调用但缺少有效思考块 | 来自其他厂商的历史 | Rust messages_tests::continuation_rule_unsigned_history_drops_thinking；passthrough_tests::messages_request_other_vendor_drops_thinking |
| 第一版不支持的内容明确报错 | Responses 内置工具跨协议 | Rust responses_tests::builtin_tools_pass_through_to_responses_upstream；messages_tests::builtin_tool_is_rejected_for_messages_upstream；chat_completions_tests::builtin_tool_is_rejected |
| 第一版不支持的内容明确报错 | 同协议时内置工具可用 | Rust responses_tests::builtin_tools_pass_through_to_responses_upstream；messages_tests::builtin_server_tool_is_marked_and_unsupported_blocks_error |
| 第一版不支持的内容明确报错 | 服务端状态续接 | Rust responses_tests::rejects_server_side_state_and_foreign_history |
| 转换损失写入日志 | 损失项可见 | Rust IT logging::successful_request_logs_losses_usage_first_byte_and_attempts；ir::loss::label_includes_detail_when_present；前端 LogsPage.test「展开详情…」 |
| 上游密钥替换与脱敏 | 客户端密钥不出现在上游 | Rust IT gateway_http::client_access_key_is_never_forwarded_upstream |
| 上游密钥替换与脱敏 | 错误体中的密钥被脱敏 | Rust IT logging::failed_request_logs_error_redacted_and_truncated；redact::replaces_all_configured_secrets |

## 6. 模型发现（providers/model-discovery）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 按协议拉取模型列表 | Chat Completions 与 Responses 端点 | Rust IT upstream_http::fetches_openai_style_models_with_bad_entries；upstream::models::openai_parser_accepts_multiple_shapes_and_skips_bad_entries |
| 按协议拉取模型列表 | Messages 端点 | Rust IT upstream_http::fetches_anthropic_style_models_with_pagination；upstream::models::anthropic_parser_paginates |
| 自动拉取的时机 | 新建厂商 | Rust discovery::save_trigger_fetches_models_and_refreshes_snapshot；IT service::save_vendor_normalizes_fields_and_triggers_discovery_events；前端 VendorsPage.test「通过预置搜索并创建厂商…」；真机 A-2 |
| 自动拉取的时机 | 启动时刷新 | Rust discovery::startup_refreshes_only_stale_lists；真机 A-2（启动后模拟上游收到 /v1/models） |
| 自动拉取的时机 | 未知模型触发刷新 | Rust discovery::unknown_model_triggers_sync_refresh_within_budget；discovery::sync_refresh_gives_up_after_wait_budget |
| 自动拉取的时机 | 拉取使用厂商自己的代理 | Rust IT upstream_http::custom_proxy_forwards_requests_and_direct_bypasses_it；upstream::client::builds_clients_for_every_proxy_mode |
| 拉取失败后不频繁重试 | 上游不可达 | Rust discovery::failure_sets_five_minute_backoff_but_manual_bypasses_it |
| 手动刷新 | 手动刷新 | 前端 VendorsPage.test「连通性测试、刷新模型、恢复健康与启用开关」；Rust discovery::failure_sets_five_minute_backoff_but_manual_bypasses_it；真机 A-2 |
| 容错解析 | 存在坏条目 | Rust IT upstream_http::fetches_openai_style_models_with_bad_entries；upstream::models::openai_parser_accepts_multiple_shapes_and_skips_bad_entries |
| 标记并默认隐藏非对话模型 | 过滤向量模型 | Rust upstream::models::non_chat_keywords；routing::model_list_hides_hidden_and_non_chat_models；前端 ModelsPage.test「按厂商与类型筛选…」；真机 A-2 |
| 手动添加与隐藏模型 | 手动添加 | 前端 ModelsPage.test「手动添加模型：校验必填，提交厂商与模型 id」；Rust IT service::preset_models_routes_and_aliases；routing::vendor_pinned_syntax |
| 手动添加与隐藏模型 | 隐藏 | 前端 ModelsPage.test「隐藏与显示模型调用 set_model_override…」；Rust routing::hidden_models_are_not_routable；routing::model_list_hides_hidden_and_non_chat_models |
| 补全模型能力信息 | 资料中有记录 | Rust model_catalog::exact_provider_match_wins；真机 A-2（模型页显示内置资料能力） |
| 补全模型能力信息 | 资料中没有记录 | Rust routing::model_list_includes_aliases_and_union_capabilities；前端 ModelsPage.test「按厂商与类型筛选…」（推理：未知）；真机 A-2（mock-chat 能力未知） |
| 用户可覆盖模型能力 | 覆盖上下文窗口 | Rust model_catalog::user_override_wins_over_catalog；store::models_and_overrides_round_trip；前端 ModelsPage.test「编辑模型能力：覆盖上下文窗口与能力标记」 |
| 离线资料可更新 | 离线可用 | Rust model_catalog::embedded_snapshot_is_usable；presets::quirks_match_protocols |
| 离线资料可更新 | 手动更新 | Rust IT service::apply_catalog_snapshot_updates_shared_catalog_and_persists；model_catalog::trims_raw_models_dev_keeping_only_our_providers；前端 SettingsPage.test「开机自启开关、打开数据目录与更新模型资料」 |

## 7. 厂商管理（providers/vendor-management）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 内置厂商预置 | 用预置接入 | 前端 VendorsPage.test「通过预置搜索并创建厂商：需要密钥、提示明文保存」；Rust IT service::preset_models_routes_and_aliases；service::preset_vendor_keeps_raw_endpoints_after_repeated_saves；真机 A-4（DeepSeek / 智谱预置真实接入） |
| 内置厂商预置 | 预置覆盖面 | Rust presets::loads_all_presets_with_unique_ids；presets::every_preset_has_doc_reference_and_verified_date；docs/presets.md；真机 A-2（预置列表可见 15 个） |
| 自定义厂商 | 只有一种协议 | 前端 VendorsPage.test「自定义厂商：至少填写一种协议地址，保存时提交端点、代理与超时」；Rust IT protocol_matrix::nine_combinations_request_and_non_stream_response |
| 自定义厂商 | 一种协议都没填 | 前端 VendorsPage.test「自定义厂商：至少填写一种协议地址…」；Rust config::vendor_validation |
| 一个厂商可有多个协议地址 | 预置带多个协议 | Rust presets::preset_creates_usable_vendor；presets::endpoints_are_normalized_and_resolve_to_expected_urls；IT service::preset_models_routes_and_aliases |
| 一个厂商可有多个协议地址 | 移除某个协议地址 | 前端 VendorsPage.test「编辑厂商：密钥默认掩码，可手动查看；清空某协议地址后不再提交」 |
| 接口地址规范化 | 自动补全 | Rust config::normalizes_missing_v1；config::other_path_gets_v1_appended |
| 接口地址规范化 | 已带 /v1 | Rust config::keeps_existing_v1 |
| 接口地址规范化 | 原样使用 | Rust config::hash_suffix_uses_address_as_is；config::raw_address_normalization_is_idempotent；IT service::preset_vendor_keeps_raw_endpoints_after_repeated_saves；service::repairs_legacy_double_normalized_preset_endpoints_on_start |
| 每厂商独立代理 | 各厂商互不影响 | Rust IT upstream_http::custom_proxy_forwards_requests_and_direct_bypasses_it；upstream::client::builds_clients_for_every_proxy_mode |
| 每厂商独立代理 | 默认跟随系统 | Rust upstream::client::builds_clients_for_every_proxy_mode；upstream::proxy::simple_host_port_with_bypass；前端 VendorsPage.test「展示厂商列表…」（代理：跟随系统） |
| 每厂商独立代理 | 代理地址不合法 | Rust config::proxy_validation_rejects_bad_addresses；前端 VendorsPage.test「服务端校验失败时在表单内显示错误」 |
| 每厂商独立超时 | 默认值 | Rust config::default_timeouts；upstream::transport::timeouts_convert_from_config_ms |
| 每厂商独立超时 | 调高超时 | Rust IT upstream_http::first_byte_timeout；failover::first_byte_timeout_switches_to_next_target |
| 启用、停用与排序 | 停用厂商 | Rust routing::unknown_and_disabled_vendors；IT service::vendor_reorder_delete_and_health_recovery；前端 VendorsPage.test「连通性测试、刷新模型、恢复健康与启用开关」 |
| 启用、停用与排序 | 删除厂商 | Rust IT service::vendor_reorder_delete_and_health_recovery；store::route_rules_round_trip_and_vendor_delete_cleans_them；前端 VendorsPage.test「删除厂商需要二次确认」 |
| 密钥的保存与显示 | 掩码显示 | Rust config::debug_hides_key_and_mask_shows_last_four；前端 VendorsPage.test「展示厂商列表、密钥掩码、健康标记与协议端点」 |
| 密钥的保存与显示 | 日志脱敏 | Rust IT logging::failed_request_logs_error_redacted_and_truncated；redact::replaces_all_configured_secrets；run_logs::run_log_file_is_created_and_never_contains_plaintext_keys |
| 密钥的保存与显示 | 明文告知 | 前端 VendorsPage.test「通过预置搜索并创建厂商…提示明文保存」「自定义厂商…」（明文告知条）；真机 A-2（表单提示） |
| 连通性测试 | 测试成功 | Rust IT upstream_http::probe_reports_success_with_timing；真机 A-2（界面连通性测试显示耗时与模型数） |
| 连通性测试 | 代理不可用 | Rust IT upstream_http::probe_reports_unreachable_and_proxy_failure；前端 VendorsPage.test「连通性测试、刷新模型、恢复健康与启用开关」 |
| 连通性测试 | 密钥无效 | Rust IT upstream_http::probe_reports_invalid_key |
| 同一预置可创建多个实例 | 两个账号 | Rust IT service::same_preset_can_create_independent_instances；前端 VendorsPage.test「通过预置搜索并创建厂商…」 |

## 8. 故障转移（routing/failover）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 按顺序逐个尝试 | 首选失败次选成功 | Rust IT failover::primary_fails_secondary_succeeds_non_stream；failover::failure_matrix_stream_mode_primary_fails_secondary_succeeds |
| 尝试次数上限 | 目标多于上限 | Rust IT failover::max_attempts_limits_targets |
| 尝试次数上限 | 目标只有一个 | Rust IT failover::single_cooled_target_is_still_tried；failover::failure_matrix_every_class_times_three_ingress_protocols |
| 只在输出开始前切换 | 输出前的失败可切换 | Rust IT failover::stream_error_event_before_content_switches_cleanly；failover::responses_failed_event_in_stream_switches |
| 只在输出开始前切换 | 生命周期事件不构成提交 | Rust IT failover::lifecycle_only_stream_ending_before_content_switches；responses_tests::stream_emits_lifecycle_only_at_first_substantive_event；ir::stream::lifecycle_events_do_not_count_as_substantive |
| 只在输出开始前切换 | 输出后中断不切换 | Rust IT failover::output_then_disconnect_does_not_switch；failover::post_commit_idle_timeout_ends_stream_with_error_and_never_switches |
| 只在输出开始前切换 | 缓冲上限 | Rust IT failover::buffer_over_limit_commits_before_any_substantive_content；ir::stream::content_events_count_as_substantive |
| 非流式请求在完成前的失败可切换 | 响应体传输中断 | Rust IT failover::non_stream_body_interruption_switches |
| 识别 2xx 状态中的错误 | 200 包裹错误体 | Rust IT failover::error_wrapped_in_200_json_body_is_a_failure；classify::detects_errors_wrapped_in_2xx_bodies |
| 永不直接拒绝 | 全部冷却时放行探测 | Rust IT failover::all_cooled_picks_earliest_expiring_and_probes_after_window；health::half_open_probe_success_recovers_and_failure_reopens_breaker |
| 永不直接拒绝 | 只有一个目标 | Rust IT failover::single_cooled_target_is_still_tried |
| 冷却期间的探测频率 | 探测窗口内的并发请求 | Rust IT failover::all_cooled_within_probe_window_replays_last_failure；failover::probe_throttle_allows_one_probe_per_two_seconds_per_target；health::probe_throttle_allows_one_probe_every_two_seconds |
| 全部失败时的错误 | 两个目标都失败 | Rust IT failover::all_failed_returns_primary_error_and_attempts_header；failover::cross_protocol_failure_builds_error_in_client_protocol_shape；前端 ConnectPage.test「…失败显示原因与每次尝试的厂商」 |
| 成功时披露实际上游 | 发生切换 | Rust IT failover::primary_fails_secondary_succeeds_non_stream；gateway_http::failover_through_http_sets_disclosure_headers；failover::stream_error_event_before_content_switches_cleanly |
| 成功时披露实际上游 | 未发生切换 | Rust IT failover::success_on_primary_has_fallback_false；gateway_http::failover_through_http_sets_disclosure_headers |
| 切换时清理上一家的推理状态 | 切换后不转发别家的签名 | Rust messages_tests::redacted_thinking_replays_only_for_issuing_vendor；passthrough_tests::messages_request_other_vendor_drops_thinking；responses_tests::opaque_reasoning_replays_only_for_issuing_vendor |
| 客户端断开后停止尝试 | 首选失败时客户端已断开 | Rust IT failover::dropping_the_handler_future_cancels_waiting_and_stops_further_attempts |
| 超时按切换规则处理 | 首字节超时 | Rust IT failover::first_byte_timeout_switches_to_next_target；upstream_http::first_byte_timeout |
| 超时按切换规则处理 | 输出后空闲超时 | Rust IT failover::post_commit_idle_timeout_ends_stream_with_error_and_never_switches；upstream_http::idle_timeout_while_streaming |

## 9. 失败分类与健康（routing/failure-classification）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 失败类别 | 类别互斥 | Rust classify::quota_beats_rate_limit_on_429_and_400；failure::labels_and_flags |
| 以错误体为主进行分类 | 400 表示密钥无效 | Rust classify::credential_from_401_and_400_key_errors |
| 以错误体为主进行分类 | 429 表示欠费 | Rust classify::quota_beats_rate_limit_on_429_and_400 |
| 以错误体为主进行分类 | 400 表示余额不足 | Rust classify::quota_beats_rate_limit_on_429_and_400 |
| 以错误体为主进行分类 | 普通限流 | Rust classify::plain_rate_limit；classify::retry_after_parsing |
| 凭据失效 | 401 | Rust classify::credential_from_401_and_400_key_errors；health::credential_failure_cools_vendor_for_30_minutes |
| 凭据失效 | 冷却不影响其他厂商 | Rust health::credential_failure_cools_vendor_for_30_minutes；health::manual_recovery_clears_all_scopes_of_vendor_only |
| 额度耗尽 | 余额不足 | Rust classify::quota_beats_rate_limit_on_429_and_400；IT failover::failure_matrix_every_class_times_three_ingress_protocols |
| 模型不可用 | 模型级冷却 | Rust classify::model_unavailable；health::model_unavailable_only_cools_that_model_on_that_endpoint |
| 限流 | 遵守上游等待时间 | Rust classify::retry_after_parsing；health::rate_limit_uses_given_wait_time_endpoint_scope；health::rate_limit_wait_time_capped_at_10_minutes_and_defaults_to_60s |
| 限流 | 没有等待提示 | Rust health::rate_limit_wait_time_capped_at_10_minutes_and_defaults_to_60s；classify::plain_rate_limit |
| 瞬时故障 | 服务端错误 | Rust classify::transient_from_5xx_and_overloaded；health::transient_failures_breaker_opens_after_three |
| 瞬时故障 | 连接失败只影响该厂商 | Rust classify::transport_errors_are_transient；health::transient_failures_breaker_opens_after_three |
| 地区受限 | 地区不支持 | Rust classify::region_blocked；health::region_and_unknown_cool_endpoint_for_short_durations |
| 熔断与恢复 | 触发熔断 | Rust health::transient_failures_breaker_opens_after_three |
| 熔断与恢复 | 探测成功 | Rust health::half_open_probe_success_recovers_and_failure_reopens_breaker |
| 熔断与恢复 | 探测失败 | Rust health::half_open_probe_success_recovers_and_failure_reopens_breaker |
| 熔断与恢复 | 成功重置计数 | Rust health::success_resets_consecutive_transient_count |
| 请求本身的问题 | 上下文超长 | Rust IT failover::context_length_exceeded_does_not_switch_or_cool；classify::request_faults_do_not_switch |
| 请求本身的问题 | 内容被拒绝 | Rust classify::request_faults_do_not_switch；IT failover::failure_matrix_request_fault_times_three_ingress_protocols |
| 未识别的失败 | 返回 HTML 的 404 | Rust classify::html_404_is_unknown_and_other_4xx_unknown |
| 取消不计失败 | 客户端取消 | Rust IT logging::client_disconnect_during_stream_logs_cancelled_and_keeps_health；failover::dropping_stream_receiver_ends_pump_without_switching |
| 冷却到期后恢复 | 冷却到期后成功 | Rust IT failover::all_cooled_picks_earliest_expiring_and_probes_after_window；health::half_open_probe_success_recovers_and_failure_reopens_breaker |
| 手动恢复 | 手动恢复 | Rust health::manual_recovery_clears_all_scopes_of_vendor_only；IT service::vendor_reorder_delete_and_health_recovery；前端 VendorsPage.test「连通性测试、刷新模型、恢复健康与启用开关」 |
| 健康状态可见 | 显示冷却原因 | Rust health::reports_include_reason_and_recovery_time；前端 VendorsPage.test「展示厂商列表、密钥掩码、健康标记与协议端点」 |

## 10. 模型路由（routing/model-routes）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 模型名解析为有序目标列表 | 解析结果 | Rust routing::same_name_aggregates_by_priority；routing::unknown_and_disabled_vendors |
| 同名模型自动聚合 | 两家厂商都有同名模型 | Rust routing::same_name_aggregates_by_priority |
| 同名模型自动聚合 | 只有一家提供 | Rust routing::same_name_aggregates_by_priority |
| 厂商优先级可调整 | 调整优先级 | 前端 RoutesPage.test「展示聚合路由总览，并可按优先级调整厂商顺序」；前端 VendorsPage.test「支持上移下移与拖动调整优先级」；Rust IT service::vendor_reorder_delete_and_health_recovery |
| 按模型排除厂商 | 排除 | Rust routing::per_model_exclusion_only_affects_that_model；前端 RoutesPage.test「按模型排除厂商，不影响其他模型；恢复后删除空规则」 |
| 指定厂商的写法 | 指定厂商 | Rust routing::vendor_pinned_syntax |
| 指定厂商的写法 | 首段不是厂商 | Rust routing::vendor_pinned_syntax |
| 指定厂商的写法 | 与厂商标识同名的模型 | Rust routing::model_named_like_vendor_prefix_is_pinned_only |
| 用户定义别名 | 别名指向不同模型 | 前端 RoutesPage.test「新建别名：校验名称与目标，提交有序目标列表」；Rust IT service::preset_models_routes_and_aliases；routing::alias_takes_priority_over_model_with_same_name |
| 用户定义别名 | 别名优先于同名模型 | Rust routing::alias_takes_priority_over_model_with_same_name |
| 目标端点的协议选择 | 同协议优先 | Rust routing::endpoint_selection_order |
| 目标端点的协议选择 | 没有同协议端点 | Rust routing::endpoint_selection_order |
| 模型列表端点的呈现规则 | 同时列出两种写法 | Rust routing::model_list_contains_public_names_and_vendor_entries |
| 模型列表端点的呈现规则 | 隐藏模型 | Rust routing::model_list_hides_hidden_and_non_chat_models；routing::hidden_models_are_not_routable；前端 ModelsPage.test「隐藏与显示模型调用 set_model_override…」 |
| 模型列表只列公开模型名 | 只列出公开模型名 | Rust IT gateway_http::models_endpoint_supports_both_client_formats_and_single_lookup（列表不含任何带 `/` 的 id） |
| 模型列表只列公开模型名 | 厂商写法仍可路由与查询 | Rust routing::vendor_pinned_syntax；Rust IT gateway_http::models_endpoint_supports_both_client_formats_and_single_lookup（`GET /v1/models/A/shared` 与 `A%2Fshared`） |
| 模型列表只列公开模型名 | 隐藏模型 | Rust IT gateway_http::models_list_hides_hidden_model_and_its_vendor_entries；routing::hidden_models_are_not_routable |
| 未知模型 | 未知模型 | Rust routing::unknown_and_disabled_vendors；IT gateway_http::unknown_model_returns_404_with_model_name；logging::unknown_model_is_logged_as_404 |
| 停用厂商退出路由 | 停用厂商 | Rust routing::unknown_and_disabled_vendors；routing::alias_with_disabled_vendor_is_skipped；前端 VendorsPage.test「…启用开关」 |

## 11. 会话粘性（routing/session-affinity）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 提取会话标识 | 会话头 | Rust session::header_priority_order |
| 提取会话标识 | 缓存键 | Rust session::body_fields_then_conversation_hash |
| 提取会话标识 | 对话前缀哈希 | Rust session::body_fields_then_conversation_hash |
| 粘住上次成功的厂商 | 粘住非首选厂商 | Rust session::sticks_to_last_successful_vendor_when_available；IT failover::session_affinity_binds_after_successful_failover_and_can_be_disabled |
| 粘住上次成功的厂商 | 绑定的厂商不在目标列表中 | Rust session::bound_vendor_not_in_targets_keeps_normal_order |
| 失败后才改绑 | 改绑 | Rust session::sessions_do_not_affect_each_other（改绑只影响本会话）；IT failover::session_affinity_binds_after_successful_failover_and_can_be_disabled（成功切换后绑定到新厂商） |
| 粘性不阻止切换 | 绑定的厂商不可用 | Rust session::unavailable_bound_vendor_does_not_block_failover |
| 绑定会过期 | 过期 | Rust session::binding_expires_after_one_hour_without_requests |
| 会话之间互不影响 | 两个会话 | Rust session::sessions_do_not_affect_each_other |
| 可以关闭会话粘性 | 关闭粘性 | Rust IT failover::session_affinity_binds_after_successful_failover_and_can_be_disabled；前端 SettingsPage.test「保存监听地址、端口、尝试次数上限与会话粘性；端口非法时提示」 |

## 12. 用量指标（observability/usage-metrics）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 计算并展示缓存命中率 | 整体命中率 | 前端 StatsPage.test「展示指标卡、请求/Token 趋势、厂商/模型排行、失败类别与协议分布」 |
| 计算并展示缓存命中率 | 无输入时的显示 | 前端 StatsPage.test「输入为 0 时命中率显示 —，没有符合条件的流式请求时平均速度显示 —」 |
| 计算并展示缓存命中率 | 分组命中率 | 前端 StatsPage.test「展示指标卡…」（厂商 / 模型排行明细） |
| 计算并展示缓存命中率 | 日志单条命中率 | 前端 LogsPage.test「展开详情显示尝试轨迹、转换损失、用量与错误」 |
| 计算并展示平均生成速度 | 按 token 加权而非简单平均 | 前端 StatsPage.test「展示指标卡…」；Rust stats::today_aggregates_metrics_breakdowns_and_hourly_buckets |
| 计算并展示平均生成速度 | 排除不符合条件的请求 | Rust stats::first_token_time_is_preferred_and_decode_ms_only_counts_eligible_streams；前端 StatsPage.test「输入为 0 时…」 |
| 计算并展示平均生成速度 | 无速度数据 | 前端 StatsPage.test「输入为 0 时…」；format.test「formatSpeed 按 tokens/s 保留 1 位小数，无数据返回 —」 |
| 计算并展示平均生成速度 | 按厂商与模型展示速度 | 前端 StatsPage.test「展示指标卡…」（厂商 / 模型排行平均速度） |
| 计算并展示平均生成速度 | 日志单条速度 | 前端 LogsPage.test「展开详情…」；format.test「logSpeed 只统计流式成功且有输出的请求」 |
| 模型列表展示当前实时速度 | 生成中实时更新 | Rust live::waiting_then_generating_then_removed_without_completion、live::active_stream_takes_over_from_decayed_completed_speed；Rust IT service::model_speeds_and_filtered_stats_follow_streaming_requests；前端 ModelsPage.test「按厂商与类型筛选，展示上下文窗口与能力」 |
| 模型列表展示当前实时速度 | 请求结束后逐渐变小 | Rust live::completed_speed_decays_to_zero_when_idle |
| 模型列表展示当前实时速度 | 空闲与无记录 | Rust live::completed_speed_decays_to_zero_when_idle；前端 ModelsPage.test「没有实时速度记录的模型显示 —」（从未请求显示 —；空闲显示 0.0 见 live 测试与真机走查） |
| 模型列表展示当前实时速度 | 模型页不展示平均速度 | 前端 ModelsPage.test「按厂商与类型筛选，展示上下文窗口与能力」（速度列不含「平均」） |
| 模型列表展示当前实时速度 | 离开页面停止轮询 | 前端 useModelSpeedsQuery（仅 ModelsPage 挂载时轮询，refetchIntervalInBackground: false）；真机走查离开模型页后不再调用 model_speeds |
| 统计页按厂商与模型筛选 | 按厂商筛选 | Rust stats::compute_filtered_narrows_to_vendor_and_upstream_model；前端 StatsPage.test「按厂商与模型筛选统计，结果跟随筛选变化」 |
| 统计页按厂商与模型筛选 | 按厂商与模型筛选 | Rust stats::compute_filtered_narrows_to_vendor_and_upstream_model；Rust IT service::model_speeds_and_filtered_stats_follow_streaming_requests；前端 StatsPage.test「按厂商与模型筛选统计，结果跟随筛选变化」 |
| 统计页按厂商与模型筛选 | 切换厂商重置模型 | 前端 StatsPage.test「按厂商与模型筛选统计，结果跟随筛选变化」 |
| 统计页按厂商与模型筛选 | 筛选无结果 | 前端 StatsPage.test「没有请求时显示空状态；加载失败显示错误原因」；Rust stats::unknown_range_and_empty_logs |
| 统计页按厂商与模型筛选 | 时间线跟随筛选 | Rust stats::model_series_follows_filter_and_sorts_by_requests；前端 StatsPage.test「筛选到单个模型后只剩一条线」 |
| 按模型的生成速度与缓存命中率时间线 | 今日按 10 分钟分桶并按 token 加权 | Rust stats::model_series_uses_ten_minute_buckets_and_token_weighted_sums；stats::model_series_serializes_bucket_secs_and_points；前端 StatsPage.test「鼠标移到时间线上显示该桶起止与各模型数值…」（速度 100.0 tokens/s） |
| 按模型的生成速度与缓存命中率时间线 | 近 7 天按小时分桶 | Rust stats::seven_day_model_series_uses_hourly_buckets；前端 StatsPage.test「切换近 7 天后按 1 小时桶、标签为本地日期」 |
| 按模型的生成速度与缓存命中率时间线 | 空桶断线 | 前端 LineChart.test「空桶处断线：null 两侧的子路径互不相连，不落到基线；孤立点画成点」 |
| 按模型的生成速度与缓存命中率时间线 | 多模型各一条线 | 前端 StatsPage.test「每个上游模型一条线并带图例；今日为 10 分钟桶、标签为本地时间」；LineChart.test「每个系列一条折线，图例按顺序列出模型…」 |
| 按模型的生成速度与缓存命中率时间线 | 按上游模型归组 | Rust stats::model_series_follows_filter_and_sorts_by_requests（按 `upstream_model` 归组、无上游模型的失败日志不进时间线） |
| 时间线悬停读数 | 悬停显示该桶数值 | 前端 LineChart.test「鼠标移动到某位置时显示该桶的十字线与浮层，无数据的模型显示 —」；StatsPage.test「鼠标移到时间线上显示该桶起止与各模型数值…」 |
| 时间线悬停读数 | 部分模型无数据 | 前端 LineChart.test「鼠标移动到某位置时显示该桶的十字线与浮层，无数据的模型显示 —」；StatsPage.test「鼠标移到时间线上显示该桶起止与各模型数值…」（coding → —） |
| 时间线悬停读数 | 命中率时间线独立悬停 | 前端 StatsPage.test「鼠标移到时间线上显示该桶起止与各模型数值…」（命中率图 24.0%） |
| 今日与时间轴按本地时区 | 本地日边界 | Rust store::day_start_honors_timezone_offset；stats::local_day_boundary_uses_tz_offset；Rust IT service::today_usage_and_stats_follow_local_day |
| 今日与时间轴按本地时区 | 时间标签为本地时间 | Rust stats::labels_follow_local_time；stats::seven_day_labels_follow_local_time；前端 StatsPage.test「每个上游模型一条线并带图例；今日为 10 分钟桶、标签为本地时间」 |
| 统计页定时刷新 | 可见时定时刷新 | 前端 StatsPage.test「停留在统计页时每 60 秒自动重新取数，离开后停止」（`src/state/queries.ts` 的 `refetchInterval: STATS_REFETCH_MS`） |
| 统计页定时刷新 | 离开后停止 | 前端 StatsPage.test「停留在统计页时每 60 秒自动重新取数，离开后停止」（卸载后快进 180 秒不再调用） |
| Token 趋势分段互斥 | 缓存不重复计入 | 前端 StatsPage.test「展示指标卡、请求/Token 趋势…」（Token 趋势堆叠分段） |
| Token 趋势分段互斥 | 推理不重复计入 | 前端 StatsPage.test「展示指标卡、请求/Token 趋势…」（非推理输出与推理分段） |
| 统计页指标区完整呈现 | 八项指标齐全 | 前端 StatsPage.test「展示指标卡…」 |
| 统计页指标区完整呈现 | 窄窗口排布 | StatsPage.tsx 指标区 `grid-cols-2 md:grid-cols-4`；窗口走查无横向溢出 |

## 13. 桌面窗口行为（desktop-app/window-behavior）

| 需求 | 场景 | 覆盖（自动化测试 / 验收项） |
| --- | --- | --- |
| 禁用浏览器功能与快捷键 | 刷新快捷键不重载 | 前端 desktopGuards.test「拦截浏览器快捷键，但输入框内 Ctrl+A 与编辑快捷键正常」；真机走查（tauri dev 按 F5 / Ctrl+R 不刷新） |
| 禁用浏览器功能与快捷键 | 开发者工具不打开 | tauri.conf.json `devtools: false`；真机走查（F12 / Ctrl+Shift+I 不出现检查器） |
| 禁用浏览器功能与快捷键 | 浏览器快捷键与缩放被拦截 | 前端 desktopGuards.test「拦截浏览器快捷键…」「拦截 Ctrl+滚轮，普通滚轮放行」；真机走查 |
| 禁用浏览器功能与快捷键 | 输入编辑快捷键正常 | 前端 desktopGuards.test「拦截浏览器快捷键…」；EditContextMenu.test「剪切、粘贴与全选更新受控输入值」；真机走查 |
| 禁用浏览器功能与快捷键 | 拖入文件不跳转 | 前端 desktopGuards.test「阻止文件与链接拖放，普通文本拖放放行」；真机走查 |
| 限定文本可选范围 | 非输入区域 Ctrl+A 不全选页面 | 前端 desktopGuards.test「拦截浏览器快捷键…」；真机走查 |
| 限定文本可选范围 | 输入框内 Ctrl+A 全选 | 前端 desktopGuards.test「拦截浏览器快捷键…」；真机走查 |
| 限定文本可选范围 | 非内容区不可拖选 | src/index.css `@layer base` 规则；前端 desktopGuards.test「阻止鼠标侧键与不可选区域的 selectstart」；真机走查 |
| 限定文本可选范围 | 指定内容可选中复制 | 前端 ConnectPage.test / LogsPage.test / App.test 的 `select-text` 断言；desktopGuards.test「只允许输入控件与 select-text 区域开始选择」；真机走查 |
| 限定文本可选范围 | 复制按钮不受影响 | 前端 ConnectPage.test「展示带 /v1 与不带 /v1 两种地址、掩码密钥并支持一键复制」；真机走查 |
| 输入框右键编辑菜单 | 输入框右键显示应用菜单 | 前端 EditContextMenu.test「输入框右键显示应用菜单、通过 Portal 渲染，非输入区不弹出菜单」 |
| 输入框右键编辑菜单 | 选区相关菜单项禁用 | 前端 EditContextMenu.test「输入框右键显示应用菜单…」「只读输入框禁用剪切与粘贴，禁用输入框不弹菜单」 |
| 输入框右键编辑菜单 | 剪切复制粘贴与全选生效 | 前端 EditContextMenu.test「有选区时启用剪切与复制…」「剪切、粘贴与全选更新受控输入值」；textEditing.test「读取选区并复制所选文本」「剪切复制所选文本并移除选区」「粘贴替换选区并遵守 maxLength」；真机走查 |
| 输入框右键编辑菜单 | 只读与禁用字段 | 前端 EditContextMenu.test「只读输入框禁用剪切与粘贴，禁用输入框不弹菜单」；textEditing.test「只读控件可复制与全选，但不能剪切或粘贴」；真机走查 |
| 输入框右键编辑菜单 | 非输入区域右键无菜单 | 前端 desktopGuards.test「右键阻止原生菜单，可编辑输入框触发回调」「键盘触发右键时以输入框左下角为落点，非输入区不触发回调」；EditContextMenu.test「输入框右键显示应用菜单…」；真机走查 |
| 输入框右键编辑菜单 | 菜单关闭 | 前端 EditContextMenu.test「支持方向键导航、Enter 执行与 Esc / 外部点击 / 滚动 / 失焦关闭」；真机走查 |
| 关闭表单浏览器辅助 | 拼写检查关闭 | 前端 ui.test「默认关闭拼写检查与自动填充，密码字段使用 new-password」；真机走查 |
| 关闭表单浏览器辅助 | 自动填充关闭 | 前端 ui.test「默认关闭拼写检查…」；真机走查 |
| 关闭表单浏览器辅助 | 密码字段不回填 | 前端 ui.test「…密码字段使用 new-password」；VendorFormDialog / VendorsPage 密钥输入 `autoComplete="new-password"`；真机走查 |
| macOS 关闭快捷键等同于关闭按钮 | macOS 上 Cmd+W 隐藏到托盘 | 前端 desktopGuards.test「macOS 上 Cmd+W 不被守卫吞掉，Cmd+R 仍拦截」（守卫放行）；原生链路 `performClose: → CloseRequested → hide()` 需 macOS 真机走查（待归档 `macos-cmd-w-close-to-tray` 任务 2.2） |
| macOS 关闭快捷键等同于关闭按钮 | Cmd+W 隐藏后仍可唤出 | 复用 `desktop-app/shell`「关闭窗口不退出」的托盘唤出路径；macOS 真机走查 |
| macOS 关闭快捷键等同于关闭按钮 | 非 macOS 行为不变 | 前端 desktopGuards.test「非 macOS 上 Ctrl+W 与 Cmd+W 仍被拦截（与变更前一致）」 |
| macOS 关闭快捷键等同于关闭按钮 | macOS 其余拦截不变 | 前端 desktopGuards.test「macOS 上放行纯 Cmd+W（系统关闭窗口），其余组合键与非 macOS 行为不变」 |

## 汇总

| 规格 | 需求数 | 场景数 |
| --- | ---: | ---: |
| desktop-app/connect-guides | 7 | 12 |
| desktop-app/shell | 11 | 14 |
| desktop-app/window-behavior | 4 | 19 |
| gateway/local-endpoint | 15 | 27 |
| observability/request-log | 10 | 18 |
| observability/usage-metrics | 6 | 22 |
| protocol/conversion | 22 | 40 |
| providers/model-discovery | 10 | 17 |
| providers/vendor-management | 10 | 23 |
| routing/failover | 12 | 19 |
| routing/failure-classification | 15 | 25 |
| routing/model-routes | 10 | 16 |
| routing/session-affinity | 7 | 10 |
| 合计 | 139 | 262 |
