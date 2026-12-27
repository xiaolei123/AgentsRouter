# protocol/conversion Specification

## Purpose

让使用任一种支持协议的客户端能够使用讲另一种协议的厂商，而无需改动客户端；并明确哪些内容可以无损转换、哪些会降级、哪些第一版不支持。

## Requirements

### Requirement: 三种协议任意组合

系统 MUST 支持客户端协议与厂商协议的任意组合，共九种：Chat Completions、Responses、Messages 各自作为入口和出口。

#### Scenario: Messages 客户端使用其他协议的厂商
- **WHEN** Messages 客户端的请求被路由到只讲 Responses 或 Chat Completions 的厂商
- **THEN** 客户端得到符合 Messages 协议的成功响应

#### Scenario: Responses 客户端使用其他协议的厂商
- **WHEN** Responses 客户端的请求被路由到只讲 Messages 或 Chat Completions 的厂商
- **THEN** 客户端得到符合 Responses 协议的成功响应

#### Scenario: Chat Completions 客户端使用其他协议的厂商
- **WHEN** Chat Completions 客户端的请求被路由到只讲 Messages 或 Responses 的厂商
- **THEN** 客户端得到符合 Chat Completions 协议的成功响应

### Requirement: 同协议透传

厂商端点的协议与客户端协议相同时，系统 MUST 以透传方式转发：请求体中系统不认识的字段 MUST 原样到达上游；响应内容 MUST NOT 因解析和重新序列化而改变。

#### Scenario: 未知字段被保留
- **WHEN** 客户端请求含系统不认识的字段，且目标端点与客户端协议相同
- **THEN** 该字段原样出现在发往上游的请求体中

#### Scenario: 响应内容不被改写
- **WHEN** 同协议的请求成功
- **THEN** 客户端收到的响应内容与上游返回的一致，仅模型名回写和密钥脱敏除外

### Requirement: 响应中的模型名回写

当上游模型名与客户端请求的模型名不同时，系统 MUST 把响应（含流式事件）中的 `model` 字段改写为客户端请求的模型名。

#### Scenario: 别名请求
- **WHEN** 客户端请求别名 `coding`，实际由上游模型 `vendor-model-x` 服务
- **THEN** 响应中的 `model` 为 `coding`

### Requirement: 文本与提示词

转换 MUST 保留系统提示词（system / developer / instructions）以及用户与助手消息的先后顺序和文本内容。

#### Scenario: 系统提示词跨协议
- **WHEN** Chat Completions 请求含两条 system 消息，被发往 Messages 上游
- **THEN** 两条 system 消息的文本按原顺序出现在上游请求的 `system` 字段中

### Requirement: 图片输入

转换 MUST 在三种协议之间转换 base64 与 URL 两种形式的图片输入。

#### Scenario: base64 图片
- **WHEN** Chat Completions 请求的 `image_url` 为 data URL，被发往 Messages 上游
- **THEN** 上游收到 `source.type` 为 `base64` 的 image 块，媒体类型与数据一致

#### Scenario: URL 图片
- **WHEN** Messages 请求的 image 块 `source.type` 为 `url`，被发往 Responses 上游
- **THEN** 上游收到 `input_image` 项，其 `image_url` 与原地址一致

### Requirement: 工具定义与工具选择

转换 MUST 转换 function 工具的名称、描述和参数 schema，并 MUST 转换四种工具选择：自动、必须调用、禁止调用、指定工具。

#### Scenario: 工具定义
- **WHEN** Messages 请求声明了一个 `tool` 块，被发往 Chat Completions 上游
- **THEN** 上游收到对应的 `tools[].function` 定义，名称、描述和参数 schema 一致

#### Scenario: 指定工具
- **WHEN** Responses 请求的 `tool_choice` 指定调用某个 function，被发往 Messages 上游
- **THEN** 上游收到 `tool_choice` 为 `{"type": "tool", "name": "<该工具名>"}`

### Requirement: 自由文本工具的降级与还原

Responses 的自由文本工具（`custom` 类型，如 `apply_patch`）发往不支持该类型的协议时，系统 MUST 把它降级为带单个字符串参数的 function 工具，并 MUST 把模型返回的调用还原为客户端协议期望的形式。

#### Scenario: 工具定义降级
- **WHEN** Responses 请求声明了 `custom` 类型的 `apply_patch` 工具，被发往 Chat Completions 上游
- **THEN** 上游收到名为 `apply_patch` 的 function 工具，其参数 schema 只有一个字符串字段

#### Scenario: 调用还原
- **WHEN** Chat Completions 上游返回对 `apply_patch` 的工具调用，客户端为 Responses 协议
- **THEN** 客户端收到 `custom_tool_call` 项，其 `input` 为该字符串参数的值

### Requirement: 工具调用历史

