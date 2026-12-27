# 厂商预置核对记录

预置数据在 [`crates/ar-core/presets.toml`](../crates/ar-core/presets.toml)，本文记录每个地址对照官方文档的核对结论（核对日期 2026-12-26）。

地址写法约定：预置里的 `base_url` 是用户会填写的原始写法；以 `#` 结尾表示原样使用（不追加 `/v1`），其余地址加载时规范化成以 `/v1` 结尾，再拼上协议相对路径（`chat/completions`、`responses`、`messages`）。表中"最终端点"是规范化后实际请求的地址。

## 汇总

| 预置 | 协议 | 预置里的地址 | 最终端点 |
| --- | --- | --- | --- |
| 智谱 `zhipu` | Chat Completions | `https://open.bigmodel.cn/api/paas/v4#` | `…/api/paas/v4/chat/completions` |
| | Messages | `https://open.bigmodel.cn/api/anthropic` | `…/api/anthropic/v1/messages` |
| Z.ai `zai` | Chat Completions | `https://api.z.ai/api/paas/v4#` | `…/api/paas/v4/chat/completions` |
| | Responses | `https://api.z.ai/api/v1` | `…/api/v1/responses` |
| | Messages | `https://api.z.ai/api/anthropic` | `…/api/anthropic/v1/messages` |
| DeepSeek `deepseek` | Chat Completions | `https://api.deepseek.com` | `…/v1/chat/completions` |
| | Messages | `https://api.deepseek.com/anthropic` | `…/anthropic/v1/messages` |
| Moonshot `moonshot` | Chat Completions | `https://api.moonshot.cn/v1` | `…/v1/chat/completions` |
| | Responses | `https://api.moonshot.cn/v1` | `…/v1/responses` |
| | Messages | `https://api.moonshot.cn/anthropic` | `…/anthropic/v1/messages` |
| 阿里云百炼 `bailian` | Chat Completions | `https://dashscope.aliyuncs.com/compatible-mode/v1` | `…/compatible-mode/v1/chat/completions` |
| | Messages | `https://dashscope.aliyuncs.com/apps/anthropic` | `…/apps/anthropic/v1/messages` |
| 火山方舟 `volcengine` | Chat Completions | `https://ark.cn-beijing.volces.com/api/v3#` | `…/api/v3/chat/completions` |
| | Responses | `https://ark.cn-beijing.volces.com/api/v3#` | `…/api/v3/responses` |
| | Messages | `https://ark.cn-beijing.volces.com/api/compatible` | `…/api/compatible/v1/messages` |
| MiniMax `minimax` | Chat Completions | `https://api.minimax.cn/v1` | `…/v1/chat/completions` |
| | Messages | `https://api.minimax.cn/anthropic` | `…/anthropic/v1/messages` |
| 阶跃星辰 `stepfun` | Chat Completions | `https://api.stepfun.com/v1` | `…/v1/chat/completions` |
| | Messages | `https://api.stepfun.com/step_plan` | `…/step_plan/v1/messages` |
| 百度千帆 `qianfan` | Chat Completions | `https://qianfan.baidubce.com/v2#` | `…/v2/chat/completions` |
| | Responses | `https://qianfan.baidubce.com/v2#` | `…/v2/responses` |
| | Messages | `https://qianfan.baidubce.com/anthropic` | `…/anthropic/v1/messages` |
| 硅基流动 `siliconflow` | Chat Completions | `https://api.siliconflow.cn/v1` | `…/v1/chat/completions` |
| | Messages | `https://api.siliconflow.cn` | `…/v1/messages` |
| OpenAI `openai` | Chat Completions | `https://api.openai.com/v1` | `…/v1/chat/completions` |
| | Responses | `https://api.openai.com/v1` | `…/v1/responses` |
| Anthropic `anthropic` | Messages | `https://api.anthropic.com` | `…/v1/messages` |
| Google Gemini `gemini` | Chat Completions | `https://generativelanguage.googleapis.com/v1beta/openai#` | `…/v1beta/openai/chat/completions` |
| xAI `xai` | Chat Completions | `https://api.x.ai/v1` | `…/v1/chat/completions` |
| | Responses | `https://api.x.ai/v1` | `…/v1/responses` |
| OpenRouter `openrouter` | Chat Completions | `https://openrouter.ai/api/v1` | `…/api/v1/chat/completions` |
| | Messages | `https://openrouter.ai/api` | `…/api/v1/messages` |

