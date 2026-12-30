# AgentsRouter Design System

> 本文件记录 AgentsRouter 桌面界面的视觉立场与实现约定。产品事实见 [PRODUCT.md](PRODUCT.md)；本次改版的完整论证见 `openspec/changes/macos-native-window-redesign/design.md`。

## 视觉立场

- **像 macOS 原生桌面工具，而不是网页后台**：参照 macOS「系统设置」的侧栏 + 工具栏 + 分组面板、活动监视器的工具栏与密集表格、控制台的日志与详情。
- **冷静的中性底，颜色只做该做的事**：窗口与内容区使用冷中性灰；系统蓝用于交互、选择与焦点；绿 / 橙 / 红只表达健康与结果；图表使用 Apple 系统色板并始终配合文字图例。
- **分组面板承载信息**：相关内容放进同一块圆角面板，用发丝线分行；面板只用发丝边，浮层才用阴影；不嵌套卡片、不堆同尺寸图标卡片。
- **产品母题「路由链」**：把「一个出口，多厂商有序回退」画成带健康点的目标胶囊链，在「路由」页、日志展开的尝试轨迹与「接入」页测试结果中复用。它是信息结构的一部分，不是装饰。
- **桌面密度**：正文与控件 13px，说明 12px；行高 40–44px；控件高 28 / 32 / 36px；4px 间距节奏。
- **克制的动效**：按压 100ms、悬停 150ms、页面切换 160ms、弹窗 180ms；只动 `transform` / `opacity` / 颜色；尊重减少动态效果、减少透明度、增强对比度。

## 语义 Token

实现位置：`src/index.css`。浅色定义在 `:root`，深色定义在 `:root[data-theme="dark"]`；`data-theme` 由设置页的「跟随系统 / 浅色 / 深色」偏好解析后写在 `<html>` 上（偏好保存在 `localStorage` 的 `agentsrouter.theme`，启动时在首帧前应用）。通过 Tailwind 4 `@theme inline` 映射为 `bg-window`、`bg-panel`、`text-label-2`、`border-separator` 等工具类。

| Token（工具类） | CSS 变量 | 浅色 | 深色 | 用途 |
| --- | --- | --- | --- | --- |
| `window` | `--ar-window` | `#F2F2F7` | `#1C1C1E` | 窗口底、主内容区 |
| `panel` | `--ar-panel` | `#FFFFFF` | `#2C2C2E` | 分组面板、输入框、浮层 |
| `fill` | `--ar-fill` | `rgba(120,120,128,0.10)` | `rgba(255,255,255,0.08)` | 凹槽、表头、分段轨道、进度轨道 |
| `fill-strong` | `--ar-fill-strong` | `rgba(120,120,128,0.16)` | `rgba(255,255,255,0.14)` | 悬停行、次级凹槽 |
| `label` | `--ar-label` | `#1D1D1F` | `#F5F5F7` | 主文字 |
| `label-2` | `--ar-label-2` | `#636366` | `#A1A1A6` | 次要文字 |
| `label-3` | `--ar-label-3` | `#75757A` | `#98989D` | 面板上的占位符、装饰图标（不用于窗口底上的说明文字） |
| `separator` | `--ar-separator` | `rgba(60,60,67,0.16)` | `rgba(255,255,255,0.14)` | 发丝分隔线、面板边框 |
| `separator-strong` | `--ar-separator-strong` | `rgba(60,60,67,0.28)` | `rgba(255,255,255,0.26)` | 悬停边框、强分隔 |
| `accent` | `--ar-accent` | `#007AFF` | `#0A84FF` | 焦点环、选中底、进度、图标强调 |
| `accent-solid` | `--ar-accent-solid` | `#0066D6` | `#0A6ED6` | 主按钮 / 选中导航项底（白字 ≥4.5:1） |
| `accent-solid-hover` | `--ar-accent-solid-hover` | `#005BBE` | `#0A72D9` | 主按钮悬停 |
| `accent-soft` | `--ar-accent-soft` | `rgba(0,122,255,0.12)` | `rgba(10,132,255,0.18)` | 选中行、信息提示底 |
| `link` | `--ar-link` | `#0066CC` | `#5CADFF` | 链接文字 |
| `success` | `--ar-success` | `#1F7A34` | `#30D158` | 成功 / 健康文字与图标 |
| `success-fill` | `--ar-success-fill` | `#34C759` | `#30D158` | 开关轨道、状态点、图表 |
| `success-soft` | `--ar-success-soft` | `rgba(52,199,89,0.12)` | `rgba(48,209,88,0.14)` | 成功提示底 |
| `warning` | `--ar-warning` | `#B25000` | `#FF9F0A` | 警告文字与图标 |
| `warning-fill` | `--ar-warning-fill` | `#FF9500` | `#FF9F0A` | 警告点、图表 |
| `warning-soft` | `--ar-warning-soft` | `rgba(255,149,0,0.12)` | `rgba(255,159,10,0.14)` | 警告提示底 |
| `danger` | `--ar-danger` | `#D70015` | `#FF7A72` | 危险 / 失败文字与图标 |
| `danger-fill` | `--ar-danger-fill` | `#FF3B30` | `#FF453A` | 错误点、图表 |
| `danger-soft` | `--ar-danger-soft` | `rgba(255,59,48,0.10)` | `rgba(255,69,58,0.16)` | 危险提示底 |
| `brand` | `--ar-brand` | `#0D9488` | `#2DD4BF` | 仅侧栏品牌图标，不参与交互 |

