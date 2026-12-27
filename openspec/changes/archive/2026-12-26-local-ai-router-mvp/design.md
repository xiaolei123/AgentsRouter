# Design: local-ai-router-mvp

## Context

全新仓库，目前只有 `openspec/`。动机与范围见 proposal.md，这里只列约束出发点的事实。

- **技术栈已定**：Rust 核心 + Tauri 2 桌面外壳 + Web 前端。本机工具链为 Rust 1.95、Node 24、npm（没有装 pnpm），前端工程按 npm 管理。
- **平台**：Windows 优先，代码保留跨平台能力。
- **规模假设**：单用户桌面负载，并发请求数在几十以内。不按服务器网关的并发目标设计。
- **竞品结论**：下面是调研过的主要方案与本设计的关系。它们的具体行为见会话记录，这里只保留影响决策的部分。

| 项目 | 形态 | 路由单位 | 失败处理 | 代理粒度 | 协议转换方式 | 本设计借鉴了什么 |
|---|---|---|---|---|---|---|
| cc-switch | Tauri 桌面 | 每个工具一条厂商队列，切换后停留 | 熔断器加同厂商整流重试 | 全局 | 两两转换，约 2.4 万行 | 提交边界的判定、整流器、桌面外壳的技术选型 |
| uni-api | Rust 网关 | 公开模型名聚合同名渠道 | 按失败证据决定冷却范围 | 每渠道 | JSON 两两转换 | 同名自动聚合、按失败范围冷却、永不拒绝加探测 |
| LiteLLM | 服务端网关 | 模型组别名加回退链 | 比例或计数冷却 | 进程级 | 以 Chat 形状为统一表示 | 唯一目标不冷却、全部不健康时放行、按错误类型配置策略 |
| new-api | 服务端网关 | 模型名聚合多渠道 | 优先级分档重试加自动禁用 | 每渠道 | 两两转换，带质量标注 | 会话粘性、按渠道类型拉模型、每渠道代理 |
| claude-code-router | 桌面加网关 | `供应商/模型` 加回退链 | 按模式决定触发码 | — | — | 指定厂商的写法、回退响应头、推理状态的会话标识 |
| Bifrost | Go 网关 | 请求内回退链 | 按失败类别细分 | 每厂商 | — | 失败类别的划分与识别方式 |
| cherry-studio | Electron 客户端 | — | 三级重试 | 全局 | 委托 AI SDK | 厂商预置的结构、按协议的模型拉取策略、宽松解析 |
| gpt-load | Go 网关 | — | 凭据级和模型级冷却 | 每组 | — | 冷却范围的粒度 |
| rust-genai | Rust 客户端库 | — | — | — | 类型化统一表示 | 统一类型的形状 |

共同缺口：没有一个项目同时具备三协议进出、每厂商代理和桌面形态；cc-switch、LiteLLM、cherry-studio 的代理都是全局的。

## Goals / Non-Goals

**Goals:**

- 核心逻辑放在不依赖 Tauri 的库 crate 里，可以脱离界面做端到端的自动化测试。
- 任何跨协议转换最多经过"入口适配 → 统一表示 → 出口适配"各一次；同协议一律透传。
- 失败处理由一张可数据的分类表驱动。新增一家厂商的差异只改预置和分类规则，不改主流程。
- 三个协议的客户端在第一版范围内无感：响应形状、流事件、结束原因、用量都符合各自的官方协议。

**Non-Goals:**

- 不支持 Chat Completions、Responses、Messages 之外的协议（含 Gemini 原生）。
- 统一表示只覆盖第一版范围，加一个透传口袋；不追求表达三种协议的全部字段。
- 不做按上下文窗口大小选择兜底、按价格或延迟智能选路。
- 健康状态与会话粘性只存在内存里，重启即清空。

## Decisions

### D1. 工作区划分：核心库、桌面外壳、前端三部分

```
AgentsRouter/
  Cargo.toml                 workspace
  crates/ar-core/            库 crate：协议、路由、厂商、发现、存储、服务。不依赖 Tauri
  src-tauri/                 Tauri 应用 crate，只做外壳与命令转发
  src/                       React + TypeScript 前端
  data/                      内置模型资料快照（models.dev 的裁剪版）
  scripts/                   开发与校验脚本
```

