# gateway/local-endpoint Specification

## Purpose

在本机提供一个统一的 HTTP 出口，让任何支持三种主流协议的客户端只需把接口地址指向这里就能使用，并保证这个出口只对本机开放、行为可预期。

## Requirements

### Requirement: 只在配置的本地地址监听

出口服务 MUST 只监听用户设置的地址，默认为本机回环地址 `127.0.0.1`。第一版 MUST NOT 提供对局域网或其他地址开放的选项。

#### Scenario: 默认只监听回环地址
- **WHEN** 应用以默认设置启动服务
- **THEN** 服务监听 `127.0.0.1:<端口>`
- **AND** 从其他机器无法连接到该端口

#### Scenario: 用户修改端口
- **WHEN** 用户把端口从默认值改为其他值并保存
- **THEN** 服务重启后监听新端口
- **AND** 接入指引中显示的地址同步更新

### Requirement: 端口被占用时明确报错

配置的端口已被其他程序占用时，服务 MUST 启动失败并明确告知被占用的端口，MUST NOT 自动改用其他端口。

#### Scenario: 端口冲突
- **WHEN** 配置的端口已被其他程序占用
- **THEN** 应用界面显示启动失败及被占用的端口号，并提供修改入口
- **AND** 托盘显示服务未运行
- **AND** 服务没有绑定到任何其他端口

### Requirement: 提供 Chat Completions 端点

服务 MUST 提供 Chat Completions 协议端点，接受该协议定义的非流式与流式请求。

#### Scenario: Chat Completions 非流式
- **WHEN** 客户端 POST `/v1/chat/completions`，请求体的 `stream` 为 false 或缺省
- **THEN** 返回 `application/json` 响应，其 `object` 为 `chat.completion`

#### Scenario: Chat Completions 流式
- **WHEN** 客户端 POST `/v1/chat/completions`，请求体的 `stream` 为 true
- **THEN** 返回 `text/event-stream`
- **AND** 每个数据块是一个 `chat.completion.chunk`
- **AND** 流以 `data: [DONE]` 结束

### Requirement: 提供 Responses 端点

服务 MUST 提供 OpenAI Responses 协议端点，接受非流式与流式请求。

#### Scenario: Responses 非流式
- **WHEN** 客户端 POST `/v1/responses`，请求体的 `stream` 不为 true
- **THEN** 返回 `object` 为 `response` 的 JSON 对象

#### Scenario: Responses 流式
- **WHEN** 客户端 POST `/v1/responses`，请求体的 `stream` 为 true
- **THEN** 返回带命名事件的 `text/event-stream`
- **AND** 流以 `response.completed`、`response.incomplete` 或 `response.failed` 事件结束

### Requirement: 提供 Messages 端点

服务 MUST 提供 Anthropic Messages 协议端点，接受非流式与流式请求。

#### Scenario: Messages 非流式
- **WHEN** 客户端 POST `/v1/messages`，请求体的 `stream` 不为 true
- **THEN** 返回 `type` 为 `message` 的 JSON 对象

#### Scenario: Messages 流式
- **WHEN** 客户端 POST `/v1/messages`，请求体的 `stream` 为 true
- **THEN** 返回 `text/event-stream`
- **AND** 事件序列以 `message_start` 开始、以 `message_stop` 结束

### Requirement: 路径规范化

三种端点 MUST 同时接受三种路径写法：带 `/v1` 前缀、不带 `/v1` 前缀，以及以 `/v1/<端点名>` 结尾的任意前缀路径。

#### Scenario: 客户端基地址带 /v1
- **WHEN** 客户端的基地址填为 `http://127.0.0.1:<端口>/v1`，并请求 `/chat/completions`
- **THEN** 请求被作为 Chat Completions 请求正常处理

#### Scenario: 客户端基地址不带 /v1
- **WHEN** 客户端的基地址填为 `http://127.0.0.1:<端口>`，并请求 `/v1/messages`
- **THEN** 请求被作为 Messages 请求正常处理

#### Scenario: 带自定义前缀
- **WHEN** 请求路径为 `/anything/v1/responses`
- **THEN** 请求被作为 Responses 请求正常处理

### Requirement: 出口访问密钥默认开启

应用首次运行时 MUST 自动生成一个出口访问密钥。开启校验时，每个请求 MUST 携带正确的密钥，密钥 MUST 可通过 `Authorization: Bearer <密钥>` 或 `x-api-key: <密钥>` 任一方式传递。

