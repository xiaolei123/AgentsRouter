# Design: disable-browser-behaviors

## Context

动机见 proposal.md，行为契约见 `specs/desktop-app/window-behavior/spec.md`。影响实现方式的现状与约束：

- **窗口与 WebView**：Tauri 2.13.1 / wry 0.58.2（Windows WebView2）。`src-tauri/tauri.conf.json` 主窗口已无边框、透明、Acrylic，但未设置任何 WebView 浏览器开关，默认允许浏览器快捷键、开发者工具、原生右键菜单、通用自动填充与缩放。
- **Tauri 可配置项**：主窗口配置支持 `browserAcceleratorKeys`（默认 `true`，映射 WebView2 `AreBrowserAcceleratorKeysEnabled`）、`devtools`（未设置时按 debug 默认开启；设为 `false` 会映射 `SetAreDevToolsEnabled(false)`）与 `zoomHotkeysEnabled`（默认 `false`，映射 `SetIsZoomControlEnabled` / `SetIsPinchZoomEnabled`）。wry 另有 `with_default_context_menus(false)`，但 Tauri 2.13 的配置与 Builder 均未暴露；直接通过 `with_webview` 调 WebView2 COM 接口需要 `unsafe`，而工作区 lint 为 `unsafe_code = "forbid"`。
- **前端启动与运行环境**：`src/main.tsx` 负责设置主题并挂载 React；`runningInShell()` 用 `isTauri()` 判断是否在桌面外壳内。`npm run tauri dev`（开发模式）与发布构建都在外壳内，`npm run dev` 浏览器预览与 Vitest 不在外壳内。当前没有任何全局 `keydown`、`contextmenu`、拖放或选择监听。
- **表单与弹窗**：输入控件统一封装在 `src/components/ui/Input.tsx`（`Input` / `Textarea`）；厂商编辑与厂商创建使用 Radix Dialog（弹窗 Portal 到 `body`，打开时 `body` 被设为不可点击、焦点被锁在弹窗内）；VendorsPage 的厂商排序基于 Pointer Events 而非 HTML5 拖放。
- **剪贴板**：已有 `tauri-plugin-clipboard-manager`，Rust 命令 `copy_text` 从系统剪贴板写入；尚无读取命令，前端也没有安装剪贴板插件 JS 包。
- **样式层**：`src/index.css` 用 Tailwind 4，基础样式位于 `@layer base`，工具类位于 `utilities` 层；当前 `::selection` 只定义配色，没有全局 `user-select` 规则。

## Goals / Non-Goals

**Goals:**

- 用「WebView 原生开关 + 外壳内前端捕获层 + CSS 选择策略」关闭浏览器特有的刷新、开发者工具、缩放、导航、右键菜单与全页选中，同时保留输入框编辑能力。
- 为可编辑文本控件提供应用风格右键编辑菜单（剪切 / 复制 / 粘贴 / 全选），剪贴板读取复用已有插件，菜单在弹窗内也可用且不破坏 React 受控值与选区。
- 非内容界面不可选中；接入页地址/代码/测试结果、日志错误详情、服务启动错误原因保持可选中。
- 不新增 npm / Cargo 依赖，不引入 `unsafe`，不改变业务命令与数据模型，不破坏浏览器预览与现有测试。

**Non-Goals:**

- 不拦截操作系统级快捷键（Alt+F4、Win 键、PrintScreen、Ctrl+Alt+Del 等），也不改托盘菜单、窗口控制点与拖拽排序。
- 不为非输入区域提供自定义右键菜单；右键在这些区域只做抑制。
- 不承诺屏蔽 WebView2 原生的密码保存气泡（见 Risks）。
- 不通过 `additionalBrowserArgs` 改写 Chromium 启动参数，不改 CSP、远程调试端口或其他安全配置。
- 不改浏览器 `npm run dev` 预览中的行为；防护只在 Tauri 外壳内生效。

## Decisions

### D1. 原生 WebView 开关

在 `src-tauri/tauri.conf.json` 的主窗口条目中显式加入：

```json
"browserAcceleratorKeys": false,
"devtools": false,
"zoomHotkeysEnabled": false
```