### 图表色板

通过 CSS 变量 `--ar-chart-1` … `--ar-chart-9`、`--ar-chart-muted` 在组件内引用，随浅 / 深色自动切换。

| 序号 | 浅色 | 深色 |
| --- | --- | --- |
| 1 | `#007AFF` | `#0A84FF` |
| 2 | `#34C759` | `#30D158` |
| 3 | `#FF9500` | `#FF9F0A` |
| 4 | `#FF3B30` | `#FF453A` |
| 5 | `#AF52DE` | `#BF5AF2` |
| 6 | `#30B0C7` | `#40C8E0` |
| 7 | `#5856D6` | `#5E5CE6` |
| 8 | `#FFCC00` | `#FFD60A` |
| 9 | `#FF2D55` | `#FF375F` |
| muted | `#8E8E93` | `#98989D` |

## 字体与空间

- **无衬线**：`-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif`。
- **等宽**：`"SF Mono", "Cascadia Mono", "Consolas", "JetBrains Mono", monospace`。
- **字号**：正文 / 控件 `13px`（`text-sm`），说明 / 提示 `12px`（`text-xs`），小节标题 `13px / 600`，顶栏页面标题 `17px / 600`（`text-xl`），指标数值 `24px / 600`（`text-2xl`），图表轴 `11px`。数据统一 `tabular-nums`。
- **圆角**：控件 `7px`（`rounded-control`）、面板 `12px`（`rounded-panel`）、弹窗 `14px`（`rounded-sheet`）、胶囊 `rounded-full`。
- **间距**：4px 基准；控件高 28 / 32 / 36px（sm / md / lg，icon 32px）；面板内边距 16px；页面左右内边距 28px（窗口 < 980px 时 20px）；区块间距 24px；行高 40–44px。
- **立体**：面板 = 面板底 + 1px `border-separator`，无宽阴影；浮层（弹窗、下拉、菜单、提示）= `material-float` + `shadow-float` + 发丝边；次按钮可带 `shadow-control` 的 1px 底影。

## 材质与窗口