- **选择**：核心是独立 crate，而不是把逻辑写进 Tauri 应用的 `lib.rs`。
- **理由**：Tauri 依赖编译慢且需要图形环境；独立后可以对核心跑 `cargo test` 完成全部协议与故障转移的验证。
- **备选**：单 crate（被否：测试和复用都被 Tauri 绑住）；把核心放到另一个仓库（被否：现阶段过早）。

### D2. 自运行时：核心拥有一个专用的 tokio 运行时

- **选择**：`RouterService` 在一个专用线程上创建多线程 tokio 运行时，axum 服务和所有上游请求都在这个运行时上跑。Tauri 命令通过 channel 与它通信。
- **理由**：生命周期由核心自己控制，测试里不需要 Tauri 就能起停服务；SQLite 的阻塞写入也可以放在这个运行时的阻塞线程池里，不碰 Tauri 的运行时。
- **备选**：复用 `tauri::async_runtime`（被否：核心对 Tauri 产生依赖，测试需要模拟它）。

### D3. 统一表示加逐协议适配器，不做两两转换

- **选择**：定义一套类型化的统一表示（下称 IR）。每种协议各有一个入口适配器（协议 → IR）和一个出口适配器（IR → 协议），流式方向同理。共 3 个入口加 3 个出口。
- **理由**：两两转换的代价在调研里非常明显——cc-switch 围绕 4 种协议写了 6 组两两转换模块，每组都含请求、响应和流式三部分，`transform_codex_anthropic` 是 `transform_responses` 的镜像复制；CLIProxyAPI 的转换器约 100 个源文件，而且至今没有"Messages 进、Responses 出"。LiteLLM 以 Chat 为中枢，代价是 Responses 与 Anthropic 的原生特性要走两跳，思考签名只能靠塞进 `encrypted_content` 补救。
- **备选**：以 Chat Completions 形状作统一表示（被否：它没有内容块、没有推理项，是最贫乏的一种，以它为中枢等于让另外两种协议迁就它）。

IR 的形状以 Anthropic 的"内容块"模型为基础，因为它是三者中表达力最强的。要点：

```rust
pub struct ChatRequest {
    pub model: String,
    pub instructions: Option<String>,          // system / developer / instructions 合并
    pub items: Vec<InputItem>,                 // 有序的对话项
    pub tools: Vec<ToolDef>,
    pub tool_choice: ToolChoice,
    pub output: OutputParams,                  // max_tokens、stop、采样参数、text.format
    pub reasoning: Option<ReasoningParams>,    // effort / budget / 开关
    pub stream: bool,
}

pub enum InputItem {
    Message { role: Role, content: Vec<ContentBlock> },
    FunctionCall { call_id: String, name: String, arguments: String },      // arguments 保留原始 JSON 文本
    FunctionCallResult { call_id: String, output: Vec<ContentBlock>, is_error: bool },
    Reasoning { summary: Vec<String>, opaque: Option<OpaqueState> },
}

pub enum ContentBlock {
    Text(String),
    Image { media_type: String, source: ImageSource },
    Thinking { text: String, signature: Option<OpaqueState> },
    RedactedThinking { data: OpaqueState },
    Refusal(String),
}

pub enum StreamEvent {
    Started { id: String },
    TextDelta(String),
    ReasoningDelta(String),
    OpaqueState(OpaqueState),
    ToolCallStarted { index: u32, call_id: String, name: String },
    ToolCallDelta { index: u32, arguments_delta: String },
    ToolCallFinished { index: u32 },
    Usage(Usage),
    Finished { reason: StopReason },
    Ping,
}
```

- `OpaqueState` 是厂商签发、原样保存的不透明数据（加密推理内容、思考签名、redacted 块），详见 D8。
- IR 只在入口协议与出口协议不同时使用。同协议走 D4 的透传。
- rust-genai 的 `ContentPart`、`StopReason` 和 7 种流事件证明了这种规模的类型足够覆盖多家厂商；本项目在其上补了 `FunctionCallResult`、`Reasoning.opaque` 和工具调用的流式分片。

