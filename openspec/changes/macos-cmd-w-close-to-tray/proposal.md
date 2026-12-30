# Proposal: macos-cmd-w-close-to-tray

## Why

macOS 上按 Cmd+W 没有任何反应，而点击红色关闭按钮可以正常隐藏到托盘。根因在前端：浏览器快捷键守卫把 `w` 列入黑名单且同时匹配 `metaKey`，在 keydown 捕获阶段 `preventDefault()`；WKWebView 据此把该组合键标记为"页面已处理"，Tauri 默认应用菜单「Close Window」绑定的原生 `performClose:` 不再触发。红绿灯不经过键盘，所以同一条 `CloseRequested → 隐藏到托盘` 管道对它正常。对 macOS 用户而言 Cmd+W 就是"关闭"，这个缺口让窗口行为不像原生应用。

## What Changes

- **macOS 上 Cmd+W 等同于点击关闭按钮**：组合键不再被守卫吞掉，交给系统默认菜单触发 `performClose:`，复用现有 `CloseRequested` 处理（隐藏主窗口、出口服务继续运行、程序坞图标随隐藏移除）。
- **守卫按平台放行**：快捷键守卫在 macOS 上放行 Cmd+W（带 ⌘、不带 Ctrl / Alt）；其余被拦截的组合键与 Windows 上的现有行为完全不变。
- **依赖在途变更**：`performClose:` 需要窗口带系统关闭按钮，本变更依赖 `macos-native-window-experience` 带来的 macOS 原生标题栏；实施与归档排在其后。
- **明确不做**：不新增自定义应用菜单；不改 Rust 侧的关闭 / 隐藏 / 程序坞逻辑；不改 Windows 行为；不扩展到黄点（最小化）或 Cmd+M。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `desktop-app/window-behavior`：新增「macOS 关闭快捷键等同于关闭按钮」要求——快捷键拦截 MUST NOT 吞掉 Cmd+W，主窗口 MUST 走与关闭按钮相同的隐藏路径；非 macOS 的现有行为保持不变。

## Impact

- **`src/lib/desktopGuards.ts`**：`isBlockedBrowserShortcut` 增加平台上下文（macOS 上 Cmd+W 不判定为拦截）；`installDesktopGuards` 调用处传入 `isMacOS()`（`src/lib/window.ts` 已有）。
- **`src/lib/desktopGuards.test.ts`**：新增用例覆盖 macOS 放行与各平台其余组合键不变。
- **`DESIGN.md`**：若"桌面外壳防护"相关说明涉及快捷键拦截，补一条 macOS 放行规则，并注明"不可禁用 Tauri 默认应用菜单（Cmd+W 依赖其 Close Window 项）"。
- **验证约束**：本机 `/Applications/AgentsRouter.app` 正在运行（单实例、共用数据目录与 `127.0.0.1:7788`）。实施期间不得再启动应用实例；Cmd+W 的实机验证需在用户退出该实例后进行，或由用户在换装新构建后自行确认。
- **风险**：守卫函数是平台无关的纯函数，被单测直接调用；放行规则必须以可选参数形式加入，保证 Windows、浏览器预览与 jsdom 下的现有断言不变。