- 根容器 `.app-window-bg` 使用「柔和环境光 + 窗口渐变」的多层径向渐变底（浅色蓝 / 青 / 靛 / 暖橙，深色深蓝 / 青 / 靛），为毛玻璃提供可透出的色彩与层次。
- **降级模式（Windows 10 / 浏览器 / 减少透明度）**：根容器 `.app-window-bg` 铺不透明环境光渐变；侧栏/顶栏为半透明 CSS 毛玻璃（浅色 0.62 / 0.60，深色 0.56 / 0.54，`backdrop-filter: blur(36px) saturate(190%)`），面板保持不透明。即使透出最强环境光，侧栏次要文字对比度仍满足 ≥ 4.5:1（浅色约 4.95:1、深色约 5.65:1）。
- **原生窗口材质（Windows 11）**：Tauri 主窗口启用 `transparent: true`、`noRedirectionBitmap: true`、`windowEffects: { effects: ["acrylic"] }`；前端在确认 Windows 11 且原生 Acrylic 应用成功后，给 `<html>` 加 `.native-glass`，让 `html / body / .app-window-bg` 透明，整窗真正透出并模糊窗口后面的画面。系统主题切换时重新应用 Acrylic，保持深浅色一致。
- **原生窗口材质（macOS）**：`src-tauri/tauri.macos.conf.json` 平台覆盖主窗口为原生装饰（`decorations: true` + `titleBarStyle: Overlay` + `hiddenTitle: true`），窗口控制交给系统红绿灯（黄点为系统最小化、绿点跟随系统设置），并获得系统圆角与阴影；毛玻璃用系统「窗口后方模糊」`windowEffects: { effects: ["underWindowBackground"] }`，前端确认生效后同样挂 `.native-glass`（复用同一套 `--ng-*` 透明度阶梯）。材质自动跟随系统深浅色；应用内手动主题时同步 `setTheme`。
- **窗口配置同步约定**：`tauri.macos.conf.json` 因平台配置合并为数组整体替换，必须包含主窗口完整定义——修改 `tauri.conf.json` 的窗口字段（label、尺寸、最小尺寸、transparent、shadow、browserAcceleratorKeys 等）时 MUST 同步 macOS 覆盖文件（差异仅限 decorations / titleBarStyle / hiddenTitle / windowEffects / noRedirectionBitmap）。**发布前 Windows 检查项**：在 Windows 实机走查窗口仍为无边框 + Acrylic（本仓库 macOS 开发机上无法覆盖）。
- **统一的材质层级（低反差透明度阶梯）**：毛玻璃贯穿整窗，各层只用很小的明度差与发丝边区分，不出现纯白块。原生模式下：
  - 侧栏 / 顶栏 / 内容区共用同一层底材：浅色 `rgba(242,245,250,0.45)`、深色 `rgba(22,24,29,0.42)`。原生模式下着色由滚动容器 `.app-content-scroll` 单层提供；顶栏与侧栏不再使用 CSS `backdrop-filter`（Windows 11 原生 Acrylic 已模糊窗口后的画面，WebView2 在透明窗口上再叠 `backdrop-filter` 会把区域冲白），顶栏在页面顶部时完全透明、与内容像素一致且不显示底线，仅当内容滚动（`[data-scrolled]`）后浮现同色高不透明度底（`0.97`）与发丝线；侧栏用同一底色加发丝分隔线；
  - 分组面板 / 卡片 `.material-panel`：浅色叠加 `rgba(255,255,255,0.30)` + 顶部 1px 内高光，深色叠加 `rgba(255,255,255,0.06)`；
  - 可操作控件 `.material-control`（输入框、下拉、次按钮、分段 / 标签激活项、路由链胶囊、序号圆点）：在面板基础上再亮一档，浅色 `rgba(255,255,255,0.50)`、深色 `rgba(255,255,255,0.11)`；控件样式放在 `@layer components`，不覆盖 `hover:bg-*` 等工具类；
  - 弹窗 `.material-sheet`：浅色 `rgba(248,250,254,0.86)`、深色 `rgba(34,36,42,0.88)` + 背景模糊；浮层 `.material-float`：`0.84 / 0.86`。
  - 降级模式（Windows 10 / 浏览器 / 减少透明度）下 `.material-panel` / `.material-control` / `.material-sheet` 均为不透明 `--ar-panel`，与之前的观感一致。
