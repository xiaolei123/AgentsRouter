# Spec Delta

## ADDED Requirements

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
