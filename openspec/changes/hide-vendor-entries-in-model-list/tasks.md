# Tasks

## 1. 网关：列表只输出公开条目

- [x] 1.1 `crates/ar-core/src/gateway.rs`：`LocalRoute::ListModels` 只输出 `vendor_id.is_none()` 的条目；`LocalRoute::GetModel` 保持不变，仍在完整条目集中按 id 查找。验证：`cargo check -p ar-core` 与 `cargo clippy --workspace` 零告警
- [x] 1.2 `crates/ar-core/src/routing.rs`：在 `list_models` 的文档注释点明"出口列表端点只输出其中的公开条目，按 id 查询使用完整集合"。验证：`cargo test -p ar-core routing::` 全部通过且无需改用例

## 2. 网关集成测试

- [x] 2.1 `crates/ar-core/tests/gateway_http.rs::models_endpoint_supports_both_client_formats_and_single_lookup`：列表断言改为"含 `shared`、`only-a`，且 `data[].id` 没有任何含 `/` 的条目"；保留 OpenAI / Anthropic 两种格式字段断言；保留 `GET /v1/models/A/shared` 与 `A%2Fshared` 返回 200 且 `vendor_id == "A"`、`nope` 返回 404。验证：`cargo test -p ar-core --test gateway_http models_endpoint` 通过
- [x] 2.2 新增用例 `models_list_hides_hidden_model_and_its_vendor_entries`：用带 `hidden` 覆盖的快照启动网关，确认 `/v1/models` 不含该公开名、`GET /v1/models/A/<该模型>` 返回 404、以该公开名请求生成端点返回 404。验证：`cargo test -p ar-core --test gateway_http models_list_hides` 通过，并对照 `specs/routing/model-routes/spec.md` 的「隐藏模型」场景

## 3. 文档与集成检查

- [x] 3.1 `README.md` 与 `README.en.md` 的「`厂商/模型`」条目补一句：`GET /v1/models` 只返回公开模型名，厂商写法需直接使用（按 id 查询仍可用）。验证：两份 README 均出现该说明
- [ ] 3.2 全量检查：`cargo test -p ar-core` 与 `cargo clippy --workspace`（workspace lints：unwrap_used / print_* 零告警）。验证：命令零失败；全程只用进程内网关与随机端口，不向本机运行中的 `127.0.0.1:7788` 实例发请求、不启动应用实例

  实施记录（2026-12-30）：本变更相关用例全部通过；`cargo clippy --workspace` 零代码告警（仅本机 cargo 配置文件的历史弃用提示）。`cargo test -p ar-core` 中 `tests/failover.rs` 有 3 个墙钟敏感用例在这台 Mac 上失败（`first_byte_timeout_switches_to_next_target`、`buffer_over_limit_commits_before_any_substantive_content`、`dropping_the_handler_future_cancels_waiting_and_stops_further_attempts`），已用 `git worktree` 在 HEAD 基线复现，属既有环境问题、与本变更无关，故未勾选，待需求方决定处理方式。