### D4. 同协议透传：只做定点编辑，不解析再序列化

- **选择**：入口协议与厂商端点协议相同时，请求体保持原始 JSON，只做三类定点编辑：把 `model` 换成上游模型名；按 D9 的规则做清理；按厂商预置做方言调整。响应同理，只在透传的字节流上改写 `model` 字段并做密钥脱敏。
- **理由**：Codex、Claude Code 这类客户端会发送大量路由器不认识或不需要理解的字段（`store`、`include`、`text.verbosity`、内置工具、`cache_control`）。解析再序列化要么丢字段，要么要求 IR 表达一切。透传把这些风险降到零。
- **备选**：全部经过 IR 再渲染（被否：同厂商同协议本不该有任何损失）。

### D5. 路由解析：名字到有序目标

解析按下面的顺序，命中即止：

```
resolve(public_name, ingress_protocol):
  1. 别名表里有 public_name            -> 别名定义的有序目标
  2. "<vendor_id>/<model_id>"，首段是已配置厂商 -> 该厂商的目标（固定为这一家）
  3. 自动聚合：所有已启用厂商端点中列有该模型的，按厂商优先级排序，去掉该模型被排除的厂商
  4. 都没有                              -> 未知模型（触发一次节流后的列表刷新，再判定）
```

每个候选的"厂商 + 模型"再落到具体端点，端点选择顺序是：与入口协议相同的端点优先，其余按 Messages、Responses、Chat Completions 的顺序。

- **名字冲突规则**：上游模型名本身含 `/` 且首段等于某个已配置厂商的标识时（例如 `anthropic/claude-x` 与名为 `anthropic` 的厂商），该模型不进入公开模型列表，只能通过 `所属厂商/完整模型名` 访问。这保证指定厂商的写法永远无歧义。
- **`/v1/models` 的生成**：公开模型名去重后每项一条，外加每个"厂商端点 + 模型"一条。两种客户端格式需要的字段取并集。
- **备选**：只做用户手排的路由（被否：接入厂商后还要逐个配置才能受益，与"大众用户"的假设不符）；只做自动聚合（被否：无法表达"用 `coding` 时先试 B"）。

### D6. 尝试循环与提交边界

```
handle(request):
  targets     = resolve(model, ingress)                    // 有序
  targets     = affinity.reorder(session_key, targets)      // 粘住的厂商提前，见 D10
  targets     = health.admit(targets)                       // 跳过冷却中的；全冷时按探测规则放行
  attempts    = targets[..max_attempts]                     // 默认 4

  for t in attempts:
      upstream_request = passthrough_edits(...) 或 egress.render(ir, t)
      outcome = send_and_prime(t, upstream_request)         // 见下
      match outcome:
          Committed(stream) -> health.success(t); affinity.bind(session, t); return respond(stream)
          Failed(err)      -> health.record(t, class(err))
                              if class 是"请求本身的问题": return error(err)   // 不切换
                              if class 是"取消":           return
                              if 可参数修正且未修正过:     对同一目标重试一次
                              记下首选目标的错误，继续下一个
  return error(首选目标的错误, attempts 响应头)
```

`send_and_prime` 的规则：

- **非流式**：把完整响应体读入内存。读超时或连接中断都算这次尝试失败，回到循环。
- **流式**：读取上游事件并缓冲，直到出现第一个"有效内容"事件（文本、推理、工具调用、拒绝、完成）。只有生命周期事件时继续等。缓冲超过 256 KiB 时立即提交。
- **提交前不写任何字节**：所以提交前的失败对客户端不可见，可以换目标。提交后不再切换，之后的失败或超时按客户端协议写成流内错误事件。
- **提交后发 SSE 注释心跳**：防止客户端因长时间无输出而自行断开。
- **2xx 里的错误**：三种协议都可能在 200 里报错（Anthropic 的 `event: error`、Responses 的 `response.failed` 或 `status: failed`、Chat 的 200 加错误体），在 prime 阶段识别并转为失败。