- `prefers-reduced-transparency: reduce` 或原生材质不可用时自动回退到不透明 CSS 方案，不出现透明无底色窗口。
- 顶栏高 52px，`sticky top-0` 放在主区滚动容器内，内容从下方滚过。
- 侧栏宽 232px；窗口宽 `< 980px` 时收窄到 200px。
- 主内容最大宽度 1120px，居中。

## 桌面原生行为约定

窗口在开发（`tauri dev`）与发布构建中都按原生桌面应用约束 WebView2 行为，避免露出浏览器痕迹：

- **原生开关**：`src-tauri/tauri.conf.json` 主窗口设置 `browserAcceleratorKeys: false`、`devtools: false`、`zoomHotkeysEnabled: false`；不覆盖 `additionalBrowserArgs`，不引入 `unsafe`。开发时如需界面检查器，临时把 `devtools` 改回 `true` 或使用浏览器预览。
- **前端防护**：`src/main.tsx` 在 `runningInShell()` 时调用 `installDesktopGuards()`（`src/lib/desktopGuards.ts`），捕获拦截刷新 / 查找 / 打印 / 保存 / 开发者工具等浏览器快捷键、非输入区 Ctrl+A、Ctrl+滚轮、文件与链接拖入、鼠标侧键与任意区域的浏览器原生右键菜单；`contextmenu` 一律阻止，输入控件交给应用内菜单。浏览器 `npm run dev` 预览不启用这些限制。**macOS 例外**：纯 Cmd+W 不拦截——它是系统「关闭窗口」，由 Tauri 默认应用菜单的 Close Window 触发 `performClose:`，走 `CloseRequested → 隐藏到托盘`（与点红绿灯一致）；WKWebView 里页面一旦对 Cmd 组合键 `preventDefault`，原生菜单就收不到它，所以守卫必须放行（`isBlockedBrowserShortcut(event, { macOs: isMacOS() })`）。因此**不得禁用 Tauri 默认应用菜单**（`enable_macos_default_menu(false)` 会让 Cmd+W 失效）。Windows 上 Ctrl+W 仍按原样拦截。
- **选择范围**：`src/index.css` 的 `@layer base` 对 `body` 禁用 `user-select`，`input` / `textarea` / `[contenteditable]` 恢复可选；可复制内容用 Tailwind `select-text` 白名单放行。白名单包括接入页的地址、访问密钥、模型名、四份指引（含代码块）与测试结果，日志展开后的尝试失败消息与请求错误，服务启动失败原因及各处错误提示。侧栏、顶栏、按钮、徽标、卡片、表头与收起的日志行不可选中。
- **输入框右键菜单**：`EditContextMenu` Portal 到 `body`（`z-[60]`、`pointer-events-auto`，高于 Radix Dialog），只在文本输入框与文本域弹出，提供「剪切 / 复制 / 粘贴 / 全选」。无选区时禁用剪切 / 复制，只读字段禁用剪切 / 粘贴，禁用字段不弹菜单；保持输入框焦点与选区，支持 ↑/↓/Home/End/Enter/Space/Esc/Tab，点击菜单外部、滚动或窗口失焦时关闭，定位限制在视口内。粘贴通过 `read_text` 命令读取系统剪贴板（`src/lib/textEditing.ts` 优先 `execCommand('insertText')`，回退原生 value setter + `input` 事件同步受控值）。
- **表单辅助**：`Input` / `Textarea` 默认 `autoComplete="off"`、`spellCheck={false}`；厂商创建与编辑弹窗的密钥输入框显式 `autoComplete="new-password"`。
- **已知边界**：项目禁止 `unsafe`，无法直接调用 WebView2 COM 关闭原生右键菜单、自动填充 / 密码保存设置；右键由前端阻止，密码保存提示仅靠表单属性尽量抑制。

## 控件规则

