# 验收记录

记录 `local-ai-router-mvp` 的验证环境、自动化检查结果、真机走查结果，以及仍需在真实客户端 / 真实厂商密钥 / 干净 Windows 环境中完成的人工验收项。

- 记录日期：2026-12-26
- 变更：`local-ai-router-mvp`（已归档至 `openspec/changes/archive/2026-12-26-local-ai-router-mvp`；主规格位于 `openspec/specs/`）

## 1. 环境

| 项目 | 版本 / 值 |
| --- | --- |
| 操作系统 | Windows 11（win32 10.0.28000 x64） |
| 屏幕 / DPI | 3072×1728，系统缩放 125% |
| Rust | 1.95.0（MSVC 工具链；工作区 MSRV 1.92） |
| Node.js / npm | 24.15.0 |
| 浏览器内核 | Microsoft Edge WebView2 159.0.4402.78 |
| 应用版本 | 0.1.0 |
| 应用数据目录 | `%APPDATA%\com.agentsrouter.desktop` |
| WebView2 数据目录 | `%LOCALAPPDATA%\com.agentsrouter.desktop\EBWebView` |

本机安装的 AI 客户端探测（用于 11.1）：

| 客户端 | 探测结果 |
| --- | --- |
| ZCode | 已安装并运行：**ZCode 4.2.1**（`D:\apps\ZCode\ZCode.exe`，注册表卸载项 DisplayVersion 4.2.1） |
| Codex | 开始菜单存在 `Codex.lnk`，但目标 `D:\apps\Codex-win\Codex.exe` 不存在（安装残留），无法启动；`%LOCALAPPDATA%\Codex` 仅有 Logs |
| Claude Code | 未发现 CLI（`claude` 不在 PATH），`%USERPROFILE%\.claude` 仅存配置目录，无可执行文件 |

### 客户端接入验证记录（11.1）

| 客户端 | 客户端版本 | 协议 | 结果 | 日期 / 说明 |
| --- | --- | --- | --- | --- |
| ZCode | 4.2.1 | Anthropic Messages（`/v1/messages`） | **通过**（用户实测） | 2026-12-26；按应用内「接入 → ZCode」指引新增 Anthropic Messages 类型自定义供应商，地址 `http://127.0.0.1:7788`，经出口对话成功（对应 M-10） |
| 通用 OpenAI 兼容客户端 | curl（非客户端应用） | Chat Completions（`/v1/chat/completions`） | 链路通过（待真实客户端复验） | 真机 A-2；响应格式与鉴权均通过 |
| Codex | 未安装可用版本（快捷方式指向不存在的 `D:\apps\Codex-win\Codex.exe`） | Responses | 待验证 | 对应 M-8 |
| Claude Code | 未安装 CLI | Messages | 待验证 | 对应 M-9 |

## 2. 自动化质量门禁（`npm run check`）

最近一次运行（2026-12-26）全部通过，共约 35 秒：

| 步骤 | 结果 |
| --- | --- |
| Rust 格式（`cargo fmt --all -- --check`） | 通过 |
| Rust clippy（`--workspace --all-targets -- -D warnings`） | 通过，无警告 |
| Rust 测试（`cargo test --workspace`） | 通过：355 项通过、1 项 ignored（256 个单元测试 + 1 个文档示例 + 99 个集成测试：doc_examples 1、failover 27、fixtures_valid 4、gateway_http 19、logging 8、mock_upstream_smoke 4、protocol_matrix 3、run_logs 1、service 15、upstream_http 17） |
| 前端 lint（ESLint，0 warnings） | 通过 |
| 前端类型检查（`tsc --noEmit`，两套 tsconfig） | 通过 |
| 前端测试（Vitest，12 个文件） | 通过：53 项（App 4、Connect 5、guides 4、Logs 5、Models 5、Routes 4、Settings 6、Stats 4、Vendors 8，以及既有控件/表单/外壳 8 项） |
| 前端构建（`tsc` + `vite build`） | 通过 |
| 规格覆盖审计（`scripts/check-spec-coverage.mjs`） | 通过：11 份规格 / 128 条需求 / 216 个场景全部有覆盖映射（见 [spec-coverage.md](spec-coverage.md)） |

