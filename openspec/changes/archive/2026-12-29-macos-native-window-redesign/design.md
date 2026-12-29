# Design: macos-native-window-redesign

## Context

动机与范围见 proposal.md；行为契约见 `specs/desktop-app/interface/spec.md`。这里只记录影响实现方式的现状与约束：

- **技术栈**：界面为 React 18 + TypeScript + Vite + Tailwind CSS 4 + Radix 原语 + TanStack Query；桌面外壳为 Tauri 2（Windows 优先，WebView2）。界面全部位于 `src/`，外壳配置位于 `src-tauri/`。
- **窗口现状**：`src-tauri/tauri.conf.json` 使用系统默认标题栏（`decorations` 默认 true），窗口 1120×780、最小 920×620；关闭窗口由 `src-tauri/src/lib.rs` 的 `CloseRequested` 拦截并隐藏到托盘，出口服务继续运行。
- **已有权限**：`src-tauri/capabilities/default.json` 已声明 `allow-start-dragging`、`allow-minimize`、`allow-unminimize`、`allow-toggle-maximize`、`allow-close`、`allow-show`、`allow-set-focus`；读取最大化状态需要补充 `core:window:allow-is-maximized`（生成 schema 中已确认存在该权限）。
- **主题现状**：`src/lib/theme.ts` 的 `useSystemTheme` 监听 `prefers-color-scheme` 并写入 `<html data-theme>`；界面使用 Tailwind 默认 `neutral` / `teal` 色板加逐处 `dark:` 变体，`src/index.css` 只有字体与高度设置。
- **现有控件**：`Button`、`Card`、`Dialog`（含 `ConfirmDialog`）、`Input` / `Textarea`、`Field`、`NativeSelect`、`Select`、`Switch`、`Tabs`、`Notice`、`DropdownMenu`、`Tooltip`、`CopyButton` 已具备完整 props 与测试；页面均通过 `PageHeader` 渲染自己的 `h1`，与顶栏标题会重复。
- **测试约束**：现有 53 个 Vitest + Testing Library 测试依赖角色（`navigation` 名「主导航」、`heading` level 1、`status`、`list`、`dialog`、`tab`、`switch` 等）、文案与 `data-testid`（`vendor-card-*`、`model-row-*`、`log-row-*`、`route-card-*`、`metric-*`、`chart-*` 等）。改版必须保持这些可观察契约，不改测试断言。
- **工程现状**：仓库没有初始化 git，回滚不能依赖版本控制；改动需收敛在界面与外壳配置内。不新增 npm / Cargo 依赖。项目没有现成的 `PRODUCT.md` / `DESIGN.md`。

## Goals / Non-Goals

**Goals:**

- 在 Windows 上获得可信的 macOS 原生窗口观感：无边框自绘标题栏、红黄绿控制点、毛玻璃侧栏 / 顶栏、系统语义色、系统字体层级，以及「系统设置 / 活动监视器」式的分组排版。
- 用一套语义 token 同时服务浅色 / 深色外观，替换散落的 `teal-*` / `neutral-*` / `dark:*` 类名，后续扩展不再重复造色。
- 建立统一的产品视觉语言：路由链与尝试轨迹贯穿路由、日志与接入页，让「自动故障转移」成为可识别的界面特征。
- 共享控件状态完整、动效克制、键盘与读屏可用；既有功能、文案、测试与性能不回退。
- 留下可维护的设计依据：`PRODUCT.md` 记录产品事实，`DESIGN.md` 记录 token 与组件规则。

**Non-Goals:**

- 不启用透明窗口、系统级 Mica / Acrylic 或 vibrancy 插件；毛玻璃只在窗口内部用 CSS 实现。
- 不新增功能（手动主题切换、全局搜索、命令面板、通知中心等）；不改写现有文案与信息架构中的页面名称。
- 不改 `crates/ar-core`、`src-tauri/src/`、IPC 命令、数据库与网络行为。
- 不引入动画库、组件库或图标库；不生成位图界面稿作为构建依据（本界面属于工具类 Operate 模式，按代码与实机截图迭代）。
- 不为 macOS 单独打包或适配原生 `titleBarStyle`；本次面向 Windows WebView2，但 CSS 方案天然跨平台。

## Decisions

### D0. 视觉方向：macOS 原生窗口，而不是给网页换皮

- **参照对象**：macOS「系统设置」的侧栏 + 顶栏 + 分组面板、活动监视器的工具栏与密集表格、控制台的日志列表与详情、Apple HIG 的材质与层级。只借它们的结构、材质与控件语法，不照搬任何具体应用的品牌元素。
- **视觉立场**：窗口整体是冷静的冷中性灰，交互色只用 macOS 系统蓝，绿 / 橙 / 红只用于健康与结果；通过「分组面板 + 发丝线 + 极轻投影」建立层级，而不是靠更多颜色或更重的卡片阴影。页面应像桌面工具，而不是营销页：没有大标题横幅、没有装饰性眉题、没有同尺寸图标卡片网格。
- **产品母题（路由链）**：把「一个出口，多厂商有序回退」做成可复用的路由链语言——有序目标胶囊由箭头连接，胶囊内含健康状态点、厂商名、上游模型与协议；日志的尝试轨迹和接入页测试结果沿用同一语法。它是页面信息的一部分，不额外增加装饰。
- **页面结构语法**：每个页面 = 顶栏「当前页标题 + 服务状态」+ 页首「一句说明 + 操作按钮」+ 若干分组面板。面板内部用发丝线分行，不再把每个区块做成同质卡片。
- **非目标校准**：不采用紫色渐变、霓虹发光、玻璃拟态堆叠、拟物图标、emoji 图标、厚重阴影或大面积高饱和色块。