- **作用**：在页面脚本加载前关闭 WebView2 的浏览器快捷键（刷新、查找、打印、保存、F12 等）、开发者工具（含调试与发布构建）与缩放 / 捏合缩放；`devtools: false` 同时保证 `tauri dev` 下也无法用原生方式打开检查器。这些开关由 WebView2 原生设置执行，比纯 JS 拦截更可靠。
- **不选 `additionalBrowserArgs`**：会覆盖 wry 默认的 `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`，且 Chromium 开关无法可靠禁用右键菜单/自动填充，风险大于收益。
- **不选 `with_webview` 原生 COM 设置**：需要 `unsafe` 调用 WebView2 接口，违反工作区 `unsafe_code = "forbid"`；Tauri 2.13 没有暴露 `default_context_menus` 的配置项。右键菜单改由前端捕获 `contextmenu` + `preventDefault` 抑制，在 WebView2/Chromium 中可阻止包括右键菜单键与 Shift+F10 触发的原生菜单。
- **开发模式影响**：配置同时作用于 `tauri dev` 与发布构建；开发调试期间需要检查器时临时改回 `devtools: true` 或使用浏览器预览。

### D2. 外壳内前端防护层

新增 `src/lib/desktopGuards.ts`，在 `src/main.tsx` 中调用 `installDesktopGuards()`；函数内部先判断 `runningInShell()`，不在外壳内时直接返回空清理函数，因此浏览器预览、Vitest 与现有页面测试不受影响。事件全部使用捕获阶段挂载到 `window`，并同时导出纯判定函数便于测试：

- **键盘**：`keydown` 捕获。
  - 可编辑文本控件判定 `isEditableTextTarget`：`textarea`、`contenteditable`、以及类型属于文本输入集合的 `input`（排除 `checkbox/radio/button/submit/reset/file/range/color/image/hidden`）。
  - `Ctrl/Meta+A`：仅当焦点不在可编辑文本控件内时 `preventDefault()` + `stopPropagation()`；输入框内放行，保留全选输入文本。
  - 浏览器快捷键黑名单（与输入框编辑快捷键不冲突）：`F3`、`F5`、`F12`、`Ctrl+R`、`Ctrl+Shift+R`、`Ctrl+F`、`Ctrl+P`、`Ctrl+S`、`Ctrl+U`、`Ctrl+W`、`Ctrl+L`、`Ctrl+O`、`Ctrl+D`、`Ctrl+Shift+I/J/C`、`Ctrl+加号/减号/0`、`Alt+←/→`。判定同时检查 `event.code` 与 `event.key.toLowerCase()`，避免中文输入法或非 QWERTY 布局漏判；命中即阻止默认行为。
  - `Ctrl+C/X/V/Z/A/Y` 等编辑快捷键不在黑名单内。
- **缩放**：`wheel` 捕获且 `passive: false`，`event.ctrlKey` 时 `preventDefault()`，兜底阻止 Ctrl+滚轮缩放。
- **右键**：`contextmenu` 捕获，所有区域一律 `preventDefault()`。若目标为可编辑文本控件，调用已注册的编辑菜单处理器（见 D4），传入目标与指针坐标；键盘触发的 `contextmenu`（`clientX/Y` 为 0）用目标元素的 `getBoundingClientRect()` 左下角作为菜单锚点。非可编辑区域不显示任何菜单。
- **拖放**：`dragover` 与 `drop` 捕获；当 `dataTransfer.types` 含 `Files` 或 `text/uri-list` 时阻止默认行为，防止拖入文件 / 链接导致 WebView 导航；普通文本在输入框内的拖放不受影响。
- **鼠标侧键**：`mouseup` / `auxclick` 捕获，`button` 为 3 或 4 时阻止默认行为（WebView 前进/后退按钮）；与 Alt+←/→ 一起兜底导航。
- **选择兜底**：`selectstart` 捕获；目标不在可编辑控件或可选中内容区域内时 `preventDefault()`，与 D3 的 CSS 规则双保险。安装函数返回清理函数，移除全部监听。

### D3. 文本选择策略

在 `src/index.css` 的 `@layer base` 中增加：

- `body { user-select: none; -webkit-user-select: none; }`，使侧栏、顶栏、按钮、徽标、卡片、表头、日志行等界面文字不可拖选。
- `input, textarea, [contenteditable="true"] { user-select: text; -webkit-user-select: text; }`，保持输入控件正常的鼠标选择与选区操作。

