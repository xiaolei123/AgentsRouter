# Design

## Context

动机见 proposal.md「Why」。与方案相关的现状：

- 守卫：`src/lib/desktopGuards.ts` 的 `BROWSER_SHORTCUT_CODES` / `BROWSER_SHORTCUT_KEYS` 含 `KeyW` / `w`；`isBlockedBrowserShortcut` 对 `ctrlKey || metaKey` 的组合键都返回拦截；`installDesktopGuards`（仅 `runningInShell()` 时安装）在 keydown 捕获阶段 `preventDefault()` + `stopPropagation()`。
- 原生链路（已对照 tauri 2.13.1 / muda 0.22.3 / tao 0.38.0 源码）：应用没有设置自定义菜单，Tauri 在 macOS 默认安装 `Menu::default`（`enable_macos_default_menu` 默认开启），其中 File 与 Window 子菜单各有一个「Close Window ⌘W」；muda 把它实现为原生 selector `performClose:`（target 为 nil，走响应链到 key window）→ `windowShouldClose:` → tao 发出 `CloseRequested` 并返回 false → tauri-runtime-wry 转成 Tauri 窗口事件 → `src-tauri/src/lib.rs` 的 `CloseRequested` 处理：`prevent_close()` + `hide()` + `set_dock_visible(false)`。
- `performClose:` 要求窗口带系统关闭按钮；这由在途变更 `macos-native-window-experience` 的 `tauri.macos.conf.json`（`decorations: true`）提供，代码已在仓库中。
- WKWebView 的按键等效流程：`performKeyEquivalent:` 先送到网页进程；页面在 keydown 上 `preventDefault()` 后 WebKit 把该组合键报告为"已处理"，菜单项不再触发。这正是守卫能拦 Ctrl+R / F12 的机制，在 macOS 上误伤了 Cmd+W。

## Goals / Non-Goals

**Goals:**

- macOS 上 Cmd+W 与红色关闭按钮效果完全一致，复用现有 Rust 侧关闭路径。
- 其它组合键、Windows、浏览器预览与 jsdom 测试的语义零变化。
- 不引入新依赖，不改 Rust 代码。

**Non-Goals:**

- 不做自定义应用菜单；不重映射其它 ⌘ 快捷键。
- 不把 Windows 的 Ctrl+W 改成隐藏到托盘（那是另一个产品决定）。
- 不处理黄点 / Cmd+M。

## Decisions

### D1. 只放行 macOS 上的 Cmd+W，其余守卫原样保留

`isBlockedBrowserShortcut` 增加可选的平台上下文参数（如 `{ macOs }`）；当 `macOs && metaKey && !ctrlKey && !altKey` 且键为 `w` / `KeyW` 时返回"不拦截"。`installDesktopGuards` 调用处传入 `isMacOS()`（`src/lib/window.ts` 已有，基于 `navigator.userAgent`）。参数可选、默认 false，现有调用与测试不变。

- 备选一（被否）：从黑名单整体删掉 `w`。会改变 Windows 上 Ctrl+W 的现状（今天是空操作；WebView2 可能把它当关闭处理），违反"Windows 行为不变"。
- 备选二（被否）：macOS 上跳过整个 `metaKey` 分支。比需要的改动面大，且"Cmd+R 不刷新"的保证会退化为依赖默认菜单没有 Reload 项；日后谁加一个 View > Reload 菜单项就会悄悄破功。
- Ctrl+⌘+W、⌥⌘W 仍被拦截——它们在 macOS 上不是"关闭"。

### D2. 沿用 Tauri 默认菜单，不自建菜单

默认菜单已含 Close Window，也承载 Edit 子菜单（Cmd+C / V / X / Z / A 在 WKWebView 里依赖它）。自建菜单只多出维护面，没有收益。

- 约束：不得调用 `enable_macos_default_menu(false)`；在 DESIGN.md 的外壳防护说明旁记一笔，避免日后被当成"无用默认菜单"关掉。

### D3. Rust 侧不改

`CloseRequested` 处理已经完成"隐藏 + 程序坞移除"，Cmd+W 与红绿灯在这之后没有分叉。`performClose:` 会让关闭按钮短暂高亮一下（AppKit 行为），可接受。

## Risks / Trade-offs

- ["WKWebView 吞键"是由源码与现象推出的根因，尚未在实机观察] → 实机任务是验证点：放行后 Cmd+W 应直接生效；若仍无反应，下一个怀疑对象是 Accessory ↔ Regular 切换后主菜单的按键等效失效，用 `NSApp.mainMenu` 检查 Close Window 项是否存在且可用。
- [Accessory ↔ Regular 切换可能让菜单按键等效"变陈旧"] → 实机同时覆盖"首次启动即按"与"隐藏 → 托盘唤出后再按"两条路径。
- [本机正在运行正式安装版，无法并行起第二个实例验证] → 单实例插件只会唤起用户现有窗口，且数据目录与 `127.0.0.1:7788` 共用；实机验证须在用户退出该实例后进行。逻辑层面由单测覆盖。
- [守卫函数被单测以平台无关的方式直接调用] → 平台参数可选且默认 false，现有断言不变；新用例显式传 `{ macOs: true }`。

## Migration Plan

无数据迁移。本变更须在 `macos-native-window-experience` 之后实施与归档（依赖其原生标题栏）。回滚即回退本变更的提交。

## Open Questions

无。
