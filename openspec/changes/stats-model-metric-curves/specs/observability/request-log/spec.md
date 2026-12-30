# Spec Delta

## MODIFIED Requirements

### Requirement: 当日用量汇总

界面 MUST 显示当日各厂商、各模型的请求数和 token 用量。「当日」MUST 按用户本地时区的自然日计算。

#### Scenario: 按厂商汇总
- **WHEN** 当日厂商 A 成功服务了 3 个请求
- **THEN** 汇总中厂商 A 的请求数为 3，并显示其 token 合计

#### Scenario: 当日按本地时区
- **WHEN** 用户本地时区为 UTC+8，本地时间为 07:00，且本地前一天 23:50 有一次请求
- **THEN** 当日用量只汇总本地当天 00:00 起的请求，该请求不计入