可选中内容使用 Tailwind 的 `select-text` 工具类标记（位于 `utilities` 层，优先级高于 `@layer base`，不会被全局规则覆盖；不使用未分层的 `*` 规则，否则会压过工具类）：

- `ConnectPage.tsx`：两个地址块、访问密钥值、模型胶囊文字、四份接入指引内容（地址、密钥提示、模型提示、代码块）、测试结果面板与测试错误提示。
- `LogsPage.tsx`：尝试轨迹中的失败消息、请求展开后的错误信息。
- `ServerErrorBanner.tsx`：服务启动失败原因文本。
- 其他承载错误详情或可复制数据的区域（例如厂商连通性测试的错误消息）同样添加 `select-text`；不放宽到导航、按钮与卡片说明等 UI 文案。

### D4. 输入框应用内右键编辑菜单

- **组件与数据流**：新增 `src/components/EditContextMenu.tsx`，在 `App` 根部挂载一次（始终存在，覆盖所有页面与 Radix Dialog 内的输入控件）。组件挂载时向 `desktopGuards` 注册右键回调并接收 `{ target, x, y }`，卸载时注销；菜单通过 `createPortal` 渲染到 `document.body`，使用 `fixed` 定位、`z-[60]`（高于 Dialog 的 `z-50`）与 `pointer-events-auto`（抵消 Radix Dialog 打开时给 `body` 施加的 `pointer-events: none`）。
- **范围**：仅 `input`（文本类）与 `textarea`；`disabled` 控件不弹菜单，`readOnly` 控件保留菜单但禁用「剪切」「粘贴」；`checkbox` / `radio` / `select` 等不处理。
- **焦点与选区**：打开菜单时不把焦点移到菜单，保持原输入控件焦点与选区，避免触发 Radix Dialog 焦点锁；菜单项 `onMouseDown` 阻止默认行为，点击不抢焦点。打开时快照目标控件的选区；执行动作前重新聚焦并恢复选区。菜单打开期间在 `window` 捕获阶段处理键盘：↑/↓/Home/End 移动高亮项（跳过禁用项）、Enter/Space 执行、Esc 关闭、Tab 关闭；鼠标悬停同步高亮；使用 `role="menu"` / `role="menuitem"` 与 `aria-disabled`。
- **定位与关闭**：首次布局后测量菜单尺寸，把坐标限制在视口内（预留 8px 边距）；支持指针位置与输入框左下角锚点。点击菜单外部、按 Esc、捕获阶段滚动、窗口失焦或尺寸变化时关闭；关闭后把焦点还给原输入控件（若仍连接在文档中）。
- **动作实现**：新增 `src/lib/textEditing.ts` 封装纯逻辑：
  - 选区读取 / 替换兼容 `input` 与 `textarea`；`type="number"` 等不支持 `selectionStart` 的类型按整个值处理（复制/剪切整个值、粘贴替换整个值、全选调用 `select()`）。
  - **复制**：调用现有 `copyToClipboard`（外壳内走 `copy_text` 命令）。
  - **剪切**：先复制，写入成功后删除选区；复制失败不修改值。
  - **粘贴**：调用新增的 `readClipboardText()` 读取系统剪贴板，再替换选区。优先使用 `document.execCommand('insertText', false, text)`（WebView2 支持，可保留原生撤销栈并触发原生 `input` 事件供 React 同步）；不可用或返回 `false` 时回退为「原生 value setter 赋值 + 派发 `input` 事件」，确保受控 `onChange` 更新且不触发无限循环。
  - **全选**：聚焦控件后调用 `select()`。
  - 粘贴/剪切结果遵循 `maxLength`（若设置）并尽量恢复光标到插入内容末尾。
- **剪贴板读取命令**：在 `src-tauri/src/commands.rs` 新增 `read_text(app: tauri::AppHandle) -> CmdResult<String>`，使用已有 `ClipboardExt::read_text()`，错误码 `clipboard`；在 `lib.rs` 注册。前端 `api.readText()` 调用 `read_text`；`src/lib/clipboard.ts` 增加 `readClipboardText()`，外壳内走命令、浏览器环境回退 `navigator.clipboard.readText()`。不新增 npm/Cargo 依赖、不改能力清单（与现有 `copy_text` 一致，自定义命令无需额外 capability）。
- **文案与测试夹具**：`src/i18n/zh.ts` 增加 `editMenu.cut/copy/paste/selectAll` 四项；`src/test/fixtures.ts` 默认命令表增加 `read_text: () => ''`。

