# 本地接口文档

AgentsRouter 在本机回环地址上提供统一的 AI 模型出口。客户端把接口地址指向这里、带上出口访问密钥，就能用三种协议中的任意一种访问已配置的厂商；厂商出问题时由本工具自动切换，客户端无感知。

- 默认地址：`http://127.0.0.1:7788`
- 默认只监听回环地址（`127.0.0.1`、`localhost`、`[::1]`），不对局域网开放
- 本文所有示例都用三个 shell 变量：`AR_URL`（出口地址）、`AR_KEY`（出口访问密钥，见应用"接入"页）、`AR_MODEL` / `AR_STREAM_MODEL`（模型名，见 `GET /v1/models`）

```bash
AR_URL="http://127.0.0.1:7788"
AR_KEY="sk-ar-你的出口访问密钥"
AR_MODEL="你的模型名"
AR_STREAM_MODEL="你的模型名"
```

## 端点一览

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| POST | `/v1/chat/completions` | OpenAI Chat Completions，支持非流式与流式（`stream: true`） |
| POST | `/v1/responses` | OpenAI Responses，支持非流式与流式（命名事件） |
| POST | `/v1/messages` | Anthropic Messages，支持非流式与流式（`stream: true`） |
| POST | `/v1/messages/count_tokens` | 估算 Messages 请求的输入 token 数，不访问上游 |
| GET | `/v1/models` | 模型列表（同时带 OpenAI 与 Anthropic 两种格式的字段） |
| GET | `/v1/models/{id}` | 查询单个模型条目 |

### 路径写法

三种端点都同时接受下列写法，末尾斜杠忽略：

- 带 `/v1` 前缀：`/v1/messages`
- 不带 `/v1` 前缀：`/messages`、`/chat/completions`、`/responses`
- 任意前缀并以 `/v1/<端点名>` 结尾：`/anything/v1/responses`

因此客户端基地址可以填 `http://127.0.0.1:7788`（再拼 `/v1/...`），也可以填 `http://127.0.0.1:7788/v1`（再拼 `/chat/completions`）。

## 鉴权

默认开启出口访问密钥校验。每个请求（包括模型列表与 token 估算）都要带上下两种写法之一：

- `Authorization: Bearer <密钥>`
- `x-api-key: <密钥>`

密钥在首次运行时自动生成（`sk-ar-` 开头），保存在应用数据目录。设置里可以关闭校验（关闭后本机上的任何程序都可以调用此出口）。

## 请求约束

- **Host**：必须是本机地址（`127.0.0.1`、`localhost` 或 `[::1]`，可带端口），否则返回 403。
- **Content-Type**：生成类端点与 `count_tokens` 只接受 `application/json`（可带 `; charset=utf-8`），否则返回 415。
- **请求体**：必须是 JSON 对象，上限 64 MiB；超限返回 413，请求不会发往上游；JSON 非法返回 400。
- **跨源（CORS）**：允许任意来源与 `OPTIONS` 预检，响应带 `access-control-allow-origin: *`，并暴露 `x-agents-router-*` 响应头；浏览器里的客户端携带密钥即可跨源调用。

## 响应头

成功响应：

| 响应头 | 含义 |
| --- | --- |
| `x-agents-router-upstream` | 实际服务的上游，格式为 `厂商 id/模型`，例如 `v_ab12cd34ef56/glm-4.6` |
| `x-agents-router-fallback` | 是否发生切换：`true` 表示首选失败后由其它目标服务；`false` 表示首选直接成功 |
| `x-agents-router-request-id` | 本机为这次请求生成的请求 ID（所有响应都带，含错误与提前拒绝） |

全部失败时：

| 响应头 | 含义 |
| --- | --- |
| `x-agents-router-attempts` | 尝试轨迹，分号分隔的 `厂商 id:失败类别`；探测窗口内直接回放时带 `(replay)` 后缀。失败类别：`credential`、`quota`、`model_unavailable`、`rate_limit`、`transient`、`region_blocked`、`request_fault`、`unknown` |

## 错误形状

**出口自身的错误**（401、403、404、405、413、415、400 非法 JSON）统一为：

```json
{ "error": { "message": "人类可读的说明", "type": "invalid_request_error", "code": "机器可读的错误码" } }
```

常见 `code`：`missing_access_key`、`invalid_access_key`、`forbidden_host`、`not_found`、`method_not_allowed`、`payload_too_large`、`unsupported_media_type`、`invalid_json`、`model_not_found`。

**上游全部失败**时，返回首选目标的失败状态码与错误体：

- 首选失败来自与客户端相同的协议时，错误体原样返回（例如 OpenAI 的 `{"error":{...}}`、Anthropic 的 `{"type":"error","error":{...}}`）；
- 跨协议时按客户端协议构造：Chat 与 Responses 为 `{"error":{"message":...,"type":"upstream_error","code":"<失败类别>"}}`，Messages 为 `{"type":"error","error":{"type":"api_error","code":"<失败类别>","message":...}}`。

**请求本身的问题**（上下文超长、内容被拒、取值不合法等，类别 `request_fault`）不切换、不冷却，直接把上游的错误返回给客户端。

**未知模型**返回 404，错误信息里写明请求的模型名。

## curl 示例

以下的 `AR_URL`、`AR_KEY`、`AR_MODEL`、`AR_STREAM_MODEL` 先按开头的方式设置好。示例里的 `-f` 让 HTTP 状态码 ≥ 400 时 curl 以非零码退出。