### D1. 无边框窗口与自绘标题栏

- **配置**：`src-tauri/tauri.conf.json` 主窗口增加 `"decorations": false`、`"shadow": true`，保留 `width / height / minWidth / minHeight` 与 `resizable: true`。
- **组件**：新增 `src/components/WindowTitleBar.tsx`，导出：
  - `WindowControls`：红黄绿三个 12px 圆点，左上角水平排列，间距 8px，外圈 16px 命中区；悬停时显示对应的 SVG 符号（关闭 ×、最小化 −、放大/还原对角箭头），不仅靠颜色区分；中文 `aria-label` 与 `title`。
  - `WindowToolbar`：主区 52px 高粘性顶栏，空白区域为拖动区；左侧 `h1` 显示当前页名称，右侧 `ServiceStatusPill`。
- **窗口 API 封装**：新增 `src/lib/window.ts`，用动态 `import('@tauri-apps/api/window')` 获取 `getCurrentWindow()`，在 `runningInShell()` 与 `try/catch` 保护下提供 `minimizeWindow`、`toggleMaximizeWindow`、`closeWindow`、`isWindowMaximized`、`onWindowResized`。Vitest/jsdom 与浏览器 `vite dev` 下调用不抛错、不崩溃。
- **拖动与双击**：侧栏顶部控制点区域与主区顶栏空白区域使用 `data-tauri-drag-region`；控制点、状态胶囊、按钮不参与拖动。实现时先验证 Tauri 内置双击拖动区是否已触发最大化：若已触发，不再额外绑定 `onDoubleClick`，避免双重切换；若未触发，再显式绑定并 `preventDefault`，确保双击只切换一次。
- **最大化状态**：首次挂载后异步查询 `isWindowMaximized()`，并监听窗口尺寸变化（`onResized` 或 DOM `resize` 去抖 100ms）同步 Windows 贴靠、双击标题栏、系统菜单等外部变化；放大/还原按钮的 `aria-label` 随状态在「放大窗口」「还原窗口」间切换。
- **关闭语义**：红色按钮调用 `getCurrentWindow().close()`，由既有 `CloseRequested` 拦截隐藏到托盘，服务继续运行；Rust 侧不改。
- **权限**：`src-tauri/capabilities/default.json` 增加 `core:window:allow-is-maximized`；若使用 Tauri 的 `onResized`，确认事件监听权限已包含在 `core:default` 中，否则补充对应权限。
- **圆角与阴影的诚实处理**：Windows 11 上无边框窗口的 DWM 圆角与阴影表现取决于 `tao` / WebView2 版本。实现后在目标系统走查：若圆角与阴影正常则保持；若四角为直角但阴影正常，保持不透明方角（Windows 风格）而不强行启用透明窗口；只有确认无闪烁且缩放正常时才考虑透明圆角方案。
- **备选**：保留系统标题栏只改内部样式（被否：无法得到 macOS 窗口外壳）；使用 `titleBarStyle: Overlay`（被否：只在 macOS 生效）；引入第三方标题栏插件（被否：新增依赖）。

### D2. 窗口材质与滚动层次（仅 CSS）

- **选择**：窗口保持不透明。根容器铺一层非常轻的冷色底（浅色 `#E9EBEF -> #F2F2F7`，深色 `#18181B -> #1C1C1E`），让侧栏 / 顶栏的半透明材质有东西可折射。侧栏与顶栏使用 `rgba` 底色 + `backdrop-filter: blur(30px) saturate(180%)`；主内容区使用窗口底色，分组面板使用不透明面板色。
- **滚动结构**：侧栏固定全高；主区是独立滚动容器，顶栏 `position: sticky; top: 0` 放在滚动容器内，内容从顶栏下方滚过，由模糊与发丝底边保持可读。不监听滚动位置，不做透明度随滚动变化。
- **降级**：`prefers-reduced-transparency: reduce` 时侧栏 / 顶栏改为不透明面板色并去掉 `backdrop-filter`；`prefers-contrast: more` 时分隔线与控件边框改为高对比不透明色；`prefers-color-scheme` 切换时颜色过渡不超过 150ms，避免亮度突变。
- **性能**：`backdrop-filter` 只用于侧栏与顶栏两块固定区域，不随滚动改变模糊半径；不给每个卡片加模糊。
- **备选**：`transparent: true` + `windowEffects: [mica]`（被否：WebView2 透明窗口有白闪、命中测试与远程桌面兼容风险，且无法稳定截图验证）。

### D3. 语义 token、字体与空间（`src/index.css`）

- **实现方式**：在 `:root` 定义浅色变量，在 `@media (prefers-color-scheme: dark)` 覆盖深色变量；用 Tailwind 4 的 `@theme inline` 映射成语义工具类（`bg-window`、`bg-panel`、`text-label`、`text-label-2`、`border-separator`、`bg-accent-solid`、`text-danger` 等），组件不再写 `dark:` 链。
- **语义色表**（已用 WCAG 公式核算关键组合）：