**为什么选"首个有效内容"而不是"首个数据块"**：cc-switch 与 Bifrost 都是这么做的；Azure 的流会在报错前先吐一段启动元数据，按数据块提交会让这些错误逃过切换。**为什么不采用 uni-api 的"推理内容也压着"**：那样首字可见延迟会明显变长，第一版不值得。

- **备选**：提交后允许换厂商重发整个请求（被否：客户端已经收到一半内容，重发会造成重复输出）。
- **尝试上限**：默认 4 个目标，避免一个聚合了很多厂商的模型在全部不可用时把 15 个超时串起来。

### D7. 失败分类：以错误体为主的数据驱动规则表

分类器的输入是 `(HTTP 状态, 结构化的 error.code / error.type, 消息文本, 响应体形态)`。规则写在一张表里，按固定顺序求值，首个命中生效：

| 顺序 | 类别 | 主要识别依据（节选） | 切换 | 冷却范围 | 冷却时长 |
|---|---|---|---|---|---|
| 1 | 凭据失效 | 401；`invalid_api_key`、`authentication_error`、`API key not valid`、`API key expired`、裸 403 | 立即 | 该厂商 | 30 分钟 |
| 2 | 额度耗尽 | 402；`insufficient_quota`、`INSUFFICIENT_BALANCE`、`credit balance is too low`、余额不足、欠费 | 立即 | 该厂商 | 30 分钟 |
| 3 | 模型不可用 | `model_not_found`、`DeploymentNotFound`、`unknown_model`、模型不存在 | 是 | 该厂商端点上的该模型 | 10 分钟 |
| 4 | 地区受限 | `unsupported_country_region_territory`、`User location is not supported` | 是 | 该厂商端点 | 60 秒 |
| 5 | 限流 | 其余 429 | 是 | 该厂商端点 | 取 `Retry-After`，上限 10 分钟；没有则 60 秒 |
| 6 | 请求本身的问题 | 其余 400/413/415/422：上下文超长、参数被拒、内容策略违规、JSON 非法 | 否 | 不冷却 | — |
| 7 | 瞬时故障 | 5xx、各类超时、连接失败、`overloaded_error` | 是 | 该厂商端点 | 20 秒，另有熔断 |
| 8 | 未识别 | 以上都不命中的 4xx，常见于 HTML 响应 | 是 | 该厂商端点 | 20 秒 |

- **为什么错误体优先**：同一种事实在不同厂商的状态码不同。Gemini 用 400 表示密钥无效，Anthropic 用 400 表示余额不足，OpenAI 用 429 表示额度耗尽。只看状态码会把"没钱了"误判成"限流"。
- **为什么是数据表而不是代码分支**：各家的错误文本会变，集中成表便于对照日志增补，也便于为某家厂商追加专用规则。
- **备选**：只按状态码（被否，理由同上）；每家厂商一个分类插件（被否：第一版厂商数量下过度设计）。

### D8. 不透明推理状态的携带与清理

多轮工具调用是最容易出问题的路径，因为两家最讲究的上游都要求回放上一轮的推理状态：

- OpenAI Responses 在 `store: false` 时要求把上一轮的 reasoning 项（含 `encrypted_content`）原样回放，否则返回 400。
- Anthropic 在开启思考时要求续接的那一轮助手消息以带签名的思考块开头，否则返回 400。

当客户端协议与厂商协议不同，客户端回放的历史是另一种形状。处理办法是**把厂商签发的原始状态装进一个带版本号和厂商标识的信封，放进客户端会原样回传的字段里**：

| 方向 | 放在哪里 | 回放时 |
|---|---|---|
| Messages 上游 → Responses 客户端 | reasoning 项的 `encrypted_content` | 信封里的厂商等于当前目标则还原成思考块，否则丢弃 |
| Responses 上游 → Messages 客户端 | 思考块的 `signature` | 信封里的厂商等于当前目标则还原成 reasoning 项，否则丢弃 |

信封格式为 `ar1.` 加 base64url 编码的 JSON（版本、厂商标识、原始状态）。不以 `ar1.` 开头的内容视为别家签发，一律不转发。发往 Chat Completions 上游时不透明状态一律丢弃，因为该协议没有位置存放。