- **按钮**：主按钮 `bg-accent-solid text-white` + 细内高光；次按钮 `bg-panel border-separator` + 轻微底影；幽灵按钮透明底、悬停 `bg-fill`；危险按钮 `text-danger` + 浅红底悬停；按下 `scale(0.97)`；统一 3px `accent/35` 焦点环；禁用降透明度；加载时禁用并显示转圈 + `aria-busy`。
- **输入类**：高 32px、`bg-panel`、1px 发丝边、7px 圆角；聚焦边框 `accent` + 3px 光环；`invalid` 用 `danger`；占位符 `text-label-3`。
- **开关**：轨道 38×22px、圆钮 18px、开启 `success-fill`、关闭 `fill-strong`；滑块过渡 180ms；保留 `role="switch"`。
- **分段控件 / Tabs**：外层 `bg-fill` 圆角 8px、内边距 2px；激活项 `bg-panel` + 轻阴影；项高 28px。
- **弹窗**：遮罩 `bg-black/25 backdrop-blur-[3px]`；面板 `material-sheet rounded-sheet shadow-float`（原生材质下为磨砂玻璃，降级下为面板底）；宽度只用三档：`sm` 560px（确认 / 简单表单）、`md` 640px（别名等多字段编辑）、`lg` 700px（厂商新增 / 编辑完整表单）；打开 180ms 上浮 + 缩放；内容区独立滚动，底部操作栏吸底 + 发丝顶边，继承弹窗材质不再单独铺底；关闭按钮 28px 圆形悬停底。保留 Radix 焦点锁与 Esc 关闭。
- **浮层**：Select / DropdownMenu / Tooltip 用 `material-float` + `shadow-float` + 10px 圆角；菜单项高 28px。
- **提示条 Notice**：10px 圆角、语义色 8–10% 透明底 + 同色细边框 + 语义色文字与图标；保留 `role` 透传。
- **徽标 Badge**：12px / 500 胶囊；语义色浅底 + 深色文字 + 同色细边框；可带状态圆点。
- **凹槽 / 代码 / 密钥**：`bg-fill` 圆角 6–10px；统一使用 token 本身的 10% 填充（不再混用 `/30` `/40` `/50` 等零散透明度），等宽 12px，允许选择文本，配合复制按钮。
- **滚动条**：10px、透明轨道、圆角半透明滑块；`color-scheme` 跟随主题。

## 动效与降级

- 时长：按压 100ms、悬停 / 展开 150ms、页面切换 160ms、弹窗 180ms；缓动 `cubic-bezier(0.2, 0.8, 0.2, 1)`；开关滑块用轻微回弹曲线。
- 关键帧：`page-in`（淡入 + 4px 上移）、`overlay-in`、`sheet-in`（淡入 + 上浮 + 0.97→1 缩放）、`pulse-soft`（启动中状态点呼吸）。
- `prefers-reduced-motion: reduce`：动画与过渡缩短为瞬时，关闭脉冲呼吸。
- `prefers-reduced-transparency: reduce`：`.material-*` 改为不透明面板色并移除模糊。
- `prefers-contrast: more`：分隔线 / 边框加深、次要文字加深、焦点改用 2px 外描边 + 4px 光晕。

## 页面结构

- 外壳：左侧毛玻璃侧栏（顶部窗口控制点与拖动区、品牌区、工作区 / 观测分组导航、底部设置与本机说明）+ 主区独立滚动容器 + 粘性顶栏（`h1` 当前页标题 + 服务状态胶囊）。
- 每个页面：页面导语行（说明 + 操作按钮，不再渲染 `h1`）+ 分组面板。无重复标题、无装饰眉题、无同尺寸图标卡片网格。
- **路由链**：`TargetChain` 按顺序渲染目标胶囊（健康点 + 厂商名 + 上游模型 + 协议），异常目标带 `warning` 着色与文字说明；日志尝试轨迹、接入测试结果沿用同一语法。

### 页面排版最终细则