转换 MUST 把历史中的工具调用和工具结果转换为目标协议的对应结构，并保持调用 id 的对应关系。

#### Scenario: Chat 历史发往 Responses 上游
- **WHEN** Chat Completions 请求含一条带 `tool_calls` 的助手消息和一条 `role: tool` 的结果消息，被发往 Responses 上游
- **THEN** 上游收到 `function_call` 项和 `call_id` 相同的 `function_call_output` 项，顺序不变

#### Scenario: Responses 历史发往 Messages 上游
- **WHEN** Responses 请求含 `function_call` 与 `function_call_output` 项，被发往 Messages 上游
- **THEN** 上游收到含 `tool_use` 的助手消息和含 `tool_result` 的用户消息，`id` 与 `tool_use_id` 对应

### Requirement: 输出长度上限

转换 MUST 映射输出长度上限参数。目标为 Messages 协议而客户端未指定时，系统 MUST 补一个默认上限。

#### Scenario: 未指定上限发往 Messages 上游
- **WHEN** Chat Completions 请求未带 `max_tokens`，被发往 Messages 上游
- **THEN** 上游请求带有 `max_tokens`，其值不高于该模型已知的最大输出长度，未知时为 32000

### Requirement: 停止序列

目标协议不支持停止序列时，系统 MUST 丢弃该参数，并 MUST 记录为转换损失。

#### Scenario: 停止序列发往 Responses 上游
- **WHEN** Chat Completions 请求带 `stop`，被发往 Responses 上游
- **THEN** 上游请求不含 `stop`
- **AND** 该请求的日志列出转换损失"停止序列"

### Requirement: 推理控制

转换 MUST 把客户端的推理控制（推理强度、思考预算、开关）按目标厂商的推理参数风格映射。

#### Scenario: 推理强度发往 Messages 上游
- **WHEN** Responses 请求的 `reasoning.effort` 为 `high`，被发往开启思考的 Messages 上游
- **THEN** 上游请求带有与 `high` 对应的 `thinking.budget_tokens`

#### Scenario: 厂商专用思考参数
- **WHEN** 目标厂商的预置指定了专用的推理参数风格
- **THEN** 推理控制按该风格写入上游请求

### Requirement: 结构化输出

目标协议支持结构化输出时，转换 MUST 映射 JSON Schema 与 JSON 对象两种格式；不支持时，系统 MUST 把 schema 要求降级为提示词指示，并 MUST 记录为转换损失。

#### Scenario: JSON Schema 跨协议
- **WHEN** Chat Completions 请求带 `response_format` 的 `json_schema`，被发往 Responses 上游
- **THEN** 上游请求的 `text.format` 携带同一 schema

#### Scenario: 目标不支持结构化输出
- **WHEN** 带 `json_schema` 的请求被发往 Messages 上游
- **THEN** 上游请求的系统提示词末尾附加按该 schema 输出 JSON 的指示
- **AND** 该请求的日志列出转换损失"结构化输出"

### Requirement: 流式内容映射

系统 MUST 把上游流式事件转换为客户端协议的流式事件，覆盖文本增量、推理增量、工具调用增量（含参数的分片）和完成事件。

#### Scenario: Messages 上游的文本流发往 Chat 客户端
- **WHEN** Messages 上游发出 `content_block_delta`（`text_delta`）
- **THEN** Chat Completions 客户端收到 `choices[0].delta.content` 增量

#### Scenario: Chat 上游的工具调用流发往 Responses 客户端
- **WHEN** Chat Completions 上游分多片发出 `tool_calls[].function.arguments`
- **THEN** Responses 客户端收到 `response.function_call_arguments.delta` 事件
- **AND** 参数发完后收到携带完整参数的 `response.function_call_arguments.done` 事件

#### Scenario: Messages 上游的思考流发往 Responses 客户端
- **WHEN** Messages 上游发出 `thinking_delta`
- **THEN** Responses 客户端收到 reasoning 项的摘要增量事件

### Requirement: 结束原因映射

转换 MUST 把结束原因在各协议之间对应映射：正常结束、达到长度上限、调用工具、内容被过滤。

#### Scenario: 上游因工具调用结束
- **WHEN** Messages 上游的 `stop_reason` 为 `tool_use`，客户端为 Responses 协议
- **THEN** 响应 `status` 为 `completed`，输出中含 `function_call` 项

#### Scenario: 上游达到长度上限
- **WHEN** Chat Completions 上游的 `finish_reason` 为 `length`，客户端为 Messages 协议
- **THEN** 响应的 `stop_reason` 为 `max_tokens`

### Requirement: 用量映射

转换 MUST 把上游返回的 token 用量映射到客户端协议的字段，包括输入、输出、缓存读取、缓存写入和推理 token。