| Token | 浅色 | 深色 | 用途 |
| --- | --- | --- | --- |
| `--color-window` | `#F2F2F7` | `#1C1C1E` | 窗口底、主内容区 |
| `--color-panel` | `#FFFFFF` | `#2C2C2E` | 分组面板、输入框、浮层 |
| `--color-fill` | `rgba(120,120,128,0.10)` | `rgba(255,255,255,0.08)` | 凹槽、表头、分段轨道、进度轨道 |
| `--color-label` | `#1D1D1F` | `#F5F5F7` | 主文字（15.1:1 / 12.8:1） |
| `--color-label-2` | `#636366` | `#A1A1A6` | 次要文字（窗口底 5.37:1 / 面板 5.42:1） |
| `--color-label-3` | `#75757A` | `#98989D` | 仅用于面板上的占位符（4.58:1 / 4.85:1）与装饰图标 |
| `--color-separator` | `rgba(60,60,67,0.16)` | `rgba(255,255,255,0.14)` | 发丝分隔线、面板边框 |
| `--color-accent` | `#007AFF` | `#0A84FF` | 焦点环、选中底、进度、图标强调 |
| `--color-accent-solid` | `#0066D6` | `#0A6ED6` | 主按钮 / 选中导航项底（白字 5.42:1 / 4.98:1） |
| `--color-accent-soft` | `rgba(0,122,255,0.12)` | `rgba(10,132,255,0.16)` | 选中行、提示底、信息条 |
| `--color-link` | `#0066CC` | `#4DA3FF` | 链接文字（白底 5.57:1 / 深色面板 5.31:1） |
| `--color-success` | `#1F7A34` | `#30D158` | 成功 / 健康文字与图标（白底 5.4:1 / 深色面板 6.89:1） |
| `--color-success-fill` | `#34C759` | `#30D158` | 开关轨道、状态点、图表 |
| `--color-warning` | `#B25000` | `#FF9F0A` | 警告文字与图标（白底 5.2:1 / 深色面板 6.78:1） |
| `--color-warning-fill` | `#FF9500` | `#FF9F0A` | 警告点、图表 |
| `--color-danger` | `#D70015` | `#FF6961` | 危险 / 失败文字与图标（白底 5.38:1 / 深色面板 4.94:1） |
| `--color-danger-fill` | `#FF3B30` | `#FF453A` | 错误点、图表 |
| `--color-brand` | `#0D9488` | `#2DD4BF` | 仅用于侧栏品牌图标，不参与交互 |

- **图表色板**（按系列固定顺序分配，图例始终同时给出文字）：
  - 浅色：蓝 `#007AFF`、绿 `#34C759`、橙 `#FF9500`、红 `#FF3B30`、紫 `#AF52DE`、青 `#30B0C7`、靛 `#5856D6`、黄 `#FFCC00`、粉 `#FF2D55`。
  - 深色：蓝 `#0A84FF`、绿 `#30D158`、橙 `#FF9F0A`、红 `#FF453A`、紫 `#BF5AF2`、青 `#40C8E0`、靛 `#5E5CE6`、黄 `#FFD60A`、粉 `#FF375F`。
- **字体**：`--font-sans: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif`；`--font-mono: "SF Mono", "Cascadia Mono", "Consolas", monospace`。正文与控件 13px / 行高 1.5；次要说明与提示 12px；顶栏 `h1` 17px / 600 / 负字距 -0.01em；面板小节标题 13px / 600；指标数字 24px / 600 且 `font-variant-numeric: tabular-nums`；图表轴文字 11px。系统字体缺失时自然回退到 Segoe UI Variable / 微软雅黑。
- **空间与圆角**：4px 基准节奏。控件高 28 / 32 / 36px（sm / md / lg）；面板内边距 16px；页面左右 28px（窄窗口 20px）；页面区块间距 24px，区块内 12px；行高 40–44px。圆角：控件 7px、面板 12px、弹窗 14px、胶囊 999px。
- **立体规则**：分组面板只用 1px 发丝边或单独用极轻阴影，不叠加「1px 边框 + 大阴影」；只有浮层（弹窗、下拉、菜单、提示）使用 `--shadow-float: 0 12px 32px rgba(0,0,0,0.16), 0 2px 8px rgba(0,0,0,0.08)`（深色适当加深）。卡片内不再嵌套带边框卡片。
- **全局基础**：`::selection` 用强调色 22% 底；细滚动条（10px，透明轨道、圆角半透明滑块，悬停加深）；Lucide 图标统一 `stroke-width: 1.75`；数字使用等宽数字；正文与代码区允许选择，控件保持指针光标；`prefers-reduced-motion` 下见 D8。
- **备选**：保留 Tailwind 默认色板并逐页补 `dark:`（被否：改版散乱、后续难维护）；覆盖 `teal` / `neutral` 色阶（被否：语义不清，无法表达面板、材质层与不同的蓝）。

### D4. 应用外壳布局