- **外壳与页面节奏**：侧栏 232px（< 980px 时 200px），顶栏 52px 粘性毛玻璃；主内容最大宽度 1120px 居中，顶栏内部同样限制 1120px，使标题与内容左边缘在最大化时对齐。所有页面导语行下间距 20px、页面区块间距 20px（`space-y-5`）、筛选条下间距 16px（`mb-4`）；列表 / 空态 / 图表分组统一使用 `Card`（`material-panel`），不再手写面板底。
- **标题层级**：页面一级标题只有顶栏 `h1`（17px / 600）；面板内标题用 `CardTitle`（13px / 600，主文字色）；面板外的分区标题与弹窗 / 表单内的字段分组标题统一用 `SectionTitle`（12px / 600，次要文字色，默认 `mb-2`，弹窗内用 `as="h3"`）。不再混用 13px 主色与 12px 次要色表达同一层级。
- **模型列表**：只显示在厂商编辑弹窗中勾选启用的模型；宽屏（≥ 1024px）为 7 列网格表格（模型 / 类型 / 上下文窗口 / 最大输出 / 速度 / 能力 / 操作）；速度列只显示「当前 X tokens/s」（实时估算，请求结束后 3 秒内衰减到 0；从未请求过显示 `—`，悬浮提示说明估算与衰减口径，历史平均速度在统计页展示）；窄屏自动变为两行卡片行：第一行模型名、厂商与徽标、右侧操作按钮；第二行类型、上下文、最大输出、速度与能力。任何窗口宽度下都不需要横向滚动；行内操作保留编辑能力与移除模型。
- **厂商列表**：单个分组面板内用发丝线分行；每行左侧拖拽把手与紧凑上/下移，中间字母头像、状态徽标、密钥掩码与代理信息（不在卡片上展示接口地址，地址只在编辑弹窗内查看），底部操作行在窄窗口仍保持单行（开关 + 编辑 / 连通性测试 / 刷新模型 / 删除）；窗口宽度 < 1000px 时隐藏开关旁重复的状态文字（上方状态徽标已表达）。排序支持按住卡片或左侧把手拖动：被拖动的卡片跟随指针浮起，其余行实时上移 / 下移让位，松手后提交新优先级；也可用上/下箭头按钮精确移动。编辑弹窗底部为「启用的模型」区域：列出该厂商全部模型（含非对话与手动模型），以 1 / 2 / 3 列响应式宫格展示每个模型的复选框卡片（模型名截断并带悬浮提示、非对话 / 手动徽标），显示已选数量，提供「刷新模型」「全选」「清空」按钮与刷新结果提示；刷新后保留当前勾选并自动补选新增的可见模型；保存时一并提交勾选结果。
- **路由**：厂商优先级为带序号的凹槽列表；公开路由与别名共用 `TargetChain`（目标胶囊 + 健康点 + `→` 箭头，异常目标使用警示底色与「异常」文字）；别名弹窗目标行为带序号圆点的紧凑卡片。
- **日志**：当日用量面板为双栏（窄窗口单栏）表格，标题下显示整体缓存命中率；日志列表为单个分组面板，行内自然换行为两行，展开区为内嵌凹槽面板（时间线式尝试轨迹、转换损失、用量含单条命中率与生成速度、错误）；「首字」优先显示真实首字时间，旧日志回退响应头时间。
- **统计**：页首筛选条（厂商 / 模型两个原生下拉，模型选项随厂商收窄，切换厂商重置模型）；指标区为单块分组面板（8 格，2 / 4 列响应式：请求总数、成功率、发生切换、缓存命中率、输入 Tokens、输出 Tokens、平均生成速度、平均耗时）；趋势图整行（Token 趋势按未缓存输入、缓存读取、缓存写入、非推理输出、推理互斥分段），排行与分布 2 列（厂商 / 模型排行明细附命中率与平均速度）；图表颜色全部来自 `--ar-chart-*`。
- **统计的时区**：「今日」的日边界、小时柱标签、日志页「当日用量」都按用户本地时区的自然日计算。前端调用 `usage_stats` / `today_usage` 时传 `tzOffsetMinutes = -new Date().getTimezoneOffset()`（UTC+8 为 480），后端 `day_start(now, offset)` 据此取本地零点；参数缺省 0 即 UTC（旧调用方不变）。固定偏移在夏令时切换日会有 1 小时误差，不处理。
- **按模型时间线**：Token 趋势之后两张 `LineChart`（手写 SVG，`src/components/charts/LineChart.tsx`）——「生成速度（按模型）」与「缓存命中率（按模型）」。数据来自 `StatsSummary.model_series`（后端在同一遍日志遍历里按上游模型归组，每桶只给求和：requests / input / cache_read / output / decode_ms），前端按现有口径算比率：速度 = 输出 ÷ 生成耗时（只计流式成功请求），命中率 = 缓存读取 ÷ 输入；分母为 0 的桶为 `null`，线在该处断开而不落 0。今日每 10 分钟一个桶（144 个）、近 7 天每 1 小时一个桶（168 个），横轴固定为整个范围；标签为本地时间（今日每 2 小时一个、近 7 天每天 0 点一个）。鼠标移到线上定位到所在桶，显示十字线与浮层（桶起止 + 每个模型的值或 `—`，指针在右半边时浮层翻到左侧）。统计页可见时每 60 秒自动重新取数（`useStatsQuery` 的 `refetchInterval`）。
- **接入**：连接信息三行（标签 + 凹槽等宽值 + 复制按钮）；模型名胶囊；指引为分段样式 Tabs + 凹槽键值表 + 编号步骤 + 可横向滚动代码块；测试结果内尝试项以箭头串联。
- **设置**：macOS 系统设置式分组（服务 / 监听与路由 / 访问密钥 / 启动与数据），整行开关，行间发丝线，保存按钮位于发丝分隔的底部操作栏。

