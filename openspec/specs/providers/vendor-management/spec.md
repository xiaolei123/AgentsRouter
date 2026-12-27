# providers/vendor-management Specification

## Purpose

让用户用最少的步骤接入一家厂商，并为每家厂商单独控制协议地址、密钥、代理和网络参数，使不同网络环境下的厂商可以并存。

## Requirements

### Requirement: 内置厂商预置

系统 MUST 内置主流厂商预置。用户选择预置并填入密钥后即可使用，协议地址由预置提供。

#### Scenario: 用预置接入
- **WHEN** 用户选择"智谱"预置并填入密钥后保存
- **THEN** 厂商创建成功，其各协议地址已填好

#### Scenario: 预置覆盖面
- **WHEN** 用户打开预置列表
- **THEN** 至少包含：智谱、Z.ai、DeepSeek、Moonshot、阿里云百炼、火山方舟、MiniMax、阶跃星辰、百度千帆、硅基流动、OpenAI、Anthropic、Google Gemini、xAI、OpenRouter，以及自定义厂商

### Requirement: 自定义厂商

用户 MUST 能创建自定义厂商，为 Chat Completions、Responses、Messages 中的一种或多种分别填写接口地址，至少填写一种。

#### Scenario: 只有一种协议
- **WHEN** 用户创建自定义厂商并只填 Chat Completions 地址
- **THEN** 该厂商只有 Chat Completions 端点
- **AND** 其他协议的客户端请求经协议转换后使用该端点

#### Scenario: 一种协议都没填
- **WHEN** 用户保存自定义厂商时没有填写任何协议地址
- **THEN** 保存失败并提示至少填写一种协议地址

### Requirement: 一个厂商可有多个协议地址

一个厂商 MUST 能同时配置多种协议各自的地址。预置厂商 MUST 带好已知的各协议地址。

#### Scenario: 预置带多个协议
- **WHEN** 用户添加 DeepSeek 预置
- **THEN** 该厂商同时有 Chat Completions 与 Messages 两个地址

#### Scenario: 移除某个协议地址
- **WHEN** 用户清空某厂商的 Messages 地址
- **THEN** 该厂商不再通过 Messages 端点提供服务

### Requirement: 接口地址规范化

用户填写的接口地址缺少 `/v1` 路径时，系统 MUST 自动补全。地址以 `#` 结尾表示原样使用。

#### Scenario: 自动补全
- **WHEN** 地址填为 `https://api.example.com`
- **THEN** 实际请求发往 `https://api.example.com/v1/<端点路径>`

#### Scenario: 已带 /v1
- **WHEN** 地址填为 `https://api.example.com/v1`
- **THEN** 实际请求发往 `https://api.example.com/v1/<端点路径>`，不重复追加 `/v1`

#### Scenario: 原样使用
- **WHEN** 地址填为 `https://api.example.com/custom#`
- **THEN** 实际请求发往 `https://api.example.com/custom/<端点路径>`，不追加 `/v1`

### Requirement: 每厂商独立代理

每个厂商 MUST 能单独设置代理，可选：跟随系统、直连、自定义。自定义支持 http、https、socks5、socks5h，可带用户名和密码。

#### Scenario: 各厂商互不影响
- **WHEN** 厂商 A 设为自定义代理，厂商 B 设为直连
- **THEN** A 的上游请求经该代理发出
- **AND** B 的上游请求不经任何代理

#### Scenario: 默认跟随系统
- **WHEN** 用户没有修改某厂商的代理设置
- **THEN** 该厂商的请求使用系统代理设置

#### Scenario: 代理地址不合法
- **WHEN** 用户填写的代理地址协议不受支持或格式错误
- **THEN** 保存失败并提示原因

### Requirement: 每厂商独立超时

每个厂商 MUST 能单独设置首字节超时、空闲超时和总超时。

#### Scenario: 默认值
- **WHEN** 用户没有修改某厂商的超时设置
- **THEN** 首字节超时为 90 秒，空闲超时为 300 秒，总超时不限制

#### Scenario: 调高超时
- **WHEN** 用户把某厂商的首字节超时改为 200 秒
- **THEN** 该厂商的上游请求按 200 秒判定首字节超时，其他厂商不变

### Requirement: 启用、停用与排序

用户 MUST 能启用或停用厂商，并 MUST 能调整厂商的优先级顺序。

#### Scenario: 停用厂商
- **WHEN** 用户停用厂商 A
- **THEN** A 的模型退出路由，也不再出现在模型列表端点

#### Scenario: 删除厂商
- **WHEN** 用户删除厂商 A
- **THEN** A 的配置、模型及其相关的路由覆盖一并删除

### Requirement: 密钥的保存与显示

厂商密钥 MUST 保存在本地。界面 MUST 默认以掩码显示密钥，用户可手动查看。密钥 MUST NOT 在日志或错误信息中以明文出现。

#### Scenario: 掩码显示
- **WHEN** 用户查看厂商设置
- **THEN** 密钥只显示末 4 位

#### Scenario: 日志脱敏
- **WHEN** 上游错误信息里回显了密钥
- **THEN** 日志中的密钥为脱敏形式

#### Scenario: 明文告知
- **WHEN** 用户首次保存厂商密钥
- **THEN** 界面说明密钥将以明文形式保存在本机的应用数据目录

### Requirement: 连通性测试

用户 MUST 能对任一厂商发起连通性测试，测试 MUST 不消耗模型额度，并 MUST 区分：成功、地址不可达、代理连接失败、密钥无效。

#### Scenario: 测试成功
- **WHEN** 厂商地址可达且密钥有效
- **THEN** 显示成功及耗时

#### Scenario: 代理不可用
- **WHEN** 该厂商配置的代理无法连接
- **THEN** 显示"代理连接失败"

#### Scenario: 密钥无效
- **WHEN** 模型列表接口返回 401
- **THEN** 显示"密钥无效"

### Requirement: 同一预置可创建多个实例

用户 MUST 能基于同一预置创建多个厂商实例，各实例的配置与健康状态相互独立。

#### Scenario: 两个账号
- **WHEN** 用户用两个不同密钥各创建一个智谱厂商
- **THEN** 两者独立配置、独立计算健康状态
