# routing/session-affinity Specification

## Purpose

让同一段对话尽量固定使用同一家厂商，以保住厂商侧的提示词缓存、避免跨厂商回放问题；厂商出问题时仍然能够切换。

## Requirements

### Requirement: 提取会话标识

系统 MUST 按固定优先级从请求中提取会话标识：先查请求头 `x-claude-code-session-id`、`x-claude-session-id`、`session_id`、`x-session-id`，再查请求体的 `prompt_cache_key`、`metadata.user_id`，都没有时使用对话前缀的哈希。

#### Scenario: 会话头
- **WHEN** 请求带 `x-claude-code-session-id` 头
- **THEN** 以该头的值作为会话标识

#### Scenario: 缓存键
- **WHEN** 请求没有会话头，请求体带 `prompt_cache_key`
- **THEN** 以 `prompt_cache_key` 作为会话标识

#### Scenario: 对话前缀哈希
- **WHEN** 请求既没有会话头也没有上述请求体字段
- **THEN** 以系统提示与前两条用户消息的文本计算的哈希作为会话标识

### Requirement: 粘住上次成功的厂商

会话已绑定某厂商，且该厂商出现在本次请求的目标列表中、状态可用时，系统 MUST 把它排在目标列表首位。

#### Scenario: 粘住非首选厂商
- **WHEN** 会话上一轮由厂商 B 成功服务，而路由的首选是厂商 A
- **THEN** 本轮请求先试 B

#### Scenario: 绑定的厂商不在目标列表中
- **WHEN** 会话绑定的厂商不提供本次请求的模型
- **THEN** 按正常的路由顺序尝试

### Requirement: 失败后才改绑

绑定的厂商本次失败时，系统 MUST 按故障转移规则切换。切换成功后，会话 MUST 改绑到新的厂商。

#### Scenario: 改绑
- **WHEN** 会话绑定厂商 B，B 本次失败，厂商 C 成功服务
- **THEN** 该会话之后的请求先试 C

### Requirement: 粘性不阻止切换

会话粘性 MUST NOT 阻止故障转移，也 MUST NOT 让请求因粘性而失败。

#### Scenario: 绑定的厂商不可用
- **WHEN** 会话绑定的厂商 B 处于冷却状态
- **THEN** 请求按正常顺序尝试其他目标

### Requirement: 绑定会过期

会话绑定在该会话 1 小时没有新请求后 MUST 失效。

#### Scenario: 过期
- **WHEN** 会话超过 1 小时没有请求
- **THEN** 绑定失效，下一次请求按正常的路由顺序尝试

### Requirement: 会话之间互不影响

一个会话的改绑 MUST NOT 影响其他会话的绑定。

#### Scenario: 两个会话
- **WHEN** 会话 1 因故障改绑到厂商 C，会话 2 正常使用厂商 A
- **THEN** 会话 2 之后的请求仍先试 A

### Requirement: 可以关闭会话粘性

用户 MUST 能在设置中关闭会话粘性。

#### Scenario: 关闭粘性
- **WHEN** 用户关闭会话粘性
- **THEN** 所有请求只按路由顺序尝试，不再参考历史