```
+----------------------+--------------------------------------------------+
| [o o o]  drag area   |  h1 当前页标题            [服务状态胶囊]  drag  |  toolbar 52px, sticky + blur
+----------------------+--------------------------------------------------+
| [icon] AgentsRouter  |                                                  |
|        统一 AI 出口  |   <main> max-width 1120, px 28, py 24            |
|                      |                                                  |
| 工作区               |   页首说明 ........................ [主操作]     |
|   厂商               |                                                  |
|   模型               |   +------------------------------------------+   |
|   路由               |   | 分组面板：发丝边 / 12px 圆角 / 16px 内边距 |   |
|   接入               |   +------------------------------------------+   |
| 观测                 |                                                  |
|   日志               |   +------------------------------------------+   |
|   统计               |   | 分组面板                                  |   |
|                      |   +------------------------------------------+   |
| 设置                 |                                                  |
| 本机保存说明         |        独立滚动容器，内容从顶栏下方穿过            |
+----------------------+--------------------------------------------------+
   sidebar 232px, 全高, 毛玻璃
```

- **侧栏**：宽 232px（窗口宽度 < 980px 时收窄到 200px）；顶部 48px 控制点区 + 拖动；品牌区使用 28px 圆角应用图标（青绿底 + 白色路由图标）、13px 字重 600 的「AgentsRouter」与 11–12px 次要文字「统一 AI 出口」。分组标题为 12px `text-label-2`，导航项高 32px、圆角 7px、图标 16px；当前项使用 `bg-accent-solid text-white`，悬停项使用 `bg-fill`；底部「设置」固定在侧栏尾部，下面保留「所有配置与日志只保存在本机」小字。
- **顶栏**：高 52px，粘性定位在内容滚动容器顶部；左侧 `h1` 17px / 600；右侧 `ServiceStatusPill`；背景毛玻璃 + 底边发丝线。空白区域可拖动、双击放大/还原。
- **内容区**：`max-w-[1120px] mx-auto w-full px-7 py-6`；页面切换用 `key={page}` 触发 160ms 淡入 + 4px 上移（只动 `opacity` / `transform`）。
- **标题去重**：`PageHeader` 改为「页面导语行」：左侧说明文字（13px `text-label-2`，最大宽度约 72ch），右侧操作按钮；不再渲染 `h1`。`h1` 只在 `WindowToolbar` 出现，内容取 `NAV_ITEMS` 当前项文案；`App.test.tsx` 中 `heading level 1` 断言继续成立。
- **导航顺序**：`NAV_ITEMS` 拆为两组渲染，但七个按钮仍在同一个 `<nav aria-label="主导航">` 内，`aria-current="page"`、按钮名称与点击行为不变。
- **服务状态胶囊**：运行中 = 绿色状态点 + 「运行中」+ 等宽字体地址；未启动 = 红色/灰色点 + 「未启动」；启动中 = 中性点（可轻微呼吸动画，减少动态效果时静止）。宽度不足时隐藏地址只保留状态词，完整地址始终在 `aria-label` 中；保留 `role="status"` 与「出口服务状态」名称。
- **启动失败横幅**：保留 `ServerErrorBanner` 与 `data-testid="server-error-banner"`，视觉改为内容区顶部的 macOS 警示条（浅红底 + 发丝边 + 修改端口按钮），位于顶栏之下，不遮挡服务状态。

### D5. 共享控件重做（保留组件 API 与测试契约）