两条配套规则：

- **续接但缺少有效思考块**：目标是 Messages 协议、请求要求开启思考，而要续接的助手工具调用消息里没有本厂商的思考块时，本次请求不发送 `thinking`。这是 cc-switch 验证过的兼容做法。
- **多轮工具循环不完整时**（有工具结果但没有对应的工具调用，或反之），把不完整的部分去掉再发。

- **备选**：一律丢弃（被否：开启推理的多轮工具调用会直接失败）；在路由器里保存会话状态供还原（被否：引入服务端状态，且客户端历史才是事实来源）。

### D9. 参数适配：被动修正加记忆

- 上游返回 400/422 且错误明确拒绝某个**可选**参数（`error.param` 指向它，或消息含 `unsupported parameter`、`unknown parameter`、`not supported` 等）时，去掉该参数对同一目标重试一次。取值不合法（`invalid_value`、`must be`）不属于此类。
- 被拒的"厂商 + 模型 + 参数"记入进程内缓存，本次运行期间不再发送，避免每次多一个往返。
- 可选参数白名单：`temperature`、`top_p`、`top_k`、`seed`、`stop`、`parallel_tool_calls`、`stream_options`、推理相关参数、结构化输出、`metadata`、`service_tier`、`prediction`、`logprobs`。
- 厂商预置里的方言开关负责主动调整，例如推理参数的写法、是否接受 `developer` 角色、是否接受 `stream_options`。

### D10. 会话粘性：只调整顺序，不改变集合

- **会话标识的提取顺序**：请求头 `x-claude-code-session-id`、`x-claude-session-id`、`session_id`、`x-session-id`；请求体的 `prompt_cache_key`、`metadata.user_id`；都没有时取"系统提示 + 前两条用户消息文本"的哈希。
- **存储**：进程内 LRU，上限 1 万条，1 小时无请求过期。值是上一次成功服务该会话的目标。
- **行为**：目标在本次路由结果里且健康时排到首位；失败则按正常规则切换，成功后改绑。粘性从不阻止切换。
- **理由**：同厂商续接能命中厂商侧的提示词缓存，并让 D8 的信封能被还原。new-api 默认开启同类机制（TTL 3600 秒），LiteLLM 与 Bifrost 也有。
- **备选**：像 cc-switch 那样切换后全局停在备用厂商（被否：用户会不知情地一直用备用模型；粘性按会话粒度即可）。

### D11. 厂商预置：差异的唯一入口

预置是编译进核心的一份数据，每条包含：

```toml
id = "zhipu"
name = "智谱"
models_dev_provider = "zhipuai"        # 在 models.dev 中对应的 provider id
[[endpoints]]
protocol = "chat_completions"
base_url = "https://open.bigmodel.cn/api/paas/v4"
[[endpoints]]
protocol = "anthropic_messages"
base_url = "https://open.bigmodel.cn/api/anthropic"
[quirks]
reasoning_style = "zhipu_thinking"     # 推理控制在该厂商的写法
developer_role = false                 # 是否接受 developer 角色
stream_options = true
extra_headers = {}
```

- 一个厂商是"一组按协议分开的端点"，而不是一个类型字段。智谱、DeepSeek、通义、豆包等都同时提供两三种协议，各协议地址不同。
- **地址规范化**：路径为空时自动补 `/v1`；已以 `/v1` 结尾则不重复；以 `#` 结尾表示原样使用。三种做法与 cherry-studio 一致。
- **同一预置可建多个实例**，实例的 id 独立生成，配置与健康状态互不影响。
- **第一版预置清单**在实现时逐一对照各家官方文档核对地址，不凭记忆填写。
- **备选**：只提供"自定义 OpenAI 兼容 / Anthropic 兼容"三种通用类型（被否：与"大众用户"的假设不符，用户不该去查地址）。

### D12. 每厂商一个 HTTP 客户端

