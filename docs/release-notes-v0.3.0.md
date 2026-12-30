## AgentsRouter v0.3.0

让统计更懂你的一天，也让 macOS 用起来更像原生应用。

### 下载

| 包 | 文件 | 说明 |
| --- | --- | --- |
| macOS（Apple Silicon） | `AgentsRouter_0.3.0_aarch64.dmg` | 推荐。拖入「应用程序」；未做 Apple 公证，首次打开可能被 Gatekeeper 拦截（右键 → 打开，或到「系统设置 → 隐私与安全性」放行） |
| macOS 便携版 | `AgentsRouter_0.3.0_aarch64-portable.zip` | 解压后直接运行 `AgentsRouter.app` |

> Windows x64 安装版与便携版需在 Windows 上执行 `npm run tauri build` 与 `node scripts/make-portable.mjs` 后补传。

### 本版更新

- **按模型时间线**：统计页新增「生成速度（按模型）」与「缓存命中率（按模型）」两张曲线图。今日每 10 分钟一个时间桶、近 7 天每 1 小时一个时间桶，每个上游模型一条线；鼠标移到任意位置显示该时间桶的起止时间与每个模型的数值（无数据显示 `—`），没有数据的时段断线而不是落到 0。生成速度 = 输出 ÷ 生成耗时（仅流式成功请求，按 token 加权），缓存命中率 = 缓存读取 ÷ 输入（按 token 加权）。
- **本地时区**：统计页「今日」的日边界、小时柱标签与日志页「当日用量」改按本地时区的自然日计算；不再按 UTC 换日。
- **统计页自动刷新**：停留在统计页时每 60 秒自动重新取数，离开后停止。
- **模型列表只返回公开模型名**：出口 `GET /v1/models` 不再混入 `v_xxxxx/gpt-6.1-sol` 这类「厂商/模型」条目。`厂商/模型` 写法仍可路由，`GET /v1/models/{厂商/模型}` 仍可按 id 查询；隐藏模型仍从列表消失。
- **macOS Cmd+W**：与点击关闭按钮一致——隐藏到托盘、出口服务继续运行、程序坞图标消失。其余拦截快捷键（Cmd+R、Cmd+F、Cmd+P、Cmd+滚轮、非输入区 Ctrl+A 等）保持不变；Windows 上 Ctrl+W 行为不变。
- 同步双语 README 与版本记录。

### 说明

- macOS 要求 macOS 13+，Apple Silicon（arm64）。
- DMG 未做 Apple 公证：首次打开若被 Gatekeeper 拦截，右键 → 打开，或在「系统设置 → 隐私与安全性」里允许。
- 数据目录：macOS 为 `~/Library/Application Support/com.agentsrouter.desktop`；出口默认 `http://127.0.0.1:7788`。