- **Button**：保留 `variant`（primary / secondary / ghost / danger / link）、`size`（sm / md / lg / icon）与 `loading`。高度 sm 28px、md 32px、lg 36px、icon 32px；圆角 7px；字号 13px / 500。primary 使用 `bg-accent-solid text-white` 加细内高光（`inset 0 1px 0 rgba(255,255,255,0.18)`）；secondary 为面板底 + 发丝边 + 极轻底部阴影（`0 1px 1px rgba(0,0,0,0.04)`）；ghost 透明底、悬停 `bg-fill`；danger 使用 `text-danger` + `bg-danger/10` 悬停；link 使用 `text-link`。所有按钮 `active:scale-[0.97]`、`transition-transform duration-100`；`focus-visible` 统一 3px `accent/35` 焦点环；disabled 降透明度且不响应悬停。加载中保留转圈并禁用，保持 `aria-busy`。
- **Card / Badge**：`Card` 改为 12px 圆角、`bg-panel`、1px `border-separator`、无宽阴影；新增可选的 `inset` 变体用于面板内的凹槽区域（`bg-fill`、无边框）。`Badge` 保持胶囊形，12px / 500，带语义底色（对应色的 10–14% 透明底 + 对应语义文字 + 同色 20% 边框）；可带 6px 状态圆点。`CardTitle` 13px / 600，`CardDescription` 12px `text-label-2`。
- **Card 分组面板**：新增 `Panel` / `PanelHeader` / `PanelRow` 风格的局部结构（可直接用 `Card` + 工具类实现，不强制新文件），用于「系统设置」式分组：面板头 16px 内边距，行间发丝线缩进 16px，行内左右布局、右侧控件对齐。避免卡片套卡片。
- **Input / Textarea / NativeSelect**：高 32px、圆角 7px、`bg-panel`、1px `border-separator`、13px 文字、占位符 `text-label-3`；聚焦时边框变 `accent` 并显示 3px `accent/35` 光环；`invalid` 使用 `danger` 边框与光环；disabled 降透明度。`NativeSelect` 使用 16px 下拉箭头 SVG，`text-label-2` 描边色，两种外观可读。`Textarea` 默认 12px/1.5 行高，非等宽场景显式加 `font-sans`。
- **Field / Label**：标签 12px / 500 `text-label-2`，必填星号为 `text-danger`；说明与错误 12px，错误用 `text-danger` 并保留 `role="alert"`；字段间距 6px。
- **Switch**：轨道 38×22px、圆钮 18px、内边距 2px；关闭时 `bg-separator` 偏深中性，开启时 `bg-success-fill`；圆钮带 1px 细阴影；`transition-transform 180ms cubic-bezier(0.34,1.56,0.64,1)`（仅滑块落位的轻微回弹）；`focus-visible` 3px 光环；保留 Radix `role="switch"` 与 `aria-label`。
- **Tabs / 分段控件**：`TabsList` 改为 macOS 分段控件：外层 `bg-fill`、圆角 8px、内边距 2px；激活项 `bg-panel` + 极轻阴影 + `text-label`；非激活 `text-label-2` 悬停变深；每项高 28px、13px / 500；`focus-visible` 光环可见。模型页的「全部 / 对话 / 其他」与统计页的「今日 / 近 7 天」共用同一套 `Segmented` 样式（仍用原生 button + `aria-pressed`，不改变测试查找方式）。
- **Dialog**：遮罩 `bg-black/25 backdrop-blur-[3px]`；内容 14px 圆角、`bg-panel`、`shadow-float`、1px 发丝边、最大宽度按内容（560 / 640 / 700px），最大高度 85vh 内部滚动；`data-[state=open]` 播放 180ms 透明度 + `scale(0.97 -> 1)` + `translateY(6px -> 0)`（`cubic-bezier(0.2,0.8,0.2,1)`）；`DialogHeader` 标题 16px / 600、描述 13px `text-label-2`；关闭 X 为 28px 圆形悬停底；`DialogFooter` 吸底、半透明面板色 + 发丝顶边。`ConfirmDialog` 与所有表单弹窗复用。
- **Select / DropdownMenu / Tooltip**：浮层圆角 10px、`bg-panel/90` + `backdrop-blur-xl` + `shadow-float` + 发丝边；菜单项高 28px、圆角 6px、13px，高亮项使用 `bg-accent-solid text-white`（或浅色下 `bg-accent-soft text-label`，二选一并全站统一）；Tooltip 12px、圆角 7px、`bg-panel` + 阴影；保留 Radix 角色与键盘行为。
- **Notice**：圆角 10px、细边框（对应语义色 24% 透明）、语义色 8–10% 透明底、13px 行高 1.5；图标 16px 使用对应语义色；保留 `role` 透传与 `data-testid`。警告/错误文字使用加深的 `text-warning` / `text-danger`。
- **CopyButton**：复制成功显示对勾 + 1.5s 后恢复，保留 `aria-label` 文案变化与 Tooltip「已复制 / 复制失败」；图标按钮 28px 命中区，外圈可点击范围至少 32px。
- **ServiceStatusPill / ServerErrorBanner**：见 D4；保留 `role="status"`、`aria-label` 与 `data-testid`。
- **滚动条 / 图标 / 光标**：WebKit 细滚动条（10px，透明轨道，圆角半透明滑块，悬停加深）；`color-scheme: light dark`；Lucide 统一描边 1.75；交互控件使用 `cursor-pointer`（Windows 用户熟悉），正文与代码区 `cursor-text`。

### D6. 路由链与尝试轨迹（产品母题）

- **不新增业务数据**：所有展示复用现有 `RouteOverview` / `RequestLog` / `OutletTestResult` 字段。
- **路由目标链**：新增局部展示组件 `TargetChain`（放在 `src/components/TargetChain.tsx`，纯展示、无状态），输入目标数组，按顺序渲染：
  - 每个目标 = 一个圆角 8px、高 28px 的胶囊：6px 健康状态点（健康绿 / 异常橙）+ 厂商名（500）+ 上游模型（等宽 12px）+ 协议缩写（12px `text-label-2`）。
  - 目标之间用 12px `ChevronRight`（或细箭头）连接；目标过多时 `flex-wrap` 换行，箭头跟随目标不孤立换行。
  - 异常目标使用 `bg-warning/10` + `border-warning/30`，并在状态点加 `title` / 文本说明（健康 / 异常），不只用颜色。
  - 路由卡片的「已排除 / 可排除」区域继续使用现有按钮与可访问名称。
- **日志尝试轨迹**：展开详情内的 `AttemptItem` 改为时间线样式：左侧序号圆点 + 细竖线，右侧一行显示厂商、上游模型、协议徽标、成功/失败类别徽标、HTTP 状态、总耗时与首字耗时；错误消息在下一行用 `text-danger`。仍保留原有文本节点与 `role`。
- **接入页测试结果**：`attempts` 数组用紧凑的胶囊链展示（厂商 · 模型 · 结果），与路由链同一语法；保留 `outlet-test-result`。
- **不做**：不把路由链做成可拖拽的新交互（排序仍在厂商页 / 路由页用现有按钮完成）。