说明：测试项数以每次 `npm run check` 输出为准。

## 3. 真机走查记录

### A-1 桌面外壳与界面全流程（`npm run tauri dev`，真实 Windows 桌面）

做法：启动 `npm run tauri dev` 拉起真实 Tauri 窗口与本地出口；用本地 Node 模拟上游（`127.0.0.1:18099`，提供 `GET /v1/models` 与 `POST /v1/chat/completions`）；用 Win32 键鼠自动化 + 截图逐页操作界面；最后用 `WM_CLOSE`、第二实例启动、占用端口等方式验证外壳行为。

已验证通过：

1. **启动自动起服务**：应用启动后自动监听 `127.0.0.1:7788`（`netstat` 确认 LISTENING），界面顶部状态指示显示「运行中 http://127.0.0.1:7788」，托盘图标创建。
2. **界面布局与页签**：左侧六个页签（厂商 / 模型 / 路由 / 日志 / 接入 / 设置）+ 顶部状态条渲染正常；空状态、按钮、表单、对话框均正常显示。
3. **自定义厂商接入**：打开「添加厂商」→ 弹出 15 个预置厂商与搜索框 → 切到「自定义厂商」→ 填名称 `Mock 上游`、密钥 `sk-mock-key`、Chat Completions 地址 `http://127.0.0.1:18099/v1` → 点「连通性测试」→ 模拟上游收到 `GET /v1/models`（`Authorization: Bearer sk-mock-key`），界面显示「成功，耗时 4 ms，发现 2 个模型」→ 点「保存」→ 厂商卡片出现（密钥掩码 `••••-key`、健康、已启用、代理跟随系统）。
4. **模型自动发现**：保存后及重启后，模拟上游收到 `/v1/models`；「模型」页显示 `mock-chat`（对话，能力未知）与 `text-embedding-3-small`（非对话、默认隐藏，能力来自内置资料 8.2K / 1.5K）。
5. **接入页与出口测试**：接入页显示不带 `/v1` 与带 `/v1` 两种地址、掩码密钥、可复制模型名 `mock-chat`、四份客户端指引；点「发送测试」→ 模拟上游收到 `POST /v1/chat/completions`（Bearer 厂商密钥）→ 界面显示「成功 耗时 3 ms 状态码 200 实际服务的厂商 Mock 上游（v_…/mock-chat） 回复 pong from mock upstream」。
6. **日志与当日用量**：测试请求落库后，日志页显示 1 条成功记录与当日用量（按厂商 / 按模型：1 次请求，输入 11、输出 5）。在日志页停留时，从终端 `curl` 直接请求 `http://127.0.0.1:7788/v1/chat/completions`（带出口访问密钥）→ 返回 200 → **无需刷新**，日志页顶部自动追加新记录，用量变为 2 次 / 输入 22 / 输出 10；展开日志可看尝试轨迹（#1 Mock 上游 mock-chat Chat Completions 成功 HTTP 200）、本机请求 ID（与响应头 `x-agents-router-request-id` 一致）、会话标识与每次尝试的上游请求 ID（及来源，可矫正 / 保存为厂商 × 协议规则）；超过 200 条时可用上一页 / 下一页翻页，筛选变化回到第一页；可在「不分组 / 按会话分组」之间切换，展开会话查看会话内请求（该会话内同样分页）。终端 `curl` 未带密钥时返回 401 JSON。
7. **路由页 / 设置页**：路由总览显示厂商优先级与 `mock-chat` 自动聚合目标（健康圆点、协议、排除入口）；设置页显示运行状态、监听地址与端口、尝试次数上限、会话粘性、要求访问密钥、掩码密钥、开机自启（默认关闭）、数据目录、更新模型资料。
8. **设置保存与端口冲突引导（10.8 / shell / local-endpoint）**：先占用 `127.0.0.1:7791`，在设置页把端口改为 7791 保存 → 界面顶部出现红色横幅「出口服务启动失败 端口被占用：127.0.0.1:7791 已被其他程序使用，请修改端口后重试」+「修改端口」按钮，状态指示变为「未启动」，设置页显示「启动失败原因：…」，数据库已保存新端口；再改回 7788 保存 → 自动重启到 7788，横幅与错误消失，状态恢复「运行中」，数据库端口回到 7788。
9. **关闭窗口不退出**：向主窗口发送 `WM_CLOSE` → 窗口隐藏（`IsWindowVisible=false`），进程存活，`7788` 仍监听。
10. **单实例**：在窗口隐藏状态下再次运行 `target/debug/agents-router.exe` → 第二实例立即以退出码 0 退出，仅剩 1 个进程，既有主窗口恢复可见（被唤出到前台）。
11. **日志脱敏与数据落盘**：数据目录下生成 `agents-router.db` 与 `logs/agents-router.log.2026-12-26`；检查日志文件与 `request_logs` 表，不含厂商密钥 `sk-mock-key` 与出口访问密钥；请求日志表 2 行。

