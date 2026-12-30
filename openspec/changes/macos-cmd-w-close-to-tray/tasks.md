# Tasks

## 1. 守卫按平台放行 Cmd+W

- [x] 1.1 `src/lib/desktopGuards.ts`：`isBlockedBrowserShortcut` 增加可选平台参数 `{ macOs }`（默认 false）；当 `macOs && metaKey && !ctrlKey && !altKey` 且键为 `w` / `KeyW` 时返回 false，其余判定原样不变。验证：`npx vitest run src/lib/desktopGuards.test.ts` 通过，并新增用例——macOS 上 Cmd+W 不拦截；macOS 上 Cmd+R、Ctrl+W、Ctrl+⌘+W 仍拦截；非 macOS 上 Ctrl+W 与 Cmd+W 仍拦截（与现状一致）
- [x] 1.2 `installDesktopGuards` 的 keydown 处理传入 `{ macOs: isMacOS() }`（来自 `@/lib/window`）；`runningInShell()` 为 false 时仍不安装监听。验证：`npx vitest run src/lib/desktopGuards.test.ts src/lib/window.test.ts` 全部通过，"浏览器预览不安装监听"的现有用例不变
- [x] 1.3 `DESIGN.md` 外壳防护条目（"前端防护"一段）补充：macOS 上 Cmd+W 放行给系统默认菜单的 Close Window，且不得禁用 Tauri 默认应用菜单。验证：DESIGN.md 中出现该说明

## 2. 集成检查

- [ ] 2.1 全量前端检查：`npm run check`（lint + typecheck + test）。验证：命令零失败
  实施记录（2026-12-30，本机 Node v26 / macOS）：本变更相关检查全部通过——lint、typecheck 零错误；vitest 113/114，唯一失败 `SettingsPage`「外观主题」在 HEAD 基线同样失败（Node 26 自带 `localStorage` 全局，vitest 3.2.7 不再拷贝 jsdom 实现），与本变更无关；`npm run check` 另受基线既有问题阻塞（failover 计时用例、规格覆盖表缺 25 条 interface 映射），故未勾选。
- [ ] 2.2 实机验证（前置：用户已退出正在运行的 `/Applications/AgentsRouter.app`，本变更排在 `macos-native-window-experience` 之后）：启动开发构建，依次确认——首次启动后按 Cmd+W 窗口隐藏、出口服务继续处理请求、程序坞图标消失；托盘「显示窗口」恢复后再次 Cmd+W 同样隐藏；Cmd+C / V / A 与 Cmd+Q 行为正常；Cmd+R 不刷新页面。验证：逐条对照 `specs/desktop-app/window-behavior/spec.md` 的四个场景并在本任务勾选时附结论；全程不得出现第二个应用实例

## Workflow follow-up

- 先归档 `macos-native-window-experience`，再归档本变更。