### D7. 七个页面的排版改造（只动结构、样式与展示组件，不动逻辑）

| 文件 | 结构与视觉改造 | 必须保留 |
| --- | --- | --- |
| `pages/VendorsPage.tsx` | 导语行；厂商列表改为分组面板中的行卡片：左侧拖拽把手 + 紧凑上移/下移按钮；36px 圆角字母头像（按名称哈希取 6 个系统色之一，`aria-hidden`）；名称 13px/600 + 状态徽标一行；元信息行显示密钥掩码 / 代理 / 协议地址（地址放在等宽小字，过长截断并带 `title`）；底部发丝线分隔操作区：启用开关在左、编辑 / 测试 / 刷新模型 / 恢复健康 / 删除在右，按「主次」排列（编辑、测试为次要按钮，刷新与恢复为 ghost，删除靠右用危险样式）。拖拽悬停时整行使用强调色描边。空状态为居中图标 + 说明。 | `data-testid=vendor-card-*` / `vendor-drag-*`、全部按钮可访问名（「上移/下移 {name}」「启用 {name}」「编辑」「连通性测试」「刷新模型」「恢复健康」「删除」等）、测试结果 `role="status"`、拖拽 / 上下移动行为 |
| `pages/ModelsPage.tsx` | 筛选条：厂商 `NativeSelect`（上方小标签）+ 分段控件（全部 / 对话 / 其他）+ 右侧计数，放在同一行、可换行；表格放入分组面板：表头 `bg-fill`、表头文字 12px `text-label-2`、行高 44px、行间发丝线、悬停行 `bg-fill/60`、隐藏行降透明度；能力列用带语义色的紧凑文本（保留「工具：支持」等原文案）；操作列为「隐藏/显示」文字按钮 + 两个图标按钮，图标按钮带 `aria-label` 与 Tooltip。手动添加与能力编辑弹窗复用新 Dialog，表单按「基础信息 → 能力」分组。 | `data-testid=model-row-*`、全部按钮名（「隐藏/显示 …」「编辑能力 …」「删除 …」）、字段标签与提示、`selectOptions` 可用的原生 select |
| `pages/RoutesPage.tsx` | 厂商优先级面板：序号圆点 + 厂商名 + 启用徽标 + 上移/下移；公开路由改为分组面板中的路由卡片：模型名等宽 13px/600 + 「自动」徽标 + 目标数，正文使用 `TargetChain`，底部发丝线分隔「已排除 / 可排除」操作区；别名卡片同风格，带「别名」徽标与编辑/删除按钮；别名弹窗内每个目标改为带序号的紧凑行卡片（厂商下拉 + 模型输入 + 上移/下移/移除）。 | `data-testid=vendor-order-list` / `route-card-*` / `alias-card-*`、全部按钮名（「上移/下移 …」「恢复 …」「排除 …」「编辑 / 删除 …」等）、确认弹窗 |
| `pages/LogsPage.tsx` | 当日用量面板：标题 + 双栏（窄窗口单栏）两个子表，表头 12px、数字右对齐等宽；筛选条保留原生下拉（结果 / 厂商）+ 右侧 `filtered / total` 计数；日志列表改为**一个分组面板 + 细线分隔行**（`ul > li` 结构保留）：每行 44px，展开箭头旋转 150ms，时间等宽、协议徽标、公开模型名等宽、流式说明、结果徽标、HTTP 状态、厂商/上游、右侧耗时；展开区为 `bg-fill` 圆角内嵌面板，包含时间线式尝试轨迹、转换损失徽标、用量网格与错误提示。 | `role="list"` 名「请求日志列表」、`data-testid=log-row-*`、`aria-expanded`、展开 / 收起按钮名、`log-usage`、`usage-by-vendor` / `usage-by-model` |
| `pages/StatsPage.tsx` | 顶部：分段控件（今日 / 近 7 天）+ 刷新按钮；指标区改为**一块分组面板**，内部 6 个指标格（窄 2 列、中 3 列、宽 6 列），格间用发丝线分隔（不再 6 张独立卡片）：标签 12px、数值 24px/600 等宽数字、说明 12px；图表区：两张趋势图各占整行，下方 2x2 网格放厂商排行、模型排行、失败类别与协议分布；每张图表在分组面板内，标题 13px/600 + 说明 12px；空状态居中图标 + 说明。 | `data-testid=metric-*`、`stats-empty`、全部图表 `testid` 与 `aria-pressed`（今日 / 近 7 天按钮） |
| `pages/ConnectPage.tsx` | 连接信息改为一块分组面板的三行：左侧标签 12px `text-label-2`，中间等宽值放在 `bg-fill` 凹槽中，右侧显示/复制按钮；可用模型名用紧凑胶囊，复制按钮保持图标与可访问名；接入指引保留 Radix Tabs，改为分段控件样式，内容区「关键信息」用凹槽键值表 + 步骤序号圆点 + 代码块凹槽（可横向滚动、复制）；测试表单与结果放在同一分组面板：模型下拉 + 单行 Textarea + 主按钮，结果区用 `bg-fill` 内嵌面板展示状态徽标、耗时、上游、尝试链、回复与错误。 | `addr-no-v1` / `addr-v1` / `access-key-value` / `guide-*` / `outlet-test-result` / `key-check-off`、全部按钮名与标签、Tabs 的 `role="tab"` 与名称 |
| `pages/SettingsPage.tsx` | 改为 macOS「系统设置」结构：顶部错误 / 初始化提示；「服务」分组面板（状态徽标 + 地址 + 启动 / 停止 / 重启按钮 + 失败原因）；「监听与路由」分组面板（监听地址 / 端口 / 尝试次数上限三列 → 会话粘性整行开关 → 要求访问密钥整行开关 + 风险提示 → 底部发丝线上的「保存设置」与已保存状态）；「访问密钥」面板（凹槽 + 显示 / 复制 / 重新生成）；「启动与数据」面板（开机自启动整行开关与状态文字；数据目录凹槽 + 打开按钮；模型资料更新按钮 + 结果文字）。每个分组有 12px 小标题，行与行用发丝线分隔。 | `settings-error` / `startup-error-reason` / `settings-access-key` / `data-dir-path` / `key-check-risk` / `init-error-notice`、全部标签、按钮名与 `role="switch"` |
| `pages/vendors/VendorFormDialog.tsx` | 复用新 Dialog 外壳；表单分组为「基础信息 → 协议地址 → 代理与超时 → 高级选项（`<details>` 保留）」，每组用 12px 小标题与发丝线分隔；协议地址行改为「协议名 + 请求头说明」左列与输入框右列；代理与超时按 2 / 3 列网格；高级选项内复选框使用统一 `accent-accent` 与 13px 文字；底部测试按钮与取消 / 保存分列两端。 | `plaintext-notice`、全部字段 id / 标签、按钮名、测试结果 `role="status"`、`<details>` 展开行为 |