### 模型列表

```bash
curl -fsS "$AR_URL/v1/models" -H "Authorization: Bearer $AR_KEY"
```

每个条目同时带两种客户端需要的字段：`id`、`object: "model"`、`type: "model"`、`display_name`、`created`、`created_at`、`owned_by`，以及可选的 `context_window`、`max_output_tokens`、`tool_call`、`vision`、`reasoning`；顶层有 `object: "list"`、`data`、`has_more: false`、`first_id`、`last_id`。条目有两类：公开模型名（如 `gpt-5`），以及每个厂商的「厂商/模型」写法（如 `v_ab12cd34ef56/gpt-5`）。

### 查询单个模型

```bash
curl -fsS "$AR_URL/v1/models/$AR_MODEL" -H "Authorization: Bearer $AR_KEY"
```

### Chat Completions（非流式）

```bash
curl -fsS "$AR_URL/v1/chat/completions" -H "Authorization: Bearer $AR_KEY" -H "Content-Type: application/json" -d "{\"model\":\"$AR_MODEL\",\"messages\":[{\"role\":\"user\",\"content\":\"你好\"}]}"
```

也接受 `x-api-key` 鉴权头：

```bash
curl -fsS "$AR_URL/v1/chat/completions" -H "x-api-key: $AR_KEY" -H "Content-Type: application/json" -d "{\"model\":\"$AR_MODEL\",\"messages\":[{\"role\":\"user\",\"content\":\"你好\"}]}"
```

### Chat Completions（流式）

```bash
curl -fsSN "$AR_URL/v1/chat/completions" -H "Authorization: Bearer $AR_KEY" -H "Content-Type: application/json" -d "{\"model\":\"$AR_STREAM_MODEL\",\"stream\":true,\"messages\":[{\"role\":\"user\",\"content\":\"你好\"}]}"
```

流式响应是 `text/event-stream`：每个数据块是一帧 `chat.completion.chunk`，以 `data: [DONE]` 结束。提交之后如果上游长时间没有输出，出口会发送 `: keep-alive` 注释帧保活。

### Responses（非流式）

```bash
curl -fsS "$AR_URL/v1/responses" -H "Authorization: Bearer $AR_KEY" -H "Content-Type: application/json" -d "{\"model\":\"$AR_MODEL\",\"input\":\"你好\"}"
```

### Responses（流式）

```bash
curl -fsSN "$AR_URL/v1/responses" -H "Authorization: Bearer $AR_KEY" -H "Content-Type: application/json" -d "{\"model\":\"$AR_STREAM_MODEL\",\"input\":\"你好\",\"stream\":true}"
```

命名事件流，以 `event: response.created` 开始，以 `event: response.completed`（或 `response.incomplete`、`response.failed`）结束。

### Messages（非流式）

```bash
curl -fsS "$AR_URL/v1/messages" -H "x-api-key: $AR_KEY" -H "Content-Type: application/json" -H "anthropic-version: 2023-06-01" -d "{\"model\":\"$AR_MODEL\",\"max_tokens\":256,\"messages\":[{\"role\":\"user\",\"content\":\"你好\"}]}"
```

### Messages（流式）

```bash
curl -fsSN "$AR_URL/v1/messages" -H "x-api-key: $AR_KEY" -H "Content-Type: application/json" -H "anthropic-version: 2023-06-01" -d "{\"model\":\"$AR_STREAM_MODEL\",\"max_tokens\":256,\"stream\":true,\"messages\":[{\"role\":\"user\",\"content\":\"你好\"}]}"
```

事件序列以 `event: message_start` 开始、以 `event: message_stop` 结束。提交后长时间无输出时发送 `event: ping`。

### token 估算

```bash
curl -fsS "$AR_URL/v1/messages/count_tokens" -H "x-api-key: $AR_KEY" -H "Content-Type: application/json" -d "{\"model\":\"$AR_MODEL\",\"messages\":[{\"role\":\"user\",\"content\":\"你好\"}]}"
```

返回 `{"input_tokens": <正整数>}`；这是本地粗估（CJK 字按 1 token、其余字符按 4 字符 1 token、每条消息加固定开销），不会访问上游。

### 错误示例：没有携带密钥

```bash
# expect: 401
curl -sS -o /dev/null -w "%{http_code}" "$AR_URL/v1/models"
```

输出 `401`，错误体为 `{"error":{"message":"需要出口访问密钥：请在 Authorization: Bearer 或 x-api-key 中携带","type":"invalid_request_error","code":"missing_access_key"}}`。

## 接入方式提示

- **OpenAI SDK / Chat 客户端**：`base_url` 设为 `$AR_URL/v1`（或 `$AR_URL` 并请求 `/v1/...`），`api_key` 填出口访问密钥。
- **Anthropic SDK / Claude Code 类客户端**：`ANTHROPIC_BASE_URL` 设为 `$AR_URL`，`ANTHROPIC_AUTH_TOKEN`（或 `ANTHROPIC_API_KEY`）填出口访问密钥。
- **Codex 类 Responses 客户端**：`base_url` 设为 `$AR_URL/v1`，密钥填出口访问密钥。
- 模型名可以写公开名（同名模型自动在多个厂商间按优先级聚合与切换）、别名（路由页自定义），或「厂商 id/模型」精确指定某一家。