#### Scenario: 首次运行自动生成
- **WHEN** 应用首次启动
- **THEN** 系统自动生成一个出口访问密钥并保存在本地
- **AND** 接入指引中显示该密钥

#### Scenario: 未携带密钥
- **WHEN** 请求没有携带访问密钥
- **THEN** 返回 401
- **AND** 错误信息说明需要出口访问密钥

#### Scenario: 两种鉴权头均可
- **WHEN** 请求以 Bearer 或 `x-api-key` 任一方式携带正确的密钥
- **THEN** 请求通过鉴权

### Requirement: 允许关闭密钥校验

用户 MUST 能够在设置中关闭出口访问密钥校验。关闭后，界面 MUST 显示风险提示。

#### Scenario: 关闭校验
- **WHEN** 用户关闭"要求访问密钥"
- **THEN** 之后未携带密钥的请求也被接受
- **AND** 设置页显示"本机上的任何程序都可以调用此出口"的提示

### Requirement: 校验 Host 头

服务 MUST 只接受 Host 为本机地址的请求（`127.0.0.1`、`localhost` 或 `[::1]`，可带当前端口），用于防御 DNS 重绑定攻击。

#### Scenario: 非本机 Host
- **WHEN** 请求的 Host 头不是本机地址
- **THEN** 返回 403

### Requirement: 只接受 JSON 请求体

生成类端点 MUST 只接受 `Content-Type: application/json` 的请求体。

#### Scenario: Content-Type 不是 JSON
- **WHEN** 请求的 Content-Type 不是 `application/json`
- **THEN** 返回 415

#### Scenario: JSON 格式错误
- **WHEN** 请求体不是合法的 JSON
- **THEN** 返回 400 及说明

### Requirement: 支持跨源访问

服务 MUST 正确响应 CORS 预检请求，并允许任意来源在携带访问密钥的前提下访问，使运行在浏览器里的客户端也能使用本出口。

#### Scenario: 预检请求
- **WHEN** 浏览器发送 OPTIONS 预检请求
- **THEN** 返回允许的来源、方法和请求头

#### Scenario: 浏览器内客户端跨源调用
- **WHEN** 浏览器内的客户端从其他来源携带正确密钥调用
- **THEN** 请求被正常处理

### Requirement: 提供模型列表端点

服务 MUST 提供 `GET /v1/models`，返回出口当前提供的模型。响应 MUST 同时包含 OpenAI 与 Anthropic 两种模型列表格式各自要求的字段。

#### Scenario: OpenAI 客户端读取
- **WHEN** 以 OpenAI SDK 的方式调用 `GET /v1/models`
- **THEN** 能从 `data` 数组中解析出每个条目的 `id`

#### Scenario: Anthropic 客户端读取
- **WHEN** 以 Anthropic 的列表格式读取同一响应
- **THEN** 每个条目含 `type: "model"`、`id`、`display_name`、`created_at`
- **AND** 顶层 `has_more` 为 false

#### Scenario: 查询单个模型
- **WHEN** 请求 `GET /v1/models/{id}` 且该模型存在
- **THEN** 返回该模型的条目
- **AND** 模型不存在时返回 404

### Requirement: 提供 token 估算端点

服务 MUST 提供 `POST /v1/messages/count_tokens`，返回 `input_tokens` 估算值，且 MUST NOT 为此向上游发送请求。

#### Scenario: 估算 token
- **WHEN** 客户端调用 `/v1/messages/count_tokens`
- **THEN** 返回 `input_tokens`，其值为正整数

### Requirement: 客户端断开时取消上游请求

客户端在响应完成前断开时，系统 MUST 立即取消对应的上游请求，并 MUST NOT 因此给厂商记录失败。

#### Scenario: 流式响应中断开
- **WHEN** 客户端在流式响应进行中断开连接
- **THEN** 对上游的请求在 1 秒内被取消
- **AND** 请求日志把该请求记为"客户端取消"
- **AND** 厂商健康状态不变

### Requirement: 请求体大小限制

服务 MUST 拒绝超过 64 MiB 的请求体，并 MUST NOT 把超限请求发往上游。

#### Scenario: 请求体超限
- **WHEN** 请求体超过 64 MiB
- **THEN** 返回 413
