# Tasks

## 1. 产品事实与全局设计基础

- [x] 1.1 依据 `README.md` 与本次已确认需求创建 `PRODUCT.md`（用户、任务、能力、约束、平台、品牌与待确认项），不发明用户画像、数据或商业声明；验证：逐条对照 README 与提案，无无依据内容，平台记录为 Windows 桌面（Tauri）。
- [x] 1.2 在 `src/index.css` 定义浅色 `:root` 与 `@media (prefers-color-scheme: dark)` 的语义 token（窗口 / 面板 / 凹槽 / 三档文字 / 分隔线 / 焦点与实心强调色 / 链接 / 状态色 / 图表色板 / 品牌色）并用 Tailwind 4 `@theme inline` 映射为工具类；设置系统字体栈、13px 正文与等宽数字；验证：`npm run build` 通过，用临时对比度计算确认 `label`、`label-2`、`label-3`（白底）、`success`、`warning`、`danger`、`accent-solid` 白字及深色对应组合均 ≥4.5:1，并记录数值。
- [x] 1.3 在 `src/index.css` 补充全局基础样式：根容器冷色渐变底、`color-scheme`、`::selection`、细滚动条、Lucide 图标描边、`--ease-out` 与 `--shadow-float`、`page-in` / `overlay-in` / `sheet-in` / `pulse-soft` 关键帧，以及 `prefers-reduced-motion`、`prefers-reduced-transparency`、`prefers-contrast` 媒体查询；验证：`npm run build` 通过，浏览器 DevTools 模拟三个媒体特性时位移 / 缩放关闭、侧栏和顶栏降级为不透明、边框加深。
- [x] 1.4 创建 `DESIGN.md` 初稿，记录视觉立场（系统设置 / 活动监视器参照、路由链母题）、语义 token 表、字体与空间规则、立体规则和降级媒体查询；验证：文档中的 token 名与数值同 `src/index.css` 一致，且不含未确认的视觉方向。

## 2. 共享控件重做

- [x] 2.1 重做 `Button`、`Card`（含 `CardTitle` / `CardDescription`）、`Badge`、`CopyButton`：macOS 尺寸与圆角、实心强调色主按钮、发丝边分组面板、语义徽标、按压 `scale(0.97)` 与统一焦点环，保持全部 props、可访问名称与 `aria-busy`；验证：`npx vitest run src/components/ui/ui.test.tsx` 与 `npm run typecheck` 通过，预览中默认 / 悬停 / 聚焦 / 按下 / 禁用 / 加载状态齐全。
- [x] 2.2 重做 `Input`、`Textarea`、`Field`、`Label`、`NativeSelect`、`Switch`：32px 控件、7px 圆角、凹槽与焦点环、`invalid` 错误状态、绿色开关与 180ms 滑块过渡，保留所有 label 关联与 `role="switch"`；验证：`npx vitest run src/components/form/FormField.test.tsx src/components/ui/ui.test.tsx` 通过，键盘 Tab 聚焦可见焦点环。
- [x] 2.3 重做浮层与选择类控件：`Dialog`（含 `ConfirmDialog`、遮罩模糊、sheet 浮现动画、吸底操作栏、圆形关闭按钮）、`Select`、`DropdownMenu`、`Tooltip`、`Tabs` / 分段控件共用样式、`Notice`；保留 Radix 角色、焦点锁、Esc 关闭与 `role` 透传；验证：`npx vitest run src/components/ui/ui.test.tsx src/App.test.tsx` 通过，弹窗打开 / 关闭不阻塞输入。
- [x] 2.4 重做 `ServiceStatusPill` 与 `ServerErrorBanner` 的紧凑胶囊与警示条：状态点 + 文本 + 等宽地址、窄宽度省略地址但保留完整 `aria-label`、保留 `role="status"`（名「出口服务状态」）与 `data-testid="server-error-banner"`；验证：`npx vitest run src/App.test.tsx` 通过。

## 3. 窗口外壳与导航