走查中发现并已修复的问题（均有回归测试）：

| 问题 | 修复 | 回归测试 |
| --- | --- | --- |
| Tauri 同步命令（保存厂商）在主线程调用 `tokio::spawn` 触发 panic「there is no reactor running」，应用崩溃 | `Service` 启动时捕获 `tokio::runtime::Handle`，后台模型发现改用 `handle.spawn` | `crates/ar-core/tests/service.rs::sync_methods_can_run_on_non_runtime_threads` |
| 端口冲突导致启动失败后，修改端口保存返回成功但服务没有重新启动、错误提示不消失 | `Service::update_settings` 记录启动失败状态：未运行且上次启动失败（或正在运行且地址变化）时走 `gateway.restart()`；手动停掉的保持停止 | `crates/ar-core/tests/service.rs::update_settings_recovers_from_start_failure_and_keeps_stopped_state`；前端 `App.test.tsx` |
| 自定义厂商表单协议名称被 `/chat/completions` 提示挤压截断；长表单底部按钮需滚动 | 协议标签改两行显示；`DialogFooter` 吸底 | 组件测试 + 真机截图复查 |
| 模型表格 / 用量表格在默认 1120 宽度出现横向滚动条、操作列被截断 | 收紧编辑按钮为图标、表格最小宽度下调、用量表最小宽度下调 | 组件测试 + 真机截图复查 |
| 未启动原因很长时状态指示把「未启动」折成两行 | 标签不换行、详情截断 | 真机截图复查 |
| 启动失败横幅点「修改端口」时如果已在设置页没有反应 | 递增信号聚焦并选中端口输入框（`SettingsPage` 的 `focusPortSignal`） | `src/App.test.tsx`（断言端口输入框获得焦点） |

### A-2 本地模拟上游全链路（发布候选行为验证）

做法与结果见 A-1 第 3–6、11 条（模拟上游记录请求头/路径作为证据）。结论：在多协议转换与故障转移的完整单测/集成测试之外，真实打包路径上的「界面 → Tauri 命令 → 服务层 → SQLite → 本地出口 HTTP → 上游」与「上游响应 → 故障转移引擎 → 出口 → 界面实时刷新」链路已实际跑通。

说明：A-2 使用本地模拟上游验证链路；真实厂商密钥的冒烟验收见 A-4（用户在本机录入 DeepSeek 与智谱密钥后完成）。

### A-3 Windows 打包、安装、卸载（本机验证）

1. `npm run tauri build` 成功（release 编译 66 秒；修复 A-4 的地址问题后重新构建）：
   - NSIS 安装包：`target/release/bundle/nsis/AgentsRouter_0.1.0_x64-setup.exe`（5.11 MiB）
   - 独立可执行文件：`target/release/agents-router.exe`（20.9 MB）
