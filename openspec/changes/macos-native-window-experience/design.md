# Design

## Context

主窗口当前在 `src-tauri/tauri.conf.json` 中以 `decorations: false` + `transparent: true` + `windowEffects: ["acrylic"]` 创建，前端自绘红绿灯（`src/components/WindowTitleBar.tsx`）。原生玻璃走 `src/lib/window.ts` 的 `enableNativeGlass()`：先判 `isWindows11()`，成功调用 `setEffects([Acrylic])` 并给 `<html>` 挂 `native-glass`（body 变透明透出 DWM 材质）；macOS 在第一步即被短路，CSS `backdrop-filter` 只能模糊页面内部元素，透不出桌面。隐藏逻辑在 `src-tauri/src/lib.rs` 的 `CloseRequested`（prevent_close + hide），显示逻辑在 `focus_main_window`（show + unminimize + focus），被托盘菜单、托盘左键与单实例回调三处调用。

已验证的平台事实（tauri 2.13.1 / tauri-utils 2.11.1）：

- `AppHandle::set_activation_policy(ActivationPolicy)` 支持运行时调用（`app.rs:769`），macOS-only。
- `Window::set_title_bar_style` 有运行时 API，但 `hiddenTitle` 只有窗口创建时的 builder/配置项，没有运行时 setter——窗口样式必须在创建时生效。
- 平台配置合并遵循 RFC 7396：对象递归合并，**数组整体替换**。因此 `tauri.macos.conf.json` 若要覆盖主窗口，必须给出完整窗口定义，不能只写差异字段。
- Tauri `windowEffects` 在 macOS 上映射 NSVisualEffectView；`acrylic` 为 Windows-only，在 macOS 被静默忽略；`underWindowBackground` 对应「窗口后方模糊」材质。
- 依赖窗口已就绪的基础：`transparent: true`、`shadow: true` 跨平台有效；`noRedirectionBitmap` 仅 Windows 有效（无害）。

## Goals / Non-Goals

**Goals:**

- macOS 上窗口背景真正模糊透出桌面与窗口后方画面（与 Windows Acrylic 同级的系统材质）。
- macOS 使用系统原生红绿灯，获得系统圆角、阴影与原生控制行为；Windows 现状不变。
- macOS 隐藏窗口时程序坞图标消失，显示时恢复；三条显示路径全部接住。

**Non-Goals:**

- 不拦截原生黄点（最小化）行为；不实现「最小化也隐藏」。
- 不改业务逻辑、协议转换、路由、端口与数据模型。
- 不新增 Cargo / npm 依赖（全部用 tauri 自带能力）。
- 不处理移动端（Android / iOS）。

## Decisions

### D1. macOS 窗口样式用平台配置文件，而非运行时 API

新增 `src-tauri/tauri.macos.conf.json`，内含主窗口完整定义：`decorations: true`、`titleBarStyle: "Overlay"`、`hiddenTitle: true`、`transparent: true`、`shadow: true`、`windowEffects: { effects: ["underWindowBackground"] }`，其余字段（label/title/尺寸/最小尺寸等）与主配置保持一致。

- 理由：`hiddenTitle` 无法运行时设置，创建时配置是唯一可靠入口；Overlay + hiddenTitle + decorations:true 同时带来系统圆角与阴影，省掉 CSS 自绘圆角。
- 备选一（被否）：运行时 `set_title_bar_style(Overlay)` + `set_decorations(true)`——缺 `hiddenTitle`，标题文字会压在工具栏上；且窗口创建后改样式时序易闪烁。
- 备选二（被否）：Rust 端用 builder 在 setup 重建窗口——改动面大，回归风险高。
- **代价与约定**：窗口定义在两个配置文件间存在重复（RFC 7396 数组替换所致）。约定：主配置为基准，macOS 文件只允许平台差异字段 + 同步基准字段；tasks 中安排修改任一窗口字段时同步另一文件，并各跑一次实机走查。

### D2. `windowEffects` 平台分工

主配置维持 `["acrylic"]` 服务 Windows；macOS 文件给 `["underWindowBackground"]`。前端 `enableNativeGlass` 改为按平台分支：

```
Windows 11 → setEffects([Acrylic])
macOS      → setEffects([UnderWindowBackground])
其余       → false（CSS 降级）
```

成功后统一挂 `native-glass`。平台检测用 `navigator.userAgent` 含 `Mac`（项目已有 `isWindows11()` 同级实现）；浏览器预览与 jsdom 降级路径不变。手动主题时沿用现有 `setTheme(followSystem ? null : theme)`（Windows / macOS 均支持）。

### D3. 程序坞图标随窗口隐藏（激活策略切换）

`lib.rs` 增加 macOS-only 辅助：`set_dock_visible(app, visible)` 内部调 `set_activation_policy(Regular / Accessory)`。