## 对比度实测

使用 WCAG 2.x 相对亮度公式计算（前景 / 背景）：

| 组合 | 浅色 | 深色 |
| --- | --- | --- |
| 主文字 / 窗口底 | 15.08 | 15.63 |
| 主文字 / 面板 | 16.83 | 12.80 |
| 次要文字 / 窗口底 | 5.37 | 6.61 |
| 次要文字 / 面板 | 5.99 | 5.42 |
| 占位符 / 面板 | 4.58 | 4.85 |
| 实心强调按钮白字 | 5.42 | 4.98 |
| 实心强调按钮悬停白字 | 6.48 | 4.75 |
| 链接文字 / 面板 | 5.57 | 5.89 |
| 成功文字 / 面板 | 5.40 | 6.89 |
| 警告文字 / 面板 | 5.20 | 6.78 |
| 危险文字 / 面板 | 5.38 | 5.49 |
| 成功徽标（语义浅底） | 4.89 | 5.29 |
| 警告徽标（语义浅底） | 4.71 | 5.19 |
| 危险徽标（语义浅底） | 4.70 | 4.63 |
| 信息徽标（语义浅底） | 4.76 | 4.78 |

全部组合 ≥ 4.5:1。核对过程中将深色 `--ar-danger` 从 `#FF6961` 调整为 `#FF7A72`、`--ar-link` 从 `#4DA3FF` 调整为 `#5CADFF`、`--ar-accent-solid-hover` 从 `#0C7BE8` 调整为 `#0A72D9`，使语义浅底上的徽标文字与主按钮悬停白字同样达标。

## 窗口行为走查记录

环境：Windows 11，独立 `identifier` 的临时 Tauri 配置（`com.agentsrouter.desktop.preview`），不动正式数据目录；正式实例全程保持运行。截图覆盖 1120×780、920×620（CDP 设备尺寸模拟，42 张）与真实最大化（2048×1120 CSS）下的浅 / 深色七个页面、弹窗、启动失败、日志空态与统计空态；全部页面 `scrollWidth <= clientWidth`，无横向溢出。

