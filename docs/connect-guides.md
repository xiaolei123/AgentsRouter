# 客户端接入指引（ZCode / Codex / Claude Code / 通用 OpenAI 兼容）

把下面的地址、密钥和模型名填进你的客户端即可，客户端不需要知道背后用了哪家厂商。

- 默认地址：`http://127.0.0.1:7788`（端口以应用「接入」页显示为准；修改端口后应用内指引会自动更新）
- 出口访问密钥：在应用「接入」页复制（`sk-ar-` 开头）；如果关闭了「要求访问密钥」，客户端密钥栏可以填任意非空内容
- 可用模型名：以应用「接入」页「可用模型名」列表为准（公开模型名与别名）
- 本文与应用内「接入」页展示的指引内容一致（应用内文案由 `src/lib/guides.ts` 生成并做快照测试）

下文用 `http://127.0.0.1:7788` 与 `sk-ar-你的出口访问密钥` 作占位，请替换成你的实际值。

---

## Codex

- 协议：**Responses**
- 接口地址：`http://127.0.0.1:7788/v1`
- 密钥填法：出口访问密钥，通过环境变量 `AGENTS_ROUTER_API_KEY` 提供

1. 编辑 `~/.codex/config.toml`（Windows 为 `%USERPROFILE%\.codex\config.toml`），加入或修改：

   ```toml
   model = "你的模型名"
   model_provider = "agentsrouter"

   [model_providers.agentsrouter]
   name = "AgentsRouter"
   base_url = "http://127.0.0.1:7788/v1"
   env_key = "AGENTS_ROUTER_API_KEY"
   wire_api = "responses"
   ```

2. 设置密钥环境变量：

   ```powershell
   # PowerShell
   $env:AGENTS_ROUTER_API_KEY = "sk-ar-你的出口访问密钥"
   # 永久生效（新开终端后）
   setx AGENTS_ROUTER_API_KEY "sk-ar-你的出口访问密钥"
   ```

3. 重启 Codex，模型选择列表中的公开模型名都可以直接使用。

注意：不要把其他厂商的密钥填进 Codex；切换厂商由出口在后台自动完成。

---

## Claude Code

- 协议：**Anthropic Messages**
- 接口地址：`http://127.0.0.1:7788`（通过 `ANTHROPIC_BASE_URL` 设置，**不要带 `/v1`**）
- 密钥填法：出口访问密钥，通过 `ANTHROPIC_AUTH_TOKEN` 提供

1. 在启动 Claude Code 的终端里设置环境变量：

   ```powershell
   # PowerShell
   $env:ANTHROPIC_BASE_URL = "http://127.0.0.1:7788"
   $env:ANTHROPIC_AUTH_TOKEN = "sk-ar-你的出口访问密钥"

   # macOS / Linux
   export ANTHROPIC_BASE_URL="http://127.0.0.1:7788"
   export ANTHROPIC_AUTH_TOKEN="sk-ar-你的出口访问密钥"
   ```

2. （可选）指定模型：把 `ANTHROPIC_MODEL` 设为列表中的公开模型名，也可以启动后在 Claude Code 里用 `/model` 选择：

   ```powershell
   $env:ANTHROPIC_MODEL = "你的模型名"
   ```

3. 运行 `claude`，发送一条消息确认可以收到回复；用 `/status` 可以核对当前的接口地址。

注意：如果终端里同时设置了 `ANTHROPIC_API_KEY`，请先取消它，避免和 `ANTHROPIC_AUTH_TOKEN` 冲突。

---

## ZCode

- 协议：**Anthropic Messages**（自定义供应商类型）
- 接口地址：`http://127.0.0.1:7788`
- 密钥填法：出口访问密钥，填在自定义供应商的 API Key

1. 在 ZCode 中打开供应商/模型设置，新增一个自定义供应商，类型选择 **Anthropic Messages**。

2. 填写地址与密钥：

   ```text
   名称：AgentsRouter
   协议：Anthropic Messages
   接口地址：http://127.0.0.1:7788
   API Key：sk-ar-你的出口访问密钥
   ```

3. 添加模型：把公开模型名加入该供应商的模型列表（见应用「接入」页「可用模型名」）。

4. 保存供应商并切换为当前使用，新建对话发送一条消息确认收到回复。

注意：如果只用 OpenAI 兼容方式接入，也可以在 ZCode 里选 Chat Completions 类型，接口地址填 `http://127.0.0.1:7788/v1`；协议选 Responses 时也填同一基地址。

验证记录：2026-12-26 在 ZCode 4.2.1 上按本步骤接入通过（Anthropic Messages / `/v1/messages`，用户实测，见 [acceptance.md](acceptance.md)）。

---

## 通用 OpenAI 兼容客户端

- 协议：**Chat Completions**
- 接口地址：`http://127.0.0.1:7788/v1`
- 密钥填法：出口访问密钥，填在 API Key

1. 在客户端的模型供应商设置中新增 OpenAI 兼容供应商：

   ```text
   提供商类型：OpenAI 兼容 / Chat Completions
   API Base（Base URL）：http://127.0.0.1:7788/v1
   API Key：sk-ar-你的出口访问密钥
   ```

2. 模型名填公开模型名（见应用「接入」页「可用模型名」），不要填上游厂商的原始模型名。

3. 保存后发送一条消息确认收到回复。若客户端支持 Responses 协议，也可以把 Base URL 填同一地址使用 `/responses`。

注意：任何遵循 OpenAI Chat Completions 协议的客户端都可以这样接入，无需针对不同厂商分别配置。

---

## 关闭「要求访问密钥」后

如果在应用「设置」页关闭了「要求访问密钥」，以上四份指引中的密钥填法都变为：**可填任意非空内容**。此时应用「接入」页会显示「已关闭密钥校验」提示，并在每份指引的密钥一栏说明可填任意非空字符串。
