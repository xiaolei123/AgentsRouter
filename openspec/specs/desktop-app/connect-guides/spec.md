# desktop-app/connect-guides Specification

## Purpose

告诉用户如何把各种客户端接到本出口，提供可直接复制的地址、密钥和模型名，免除手工查协议和排错的成本。

## Requirements

### Requirement: 提供可复制的接入信息

界面 MUST 提供出口地址（带 `/v1` 与不带 `/v1` 两种写法）和出口访问密钥，并支持一键复制。

#### Scenario: 复制地址
- **WHEN** 用户点击出口地址旁的复制按钮
- **THEN** 对应写法的地址被写入剪贴板

#### Scenario: 复制密钥
- **WHEN** 用户点击出口访问密钥旁的复制按钮
- **THEN** 出口访问密钥被写入剪贴板

### Requirement: 分客户端的接入指引

系统 MUST 为 ZCode、Codex、Claude Code 和"通用 OpenAI 兼容客户端"分别提供接入步骤。每份指引 MUST 写明应使用的协议、要填写的地址、密钥填法和可用的模型名。

#### Scenario: Codex 指引
- **WHEN** 用户打开 Codex 的接入指引
- **THEN** 指引说明使用 Responses 协议、接口地址填 `http://127.0.0.1:<端口>/v1`、密钥填出口访问密钥

#### Scenario: Claude Code 指引
- **WHEN** 用户打开 Claude Code 的接入指引
- **THEN** 指引说明通过环境变量设置接口地址为 `http://127.0.0.1:<端口>`、鉴权密钥为出口访问密钥

#### Scenario: ZCode 指引
- **WHEN** 用户打开 ZCode 的接入指引
- **THEN** 指引说明新增一个类型为 Anthropic Messages 的自定义供应商，以及地址与密钥的填法

#### Scenario: 通用 OpenAI 兼容客户端指引
- **WHEN** 用户打开通用客户端的接入指引
- **THEN** 指引说明使用 Chat Completions 协议、接口地址填 `http://127.0.0.1:<端口>/v1`

### Requirement: 指引内容经过验证

每份指引中的步骤 MUST 在对应客户端的真实版本上验证可用。

#### Scenario: 按指引接入成功
- **WHEN** 在一台只安装了该客户端的机器上按指引逐步操作
- **THEN** 该客户端能通过本出口完成一次对话

### Requirement: 地址随端口设置变化

指引中的地址 MUST 使用当前实际的服务端口。

#### Scenario: 修改端口后
- **WHEN** 用户修改服务端口并保存
- **THEN** 所有指引中的地址都使用新端口

### Requirement: 推荐可用的模型名

指引 MUST 列出当前模型列表中的公开模型名，供用户填入客户端。

#### Scenario: 列出模型
- **WHEN** 模型列表中有 `m` 与 `coding` 两个公开模型名
- **THEN** 指引的模型一栏列出这两个名称

### Requirement: 密钥校验关闭时的说明

用户关闭出口访问密钥校验后，指引 MUST 说明客户端的密钥栏可以填任意非空内容。

#### Scenario: 关闭校验后的指引
- **WHEN** 用户关闭"要求访问密钥"并打开接入指引
- **THEN** 指引说明密钥栏可填任意非空字符串

### Requirement: 通过出口发送测试请求

界面 MUST 允许用户选择一个模型并向出口发送一条简短的测试消息，显示是否成功、实际服务的厂商与耗时。

#### Scenario: 测试成功
- **WHEN** 用户选择模型 `m` 并点击"发送测试"
- **THEN** 界面显示成功、实际服务的厂商与耗时

#### Scenario: 测试失败
- **WHEN** 测试请求的所有目标都失败
- **THEN** 界面显示失败原因与每次尝试的厂商
