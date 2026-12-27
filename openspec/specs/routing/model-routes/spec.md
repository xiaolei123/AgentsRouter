# routing/model-routes Specification

## Purpose

定义客户端请求的模型名如何变成"按顺序尝试哪些厂商"的决策，使同名模型的多个厂商自动互为兜底，并允许用户精确控制顺序与范围。

## Requirements

### Requirement: 模型名解析为有序目标列表

系统 MUST 把请求的模型名解析为一个有序的目标列表。每个目标由厂商、该厂商的协议端点和上游模型名组成，列表第一项为首选。

#### Scenario: 解析结果
- **WHEN** 客户端请求模型 `m`
- **THEN** 系统得到一个非空的有序目标列表
- **AND** 后续尝试严格按该顺序进行

### Requirement: 同名模型自动聚合

未被用户覆盖的模型名，其目标列表 MUST 包含所有已启用且提供该模型名的厂商，并按厂商优先级排序。

#### Scenario: 两家厂商都有同名模型
- **WHEN** 厂商 A（优先级高）和厂商 B（优先级低）都提供 `m`
- **THEN** `m` 的目标列表依次为 A、B

#### Scenario: 只有一家提供
- **WHEN** 只有厂商 B 提供 `m`
- **THEN** `m` 的目标列表只含 B

### Requirement: 厂商优先级可调整

用户 MUST 能调整厂商的优先级顺序，自动聚合的目标顺序 MUST 与之一致。

#### Scenario: 调整优先级
- **WHEN** 用户把厂商 B 移到厂商 A 之前
- **THEN** `m` 的目标列表依次为 B、A

### Requirement: 按模型排除厂商

用户 MUST 能针对某个模型名排除特定厂商，且不影响其他模型。

#### Scenario: 排除
- **WHEN** 用户对 `m` 排除厂商 A
- **THEN** `m` 的目标列表不含 A
- **AND** 其他模型的目标列表仍含 A

### Requirement: 指定厂商的写法

形如 `厂商/模型` 的模型名 MUST 只解析到该厂商。首段不是任何已配置厂商的标识时，整个字符串 MUST 视为普通模型名。

#### Scenario: 指定厂商
- **WHEN** 客户端请求 `A/m`，且 A 是已配置的厂商
- **THEN** 目标列表只含厂商 A 的 `m`

#### Scenario: 首段不是厂商
- **WHEN** 客户端请求 `someorg/somemodel`，且没有名为 `someorg` 的厂商
- **THEN** `someorg/somemodel` 被当作一个普通模型名解析

#### Scenario: 与厂商标识同名的模型
- **WHEN** 某厂商的模型名本身以 `A/` 开头，而 A 也是已配置厂商的标识
- **THEN** 该模型不出现在公开模型列表中，只能通过指定其所属厂商的写法访问

### Requirement: 用户定义别名

用户 MUST 能定义别名并指定其有序目标，目标可以是不同厂商的不同模型。别名与任何自动聚合的模型名相同时，别名 MUST 优先生效。

#### Scenario: 别名指向不同模型
- **WHEN** 用户定义别名 `coding`，目标依次为厂商 B 的 `b-model`、厂商 A 的 `a-model`
- **THEN** 请求 `coding` 时先试 B 再试 A

#### Scenario: 别名优先于同名模型
- **WHEN** 用户定义了别名 `m`，同时厂商 A 提供名为 `m` 的模型
- **THEN** 请求 `m` 时按别名定义的目标解析

### Requirement: 目标端点的协议选择

同一厂商的同一模型出现在多个协议端点时，系统 MUST 优先选择与客户端协议相同的端点；没有相同协议的端点时，MUST 依次按 Messages、Responses、Chat Completions 的顺序选择。

#### Scenario: 同协议优先
- **WHEN** Messages 客户端请求厂商 A 的 `m`，A 同时提供 Messages 与 Chat Completions 端点
- **THEN** 选择 A 的 Messages 端点

#### Scenario: 没有同协议端点
- **WHEN** Chat Completions 客户端请求的厂商只提供 Messages 与 Responses 端点
- **THEN** 选择该厂商的 Messages 端点

### Requirement: 模型列表端点的呈现规则

模型列表端点 MUST 同时列出两类条目：未被隐藏的公开模型名，以及每个「厂商/模型」写法。

#### Scenario: 同时列出两种写法
- **WHEN** 厂商 A、B 都提供 `m`
- **THEN** 模型列表包含 `m`、`A/m`、`B/m`

#### Scenario: 隐藏模型
- **WHEN** 用户隐藏模型 `m`
- **THEN** 模型列表不再包含 `m`、`A/m`、`B/m`
- **AND** 请求 `m` 时返回 404

### Requirement: 未知模型

请求的模型名无法解析到任何目标时，系统 MUST 返回 404，错误信息 MUST 写明请求的模型名。

#### Scenario: 未知模型
- **WHEN** 客户端请求 `nope`，且没有厂商提供该模型、也没有同名别名
- **THEN** 返回 404
- **AND** 错误信息包含 `nope`

### Requirement: 停用厂商退出路由

厂商被停用后，其模型 MUST 退出自动聚合，指定该厂商的写法 MUST 返回 404。

#### Scenario: 停用厂商
- **WHEN** 用户停用厂商 A
- **THEN** 所有模型的自动聚合目标列表不再含 A
- **AND** 请求 `A/m` 返回 404
