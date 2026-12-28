# PROGRESS

> 当前大阶段：M18 Redis 共享限流
> 大阶段出口：M18-1 至 M18-4 全部验证通过并记录验证证据；Redis SSE Pub/Sub 移出 v0.5.0
> 最后更新：2026-12-28

## 小阶段目标

- [x] M18-1 范围与契约冻结
  目标：明确 M18 只做 Redis 共享限流，固定 capabilities 字段、配置语义、限流行为和验收标准。
  验收：决策/规划/STATUS/API 契约/架构/部署/运维/Wiki 一致；无业务代码改动；CI 通过。

- [x] M18-2 限流实现收口、能力字段与契约生成
  目标：修正 Redis 限流实现与安全细节，暴露 capabilities 字段，清理 Redis SSE 占位指标，更新 OpenAPI/TS schema。
  验收：限流实现与契约一致；capabilities 字段和 schema 正确；Redis URL 密码不泄漏；相关基础测试通过；CI 通过。

- [ ] M18-3 多实例、启动守卫与故障回退验收
  目标：用 Actions 中的真实 Redis 服务验证共享限流、启动守卫、故障回退、并发和转发头安全。
  验收：两实例共享 429、Redis 断开回退、多实例启动失败、单实例无 Redis 正常、安全回归等测试全部通过。

- [ ] M18-4 安全回归与阶段收尾
  目标：完成 M18 最终验收、文档同步、STATUS/发布说明更新和完成记录。
  验收：M18 验收清单全部满足；PROGRESS 勾选并记录证据；全量 CI 通过；不进入 M19、不打版本 tag。

## 完成记录

- 2026-12-28：M18-1 完成，PR #5（CI run `52244834113` 两个 job 通过）；M18 范围收敛为仅 Redis 共享限流，Redis SSE Pub/Sub 移出 v0.5.0，capabilities/配置/回退/安全契约与文档基线已冻结。
- 2026-12-28：M18-2 完成，capabilities 字段与 Redis 服务端时间令牌桶已实现，SSE 占位指标已移除，OpenAPI/TS schema 经 Actions 生成并回填，CI run `52247293322` 两个 job 均通过。
<!-- 每完成一个小阶段并验证后，勾选对应复选框并追加一句完成记录；未验证不得勾选。 -->