2. `node scripts/make-portable.mjs` 生成便携版：`target/release/bundle/AgentsRouter_0.1.0_x64-portable.zip`（7.1 MB，含 `AgentsRouter.exe` 与 `使用说明.txt`）。
3. 便携版冒烟：解压到临时目录直接运行 → 进程名 `AgentsRouter`，窗口标题 `AgentsRouter`，监听 `127.0.0.1:7788`，`GET /v1/models` 无密钥返回 401 且带 CORS 暴露头；停止后端口释放。
4. NSIS 静默安装（本机）：先把应用数据目录改名备份以模拟首次运行 → `AgentsRouter_0.1.0_x64-setup.exe /S` 退出码 0 → 安装到 `%LOCALAPPDATA%\AgentsRouter`（`agents-router.exe` + `uninstall.exe`），注册表 `HKCU\...\Uninstall\AgentsRouter` 写入 DisplayVersion 0.1.0；启动已安装程序 → 首次运行自动生成新访问密钥（`sk-ar-…`），创建 `%APPDATA%\com.agentsrouter.desktop`（`agents-router.db`、`logs/agents-router.log.2026-12-26`）；无密钥 401、带新密钥 200；停止后端口释放。
5. 静默卸载：`uninstall.exe /S` 退出码 0 → 安装目录已删除，卸载注册表项与开始菜单/桌面快捷方式不存在；仅剩应用数据目录（`%APPDATA%\com.agentsrouter.desktop` 与 `%LOCALAPPDATA%\com.agentsrouter.desktop\EBWebView`）——符合「卸载后除应用数据目录外无残留」。
6. 本机安装测试结束后已恢复原先备份的应用数据目录。

仍需在**干净 Windows 环境**（无开发工具、无预装 WebView2 的 Win10 等）复验安装/启动/托盘/数据目录创建与卸载，见 M-11。

### A-4 真实厂商冒烟验收（11.2，2026-12-26）

用户在本机应用里录入了两家真实厂商（界面「添加厂商」→ 预置）：

| 厂商 | 预置 | 端点 | 模型拉取结果 |
| --- | --- | --- | --- |
| DeepSeek | `deepseek` | Chat Completions `https://api.deepseek.com/v1`；Messages `https://api.deepseek.com/anthropic/v1` | 成功：2 个模型（`deepseek-flash`、`deepseek-v4-pro`），`last_error=None` |
| 智谱 | `zhipu` | Chat Completions `https://open.bigmodel.cn/api/paas/v4#`；Messages `https://open.bigmodel.cn/api/anthropic/v1` | 成功：3 个模型（`glm-5.4`、`glm-5.3-flash`、`glm-5.3`） |

用户定义别名：`coding` → `DeepSeek/deepseek-flash`（首选）→ `智谱/glm-5.3-flash`（兜底）。

真实请求验证（均为真实厂商密钥、真实上游 HTTP）：

| # | 协议 / 客户端 | 模型 | 结果 | 证据 |
| --- | --- | --- | --- | --- |
| 1 | `/v1/messages` 流式 · ZCode 4.2.1 | `coding` | **200** | 上游 `DeepSeek/deepseek-flash`，首字 243 ms，总 1528 ms，输入 38588 / 输出 440 tokens，1 次尝试成功（日志 #1，用户实测） |
| 2 | `/v1/chat/completions` 非流式 · curl（出口访问密钥） | `coding` | **200** | 上游 `DeepSeek/deepseek-flash`，0.54 s，`fallback=false`，响应 `model` 写回 `coding`（日志 #2） |
| 3 | `/v1/responses` 非流式 · curl（出口访问密钥） | `coding` | **200** | 上游 `DeepSeek/deepseek-flash`，0.52 s，`fallback=false`，响应转换回 Responses 形状（`reasoning` output、`incomplete_details.reason=max_output_tokens`），`model=coding`（日志 #3） |
| 4 | `/v1/messages` 非流式 · 隔离临时服务强制故障切换 | 别名 `coding-smoke` → 不可达本地地址 → 真实 `DeepSeek/deepseek-flash` | **200** | `x-agents-router-upstream=…/deepseek-flash`，`x-agents-router-fallback=true`；日志 2 次尝试：第 1 次 `class=Transient`（连接失败），第 2 次成功 200；输入 33 / 输出 11 tokens；响应 `model` 写回别名 |
| 5 | `/v1/chat/completions` 非流式 · curl | `glm-5.3-flash`（智谱） | **200** | 上游 `智谱/glm-5.3-flash`，1.26 s，`fallback=false`（修复下方缺陷后验证） |
| 6 | `/v1/messages` 非流式 · curl | `glm-5.3-flash`（智谱） | **200** | 上游 `智谱/glm-5.3-flash`，0.85 s，返回 `thinking` 块且 `signature` 为 `ar1.` 密封信封 |

