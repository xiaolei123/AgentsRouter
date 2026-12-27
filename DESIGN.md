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

实现位置：`src/index.css`。浅色定义在 `:root`，深色在 `@media (prefers-color-scheme: dark)` 覆盖；通过 Tailwind 4 `@theme inline` 映射为 `bg-window`、`bg-panel`、`text-label-2`、`border-separator` 等工具类。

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
- **原生窗口材质（Windows 11）**：Tauri 主窗口启用 `transparent: true`、`noRedirectionBitmap: true`、`windowEffects: { effects: ["acrylic"] }`；前端在确认 Windows 11 且原生 Acrylic 应用成功后，给 `<html>` 加 `.native-glass`，让 `html / body / .app-window-bg` 透明，整窗真正透出并模糊窗口后面的画面。原生模式下表面透明度更低：侧栏/顶栏/内容区浅色 `0.42 / 0.38 / 0.42`、深色 `0.40 / 0.36 / 0.44`。系统主题切换时重新应用 Acrylic，保持深浅色一致。
- **统一的材质层级**：毛玻璃不止于窗口底层——分组面板/卡片用 `.material-panel`（原生模式下浅色 `rgba(255,255,255,0.74)`、深色 `rgba(44,44,46,0.66)`，顶部 1px 内高光），弹窗用 `.material-sheet`（浅色 `rgba(250,251,255,0.88)`、深色 `rgba(40,42,48,0.88)` + 背景模糊），浮层用 `.material-float`（`0.82`）；表单输入、按钮、分段控件等可操作控件仍保持不透明面板底，保证清晰的可操作性与文字对比度。降级模式下 `.material-panel` / `.material-sheet` 均为不透明 `--ar-panel`，与之前的观感一致。
- `prefers-reduced-transparency: reduce` 或原生材质不可用时自动回退到不透明 CSS 方案，不出现透明无底色窗口。
- 顶栏高 52px，`sticky top-0` 放在主区滚动容器内，内容从下方滚过。
- 侧栏宽 232px；窗口宽 `< 980px` 时收窄到 200px。
- 主内容最大宽度 1120px，居中。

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
- **模型列表**：宽屏（≥ 1024px）为 6 列网格表格（模型 / 类型 / 上下文窗口 / 最大输出 / 能力 / 操作）；窄屏自动变为两行卡片行：第一行模型名、厂商与徽标、右侧操作按钮；第二行类型、上下文、最大输出与能力。任何窗口宽度下都不需要横向滚动；隐藏/显示改为带 Tooltip 的眼睛图标按钮，保留原可访问名称。
- **厂商列表**：单个分组面板内用发丝线分行；每行左侧拖拽把手与紧凑上/下移，中间字母头像与信息，底部操作行在窄窗口仍保持单行（开关 + 编辑 / 连通性测试 / 刷新模型 / 删除）；窗口宽度 < 1000px 时隐藏开关旁重复的状态文字（上方状态徽标已表达）。
- **路由**：厂商优先级为带序号的凹槽列表；公开路由与别名共用 `TargetChain`（目标胶囊 + 健康点 + `→` 箭头，异常目标使用警示底色与「异常」文字）；别名弹窗目标行为带序号圆点的紧凑卡片。
- **日志**：当日用量面板为双栏（窄窗口单栏）表格；日志列表为单个分组面板，行内自然换行为两行，展开区为内嵌凹槽面板（时间线式尝试轨迹、转换损失、用量、错误）。
- **统计**：指标区为单块分组面板（6 格，2 / 3 / 6 列响应式）；趋势图整行，排行与分布 2 列；图表颜色全部来自 `--ar-chart-*`。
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

- **窗口外观与材质**：无边框 + `transparent: true` + `noRedirectionBitmap: true` + `shadow: true`；Windows 11 Acrylic 生效（DWM `DWMWA_SYSTEMBACKDROP_TYPE = 3`），系统阴影与圆角正常，窗口真正半透明并模糊其后的画面（浅色 / 深色均走查确认，面板保持不透明、文字清晰可读）。窗口置于桌面壁纸上时，顶栏与内容区能明显透出被模糊的背景色块；置于其他窗口上方时透出并模糊该窗口内容。Windows 10 或 `prefers-reduced-transparency` 时自动回退到不透明 CSS 毛玻璃。
- **绿色控制点**：还原 ↔ 最大化切换正常；最大化后按钮可访问名称与 Tooltip 同步变为「还原窗口」，还原后回到「放大窗口」；最大化时顶栏标题与内容左边缘对齐（608px vs 608px CSS）。
- **双击标题栏**：双击空白拖动区在最大化 / 还原之间各只切换一次；由 Tauri 内置 `data-tauri-drag-region` 的 `internal_toggle_maximize` 处理，页面未重复绑定双击事件。
- **黄色控制点**：窗口最小化（`IsIconic = true`），出口服务继续响应（`/v1/models` 返回 401，表示运行中且要求访问密钥）。
- **红色控制点**：窗口隐藏（`IsWindowVisible = false`），进程存活，出口服务继续响应；再次启动预览程序时由单实例回调唤回主窗口（`IsWindowVisible = true`）。
- **边缘缩放与最小尺寸**：`WM_NCHITTEST` 在左 / 右 / 上 / 下与四角分别返回 `HTLEFT` / `HTRIGHT` / `HTTOP` / `HTBOTTOM` / 四角命中码；`WM_GETMINMAXINFO` 最小跟踪尺寸约 1168×785 物理像素（对应 920×620 逻辑尺寸 + 非客户区）。
- **键盘焦点**：Tab 在窗口控制点之间移动，焦点环计算样式为 3px 系统蓝 35% 光环，截图中清晰可见。
- **拖动标题栏**：拖动区命中正确，`plugin:window|start_dragging` 调用返回成功；本机自动化输入无法驱动 Windows 原生拖动循环（合成鼠标事件不移动系统光标），实际拖动手感保留为唯一建议人工确认项。
- **下拉 / 菜单**：主页面下拉为原生 `<select>`（外观跟随系统主题），`SimpleSelect` 与 `DropdownMenu` 仅由组件测试覆盖，未在主页面使用。