- 每个厂商实例持有独立的 `reqwest::Client`，构建时写入该厂商的代理、连接超时、TLS 配置。代理或地址变更时重建该客户端，其余厂商不受影响。
- **代理三种模式**：
  - 直连：显式 `no_proxy()`。
  - 自定义：`Proxy::all(url)`，支持 http、https、socks5、socks5h 与用户名密码。
  - 跟随系统（默认）：Windows 上读取注册表的 `Internet Settings`（`ProxyEnable`、`ProxyServer`、`ProxyOverride`）；macOS 与 Linux 读取各自的系统代理设置。只配置了 PAC 自动脚本时无法求值，退回直连并在界面提示用户手动填写代理。
- 回环地址永不走代理。
- **超时三层**：首字节（默认 90 秒）、空闲（默认 300 秒，只对流式有意义）、总超时（默认不限）。连接超时固定 10 秒。首字节超时从发出请求起算，到收到上游第一段数据为止。
- **为什么默认跟随系统**：国内用户通常已在系统层面配置代理；默认直连会让需要代理的厂商全部不通，而让用户逐个厂商配置又违背"装上就能用"。
- **备选**：全局代理（被否：这正是调研中三个产品的缺口）；默认直连（被否，理由同上）。

### D13. 本地出口服务

- **框架**：axum 0.8 运行在 D2 的运行时上。SSE 响应手动构造字节流并逐事件 flush。
- **监听**：默认 `127.0.0.1:7788`。选这个端口是为了避开 8080、3000、8000、11434、15721 等常见占用；可配置。
- **端口冲突**：绑定失败即返回错误，由界面展示。不自动换端口，因为客户端记住了地址。
- **路径规范化**：一个中间件把以 `/v1/<端点名>` 结尾的路径、`/<端点名>`、`/v1/<端点名>` 都归一到内部路由。
- **访问密钥**：首次运行生成 `sk-ar-` 前缀的随机密钥，常量时间比较。同时接受 `Authorization: Bearer` 与 `x-api-key`。
- **三层本地防护**：访问密钥默认开启；Host 头必须是本机地址（防 DNS 重绑定）；生成端点只收 `application/json`（浏览器跨源的简单请求无法伪造这个 Content-Type，必然触发预检）。三者叠加后，恶意网页无法驱动本机的出口。
- **CORS**：允许任意来源。有了默认开启的访问密钥，允许任意来源是安全的，同时让浏览器内的客户端可用。
- **客户端断连**：连接断开时 hyper 会丢弃处理器 future，上游请求随之被取消。用 Drop 守卫把结果标为"取消"，跳过健康记录。
- **配置热更新**：配置以不可变快照保存，修改后整体替换。除监听地址与端口外，所有设置对新请求立即生效。

### D14. 存储

- SQLite，`rusqlite` 开启 `bundled`，WAL 模式。文件位于系统应用数据目录。连接由一个互斥锁保护，单写多读。
- **表**：`vendors`、`vendor_endpoints`、`models`、`discovery_state`、`model_overrides`、`aliases`、`request_logs`、`settings`。
- **迁移**：`PRAGMA user_version` 记录版本号，迁移代码内置，启动时逐级升级。版本比程序新时拒绝启动并提示升级程序。
- **请求日志**：热路径只把记录放进有界 channel，由后台任务批量落库，日志写入不阻塞响应。
- **不持久化的状态**：健康状态、熔断计数、会话粘性、被拒参数缓存。重启后一切恢复干净，符合直觉，也避免过期状态带来的诡异行为。

### D15. 模型发现与能力资料

- **按端点协议选择拉取策略**：Chat Completions 与 Responses 用 `GET {地址}/models` 加 Bearer；Messages 用 `GET {地址}/models?limit=1000` 加 `x-api-key` 与 `anthropic-version`，按 `last_id` 翻页。预置可以覆盖路径与请求头。
- **解析**：每种响应用宽松 schema，逐条解析，坏条目跳过并计数。按 id 关键字标记非对话类模型并默认隐藏。
- **触发时机与节流**：保存厂商后立即拉取；启动时超过 24 小时的在后台错峰刷新；未知模型请求触发同步刷新，至多等 5 秒；失败后 5 分钟内不自动重试。手动刷新不受节流。
- **能力资料**：`data/models-dev.json` 是 models.dev 的裁剪快照，只保留上下文窗口、最大输出、能力标记、价格。匹配顺序：先找预置声明的 `models_dev_provider` 下的同名模型，找不到再跨厂商取并集（窗口取最大）。用户手填的值优先级最高。
- **资料更新**：界面提供手动更新，从 models.dev 下载后用同一套裁剪逻辑替换本地副本。离线时一切照常。

