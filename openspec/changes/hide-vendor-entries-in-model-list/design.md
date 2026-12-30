# Design

## Context

动机见 proposal.md「Why」。现状：

- `routing::list_models`（`crates/ar-core/src/routing.rs`）一次产出两类条目：`public`（模型名 + 别名，能力取各厂商并集）与 `vendor_entries`（每个已启用厂商的每个可见模型一条，id 为 `{vendor.id}/{model_id}`），公开名在前、厂商条目按厂商优先级排在后。
- 网关 `LocalRoute::ListModels` 与 `LocalRoute::GetModel(id)` 共用 `model_entries()` → `list_models()`，后者在完整条目集里按 id 查找后返回 200 / 404。
- 出口端点是 `list_models` 的唯一消费方；桌面端模型页走 `service.list_models()`（厂商 × 模型行），互不影响。
- 厂商 id 由 `config::new_vendor_id()` 生成（`v_` + 12 位 hex），创建时由 `service.rs` 重新生成，用户不可改——所以厂商条目对人没有可读性。
- 既有测试钉住了当前行为：`routing.rs` 的 `model_list_contains_public_names_and_vendor_entries`、`model_named_like_vendor_prefix_is_pinned_only`；`tests/gateway_http.rs` 的 `models_endpoint_supports_both_client_formats_and_single_lookup`（断言列表含 `A/shared` 等，且 `GET /v1/models/A/shared` 返回 200）。

## Goals / Non-Goals

**Goals:**

- `GET /v1/models` 的响应里只剩公开名；路径、字段、排序（公开名按字母）不变。
- `厂商/模型` 的路由与按 id 查询零变化，已记住名字的客户端不受影响。
- 改动面最小，不做设置项。

**Non-Goals:**

- 不改 `厂商/模型` 解析、厂商 id 生成、隐藏 / 停用 / 非对话模型规则。
- 不提供"暴露厂商条目"的开关（若将来确有需求，再加设置项，届时本设计的过滤点就是唯一改动处）。

## Decisions

### D1. 在网关列表路由处过滤，`list_models` 继续产出完整条目集

`list_models` 保持现状作为内部"全部可用条目"的来源；`LocalRoute::ListModels` 只输出 `vendor_id.is_none()` 的条目；`LocalRoute::GetModel` 不变，仍在完整集合里按 id 查找。

- 理由：按 id 查询厂商条目要继续工作（规格「厂商写法仍可路由与查询」），完整集合必须有地方产出；只在一处过滤，`GetModel` 自然保留行为。
- 备选一（被否）：让 `list_models` 只返回公开名，`GetModel` 另写一套查找。两处各算一遍能力并集，重复逻辑。
- 备选二（被否）：新增 `list_public_models()` 并把 `list_models` 改名。改动面更大，收益只是命名清晰；过滤点的注释写清即可。

### D2. 响应里公开条目的 `owned_by` 保持 `agents-router`

`model_entries` 对公开条目写 `owned_by: "agents-router"`，厂商条目写厂商 id。列表里不再有厂商条目后，`owned_by` 恒为 `agents-router`，无需改代码；`GetModel` 查到的厂商条目仍带厂商 id。

### D3. 测试只动网关层

- `routing.rs`：`model_list_contains_public_names_and_vendor_entries` 与 `model_named_like_vendor_prefix_is_pinned_only` 断言的对象是 `list_models`（完整条目集），本变更下行为不变，无需改动；只在 `list_models` 的文档注释里点明"出口列表端点只输出其中的公开条目"。
- `tests/gateway_http.rs`：`/v1/models` 断言改为"含 `shared`、`only-a`，且 `data[].id` 没有任何含 `/` 的条目"；`GET /v1/models/A/shared` 与 `A%2Fshared` 仍 200 且 `vendor_id == "A"` 的断言原样保留——这正是"按 id 仍可查到"的集成证据。另加一条带隐藏覆盖的快照用例，覆盖规格的「隐藏模型」场景。

## Risks / Trade-offs

- [有客户端依赖清单来发现厂商条目] → 对外协议未变，`厂商/模型` 写法与按 id 查询都保留；README 已说明该写法及厂商 id 的查看位置，无需额外迁移。
- [本机正式安装版正在运行，其 `/v1/models` 仍是旧行为] → 不得用运行中的实例验证改动，也不得再起实例；验证全部走 `cargo test` 的进程内网关（随机端口）。
- [`GetModel` 的完整集合查找随厂商数线性增长] → 现状即如此，本变更不改变其复杂度。

## Migration Plan

无数据迁移、无持久化状态。回滚即回退本变更的提交。

## Open Questions

无。