### D5. 关闭表单浏览器辅助

- `Input` 与 `Textarea` 组件在展开 `props` 之前提供默认属性 `autoComplete="off"` 与 `spellCheck={false}`；调用方仍可覆盖。
- 所有密码形态的密钥输入框（厂商创建弹窗的预设密钥输入、`VendorFormDialog` 的密钥输入）显式传 `autoComplete="new-password"` 与 `spellCheck={false}`，避免回填已保存凭据并显示拼写标记。
- 组件测试断言默认属性与密码字段覆盖值。WebView2 原生自动填充开关因 D1 的 `unsafe` 限制不改，属于残余风险。

### D6. 测试与验证策略

- **单元测试**：`src/lib/desktopGuards.test.ts` 覆盖可编辑目标判定、各快捷键黑名单与输入编辑快捷键放行、非输入区 Ctrl+A 阻止、右键阻止与可编辑目标回调坐标、文件/链接拖放阻止、Ctrl+滚轮阻止；`src/lib/textEditing.test.ts` 覆盖选区读写、剪切/粘贴的受控输入更新、只读与 number 输入回退。
- **组件测试**：`src/components/EditContextMenu.test.tsx` 覆盖输入框右键出现菜单、非输入区不出现、无选区禁用剪切/复制、只读禁用剪切/粘贴、粘贴/全选更新受控输入、Esc / 外部点击关闭与键盘导航；模拟 `runningInShell()` 与剪贴板命令。
- **现有测试**：输入组件新增默认属性不改变现有查询；若 `read_text` 不影响现有用例，仅补充夹具；运行 `npm run check`（Rust fmt/clippy/测试 + 前端 lint/typecheck/测试/构建/规格审计）。
- **实机走查**：重启 `npm run tauri dev` 后在主窗口与厂商编辑弹窗内核对：F5/Ctrl+R 不刷新、F12/右键无检查器、右键输入框出现应用菜单且四项可用、右键其他区域无菜单、页面 Ctrl+A 不全选而输入框内全选、非内容区不可拖选、接入页地址/代码与日志错误可选中、Ctrl+滚轮与 Alt+← 无效、拖入文件不跳转、输入无拼写波浪线。确认 `tauri.conf.json` 的开关在 dev 生效。

## Risks / Trade-offs

- **右键与快捷键拦截依赖前端脚本** → 页面加载失败或脚本异常时可能露出原生菜单；刷新/开发者工具/缩放另有 D1 原生开关兜底，菜单抑制作为可接受残余。
- **密码保存气泡无法完全关闭** → 不改 `unsafe` 无法设置 WebView2 `IsPasswordAutosaveEnabled(false)`；应用内表单并非原生 `<form>` 提交，并通过 `autoComplete="new-password"`、`autoComplete="off"` 尽量防止回填与建议；若实机仍出现保存提示，后续需评估放宽 `unsafe` 约束或 wry 配置升级。
- **程序化编辑与撤销栈** → 优先 `execCommand('insertText')` 保留原生撤销；若 WebView2 版本下不可用则回退 value setter，此时菜单粘贴/剪切可能无法被 Ctrl+Z 撤销，但不影响值与状态正确性。
- **Radix Dialog 与自定义菜单层级** → 菜单 Portal 到 `body`，需 `pointer-events-auto` 与高于 Dialog 的 z-index；保持输入框焦点并全局处理菜单键盘，避免焦点锁冲突；实机在厂商编辑弹窗中重点走查。
- **选择样式层叠** → 全局禁用写在 `@layer base`，否则未分层规则会覆盖 `select-text` 工具类；实机核对两类区域。
- **开发模式禁用调试** → `devtools: false` 在 `tauri dev` 下也生效，开发者需要临时改配置或使用浏览器预览；产品行为优先。
- **鼠标侧键/触控板手势** → JS 对侧键是尽力拦截，WebView2 可能在页面未接管前处理；原生已关闭浏览器快捷键，若实机仍有后退现象再评估原生 WebView2 设置方案。

## Migration Plan

无数据或接口迁移。配置与前端代码随版本生效；回滚只需还原 `tauri.conf.json` 的三个开关、移除前端防护与编辑菜单及 `read_text` 命令。发布前需完成 `tauri dev` 实机走查与 `npm run check`。