### D16. 桌面外壳与前端

- **Tauri 2 插件**：`single-instance`、`autostart`（默认关）。托盘用 `tray-icon` 特性。自动更新与签名不在第一版。
- **生命周期**：启动即起服务；关窗口隐藏到托盘；托盘退出时停服务。服务启动失败时窗口照常打开并引导处理。
- **不改任何客户端配置**：第一版只展示可复制的信息与步骤。这避开了 cc-switch 为改写配置文件而做的备份、还原、并发写入保护等大量工作，也符合"最小侵入"。
- **前端**：React、TypeScript、Vite、Tailwind，组件基于 Radix 原语，表单用 react-hook-form 加 zod，服务端数据用 TanStack Query。文案集中在一个字典里，为多语言预留。
- **页面**：厂商、模型、路由、日志、接入、设置。
- **前后端通信**：Tauri 命令负责读写；状态变化通过事件推送（`server-status-changed`、`vendor-health-changed`、`request-log-appended`、`model-discovery-progress`）。

### D17. 可观测与脱敏

- **运行日志**：`tracing` 写滚动文件，按级别过滤。
- **请求日志**：每次请求一行，尝试轨迹、转换损失、用量以 JSON 列保存。保留 7 天或 5000 条。
- **当日用量**：数据量很小，直接对请求日志做 SQL 聚合，不单独维护汇总表。
- **脱敏**：一个统一的清洗函数，替换所有已配置的厂商密钥与出口访问密钥为 `sk-***` 形式，并截断到 500 字符。发往客户端的错误体、写日志的错误信息、运行日志三处都经过它。

## Risks / Trade-offs

- **[协议细节差异导致某个客户端报错]** → 每种协议建立来自真实客户端的请求与流样例作为测试夹具；同协议一律透传把风险限制在跨协议路径；每个首批客户端在真实版本上验收。
- **[D8 依赖客户端原样回传不透明字段]** → Claude Code 与 Codex 的行为需在实现时验证；验证不通过时退化为丢弃，最坏情况是该组合下关闭推理。
- **[Windows 系统代理读取复杂，PAC 无法求值]** → 注册表方式覆盖绝大多数情况；PAC 场景明确提示手动填写代理。
- **[失败分类依赖厂商的错误文本，会随时间漂移]** → 规则表可数据化增补；"未识别"类别兜底并保证仍然切换；日志可见类别，便于发现问题。
- **[同名自动聚合把"同名不同物"的模型聚在一起]** → 用户可按模型排除厂商；响应头与日志披露实际上游。
- **[明文密钥]** → 界面明确告知；数据目录属于当前用户；系统钥匙串列为后续加固。
- **[冷却让用户以为厂商坏了]** → 健康状态与原因实时可见，可一键恢复；只要配置了厂商就永不直接拒绝。
- **[健康状态与粘性重启即丢]** → 有意为之，换取实现简单与行为可预期。
- **[尝试上限 4 个可能漏掉可用厂商]** → 可在设置中调高；对绝大多数用户 4 个足够。

## Migration Plan

全新项目，没有存量数据需要迁移。发布物是 Windows 安装包与便携版。回滚方式是卸载并删除应用数据目录；由于第一版不修改任何其他应用的配置，卸载后无需善后。数据库从第一版起就带版本号，为后续升级预留。

## Open Questions

以下问题可以在实现期间回答，不影响规格、方案和任务拆分：

- ZCode 新增自定义供应商的确切界面步骤与文案，需要在真实版本上对照后写进接入指引。
- 各预置厂商每个协议端点的确切地址，需要逐一核对官方文档。
- 默认端口 7788 在用户机器上是否常被占用；可配置，上线后按反馈调整默认值。