**失败切换矩阵补充（2026-12-26，隔离临时服务 + 真实厂商密钥；不修改用户配置、不影响正在运行的应用）：**

| # | 场景 | 目标顺序 | 结果 |
| --- | --- | --- | --- |
| 7 | 凭据失效自动切换（非流式） | 故障凭据 DeepSeek → 真实智谱 `glm-5.3-flash`（`/v1/chat/completions`，别名 `fail-to-zhipu`） | **200**，上游 `智谱/glm-5.3-flash`，`fallback=true`，响应 `model` 写回别名；日志 2 次尝试：第 1 次 DeepSeek `class=Credential` HTTP 401，第 2 次智谱成功 200；故障 DeepSeek 进入冷却（reason=Credential） |
| 8 | 冷却期内再次请求（新对话） | 同上 | **200**，上游智谱；日志只有 1 次尝试（冷却中的 DeepSeek 被跳过，没有重复撞故障厂商） |
| 9 | 流式请求提交前失败切换 | 同上，`/v1/messages` `stream=true`（新对话） | **200**，`fallback=true`；客户端收到完整的智谱 SSE 流（`message_start` / `message_stop`，无 `error` 事件），故障方的 401 未泄露进流；日志 2 次尝试（DeepSeek Credential → 智谱成功） |
| 10 | 会话粘性 | 恢复 DeepSeek 健康后，用与场景 7 相同的对话再次请求 | **200**，直接走智谱（日志仅 1 次尝试，`fallback=false`）——上次成功的厂商被固定为首选 |
| 11 | 全部目标失败 | 只含故障凭据 DeepSeek 的别名 `only-bad`（`/v1/messages`） | **401**（按首选目标错误状态返回），客户端协议形状错误体；响应头 `x-agents-router-attempts: <厂商id>:credential`；日志 1 次尝试 `class=Credential` |
| 12 | 反方向切换（对称验证） | 故障凭据智谱 → 真实 DeepSeek `deepseek-flash`（`/v1/chat/completions`，别名 `fail-to-deepseek`） | **200**，上游 `DeepSeek/deepseek-flash`，`fallback=true`；日志 2 次尝试：智谱 `class=Credential` HTTP 401 → DeepSeek 成功 |

**真实厂商测试发现并修复的缺陷（重要）**：旧版本在保存预置厂商时，会把加载预置时已经规范化过、带 `#` 原样标记的地址再规范化一次，`https://open.bigmodel.cn/api/paas/v4#` 被存成 `https://open.bigmodel.cn/api/paas/v4/v1`，导致智谱 Chat Completions 真实请求返回 404（`/v4/v1/chat/completions`）。
- 修复：`normalize_base_url` 的规范形式保留末尾 `#` 使规范化幂等；`upstream_url` 与 `models_url` 拼接时去掉 `#` 标记；`Service::start` 自动把旧数据里可确定的二次规范化地址修复回预置地址（不重置用户其它配置）。
- 回归测试：`config::raw_address_normalization_is_idempotent`、`config::hash_suffix_uses_address_as_is`、`upstream::models::urls_respect_models_path_override`、`service::preset_vendor_keeps_raw_endpoints_after_repeated_saves`、`service::repairs_legacy_double_normalized_preset_endpoints_on_start`。
- 修复后已重新构建 NSIS 安装包与便携版，并用用户现有数据启动验证：启动时自动把智谱 Chat Completions 端点修复为 `https://open.bigmodel.cn/api/paas/v4#`，上表 #5/#6 均返回 200。

