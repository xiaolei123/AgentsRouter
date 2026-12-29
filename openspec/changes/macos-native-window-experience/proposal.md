# Proposal: macos-native-window-experience

## Why

当前窗口外壳按 Windows 11 WebView2 优先实现，macOS 上有三处体验缺口：原生玻璃路径被 `isWindows11()` 硬编码短路、`windowEffects` 只配了 Windows-only 的 `acrylic`，毛玻璃不生效；窗口为 `decorations: false` 的自绘红绿灯，没有系统圆角、阴影与原生控制行为；关闭窗口隐藏后程序坞图标仍然保留，不像一个托盘应用。

## What Changes

- **macOS 原生毛玻璃**：窗口底层材质改为系统级——Windows 继续用 Acrylic，macOS 用 `underWindowBackground`（NSVisualEffectView，即"窗口后方模糊"）。前端 `enableNativeGlass` 按平台分支应用效果并统一挂 `native-glass` 让页面底层透明；材质自动跟随系统深浅色，应用内手动主题时同步切换窗口外观。系统圆角与阴影由原生标题栏带来，无需 CSS 自绘。
- **macOS 原生红绿灯**：新增 `src-tauri/tauri.macos.conf.json` 平台覆盖（`decorations: true` + `titleBarStyle: Overlay` + `hiddenTitle: true`），窗口控制交给系统原生红绿灯（关闭、最小化、放大/全屏）；前端仅在非 macOS 渲染自绘 `WindowControls`，并为原生红绿灯预留侧栏左上角空间。
- **隐藏时从程序坞消失（macOS）**：主窗口隐藏（关闭到托盘）时把激活策略切为 `Accessory`，程序坞图标随之消失；所有显示路径（托盘菜单、托盘左键、单实例唤起）先恢复 `Regular` 再显示并聚焦窗口。Windows 行为不变（隐藏窗口时任务栏图标自动消失）。
- **托盘左键行为按平台区分**：macOS 上左键与右键都交给系统弹出托盘菜单（双显示器下菜单锚定到被点击的那块屏；此前右键菜单会弹到活跃屏），「显示主窗口 / 复制出口地址 / 退出」由菜单承担；Windows 保持左键直接唤出主窗口、右键弹菜单不变。
- **明确不做**：黄点（最小化）保持系统原生最小化行为，不做拦截（已与需求方确认；原生黄点无法优雅拦截）；不改业务逻辑、协议转换、路由与端口；不新增 Cargo / npm 运行依赖；不改动 Windows 上已验证的窗口行为。

### 关键决策（已与需求方确认）

1. 需求中的「iOS」实指 macOS——iOS 没有窗口红绿灯，本变更不涉及移动端。
2. 原生红绿灯的黄色按钮 = 系统原生最小化到程序坞；「最小化也触发隐藏」不再追求。
3. 绿色按钮行为跟随 macOS 系统设置（全屏或最大化），由系统决定，不再由前端控制。
4. macOS 窗口样式在窗口创建时通过平台配置文件生效（`hiddenTitle` 没有运行时设置 API）。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `desktop-app/interface`：
  - 「自绘窗口标题栏与拖动」改为按平台区分——Windows 保留自绘标题栏与三控制点；macOS 使用系统原生标题栏控件（Overlay），工具栏区域拖动交给系统，双击行为跟随系统设置。
  - 「关闭、最小化与放大还原控制」按平台拆分行为与可访问名称来源（Windows 自绘控制点维持现有中文可访问名称；macOS 由系统提供）。
  - 「窗口材质与内容滚动层次」扩展：窗口底层材质在两个平台都使用系统原生毛玻璃，窗口背景透出并模糊桌面与窗口后方画面；保留「减少透明度」降级。
  - 「既有文案、名称与操作兼容」中窗口控制可读场景按平台收窄。
- `desktop-app/shell`：「关闭窗口不退出」扩展——macOS 上隐藏主窗口时程序坞图标 MUST 隐藏，显示窗口时 MUST 恢复；单实例唤起路径同步恢复。

## Impact

- **`src-tauri/tauri.conf.json`**：主窗口 `windowEffects` 增加跨平台效果声明（macOS 由平台覆盖文件给出完整效果列表，Windows 维持 `acrylic`）。
- **新增 `src-tauri/tauri.macos.conf.json`**：macOS 平台配置覆盖。平台配置合并采用 RFC 7396——`windows` 数组整体替换，因此该文件必须包含主窗口完整定义，与主配置存在重复，需要在 design.md 记录同步约定。
- **`src-tauri/src/lib.rs`**：macOS 激活策略切换（`AppHandle::set_activation_policy`，tauri 2.13.1 支持运行时调用）；`CloseRequested` 隐藏路径与 `focus_main_window` 显示路径接入。
- **`src/lib/window.ts`**：`enableNativeGlass` 按平台分支（Windows 11 → Acrylic；macOS → UnderWindowBackground）；新增 macOS 平台检测。
- **`src/App.tsx` / `src/components/WindowTitleBar.tsx`**：macOS 隐藏自绘控制点；侧栏顶部为原生红绿灯预留约 80×28pt 空间。
- **`src/index.css`**：`native-glass` 在 macOS 生效时的透明底层与「减少透明度」适配（`@media (prefers-reduced-transparency: reduce)`）。
- **测试**：`WindowTitleBar.test.tsx` 等前端用例适配平台分支；现有业务测试保持全部通过。
- **风险**：macOS 无边框改原生装饰后窗口创建时序变化（拖动区域、缩放边缘）；全屏（绿色按钮）与毛玻璃同开时的视觉表现；平台配置与主配置的窗口定义漂移。对策见 design.md。