## 逐家结论与依据

### 智谱（`zhipu`）
- 官方文档：<https://docs.bigmodel.cn/cn/guide/develop/claude/introduction>（Claude API 兼容）、<https://docs.bigmodel.cn/cn/coding-plan/quick-start>
- 结论：Chat Completions 为 `https://open.bigmodel.cn/api/paas/v4/chat/completions`；Anthropic 兼容的 `ANTHROPIC_BASE_URL` 为 `https://open.bigmodel.cn/api/anthropic`（SDK 自动拼 `/v1/messages`）。
- 方言：`reasoning_style = "chat_thinking_object"`（`thinking: {"type": "enabled"}`）；`bearer_auth = true`（文档推荐 `ANTHROPIC_AUTH_TOKEN`）。

### Z.ai（`zai`）
- 官方文档：<https://docs.z.ai/devpack/tool/others>、<https://docs.z.ai/devpack/notice/api-key-management>
- 结论：按量 Chat Completions 为 `https://api.z.ai/api/paas/v4`；Responses 为 `https://api.z.ai/api/v1`；Anthropic Messages 为 `https://api.z.ai/api/anthropic`。Coding Plan 的 Chat 地址是 `/api/coding/paas/v4`，属套餐专用，预置不采用。
- 方言：同智谱。

### DeepSeek（`deepseek`）
- 官方文档：<https://api-docs.deepseek.com/zh-cn/guides/anthropic_api/>
- 结论：OpenAI 兼容基地址为 `https://api.deepseek.com`（也可 `/v1`，预置用规范化后的 `/v1`）；Anthropic 兼容 `ANTHROPIC_BASE_URL` 为 `https://api.deepseek.com/anthropic`。Anthropic 端点同时接受 `x-api-key` 与 `Authorization: Bearer`。
- 方言：`echo_reasoning_content = true`（思考模式多轮需要回传 `reasoning_content`）；`reasoning_style = "chat_thinking_object"`。

### Moonshot（`moonshot`）
- 官方文档：<https://platform.kimi.com/docs/api/overview>、<https://platform.kimi.com/docs/guide/claude-code-kimi>
- 结论：Chat Completions 为 `https://api.moonshot.cn/v1`；Responses 同为 `https://api.moonshot.cn/v1`（Codex 接入用）；Anthropic Messages 为 `https://api.moonshot.cn/anthropic`。国际站为 `api.moonshot.ai`，预置取国内站。
- 方言：`bearer_auth = true`（文档要求 `ANTHROPIC_AUTH_TOKEN`）。

### 阿里云百炼（`bailian`）
- 官方文档：<https://help.aliyun.com/zh/model-studio/base-url>
- 结论：OpenAI 兼容为 `https://dashscope.aliyuncs.com/compatible-mode/v1`；Anthropic 兼容当前文档为 `https://dashscope.aliyuncs.com/apps/anthropic`（旧地址 `/api/v2/apps/claude-code-proxy` 不再使用）。注意 Anthropic 兼容侧不提供 `/v1/models`，该端点的模型发现会失败，由 Chat 端点补上。
- 方言：`reasoning_style = "chat_enable_thinking"`（通义千问用 `enable_thinking` 开关）。

### 火山方舟（`volcengine`）
- 官方文档：<https://docs.volcengine.com/docs/ark/ai-tools-claude-code?lang=zh>、<https://docs.volcengine.com/docs/ark/coding-plan-personal-ai-claude-code?lang=zh>
- 结论：按量 Chat Completions 与 Responses 均为 `https://ark.cn-beijing.volces.com/api/v3`；Anthropic 兼容为 `https://ark.cn-beijing.volces.com/api/compatible`。Coding Plan 的专用地址（`/api/coding/…`）不写入预置，避免与按量混淆。
- 方言：`bearer_auth = true`（Anthropic 入口只认 `Authorization: Bearer`，`x-api-key` 会 401）。`/api/v3/models` 路由存在但字段未公开，模型发现按宽松解析处理。