#### Scenario: 用量字段
- **WHEN** Messages 上游返回 `cache_read_input_tokens`，客户端为 Chat Completions 协议
- **THEN** 响应的 `prompt_tokens_details.cached_tokens` 等于该值

### Requirement: 同厂商多轮工具调用的推理状态保留

客户端协议与厂商协议不同时，系统 MUST 保留厂商签发的推理状态，使该厂商的多轮工具调用循环在后续请求中能原样回放，厂商 MUST NOT 因缺少推理状态而拒绝请求。

#### Scenario: Responses 上游要求回放推理项
- **WHEN** Messages 客户端与 Responses 上游进行多轮工具调用
- **THEN** 后续请求中，上游此前返回的推理项被原样回传
- **AND** 上游不返回缺少推理项的错误

#### Scenario: Messages 上游要求回放思考块
- **WHEN** Responses 客户端与开启思考的 Messages 上游进行多轮工具调用
- **THEN** 后续请求中，上游此前返回的带签名思考块被恢复回传
- **AND** 上游不返回缺少思考块的错误

### Requirement: 跨厂商的推理状态不转发

目标厂商不是推理状态的签发方时，系统 MUST NOT 转发该推理状态（加密内容、思考签名、redacted 块）。

#### Scenario: 切换到另一家 Messages 上游
- **WHEN** 上一轮由厂商 A 的 Messages 端点返回了带签名的思考块，本轮目标为厂商 B 的 Messages 端点
- **THEN** 发往厂商 B 的请求不含厂商 A 的思考块

#### Scenario: 切换到另一家 Responses 上游
- **WHEN** 上一轮由厂商 A 的 Responses 端点返回了带 `encrypted_content` 的推理项，本轮目标为厂商 B 的 Responses 端点
- **THEN** 发往厂商 B 的请求不含厂商 A 的推理项

### Requirement: 上游拒绝可选参数时修正重试

上游明确拒绝某个可选参数时，系统 MUST 去掉该参数向同一目标重试一次，并 MUST 在本次运行期间不再向该厂商的该模型发送该参数。这次失败 MUST NOT 记入厂商健康度。

#### Scenario: 不支持 temperature
- **WHEN** 上游返回 400 且错误明确指出 `temperature` 不被支持
- **THEN** 系统去掉 `temperature` 后向同一目标重试
- **AND** 之后发往该厂商该模型的请求不再带 `temperature`

#### Scenario: 取值不合法不属于此类
- **WHEN** 上游返回 400 且错误指出 `temperature` 的取值不在允许范围内
- **THEN** 系统不重试，把错误返回客户端

### Requirement: Messages 上游续接工具调用但缺少有效思考块

目标为 Messages 协议、请求要求开启思考，而要续接的那一轮工具调用没有带有效签名的思考块时，本次请求 MUST NOT 发送思考参数。

#### Scenario: 来自其他厂商的历史
- **WHEN** 请求要求开启思考，历史中要续接的助手工具调用消息不含思考块
- **THEN** 上游请求不含 `thinking` 字段

### Requirement: 第一版不支持的内容明确报错

请求包含第一版不支持的跨厂商内容时，系统 MUST 返回 400 并说明原因，MUST NOT 静默丢弃；目标为同协议透传时不受此限。

#### Scenario: Responses 内置工具跨协议
- **WHEN** Responses 请求含内置工具（如 `web_search`），且目标端点不是 Responses 协议
- **THEN** 返回 400，说明内置工具仅在厂商原生支持该协议时可用

#### Scenario: 同协议时内置工具可用
- **WHEN** Responses 请求含内置工具，且目标端点为 Responses 协议
- **THEN** 请求被原样转发

#### Scenario: 服务端状态续接
- **WHEN** Responses 请求带 `previous_response_id` 或 `conversation`
- **THEN** 返回 400，说明第一版不支持服务端状态续接

### Requirement: 转换损失写入日志

转换中每丢弃或降级一项内容，系统 MUST 在该请求的日志中列出。

#### Scenario: 损失项可见
- **WHEN** 某请求的转换丢弃了停止序列并降级了结构化输出
- **THEN** 日志的转换损失栏同时列出这两项

### Requirement: 上游密钥替换与脱敏

转发时系统 MUST 用厂商自己的密钥替换客户端的出口访问密钥。厂商密钥 MUST NOT 出现在发给客户端的内容或日志中。

#### Scenario: 客户端密钥不出现在上游
- **WHEN** 请求被转发到厂商
- **THEN** 上游收到的是厂商的密钥
- **AND** 客户端的出口访问密钥不在上游请求中出现

#### Scenario: 错误体中的密钥被脱敏
- **WHEN** 上游错误信息里回显了该厂商的密钥
- **THEN** 发给客户端和写入日志的内容中，密钥为脱敏形式
