# routing/failover Specification

## Purpose

定义一个请求在多个厂商目标之间如何依次尝试，使上游出问题时对客户端透明地切换，同时不在输出开始后做会破坏一致性的重试。

## Requirements

### Requirement: 按顺序逐个尝试

系统 MUST 按目标列表的顺序尝试，每个目标至多尝试一次（参数修正重试除外），并把首个成功目标的响应返回给客户端。

#### Scenario: 首选失败次选成功
- **WHEN** 首选目标以应切换的失败类别失败，次选目标成功
- **THEN** 客户端收到次选目标的响应，HTTP 状态为 200

### Requirement: 尝试次数上限

单个请求至多 MUST 尝试 4 个目标（按目标列表顺序取前 4 个可用目标）。用户 MUST 能在设置中调整该上限。

#### Scenario: 目标多于上限
- **WHEN** 某模型聚合了 6 个可用目标，且前 3 个都失败、第 4 个成功
- **THEN** 请求由第 4 个目标成功服务，第 5、6 个目标没有被尝试

#### Scenario: 目标只有一个
- **WHEN** 目标列表只有 1 个目标
- **THEN** 尝试次数上限不产生影响

### Requirement: 只在输出开始前切换

流式请求 MUST 等到上游出现首个有效内容后才向客户端提交响应。有效内容指文本、推理内容、工具调用、拒绝或完成事件。提交之前的失败 MUST 按切换规则处理；提交之后的失败 MUST NOT 触发切换。

#### Scenario: 输出前的失败可切换
- **WHEN** 上游返回 200 开始发流，但在任何有效内容之前发出错误事件
- **THEN** 系统按切换规则改试下一个目标
- **AND** 客户端看不到这次失败

#### Scenario: 生命周期事件不构成提交
- **WHEN** 上游只发出了生命周期事件（如 `response.created`、`message_start`、仅含角色的 chunk）
- **THEN** 响应尚未提交给客户端

#### Scenario: 输出后中断不切换
- **WHEN** 上游已输出部分文本后连接中断
- **THEN** 系统不切换厂商
- **AND** 系统按客户端协议向客户端发送错误事件并结束流

#### Scenario: 缓冲上限
- **WHEN** 提交前缓冲的内容超过 256 KiB
- **THEN** 系统立即提交响应，不再继续等待

### Requirement: 非流式请求在完成前的失败可切换

非流式请求在完整响应到达之前的任何失败，MUST 按切换规则处理。

#### Scenario: 响应体传输中断
- **WHEN** 非流式上游在响应体传输过程中断开
- **THEN** 系统按切换规则处理

### Requirement: 识别 2xx 状态中的错误

上游以 2xx 状态返回错误内容（JSON 错误体或流中的错误事件）时，系统 MUST 识别为上游失败。

#### Scenario: 200 包裹错误体
- **WHEN** 上游返回 200，响应体为 `{"type": "error", ...}` 或 Responses 的 `status: "failed"`
- **THEN** 系统视为上游失败并进入失败分类

### Requirement: 永不直接拒绝

只要目标列表非空，即使所有目标都处于冷却或熔断状态，系统 MUST 仍向其中一个目标发起尝试，MUST NOT 返回"无可用厂商"之类的错误。

#### Scenario: 全部冷却时放行探测
- **WHEN** 路由的全部目标都在冷却中
- **THEN** 系统选择冷却最早到期的目标发出请求
- **AND** 该请求成功后清除该目标的冷却

#### Scenario: 只有一个目标
- **WHEN** 路由只有一个目标，且它处于冷却或熔断状态
- **THEN** 请求仍然发给该目标

### Requirement: 冷却期间的探测频率

处于冷却或熔断状态的目标，每 2 秒 MUST 至多放行一个请求。探测窗口内的其余请求 MUST 直接得到该目标最近一次的失败结果。

#### Scenario: 探测窗口内的并发请求
- **WHEN** 厂商 A 处于冷却中，2 秒内先后到达 3 个请求
- **THEN** 第一个请求被发往 A
- **AND** 其余两个请求不发往上游，直接得到 A 最近一次失败的状态码与错误类别

### Requirement: 全部失败时的错误

所有目标都失败时，系统 MUST 返回首选目标的失败结果（状态码与错误体，按客户端协议），并 MUST 在响应头 `x-agents-router-attempts` 中列出每次尝试的厂商与失败类别。

#### Scenario: 两个目标都失败
- **WHEN** 目标依次为 A、B，两者都失败
- **THEN** 响应的状态码与错误体来自 A
- **AND** `x-agents-router-attempts` 同时含 A 与 B 的条目

### Requirement: 成功时披露实际上游

成功响应 MUST 在响应头 `x-agents-router-upstream` 中标明实际服务的厂商与模型；发生切换时 `x-agents-router-fallback` MUST 为 true。

#### Scenario: 发生切换
- **WHEN** 请求由次选目标成功服务
- **THEN** `x-agents-router-upstream` 为次选目标的"厂商/模型"
- **AND** `x-agents-router-fallback` 为 true

#### Scenario: 未发生切换
- **WHEN** 请求由首选目标成功服务
- **THEN** `x-agents-router-fallback` 为 false

### Requirement: 切换时清理上一家的推理状态

目标厂商与上一轮服务该会话的厂商不同时，系统 MUST 按协议转换规则去掉目标厂商无法验证的内容。

#### Scenario: 切换后不转发别家的签名
- **WHEN** 会话上一轮由厂商 A 的 Messages 端点返回了带签名的思考块，本轮切换到厂商 B 的 Messages 端点
- **THEN** 发往厂商 B 的请求不含厂商 A 的思考块

### Requirement: 客户端断开后停止尝试

客户端断开连接后，系统 MUST NOT 再向任何目标发起尝试。

#### Scenario: 首选失败时客户端已断开
- **WHEN** 首选目标失败时客户端已经断开
- **THEN** 系统不再尝试次选目标

### Requirement: 超时按切换规则处理

提交响应之前发生的超时（首字节超时、空闲超时、总超时）MUST 按瞬时故障的切换规则处理；提交之后发生的空闲或总超时 MUST 以错误事件结束流。

#### Scenario: 首字节超时
- **WHEN** 上游在该厂商的首字节超时内没有返回任何数据
- **THEN** 该次尝试按瞬时故障处理并切换到下一个目标

#### Scenario: 输出后空闲超时
- **WHEN** 流式响应已提交，之后上游在该厂商的空闲超时内没有再发数据
- **THEN** 系统以错误事件结束流，不切换厂商