- 所有空状态、加载中、错误提示沿用原文案，只改外观；不新增路由、状态或字段。
- `VendorAvatar` 逻辑放在 `VendorsPage.tsx` 内（不单独建文件），按字符串哈希从 6 个系统色（蓝 / 青 / 绿 / 橙 / 紫 / 靛）取模，使用低饱和浅底 + 深色字母，避免每次渲染变化。

### D8. 动效与无障碍

- **动效语法**（参考 Apple「从当前状态出发、可中断、克制」的原则，用纯 CSS 实现，不引入动画库）：
  - 时长：按压 100ms；悬停 / 展开 150ms；页面切换 160ms；弹窗 180ms。
  - 缓动：`--ease-out: cubic-bezier(0.2, 0.8, 0.2, 1)`；开关滑块 180ms `cubic-bezier(0.34, 1.56, 0.64, 1)`；颜色过渡 120ms linear。
  - 只动 `transform` / `opacity` / `background-color` / `border-color` / `backdrop-filter`；不动 `width` / `height`（进度条宽度首次渲染除外）。
  - 关键帧：`page-in`（opacity 0→1，translateY 4px→0）、`overlay-in`（opacity）、`sheet-in`（opacity + scale .97→1 + translateY 6px→0）、`pulse-soft`（启动中状态点，1.6s 呼吸）。动画从第一帧即处于最终布局，不阻塞输入与测试。
- **减少动态效果**：`@media (prefers-reduced-motion: reduce)` 下所有动画 / 过渡时长压缩为 0.01ms 或仅保留 opacity 过渡；关闭 `scale`、位移、滑块回弹与状态点呼吸。
- **减少透明度**：`@media (prefers-reduced-transparency: reduce)` 下侧栏 / 顶栏 / 浮层改为不透明 `bg-panel`，移除 `backdrop-filter`。
- **增强对比度**：`@media (prefers-contrast: more)` 下分隔线与控件边框改为不透明 `label-2` 色，焦点环加粗到 4px。
- **键盘与读屏**：所有自绘按钮（导航项、分段项、窗口控制点、行内图标按钮）保持原生 `<button>` 或 Radix Trigger；`focus-visible` 光环统一且不被 `overflow-hidden` 裁切；对话框沿用 Radix 焦点锁与 Esc 关闭；窗口控制点带中文 `aria-label` 与 `title`；状态胶囊保留 `role="status"`；日志展开按钮保留 `aria-expanded`。
- **标题语义**：每页唯一 `h1` 在顶栏；对话框内 Radix `Dialog.Title` 保持原级别；页面内小节标题使用 `h2` / `h3` 且不跳级。
- **对比度验证**：实现后对 `label`、`label-2`、`label-3`、`success`、`warning`、`danger`、`accent-solid` 上的白字逐对核对 ≥4.5:1（可用临时 Node/Python 脚本计算，不提交脚本）；不达标时只调整 token，不改变语义。

### D9. 图表改造（`src/components/charts/` 与 `StatsPage.tsx`）