- [x] 3.1 新增 `src/lib/window.ts`：动态导入 `@tauri-apps/api/window`，在 `runningInShell()` 与 `try/catch` 内封装最小化、切换最大化、关闭、查询最大化与监听窗口尺寸变化；更新 `src-tauri/tauri.conf.json` 主窗口为 `decorations: false`、`shadow: true`，在 `src-tauri/capabilities/default.json` 补充 `core:window:allow-is-maximized`（如 `onResized` 需额外权限一并补充）；验证：`npm run typecheck` 通过，`npx tauri info` 或 `cargo check -p agents-router` 加载配置成功，浏览器环境调用不抛错。
- [x] 3.2 新增 `src/components/WindowTitleBar.tsx`，导出 `WindowControls`（红黄绿 12px 圆点、悬停 SVG 符号、中文 `aria-label` 与 `title`、可访问名称随最大化状态切换）和 `WindowToolbar`（52px 粘性毛玻璃顶栏、`data-tauri-drag-region`、双击放大 / 还原且只切换一次、`h1` 当前页标题、右侧 `ServiceStatusPill`）；新增 `src/components/WindowTitleBar.test.tsx` mock `@/lib/window` 覆盖控制点名称、点击调用与放大 / 还原名称切换；验证：`npx vitest run src/components/WindowTitleBar.test.tsx` 通过。
- [x] 3.3 重构 `src/App.tsx` 外壳：全高毛玻璃侧栏（顶部控制点与拖动区、品牌区、工作区 / 观测分组导航、底部设置与本机说明）、主区独立滚动容器 + 粘性顶栏 + 居中内容区（max-width 1120、响应式内边距）、页面切换淡入；将 `PageHeader` 改为只渲染说明与操作按钮的导语行，并同步移除七个页面传入的 `title`（`h1` 由 `WindowToolbar` 基于 `NAV_ITEMS` 渲染）；验证：`npx vitest run src/App.test.tsx` 通过（含 `h1` 名称、七个导航按钮、`aria-current` 断言），页面中不再出现重复一级标题，窗口宽 920px 时无页面级横向滚动。
- [x] 3.4 在浏览器预览中检查外壳滚动层次与窄窗口表现：内容从顶栏下方滚过并被模糊，920px 宽度下侧栏收窄到 200px、主内容内边距降到 20px，顶栏标题与状态仍清晰；验证：在 1120px 与 920px 两个宽度目视确认，执行 `document.documentElement.scrollWidth <= document.documentElement.clientWidth` 为真。

## 4. 图表与统计页

- [x] 4.1 改造 `src/components/charts/StackedBarChart.tsx`、`HorizontalBarChart.tsx`、`DonutChart.tsx`：网格与轨道改用语义 token、坐标轴文字随主题、柱段圆角、图例圆点、等宽数字，保留 `role="img"`、`aria-label`、`<title>` 与全部 `data-testid`；验证：`npx vitest run src/pages/StatsPage.test.tsx` 通过。
- [x] 4.2 重排 `src/pages/StatsPage.tsx`：分段控件（今日 / 近 7 天）+ 刷新按钮、单块分组面板承载 6 个指标格（窄 2 列 / 中 3 列 / 宽 6 列，发丝线分隔）、两张趋势图整行、下方 2x2 排行与分布图表、色值全部改为 Apple 系统色板 token、空状态更新；验证：`npx vitest run src/pages/StatsPage.test.tsx` 通过，`metric-*`、`chart-*`、`stats-empty` 与 `aria-pressed` 断言保持可用。

## 5. 厂商页、模型页与厂商表单

- [x] 5.1 重排 `src/pages/VendorsPage.tsx`：导语行 + 分组面板中的厂商行卡片（拖拽把手与紧凑上移 / 下移、渐变字母头像、名称与状态徽标、密钥 / 代理 / 协议地址元信息、发丝分隔的启用开关与分行操作按钮），保留 `vendor-card-*`、`vendor-drag-*`、全部按钮可访问名、拖拽与上下移动行为、测试结果 `role="status"`；验证：`npx vitest run src/pages/VendorsPage.test.tsx` 通过。
- [x] 5.2 重排 `src/pages/vendors/VendorFormDialog.tsx`：复用新 Dialog，按「基础信息 → 协议地址 → 代理与超时 → 高级选项」分组排版，保留 `<details>`、全部字段 id / 标签、`plaintext-notice`、测试按钮与保存行为；验证：`npx vitest run src/pages/VendorsPage.test.tsx` 通过（自定义厂商、编辑厂商用例）。
- [x] 5.3 重排 `src/pages/ModelsPage.tsx`：筛选条改为厂商原生下拉 + 分段控件 + 右侧计数；表格放入分组面板（凹槽表头、发丝分行、悬停高亮、隐藏行降透明度、能力文本保留原文案、操作列文字 + 图标按钮带 Tooltip）；手动添加与能力编辑弹窗跟随新样式；验证：`npx vitest run src/pages/ModelsPage.test.tsx` 通过，`model-row-*` 与全部按钮名、字段标签不变。