### MiniMax（`minimax`）
- 官方文档：<https://platform.minimaxi.com/docs/token-plan/claude-code>、<https://platform.minimaxi.com/docs/api-reference/text-openai-api>
- 结论：国内站 OpenAI 兼容 `https://api.minimax.cn/v1`，Anthropic 兼容 `https://api.minimax.cn/anthropic`（国际站 `api.minimax.io`）。
- 方言：`bearer_auth = true`。

### 阶跃星辰（`stepfun`）
- 官方文档：<https://platform.stepfun.com/docs/zh/guides/developer/integrations/claude-code>、<https://platform.stepfun.com/docs/zh/step-plan/quick-start>
- 结论：Chat Completions（按量）`https://api.stepfun.com/v1`；Anthropic 兼容（Step Plan）`https://api.stepfun.com/step_plan`，SDK 自动拼 `/v1/messages`。
- 方言：`bearer_auth = true`。

### 百度千帆（`qianfan`）
- 官方文档：<https://cloud.baidu.com/doc/qianfan-api/s/Amwbl43sp>、<https://cloud.baidu.com/doc/qianfan/s/kmracfgi2>
- 结论：OpenAI 兼容（含 Responses）`https://qianfan.baidubce.com/v2`，模型列表 `…/v2/models`；Anthropic 兼容 `https://qianfan.baidubce.com/anthropic`。套餐专属地址（`/v2/tokenplan/…`、`/anthropic/tokenplan/…`）不写入预置。

### 硅基流动（`siliconflow`）
- 官方文档：<https://docs.siliconflow.cn/cn/usercases/use-siliconcloud-in-ClaudeCode>
- 结论：OpenAI 兼容 `https://api.siliconflow.cn/v1`；Anthropic 兼容的 `ANTHROPIC_BASE_URL` 为根地址 `https://api.siliconflow.cn/`（SDK 自动拼 `/v1/messages`，规范化后即 `…/v1`）。
- 方言：`bearer_auth = true`。

### OpenAI（`openai`）
- 官方文档：<https://platform.openai.com/docs/api-reference>
- 结论：Chat Completions 与 Responses 共用 `https://api.openai.com/v1`。不提供 Messages 端点（跨协议请求由本工具转换）。

### Anthropic（`anthropic`）
- 官方文档：<https://docs.anthropic.com/en/api/messages>
- 结论：Messages 基地址 `https://api.anthropic.com`（规范化后 `/v1`）。不提供 OpenAI 协议端点。

### Google Gemini（`gemini`）
- 官方文档：<https://ai.google.dev/gemini-api/docs/openai>
- 结论：OpenAI 兼容基地址 `https://generativelanguage.googleapis.com/v1beta/openai/`（按 `#` 原样使用，去掉末尾斜杠）。不提供 Responses / Messages 兼容端点。

### xAI（`xai`）
- 官方文档：<https://docs.x.ai/>
- 结论：基地址 `https://api.x.ai/v1`；Responses 是官方推荐入口（`…/v1/responses`），Chat Completions（`…/v1/chat/completions`）为兼容保留。官方文档已把 Anthropic SDK 兼容标为弃用，因此预置不含 Messages 端点。

### OpenRouter（`openrouter`）
- 官方文档：<https://openrouter.ai/docs/cookbook/coding-agents/claude-code-integration>、<https://openrouter.ai/docs/api/api-reference/anthropic-messages/create-a-message>
- 结论：OpenAI 兼容 `https://openrouter.ai/api/v1`；Anthropic 兼容的 `ANTHROPIC_BASE_URL` 是 `https://openrouter.ai/api`（`/api` + `/v1/messages`，规范化后 `…/api/v1` 再拼 `/messages`）。鉴权用 Bearer。
- 方言：`reasoning_style = "chat_reasoning_object"`（`reasoning.effort`）；`bearer_auth = true`。

## 需要留意的点

- 各家的"套餐专用地址"（Coding Plan、Token Plan 等）与按量地址不同，且额度互不通用；预置一律取通用按量地址，用户需要套餐地址时可自行创建自定义厂商。
- 地域差异：百炼、MiniMax、Moonshot 有国际站域名；预置取国内站，海外用户需自行改用国际站地址。
- 兼容端点的模型列表接口不一定存在（例如百炼的 Anthropic 兼容侧、千帆套餐地址）；发现失败不影响其他端点。
- 核对依据来自 2026-12-26 的公开文档与搜索摘要；厂商调整地址时以官方文档为准并更新本文件。