- `StatsPage.tsx` 中硬编码色值全部替换为语义 token 变量：状态（成功 `success-fill`、失败 `danger-fill`、取消 `warning-fill`）；Token 系列按 `TOKEN_COLORS` 使用系统蓝 / 绿 / 橙 / 紫 / 青等固定顺序；协议与失败类别映射到 Apple 系统色板，避免相邻色相近。
- `StackedBarChart`：网格线 `text-separator`（`stroke="currentColor"`）；坐标轴文字使用 `fill-label-3` 类并随主题切换；柱段 `rx={2.5}`；图例圆点 `rounded-full`；空数据时保留现有空态文本。保留 `role="img"`、`aria-label`、`<title>` 与全部 `data-testid`。
- `HorizontalBarChart`：轨道 `bg-fill`、条形圆角胶囊、分段保持堆叠、数值右对齐等宽、文字用 token；保留 `data-testid` 与 `role="img"`。
- `DonutChart`：底环 `text-fill`、中心数值等宽数字、图例文字用 token；保留 `role="img"`、`<title>` 与 `data-testid`。
- 图表不增加新交互；表格类数据继续提供文字，颜色仅作辅助。

### D10. 设计过程与文档

- **方向已由用户钉死**：macOS 原生窗口风格，不做概念方向抽签；按既有产品事实执行。`impeccable` 的 Operate 模式规则适用：界面首先是好用的工具，视觉系统只贡献字体、色板、密度与一个签名母题（路由链），不改变导航模型与控件语义。
- **先写 `PRODUCT.md`**：只记录产品事实（用户、任务、能力、约束、平台、品牌），从 README 与本次需求提取；未知项标注为待确认，不发明用户画像或商业声明。
- **完成后写 `DESIGN.md`**：记录最终 token、字体、圆角、阴影、控件与页面规则，以及 `PRODUCT.md` 的边界；先给用户确认再落盘（或随实现一并提交，视实施时的交互而定）。
- **截图走查**：每个页面在浅色 / 深色、默认尺寸与最小尺寸下实机截图检查；使用 `impeccable` 的 craft-floor 清单核对对比度、间距、层级、状态、空态、焦点与文案。

### D11. 验证与降级方案

- **自动化**：现有 53 个测试全部保留并通过；新增 `src/components/WindowTitleBar.test.tsx` 验证三个控制点的可访问名称、点击调用对应窗口动作、放大状态切换后名称变化（mock `@/lib/window`）；运行 `npm run test`、`npm run typecheck`、`npm run lint`、`npm run build`，最终运行 `npm run check`（Rust 格式 / clippy / 测试 + 前端全部检查）。
- **视觉走查**：用独立 `identifier` 的临时 Tauri 配置启动开发窗口（避免触发正式实例的单实例逻辑，也不动真实数据目录），在 1120×780 与最大化下截取浅色 / 深色七个页面、弹窗、下拉 / 菜单、错误与空状态；逐张检查溢出、遮挡、错位、对比度与毛玻璃效果。
- **窗口行为走查**：标题栏拖动、双击放大 / 还原（确认只切换一次）、红点隐藏到托盘且服务继续运行、黄点最小化、绿点放大 / 还原（名称同步）、四边 / 四角缩放、最小尺寸 920×620、键盘 Tab 焦点可见。
- **降级**：若目标 Windows / WebView2 上无边框窗口的拖动、缩放或最大化存在无法接受的问题，将 `decorations` 改回 `true` 并隐藏 `WindowControls`，保留其余视觉系统与页面改版；同步调整规格与测试中与自绘窗口控制相关的场景。窗口 API 调用始终受 `runningInShell()` 保护，浏览器预览与测试环境不报错。
- **性能**：不新增依赖；毛玻璃只用于两个固定区域；图表保持纯 SVG；列表行不使用 `will-change`。

## Risks / Trade-offs

- **无边框窗口的平台差异** → 实现后逐项实机验证拖动、四边缩放、圆角、阴影与双击最大化；出现阻塞问题按 D11 降级为系统标题栏，其余视觉改动独立保留。
- **毛玻璃性能与可读性** → 只对侧栏与顶栏使用 `backdrop-filter`，不随滚动改变模糊；背景底色足够平滑；提供 `prefers-reduced-transparency` 不透明降级。
- **测试因 DOM 重排失效** → 改版前逐文件核对选择器；每个页面改完立即运行对应测试；保留角色、可访问名称、文案与 `data-testid`，不通过改测试来「修复」失败。
- **白字对比度** → 系统蓝 `#007AFF` 上的白字仅 4.02:1，因此实心控件改用加深的 `--color-accent-solid`（5.42:1 / 4.98:1）；焦点环与选中底仍用亮系统蓝。实现后再次用脚本核对全部文本组合。
- **字体回退差异** → Windows 没有 SF Pro / PingFang，使用 Segoe UI Variable 与微软雅黑；13px 中文在低分屏上可能偏小，若实机走查发现正文难读，将正文和关键控件提高到 13.5–14px 并保持行高 1.5（只调 token，不改布局）。
- **无 git 回滚困难** → 改动收敛在 proposal 的 Impact 列表内；若需回退，恢复 `tauri.conf.json` 的 `decorations` 并还原 `src/` 样式与组件文件，业务代码不受影响。
- **开发窗口与正式实例冲突** → 单实例按 `identifier` 判重；视觉走查使用临时配置覆盖 `identifier`，不干扰正在运行的出口服务。

## Migration Plan

无数据迁移、无接口变更、无依赖变更。上线即随应用发布；回滚步骤：将 `src-tauri/tauri.conf.json` 的 `decorations` 恢复为 `true`，移除 `WindowControls` 的渲染与 `src/lib/window.ts` 调用，其余视觉改动可独立保留。
