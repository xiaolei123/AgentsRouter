# Tasks

## 1. 原生 WebView 配置

- [x] 1.1 在 `src-tauri/tauri.conf.json` 的主窗口配置中设置 `browserAcceleratorKeys: false`、`devtools: false`、`zoomHotkeysEnabled: false`；验证：用 Node 读取该 JSON 并断言三项均为 `false`（`node -e "const w=require('./src-tauri/tauri.conf.json').app.windows[0]; if(w.browserAcceleratorKeys!==false||w.devtools!==false||w.zoomHotkeysEnabled!==false) process.exit(1)"`）

## 2. 剪贴板读取与表单辅助

- [x] 2.1 在 `src-tauri/src/commands.rs` 新增 `read_text` 命令（复用已有剪贴板插件，失败映射为 `clipboard` 错误）并在 `src-tauri/src/lib.rs` 注册；前端增加 `api.readText()` 与 `readClipboardText()`，测试夹具增加 `read_text` 默认响应；验证：`cargo check -p agents-router` 与 `cargo clippy -p agents-router --all-targets -- -D warnings` 通过
- [x] 2.2 在 `src/components/ui/Input.tsx` 为 `Input` 与 `Textarea` 提供 `autoComplete="off"` 与 `spellCheck={false}` 默认值，并在厂商创建弹窗与 `VendorFormDialog` 的密钥输入框显式设置 `autoComplete="new-password"`；在 `src/components/ui/ui.test.tsx` 增加默认属性与覆盖断言；验证：`npx vitest run src/components/ui/ui.test.tsx` 通过

## 3. 桌面防护与选择范围

- [x] 3.1 新增 `src/lib/desktopGuards.ts`：实现仅在 `runningInShell()` 时生效的 `installDesktopGuards()`（捕获阶段拦截浏览器快捷键与非输入区 Ctrl+A、Ctrl+滚轮、右键原生菜单、文件/链接拖放、鼠标侧键与不可选区域 `selectstart`，并支持注册可编辑控件右键回调），在 `src/main.tsx` 中安装；新增 `src/lib/desktopGuards.test.ts` 覆盖各快捷键、输入框例外、右键回调、拖放与滚轮；验证：`npx vitest run src/lib/desktopGuards.test.ts` 通过
- [x] 3.2 在 `src/index.css` 的 `@layer base` 增加全局不可选中与输入控件可选中规则；给 `ConnectPage` 地址/密钥/模型/指引代码与测试结果、`LogsPage` 错误详情、`ServerErrorBanner` 启动失败原因及其他错误详情添加 `select-text`；在 `ConnectPage.test.tsx`、`LogsPage.test.tsx`、`App.test.tsx` 增加可选中区域断言；验证：`npx vitest run src/pages/ConnectPage.test.tsx src/pages/LogsPage.test.tsx src/App.test.tsx` 通过

## 4. 输入框右键编辑菜单

- [x] 4.1 新增 `src/lib/textEditing.ts`，实现选区读取、复制 / 剪切 / 粘贴 / 全选、`maxLength` 限制、`number` 输入整值回退与受控 `onChange` 同步；新增 `src/lib/textEditing.test.ts` 覆盖正常输入、只读、数字输入、超长与受控更新；验证：`npx vitest run src/lib/textEditing.test.ts` 通过
- [x] 4.2 新增 `src/components/EditContextMenu.tsx` 并在 `App` 根部挂载一次：Portal 到 `body`、视口内夹取定位、保持输入框焦点与选区、键盘导航与 Esc / 外部点击 / 滚动 / 失焦关闭、只读与无选区禁用规则；在 `src/i18n/zh.ts` 增加 `editMenu.cut/copy/paste/selectAll` 文案并连接 `desktopGuards` 回调；新增 `src/components/EditContextMenu.test.tsx` 覆盖右键输入框弹出、非输入区不弹、菜单项禁用状态、剪切 / 复制 / 粘贴 / 全选、关闭与键盘操作；验证：`npx vitest run src/components/EditContextMenu.test.tsx` 通过

## 5. 文档与集成验证

- [x] 5.1 更新 `README.md`「界面」与 `DESIGN.md` 窗口行为说明，记录禁用的浏览器行为、输入框编辑右键菜单与可选中文本范围；更新 `docs/spec-coverage.md`，为本变更新增规格补齐场景映射，并补齐此前归档后遗漏的 `observability/request-log` 与 `observability/usage-metrics` 场景映射；验证：`node scripts/check-spec-coverage.mjs` 通过且文档描述与实现一致
- [x] 5.2 运行完整质量门禁 `npm run check`，验证 Rust 格式 / clippy / 测试、前端 lint / 类型检查 / 测试 / 构建与规格覆盖审计全部通过
- [x] 5.3 重启 `npm run tauri dev --no-watch` 并实机走查：F5 / Ctrl+R 不刷新；F12 / Ctrl+Shift+I 与右键不出现检查器；输入框右键出现应用菜单且剪切 / 复制 / 粘贴 / 全选正常（含厂商编辑弹窗内）；非输入区域右键无菜单；页面空白处 Ctrl+A 不全选而输入框内 Ctrl+A 全选；非内容区不可拖选且接入页地址/代码与日志错误可选中；Ctrl+滚轮、Alt+← 与拖入文件不缩放 / 后退 / 跳转；输入框无拼写波浪线；验证：逐项观察通过并在交付说明中记录结果
