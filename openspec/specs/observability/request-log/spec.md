# observability/request-log Specification

## Purpose

让用户能看清每个请求实际走了哪家厂商、是否发生过切换、为什么失败，并了解当日用量，同时保证密钥和对话内容不被记录。

## Requirements

### Requirement: 记录每次请求

系统 MUST 为每个到达出口的生成类请求记录一条日志，包含时间、客户端协议、请求的模型、是否流式和最终结果。

#### Scenario: 成功请求
- **WHEN** 一次请求成功完成
- **THEN** 日志中出现一条记录，含时间、协议、模型名、是否流式和"成功"

#### Scenario: 未通过鉴权的请求
- **WHEN** 请求因访问密钥错误被拒绝
- **THEN** 日志中不记录这条请求

### Requirement: 记录尝试轨迹

日志 MUST 记录该请求的每一次尝试：厂商、上游模型、使用的协议端点、结果、失败类别、HTTP 状态、耗时和首字耗时。

#### Scenario: 发生切换
- **WHEN** 请求先在厂商 A 失败，后由厂商 B 成功服务
- **THEN** 日志中有两条尝试记录
- **AND** 厂商 A 的那条标注失败类别

### Requirement: 记录转换损失

请求的转换有丢弃或降级时，日志 MUST 列出损失项。

#### Scenario: 损失可见
- **WHEN** 请求转换丢弃了停止序列
- **THEN** 日志的转换损失栏列出"停止序列"

### Requirement: 记录 token 用量

上游返回了用量时，日志 MUST 记录输入、输出、缓存读取、缓存写入和推理 token 数。

#### Scenario: 用量写入日志
- **WHEN** 上游返回的用量含缓存读取 token
- **THEN** 日志中该请求的缓存读取 token 等于上游返回的值

### Requirement: 不记录敏感内容

日志 MUST NOT 记录密钥、完整的请求体或响应体。错误信息 MUST 截断至 500 字符并脱敏。

#### Scenario: 错误信息脱敏
- **WHEN** 上游错误信息里回显了密钥
- **THEN** 日志中的密钥为脱敏形式

#### Scenario: 错误信息截断
- **WHEN** 上游返回的错误信息超过 500 字符
- **THEN** 日志中只保留前 500 字符

### Requirement: 日志保留策略

请求日志 MUST 至多保留 7 天或 5000 条，以先达到者为准。

#### Scenario: 超出条数
- **WHEN** 日志条数超过 5000
- **THEN** 最旧的日志被删除

#### Scenario: 超出天数
- **WHEN** 某条日志已超过 7 天
- **THEN** 该条日志被删除

### Requirement: 查看与筛选日志

界面 MUST 提供日志列表，可按厂商和结果筛选，并在新请求完成时实时追加显示。

#### Scenario: 筛选失败请求
- **WHEN** 用户把结果筛选设为"失败"
- **THEN** 列表只显示最终失败的请求

#### Scenario: 实时追加
- **WHEN** 界面停在日志页时有新请求完成
- **THEN** 新记录自动出现在列表顶部

### Requirement: 当日用量汇总

界面 MUST 显示当日各厂商、各模型的请求数和 token 用量。

#### Scenario: 按厂商汇总
- **WHEN** 当日厂商 A 成功服务了 3 个请求
- **THEN** 汇总中厂商 A 的请求数为 3，并显示其 token 合计

### Requirement: 可以清空日志

用户 MUST 能一键清空请求日志。

#### Scenario: 清空
- **WHEN** 用户点击"清空日志"并确认
- **THEN** 请求日志被全部删除，当日用量汇总随之清零

### Requirement: 记录真实首字时间

对流式请求，请求日志 MUST 记录从请求开始到首个实质内容事件到达的耗时 `first_token_ms`（毫秒），并与总耗时使用同一计时起点。流式请求在首个实质内容到达前失败或取消时该字段 MUST 为空；非流式请求该字段 MUST 为空。原有响应头到达耗时 `first_byte_ms` MUST 继续保留。请求日志行与统计页显示的「首字耗时」以及平均生成速度计算 MUST 优先使用 `first_token_ms`，旧日志缺少该字段时回退使用 `first_byte_ms`；尝试轨迹保留各自的首字节（响应头）耗时。

#### Scenario: 流式请求记录首字时间
- **WHEN** 流式请求从开始经过 1200 ms 后收到首个实质内容
- **THEN** 该请求日志的 `first_token_ms` 为 1200

#### Scenario: 首字前失败或取消为空
- **WHEN** 流式请求在首个实质内容到达前失败或取消
- **THEN** 该请求日志的 `first_token_ms` 为空

#### Scenario: 非流式为空
- **WHEN** 请求为非流式
- **THEN** 该请求日志的 `first_token_ms` 为空

#### Scenario: 旧日志回退
- **WHEN** 读取的日志没有 `first_token_ms`
- **THEN** 界面首字耗时与平均生成速度使用 `first_byte_ms` 计算

#### Scenario: 升级保留旧日志
- **WHEN** 旧版本数据库首次被新版本打开
- **THEN** 既有请求日志全部保留，且其 `first_token_ms` 为空
