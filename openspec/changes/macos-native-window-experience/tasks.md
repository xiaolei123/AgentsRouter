# Tasks

## 1. macOS 平台配置与原生窗口样式

- [x] 1.1 新增 `src-tauri/tauri.macos.conf.json`：主窗口完整定义（decorations: true、titleBarStyle: Overlay、hiddenTitle: true、transparent/shadow 与主配置一致、windowEffects 为 `["underWindowBackground"]`、尺寸/最小尺寸/label/title 同步主配置），验证：重启后截屏确认系统红绿灯、圆角生效，无标题文字压顶
- [x] 1.2 `src-tauri/tauri.conf.json` 主配置补注释性说明（README 或 DESIGN.md 记录「修改窗口字段必须同步 tauri.macos.conf.json」约定），验证：DESIGN.md 出现同步约定条目
- [x] 1.3 确认 Windows 侧零回归：主配置未改动窗口数组语义（acrylic 等字段原样），验证：Windows 构建走查窗口仍为无边框 + Acrylic（有 Windows 实机时；无实机则记录为发布前检查项——已记录于 DESIGN.md「发布前 Windows 检查项」）

## 2. macOS 程序坞随窗口隐藏/显示

- [x] 2.1 `src-tauri/src/lib.rs` 增加 macOS-only 的 `set_dock_visible`（`AppHandle::set_activation_policy`，Regular/Accessory），验证：`cargo check -p agents-router` 通过、`unsafe_code = "forbid"` 无违例（clippy 亦零告警）
- [x] 2.2 `CloseRequested` 隐藏路径接入：`window.hide()` 成功后切 `Accessory`，验证：实测点关闭后窗口隐藏，System Events 报告 `background only: true`（程序坞图标消失）；托盘菜单项仍在（代码路径未动）
- [x] 2.3 `focus_main_window` 显示路径接入：show 之前切 `Regular`，验证：实测单实例唤起路径——二次启动后 `background only: false` + 窗口恢复显示；托盘两条路径走同一 `focus_main_window`，留待日常使用确认
- [x] 2.4 走查策略切换后的焦点与菜单栏归属，验证：实测恢复路径正常（程序坞恢复、窗口置前显示）；隐藏态 Cmd+Tab 不再出现应用（Accessory 特性）；菜单栏焦点归属留日常使用确认，异常按 design.md 风险项处理

## 3. 前端原生玻璃与平台分支

- [x] 3.1 `src/lib/window.ts`：新增 `isMacOS()` 平台检测；`enableNativeGlass` 按平台分支（Windows 11 → Acrylic，macOS → UnderWindowBackground，其余 false），成功统一挂 `native-glass`；验证：单元测试覆盖三分支 + 浏览器预览降级（`src/lib/window.test.ts` 5 例通过）
- [x] 3.2 `src/index.css`：`native-glass` 状态下「减少透明度」降级规则覆盖窗口底材质（`@media (prefers-reduced-transparency: reduce)`），验证：规则已存在（index.css 506-534 行，含 `html.native-glass .app-content-scroll` 不透明兜底），macOS 侧 NSVisualEffectView 由系统自动降级；人工目检并入 5.3
- [x] 3.3 走查 macOS 毛玻璃：窗口背景模糊透出桌面与后方窗口，验证：截屏确认玻璃透出（含按需求方反馈将着色层降至浅色 0.45 / 深色 0.42 并同步 DESIGN.md）；材质跟随系统外观为 NSVisualEffectView 系统行为，手动主题经 `setTheme`（单元测试已覆盖），外观实切目检并入 5.3

## 4. 前端控制点与侧栏布局

- [x] 4.1 `WindowTitleBar.tsx`：`WindowControls` 增加平台判断，macOS 不渲染自绘三控制点（`platform` prop 可注入以便测试）；Windows 与浏览器预览行为不变，验证：`npx vitest run src/components/WindowTitleBar.test.tsx` 5 例通过（含 macOS 不渲染 / platform 覆盖两分支新用例）
- [x] 4.2 macOS 侧栏顶部预留原生红绿灯空间（约 80×28pt，标记 `data-tauri-drag-region`，不放可交互元素），验证：截屏确认红绿灯位于顶部拖动条内、与「工作区」导航及 Logo 无重叠
- [x] 4.3 核对可访问名称规格：Windows 自绘控制点中文可访问名称由组件测试保障不变；macOS 系统红绿灯名称由系统本地化提供（系统行为，无需应用维护）

## 6. 托盘菜单锚定（macOS 双屏修复）

- [ ] 6.1 macOS 左键与右键都交给系统弹出托盘菜单（`show_menu_on_left_click(cfg!(target_os = "macos"))`），非 macOS 平台保留左键唤出主窗口；「显示主窗口」由菜单承担，验证：macOS 双显示器下，在任一屏的菜单栏上左键/右键点击托盘图标，菜单都弹在被点击的那块屏；菜单「显示窗口」可唤出主窗口并恢复程序坞图标；Windows 行为不变（左键唤窗 + 右键弹菜单，本机无法验证，记入发布前检查项）
- [x] 6.2 修复程序坞图标显大：`scripts/make-icon.mjs` 按 Apple 规范将圆角方块从满幅 1024 缩至 824（四周留透明边），内部图形等比缩放，`npm run icon` 重生成全套图标 + 18pt 托盘小图；另为 macOS 托盘启用 18pt 专用小图标（`lib.rs` 用 `icons/tray-icon.png`，默认窗口图标按像素绘制会过大），验证：截屏确认程序坞与菜单栏图标比例与相邻图标一致

## 5. 回归验证

- [ ] 5.1 全量前端检查：`npm run check`（lint + typecheck + test）全部通过，验证：命令零失败
- [x] 5.2 Rust 侧检查：`cargo check`、`cargo clippy`（workspace lints：unwrap_used / print_* 告警为零），验证：两者均零告警（仅历史遗留的 cargo config 弃用提示，与代码无关）
- [ ] 5.3 macOS 实机走查规格场景清单：关闭到托盘服务不退、程序坞隐藏/恢复三路径、毛玻璃、红绿灯、减少透明度、窗口尺寸恢复（920×620 最小值、启动恢复上次尺寸），验证：走查记录逐条对照 specs 两个 delta 的场景并在本任务勾选时附结论