- 隐藏路径：`CloseRequested` 处理器在 `window.hide()` 成功后切 `Accessory`。
- 显示路径：`focus_main_window` 在 show 之前切 `Regular`，随后 show + unminimize + focus。该函数是托盘菜单、托盘左键、单实例回调的唯一汇聚点，一处改动覆盖三条路径。
- 备选（被否）：JS 侧调用新命令切换——策略切换属于外壳职责，与窗口生命周期强耦合，放 Rust 侧才能保证所有隐藏路径（含系统触发的 CloseRequested）都覆盖。
- 注意：切换为 `Accessory` 后应用菜单栏消失（显示 Finder），这是托盘应用的标准形态，与需求一致；退出仍走托盘菜单，不受影响。

### D4. 前端控制点按平台渲染

`WindowControls` 增加平台判断（复用 D2 的检测）：macOS 不渲染自绘三控制点，改为在侧栏顶部预留原生红绿灯空间（约 80×28pt 的 `data-tauri-drag-region` 空区，不放置任何可交互元素）。Windows 与浏览器预览维持现状（预览无外壳时三控制点静默空操作，保留现有测试语义）。

### D5. CSS 适配保持既有语义

`native-glass` 规则原样复用（body 透明）。「减少透明度」在 macOS 双通道生效：NSVisualEffectView 材质由系统自动变不透明；CSS 侧把现有 `@media (prefers-reduced-transparency: reduce)` 降级规则扩展到 `native-glass` 状态。深浅色跟随无需额外代码（NSVisualEffectView 自动响应外观变化），手动主题走 `setTheme`。

### D6. 托盘菜单锚定：macOS 左键交给系统菜单，Windows 保持左键唤窗

多显示器下右键托盘图标弹菜单会出现在活跃屏而非被点击屏。经对照实验（同依赖版本的 GwellWorkBuddy 项目 vs 本项目）定位机制：tray-icon 弹菜单的唯一底层路径是 `setMenu + performClick`，macOS 对镜像状态栏的**左键事件会把按钮实体化到被点击的屏**（performClick 随之正确锚定），**右键事件不做这个重定位**（按钮留在活跃屏）。因此把 macOS 的菜单触发从右键改为左键（与 GwellWorkBuddy 一致，`show_menu_on_left_click(true)`），行为经用户实测双屏均正确；Windows 保持左键唤出主窗口（`cfg!(target_os = "macos")` 区分），其 `on_tray_icon_event` 左键唤窗逻辑仅在非 macOS 编译。备选（被否）：按鼠标位置手动弹菜单——需要 unsafe objc，工作区 `unsafe_code = "forbid"`；保持右键菜单——锚定问题无解。规格层面 `desktop-app/shell` 只要求菜单提供显示 / 复制 / 退出操作，不约束左键行为，无需改 delta。

## Risks / Trade-offs

- [平台配置与主配置窗口定义漂移] → tasks 中「修改窗口字段必须同步两个文件」作为硬性检查项；D1 约定主配置为基准。
- [macOS 原生全屏（绿色按钮）与毛玻璃同开时视觉异常] → 实机走查全屏进出；若异常，在 macOS 配置上评估 `titleBarStyle` 保持 Overlay 时的全屏降级（`fullScreenUI` 材质兜底），不影响可用性。
- [Accessory ↔ Regular 切换后菜单栏/焦点状态短暂不刷新] → `focus_main_window` 先切策略再 show + focus 的顺序固定；实机走查托盘唤起与单实例唤起两条路径，确认菜单栏与键盘焦点归属正确。
- [overlay 拖动区域与内置 `data-tauri-drag-region` 在 macOS 的交互差异（双击行为归系统）] → 双击行为按规格交给系统设置；若实测拖动区与系统行为冲突，收缩 `data-tauri-drag-region` 覆盖范围到工具栏与侧栏空白区。
- [窗口创建时序变化（decorations true）影响 window_state 尺寸恢复] → 现有 `window_state.rs` 只读写尺寸，不依赖装饰状态；走查启动恢复、最小尺寸限制与最大化状态。
- [前端测试对 WindowControls 平台分支的假设] → 组件测试注入平台标记，覆盖「macOS 不渲染」「Windows 渲染」两分支；现有断言按 Windows 语义保留。

## Migration Plan

无数据迁移。发布顺序上，此变更随下个版本一起出；Windows 用户升级后行为与现状一致（D2 分支不改变 Windows 既有路径），macOS 用户获得新材质与新控制点。回滚即回退本变更的提交，无持久化状态需要清理。

## Open Questions

无——平台归属、黄点行为、归档顺序均已与需求方确认；其余为实机走查项，不影响规格与任务拆分。