- **窗口外观与材质**：无边框 + `transparent: true` + `noRedirectionBitmap: true` + `shadow: true`；Windows 11 Acrylic 生效（DWM `DWMWA_SYSTEMBACKDROP_TYPE = 3`），系统阴影与圆角正常，窗口真正半透明并模糊其后的画面（浅色 / 深色均走查确认；背景、卡片、控件为同一套低反差毛玻璃材质，不再有纯白块，文字清晰可读）。窗口置于桌面壁纸上时，顶栏与内容区能明显透出被模糊的背景色块；置于其他窗口上方时透出并模糊该窗口内容。Windows 10 或 `prefers-reduced-transparency` 时自动回退到不透明 CSS 毛玻璃。
- **记住窗口大小**：默认 `1280×840`；缩放主窗口后在数据目录写入 `window-size.json`（逻辑像素，300ms 防抖），下次启动恢复并居中；最大化 / 最小化 / 全屏期间不覆盖正常尺寸，恢复时超出当前显示器工作区会自动收敛。
- **绿色控制点**：还原 ↔ 最大化切换正常；最大化后按钮可访问名称与 Tooltip 同步变为「还原窗口」，还原后回到「放大窗口」；最大化时顶栏标题与内容左边缘对齐（608px vs 608px CSS）。
- **双击标题栏**：双击空白拖动区在最大化 / 还原之间各只切换一次；由 Tauri 内置 `data-tauri-drag-region` 的 `internal_toggle_maximize` 处理，页面未重复绑定双击事件。
- **黄色控制点**：窗口最小化（`IsIconic = true`），出口服务继续响应（`/v1/models` 返回 401，表示运行中且要求访问密钥）。
- **红色控制点**：窗口隐藏（`IsWindowVisible = false`），进程存活，出口服务继续响应；再次启动预览程序时由单实例回调唤回主窗口（`IsWindowVisible = true`）。
- **边缘缩放与最小尺寸**：`WM_NCHITTEST` 在左 / 右 / 上 / 下与四角分别返回 `HTLEFT` / `HTRIGHT` / `HTTOP` / `HTBOTTOM` / 四角命中码；`WM_GETMINMAXINFO` 最小跟踪尺寸约 1168×785 物理像素（对应 920×620 逻辑尺寸 + 非客户区）。
- **键盘焦点**：Tab 在窗口控制点之间移动，焦点环计算样式为 3px 系统蓝 35% 光环，截图中清晰可见。
- **拖动标题栏**：拖动区命中正确，`plugin:window|start_dragging` 调用返回成功；本机自动化输入无法驱动 Windows 原生拖动循环（合成鼠标事件不移动系统光标），实际拖动手感保留为唯一建议人工确认项。
- **下拉 / 菜单**：主页面下拉为原生 `<select>`（外观跟随当前主题），`SimpleSelect` 与 `DropdownMenu` 仅由组件测试覆盖，未在主页面使用。
- **桌面原生行为（2026-12-27 走查，tauri dev）**：F5 / Ctrl+R 不重载且页面状态保留；F12 / Ctrl+Shift+I 不打开开发者工具；非输入区右键无原生或应用菜单；接入页测试消息输入框内 Ctrl+A 全选、右键菜单剪切 / 粘贴通过系统剪贴板同步受控值（四项齐全，无选区时剪切 / 复制禁用）；厂商编辑弹窗内点击菜单不误关弹窗、Esc 只关闭菜单；空白处 Ctrl+A 后 Ctrl+C 剪贴板保持哨兵值，非内容区拖选不产生选区，接入地址拖选可复制；Ctrl+−/=/0 前后截图像素一致（不缩放）；Alt+← 不后退；英文输入无拼写波浪线；复制地址按钮仍写入剪贴板。Ctrl+滚轮与文件拖入由 `zoomHotkeysEnabled: false` / `desktopGuards` 单元测试覆盖，本机自动化未注入这两类原生输入。