**11.2 结论**：模型拉取（两家真实厂商）、三种协议各完成一次真实对话（`/v1/messages`、`/v1/chat/completions`、`/v1/responses`）、人为制造失败观察自动切换（失败尝试 + 成功切换，带 `x-agents-router-fallback: true` 与日志轨迹）均已完成并记录，**11.2 通过**（对应 M-7 ✅）。

### A-5 统计图表（新增功能，2026-12-26）

在用户已有真实数据（DeepSeek + 智谱，6 条真实请求日志含 1 次失败、三种协议）的发布版应用上实测：

- 左侧新增「统计」页签（位于「日志」与「接入」之间）；顶部范围切换「今日」（24 个小时桶）与「近 7 天」（7 个天桶，标签 MM-DD），带「刷新」按钮。
- 指标卡实测：请求总数 6（5 成功 · 1 失败 · 0 取消）、成功率 83.3%、发生切换 0、输入 Tokens 38,684（缓存读取 0）、输出 Tokens 488（推理 23）、平均耗时 796 ms（首字 536 ms）。
- 图表实测：请求趋势堆叠柱状图（成功 / 失败 / 取消，按小时，纵轴 0–8 整数刻度）；Token 用量趋势堆叠柱状图（输入 / 输出 / 缓存读取 / 缓存写入 / 推理，纵轴 0–40K）；厂商用量排行（DeepSeek 39.1K tokens · 3 次请求、智谱 46 tokens · 2 次请求，输入 / 输出分段堆叠）；模型用量排行；失败类别分布（未识别 1 次）；协议分布环形图（Chat Completions 3 · 50.0%、Responses 1 · 16.7%、Messages 2 · 33.3%）。
- 「近 7 天」切换验证通过；深色主题下图表与卡片显示正常（系统主题自动跟随）；新增请求日志事件会触发统计查询自动刷新（组件测试验证），清空日志后统计归零（服务层测试验证）。
- 图表使用原生 SVG / CSS 实现，未新增前端依赖。
- 走查中发现并修复的图表缺陷：堆叠柱状图曾用 `useId()`（含冒号）生成 SVG 渐变覆盖层，渲染异常导致柱子上方出现灰色块；纵轴四等分后出现 3 / 5 / 8 / 10 这类取整刻度。改为直接堆叠柱段 + 整数刻度（1 / 2 / 5 × 10^n 步长），修复后重新构建并截图复验正常。
- 自动化覆盖：Rust 单元测试 `stats` 4 项（今日聚合、7 天分桶与边界、空数据与未知范围、UTC 日期标签）；服务层 `service::usage_stats_covers_today_and_seven_day_ranges`；前端 `src/pages/StatsPage.test.tsx` 4 项（指标与六类图表、范围切换与刷新、空态与错误、日志事件自动刷新）。

## 4. 待人工验证清单

以下项无法仅靠当前机器的自动化完成，需要人工在真实环境确认；完成后在上表对应编号旁记录日期、版本与结果。