## 6. 路由、日志、接入与设置页

- [x] 6.1 新增纯展示组件 `src/components/TargetChain.tsx`（按顺序渲染目标胶囊、健康状态点与连接箭头，异常目标带文字说明），并重排 `src/pages/RoutesPage.tsx`：厂商优先级序号行、公开路由目标链卡片、排除 / 可排除发丝分隔操作区、别名卡片与目标编辑弹窗；验证：`npx vitest run src/pages/RoutesPage.test.tsx` 通过，`vendor-order-list`、`route-card-*`、`alias-card-*` 与全部按钮名不变。
- [x] 6.2 重排 `src/pages/LogsPage.tsx`：当日用量双栏表格、保留原生筛选下拉与计数、单个分组面板内的日志行（细线分隔、展开箭头旋转）与内嵌详情（时间线式尝试轨迹、转换损失、用量网格、错误提示）；验证：`npx vitest run src/pages/LogsPage.test.tsx` 通过，`role="list"`（请求日志列表）、`log-row-*`、`aria-expanded`、`log-usage`、`usage-by-vendor` / `usage-by-model` 不变。
- [x] 6.3 重排 `src/pages/ConnectPage.tsx`：连接信息三行复制卡片（凹槽 + 显示 / 复制按钮）、模型名胶囊、分段样式指引标签页、凹槽代码块与步骤圆点、发送测试表单与结果面板（尝试胶囊链复用路由链语法）；验证：`npx vitest run src/pages/ConnectPage.test.tsx` 通过，`addr-no-v1`、`addr-v1`、`access-key-value`、`guide-*`、`outlet-test-result`、`key-check-off` 与全部 `role="tab"` 名称不变。
- [x] 6.4 重排 `src/pages/SettingsPage.tsx`：按 macOS 系统设置分组（服务、监听与路由、访问密钥、启动与数据），整行开关、标签在左控件在右、发丝线分行、底部发丝线上的保存按钮与已保存状态；保留全部 `data-testid`、字段标签、按钮名、`role="switch"` 与风险提示；验证：`npx vitest run src/pages/SettingsPage.test.tsx` 通过。

## 7. 集成验证、视觉走查与设计文档

- [x] 7.1 核对并记录浅色 / 深色全部文字与状态色组合对比度（正文、次要文字、占位符、状态文字、实心强调按钮白字），不达标时只调整 token；验证：临时对比度计算输出全部 ≥4.5:1，数值补入 `DESIGN.md`。
- [x] 7.2 运行完整前端检查：`npm run test`（现有 53 个测试 + 新增标题栏测试全部通过）、`npm run typecheck`、`npm run lint`、`npm run build`；验证：四条命令全部零错误退出。
- [x] 7.3 用独立 `identifier` 的临时 Tauri 配置启动开发窗口（避免与正式实例单实例冲突、不动真实数据目录），在 1120×780、最大化与最小 920×620 下分别截取浅色 / 深色七个页面、弹窗、下拉 / 菜单、启动失败、空状态与统计空态；验证：逐张检查无溢出、遮挡、错位、横向滚动与对比度问题，发现的问题修完并重新截图确认。
- [x] 7.4 走查窗口行为：标题栏拖动、双击放大 / 还原只切换一次、红点隐藏到托盘且出口继续运行、黄点最小化、绿点放大 / 还原且可访问名称同步、四边 / 四角缩放、最小尺寸 920×620、键盘 Tab 焦点可见；验证：逐项操作确认并在走查记录中写明结果（含圆角 / 阴影实际表现与是否需要降级）。
- [x] 7.5 运行仓库统一检查 `npm run check`（Rust 格式 / clippy / 测试 + 前端 lint / 类型检查 / 测试 / 构建）；验证：全部通过、零警告。
- [x] 7.6 将页面排版规则、控件状态、验证后的对比度数值与窗口行为走查结论写入 `DESIGN.md`，核对 `PRODUCT.md` 中待确认项并与用户确认；验证：两份文档与实际代码、截图一致，无过期占位内容。

## Workflow follow-up

- 计划评审通过并完成实现与全部验证后，使用 openspec-archive-change 归档本次变更并同步 `desktop-app/interface` 主规格。
