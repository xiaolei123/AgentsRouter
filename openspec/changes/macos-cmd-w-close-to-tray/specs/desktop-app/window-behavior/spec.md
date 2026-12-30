# Spec Delta

## ADDED Requirements

### Requirement: macOS 关闭快捷键等同于关闭按钮

macOS 上，主窗口的快捷键拦截 MUST NOT 吞掉 Cmd+W；用户按 Cmd+W 时，主窗口 MUST 走与点击关闭按钮相同的路径：隐藏到系统托盘、出口服务继续运行、程序坞图标随主窗口隐藏而移除。非 macOS 平台上对应快捷键的现有行为 MUST 保持不变。

#### Scenario: macOS 上 Cmd+W 隐藏到托盘

- **WHEN** macOS 上主窗口可见且处于前台，用户按 Cmd+W
- **THEN** 主窗口隐藏，托盘图标保留
- **AND** 出口服务继续处理请求
- **AND** 程序坞不再显示应用图标，与点击关闭按钮的效果一致

#### Scenario: Cmd+W 隐藏后仍可唤出

- **WHEN** macOS 上用户通过 Cmd+W 隐藏主窗口后，点击托盘菜单的「显示窗口」
- **THEN** 主窗口重新显示并带焦点，程序坞图标恢复

#### Scenario: 非 macOS 行为不变

- **WHEN** Windows 上用户在主窗口按 Ctrl+W
- **THEN** 行为与变更前一致：快捷键被拦截，窗口既不关闭也不隐藏

#### Scenario: macOS 其余拦截不变

- **WHEN** macOS 上用户在主窗口按 Cmd+R
- **THEN** 页面不刷新，输入中的内容保持不变，与变更前一致