| 编号 | 对应场景 / 任务 | 步骤与通过标准 |
| --- | --- | --- |
| M-1 | 11.4 / 12.3 干净环境安装与启动 | 在干净的 Windows 10/11 x64（未装 Rust/Node，Win10 未装 WebView2）运行 `AgentsRouter_0.1.0_x64-setup.exe`（或解压便携版），能正常安装/启动；托盘出现；首次启动自动生成访问密钥并监听 7788；数据目录创建在 `%APPDATA%\com.agentsrouter.desktop`；界面正常显示各页 |
| M-2 | shell 关闭窗口 | 人工点主窗口关闭按钮：窗口隐藏、托盘图标保留、出口继续响应客户端请求；点击托盘图标或「显示窗口」恢复窗口 |
| M-3 | shell 重复启动 | 在已运行状态下双击桌面/开始菜单快捷方式：已有窗口被唤出，不出现第二个常驻进程 |
| M-4 | shell 开机自启 | 设置页打开「开机自动启动」，重启并重新登录 Windows，应用自动启动（托盘出现）；关闭开关后不再自启；首次安装默认为关闭 |
| M-5 | shell 托盘菜单与退出 | 右键托盘图标依次验证：状态项显示运行中/未运行；「显示主窗口」唤出窗口；「复制地址」后粘贴得到当前出口地址；「退出」后进程退出、`7788` 端口释放；重新启动应用正常 |
| M-6 | shell 不改写其他应用配置 | 启动前记录 ZCode / Codex / Claude Code 配置目录（含 `~/.zcode`、`~/.codex`、`~/.claude`、`%APPDATA%\ZCode`、`%APPDATA%\Codex`、`%APPDATA%\Claude`）文件清单与哈希；启动应用、经出口完成请求、退出；再次比对须完全一致 |
| M-7 | 11.2 真实厂商冒烟验收 | ✅ 已完成（2026-12-26，见 A-4）：DeepSeek 与智谱真实密钥，模型拉取成功；`/v1/messages`（ZCode 4.2.1 流式）、`/v1/chat/completions`、`/v1/responses` 三种协议均返回 200；隔离服务中强制首选失败后自动切到真实 DeepSeek 成功（日志 2 次尝试、`fallback=true`）；顺带发现并修复预置 `#` 地址二次规范化缺陷 |
| M-8 | 11.1 Codex 接入 | 安装可用的 Codex 版本（本机快捷方式指向不存在的 `D:\apps\Codex-win\Codex.exe`，需重新安装），按 [connect-guides.md](connect-guides.md) Codex 一节配置 Responses + `AGENTS_ROUTER_API_KEY`，重启后选择公开模型名完成一次对话；记录 Codex 版本与结果 |
| M-9 | 11.1 Claude Code 接入 | 安装 Claude Code CLI，按指引设置 `ANTHROPIC_BASE_URL=http://127.0.0.1:7788`、`ANTHROPIC_AUTH_TOKEN=<出口访问密钥>`（确认未设置 `ANTHROPIC_API_KEY`），运行 `claude` 完成一次对话并用 `/status` 核对地址；记录版本与结果 |
| M-10 | 11.1 ZCode 接入 | ✅ 已完成（2026-12-26，用户实测通过）：在本机 ZCode 4.2.1 中按「接入 → ZCode」指引新增 Anthropic Messages 类型自定义供应商，经出口 `/v1/messages` 完成对话 |
| M-11 | 11.4 / 11.5 干净环境安装卸载 | 在干净 Windows 环境重复 A-3 的安装 → 启动 → 托盘 → 数据目录 → 卸载流程；卸载后确认安装目录、快捷方式、卸载注册表项均消失，仅应用数据目录保留 |
| M-12 | 12.3 外观与可访问性 | 人工检查系统浅色/深色主题跟随、高 DPI、最小窗口 920×620 下各页可用（无横向滚动条遮挡关键操作）、键盘 Tab 可完成主要操作、对话框 Esc 可关闭 |
| M-13 | 真实代理环境 | 用真实 HTTP / SOCKS5（带用户名密码）代理与系统代理分别验证某厂商连通性测试与请求成功；直连厂商不受代理影响 |

## 5. 任务状态小结

- 已完成并有自动化/本机真机证据：1–10 组、11.2（A-4 真实厂商冒烟）、11.3（README 已重写并包含功能/安装/快速开始/常见问题）、12.1、12.2。
- 部分完成、待真实环境收尾：
  - 11.1：四份指引已写好并快照测试；ZCode 4.2.1 + Anthropic Messages 已由用户实测通过（M-10 ✅）。剩余 Codex（M-8）、Claude Code（M-9）与通用 OpenAI 兼容客户端真实应用程序复验。
  - 11.2：✅ 已完成（A-4 / M-7）：DeepSeek + 智谱真实密钥，模型拉取、三种协议真实对话、强制故障切换与自动恢复均通过；发现并修复预置原样地址二次规范化缺陷。
  - 11.4：打包产物已生成并通过本机安装/便携版冒烟；干净环境安装验证待办（M-1/M-11）。
  - 11.5：本机卸载无残留已验证；干净环境验证与托盘退出等人工项待办（M-5/M-11）。
  - 12.3：A-1/A-2/A-3 已走查并修复发现的问题；其余人工项见 M-1..M-13。
