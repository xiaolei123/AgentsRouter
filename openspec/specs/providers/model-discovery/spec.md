# providers/model-discovery Specification

## Purpose

自动获得每家厂商可用的模型清单以及每个模型的能力信息，让用户接入厂商后不必手工查模型名，同时允许用户手工修正。

## Requirements

### Requirement: 按协议拉取模型列表

系统 MUST 按厂商端点的协议使用对应的模型列表接口和鉴权方式。

#### Scenario: Chat Completions 与 Responses 端点
- **WHEN** 系统拉取 Chat Completions 或 Responses 端点的模型列表
- **THEN** 请求 `GET {地址}/models`，并携带 Bearer 密钥

#### Scenario: Messages 端点
- **WHEN** 系统拉取 Messages 端点的模型列表
- **THEN** 请求携带 `x-api-key` 与 `anthropic-version` 头
- **AND** 结果分页时翻页取完

### Requirement: 自动拉取的时机

以下时机系统 MUST 自动拉取：厂商新建或其地址、密钥被修改后；应用启动时某厂商的模型列表已超过 24 小时；请求了未知模型且某厂商的列表已超过 24 小时。

#### Scenario: 新建厂商
- **WHEN** 用户保存新厂商
- **THEN** 系统自动拉取该厂商各端点的模型列表

#### Scenario: 启动时刷新
- **WHEN** 应用启动，且某厂商的模型列表已超过 24 小时
- **THEN** 系统在后台刷新该厂商的模型列表

#### Scenario: 未知模型触发刷新
- **WHEN** 客户端请求的模型不在任何厂商的列表中，且某厂商的列表已超过 24 小时
- **THEN** 系统先刷新该厂商的列表，至多等待 5 秒，再判定该模型是否存在

#### Scenario: 拉取使用厂商自己的代理
- **WHEN** 厂商 A 配置了自定义代理
- **THEN** 拉取 A 的模型列表时经该代理发出

### Requirement: 拉取失败后不频繁重试

某厂商的模型列表拉取失败后，系统 MUST 在 5 分钟内不再自动重试该厂商。

#### Scenario: 上游不可达
- **WHEN** 某厂商的模型列表拉取失败，30 秒后又有未知模型请求触发刷新
- **THEN** 系统不再向该厂商发起拉取

### Requirement: 手动刷新

用户 MUST 能手动刷新任一厂商的模型列表，手动刷新不受自动重试间隔限制。

#### Scenario: 手动刷新
- **WHEN** 用户点击厂商的"刷新模型"
- **THEN** 系统立即拉取该厂商的模型列表并显示结果

### Requirement: 容错解析

模型列表中个别条目格式异常时，系统 MUST 跳过该条目继续处理其余条目，并告知跳过的数量。

#### Scenario: 存在坏条目
- **WHEN** 上游返回 50 个条目，其中 1 个缺少模型 id
- **THEN** 系统导入 49 个模型
- **AND** 提示跳过了 1 个条目

### Requirement: 标记并默认隐藏非对话模型

系统 MUST 识别非对话类模型（向量、语音、图像生成、审核等），默认不在可选对话模型中展示。

#### Scenario: 过滤向量模型
- **WHEN** 上游列表包含 `text-embedding-3-small`
- **THEN** 该模型不出现在可选对话模型中

### Requirement: 手动添加与隐藏模型

用户 MUST 能手动添加列表中没有的模型 id，也 MUST 能隐藏不想要的模型。

#### Scenario: 手动添加
- **WHEN** 用户为厂商 A 手动添加模型 `my-model`
- **THEN** 之后请求 `A/my-model` 被发往厂商 A

#### Scenario: 隐藏
- **WHEN** 用户隐藏厂商 A 的模型 `m`
- **THEN** 自动聚合 `m` 时不再考虑厂商 A

### Requirement: 补全模型能力信息

对每个模型，系统 MUST 用内置的离线模型资料补全上下文窗口、最大输出长度，以及是否支持工具、图片输入和推理。

#### Scenario: 资料中有记录
- **WHEN** 模型在内置资料中有记录
- **THEN** 界面显示其上下文窗口与各项能力

#### Scenario: 资料中没有记录
- **WHEN** 模型在内置资料中没有记录
- **THEN** 能力显示为未知，系统只假定它支持流式输出

### Requirement: 用户可覆盖模型能力

用户 MUST 能手动修改某模型的上下文窗口和能力标记，用户填写的值 MUST 优先于内置资料。

#### Scenario: 覆盖上下文窗口
- **WHEN** 用户把某模型的上下文窗口改为 200000
- **THEN** 系统按 200000 处理该模型

### Requirement: 离线资料可更新

内置模型资料 MUST 在离线状态下可用。用户 MUST 能手动检查并下载更新。

#### Scenario: 离线可用
- **WHEN** 设备没有网络连接
- **THEN** 模型能力信息仍来自内置资料

#### Scenario: 手动更新
- **WHEN** 用户点击"更新模型资料"且有新版本
- **THEN** 内置资料被更新为最新版本
