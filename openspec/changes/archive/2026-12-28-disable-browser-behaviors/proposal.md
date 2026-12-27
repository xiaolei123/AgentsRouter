# Proposal: disable-browser-behaviors

## Why

界面已经做成无边框毛玻璃桌面窗口，但底层 WebView2 仍保留浏览器默认行为：F5 / Ctrl+R 刷新、F12 与右键「检查」、浏览器右键菜单、Ctrl+A 全选整页、缩放、后退、文件拖入跳转与拼写检查等。这些行为会让用户一眼看出应用是「网页套壳」，也容易误触刷新导致表单输入丢失。需要在不牺牲输入框正常编辑能力的前提下关闭浏览器行为，并让开发模式与发布构建保持一致。

## What Changes

- **原生 WebView2 限制**：主窗口配置关闭浏览器快捷键（`browserAcceleratorKeys: false`）、开发者工具（`devtools: false`）与缩放快捷键（`zoomHotkeysEnabled: false`）；保留文本输入框内的 Ctrl+C / V / X / Z / A 正常编辑快捷键。不覆盖额外 Chromium 启动参数，不引入 `unsafe` Rust。
- **全局桌面防护（仅 Tauri 外壳，开发与发布一致）**：捕获拦截非输入区域的 Ctrl+A、刷新 / 查找 / 打印 / 保存 / 开发者工具等浏览器快捷键、Ctrl+滚轮与缩放、Alt+←/→ 与鼠标侧键后退、文件拖入导致的页面跳转；非可编辑区域的右键菜单一律阻止，包括右键菜单键与 Shift+F10。
- **文本选择范围**：侧栏、顶栏、按钮、标签、卡片与表格等非内容界面默认不可选中；文本输入框、文本域、接入页的地址 / 密钥 / 模型 / 代码 / 测试结果内容、日志展开后的错误详情与服务启动失败原因保持可选中，现有复制按钮继续可用。
- **输入框应用内右键菜单**：在可编辑文本控件上右键不再出现浏览器菜单，改为应用风格的小菜单「剪切 / 复制 / 粘贴 / 全选」；按选区与只读状态启用或禁用菜单项，操作结果正确同步到 React 受控值，支持 Esc / 点击外部关闭、视口内定位与键盘操作。粘贴通过系统剪贴板读取新命令完成。
- **表单浏览器辅助关闭**：输入框与文本域统一禁用拼写检查与自动填充属性（密码字段使用 `new-password`），避免浏览器风格的红波浪线与填充建议。
- **明确不做**：不改业务 API、路由、日志与数据模型；不影响应用内复制按钮、基于指针事件的厂商拖拽排序、托盘菜单与窗口控制；浏览器里运行的 `npm run dev` 预览不启用这些限制；不增加开发模式调试逃逸开关（开发调试需临时修改配置）。

## Capabilities

### New Capabilities

- `desktop-app/window-behavior`: 桌面主窗口的 WebView 行为约束——禁用浏览器刷新、开发者工具、缩放、浏览器快捷键、原生右键菜单、前后导航与文件拖入跳转；限定可选中文本范围；提供输入框应用内编辑右键菜单并关闭表单浏览器辅助，开发与发布构建一致。

### Modified Capabilities

无。

## Impact

- **桌面外壳 `src-tauri`**：`tauri.conf.json` 主窗口增加 `browserAcceleratorKeys: false`、`devtools: false`、`zoomHotkeysEnabled: false`；`commands.rs` 与 `lib.rs` 新增并注册 `read_text` 命令，复用已有剪贴板插件供应用内「粘贴」使用。不新增 Rust 依赖，不新增 `unsafe` 代码。
- **前端 `src`**：`main.tsx` 在 `runningInShell()` 时安装桌面防护；新增 `lib/desktopGuards.ts`（键盘 / 右键 / 拖放 / 缩放拦截）、`lib/textEditing.ts`（输入控件剪切 / 复制 / 粘贴 / 全选与受控值同步）、`components/EditContextMenu.tsx`（应用内编辑菜单）；`index.css` 增加选择范围基础规则；`components/ui/Input.tsx` 与 `Textarea` 补充表单辅助属性；`pages/ConnectPage.tsx`、`pages/LogsPage.tsx`、`components/ServerErrorBanner.tsx` 等标记可选中内容；`i18n/zh.ts`、`lib/api.ts` 与测试夹具同步更新。
- **测试**：新增桌面防护、文本编辑与编辑右键菜单的单元 / 组件测试；更新 `fixtures.ts` 的 `read_text` 默认响应；现有页面测试与 `npm run check` 全部通过，并在 `tauri dev` 窗口内实机走查关键行为。
- **行为与风险**：配置同时作用于 `npm run tauri dev` 与发布构建；右键与快捷键拦截依赖前端脚本，原生开发者工具开关由窗口配置兜底；密码保存提示无法在不使用 `unsafe` 的前提下通过 WebView2 原生设置关闭，仅能通过表单属性尽量抑制。
