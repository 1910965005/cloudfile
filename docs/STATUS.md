# cloudfile 当前状态（唯一状态源）

| 项目 | 内容 |
| --- | --- |
| 更新日期 | 2026-12-28 |
| 代码基线 | `main`（M18 执行中，未发布；验证证据见 [PROGRESS.md](../PROGRESS.md)） |
| 最新正式版本 | `v0.4.0`（生产支持基线） |
| 当前阶段 | 仅 M18 Redis 共享限流执行中（M18-1 至 M18-4）；M19/M20 及 M21-M23 冻结，等待 M18 验收 |
| 说明 | 本页是项目唯一“当前状态”来源；其他文档只描述各自主题，不再重复维护最新提交、CI 结果或完成度 |

## 1. 版本与发布边界

- **可部署版本**：`v0.4.0`。生产部署、升级、备份恢复与用户文档默认以 `v0.4.0` 为准。
- **不可部署代码**：当前 `main` 包含尚未验收的 `v0.5.0` 部分实现，没有 `v0.5.0` 标签。不得把当前 `main` 用于生产。
- **新功能状态**：仅解冻 M18 Redis 共享限流；M19/M20 及组织、OIDC RBAC、Passkey 等保持冻结，M18 未验收前不并行推进其他阶段。
- **M17 状态**：已取消并从仓库移除。不实施 OTel/OTLP、Grafana Dashboard 或 Prometheus 告警规则模板，也不引入其他复杂观测性组件。保留现有 `/healthz`、`/readyz`、`/metrics`、请求 ID 和结构化日志。
- **M18 范围（2026-12-28 收敛）**：只完成 Redis 共享限流；Redis SSE Pub/Sub 移出 v0.5.0，跨实例 SSE 继续使用既有 PostgreSQL `LISTEN/NOTIFY`。当前仅推进 M18，小阶段清单见 [PROGRESS.md](../PROGRESS.md)。

## 2. v0.5.0 里程碑状态

| 里程碑 | 状态 | 已落地内容 | 未完成 / 不能验收的原因 |
| --- | --- | --- | --- |
| M17 可观测性 A | **已取消** | 无；`deploy/observability/` 与 OTel 环境变量模板已移除 | 不纳入 `v0.5.0`，不占用后续排期 |
| M18 Redis 共享限流 | **部分实现（当前执行中）** | Redis 令牌桶（使用 Redis 服务端时间）、Redis 故障回退内存限流、多实例启动守卫、Redis 指标、Compose Redis overlay、`/system/capabilities` 限流字段；已移除 SSE 占位指标 | 未验收：无两实例共享限流/断连回退自动化测试；Redis URL 密码脱敏仅有基础单测。范围已收敛为仅共享限流；Redis SSE Pub/Sub 移出 v0.5.0，跨实例 SSE 继续使用既有 PostgreSQL `LISTEN/NOTIFY`；M18 当前按 M18-1 至 M18-4 小阶段推进 |
| M19 边缘限速与发布冒烟 | **部分实现** | Nginx 限速配置生成、429 JSON、外部 DB/S3 overlay、发布后 HTTP/HTTPS Compose 冒烟脚本 | 未验收：Nginx 限速为全局限速而非按 API/认证/下载/DAV 分类；`error_page 429` 会改写 API 自身 429 并将 `Retry-After` 固定为 1；缺少真实容器限速/SSE/大文件回归；现有发布冒烟只验证已发布镜像，不验证当前源码 |
| M20 TOTP 与安全中心 | **部分实现，禁止默认启用** | 迁移 `0016_totp_2fa.sql`、后端 TOTP/MFA API、恢复码、管理员重置 API、break-glass CLI、OpenAPI 与 Web schema 条目 | 未验收：没有 `/mfa` 页面、TOTP 安全中心和管理员重置 UI；登录接口在 OpenAPI/TS 中仍错误声明为只返回 `AuthMeResponse`；challenge 缺少失败限流且验证码/挑战消费不是原子事务；pending secret 过期时间未执行；无 TOTP 单元/集成测试；生产 Compose 未注入 `CLOUDFILE_TOTP_ENCRYPTION_KEY`，当前源码栈启动会失败 |
| M21 组织/多组织/组织管理员 | **未开始（冻结）** | 无 | 需先完成文档基线、M18-M20 验收，再单独评审是否进入 `v0.5.0` |
| M22 OIDC 角色 RBAC | **未开始（冻结）** | 无 | 依赖 M21 的身份/组织模型决策 |
| M23 Passkey | **未开始（冻结）** | 无 | 依赖 M20 完整交付与稳定 |
| M24 文档与发布 | **前置工作中** | 当前状态页与 v0.5 文档基线重整 | 尚未达到发布验收；`cargo deny` 与镜像扫描也未进入 CI |

**完成度结论**：按验收标准，`v0.5.0` 没有任何里程碑完成，整体处于早期部分实现阶段。不能用“代码已提交”替代“里程碑已验收”。

## 3. 当前部署与安全注意事项

1. 生产只使用已发布的 `v0.4.0` 镜像与 Compose 模板。
2. 当前 `main` 的 `deploy/compose/compose.yaml` 仍未把 `.env` 中的 TOTP 密钥传入 API 容器，而 TOTP 默认开启且在启动时校验密钥；使用当前源码 overlay 启动会失败。此项必须在解冻 M20 后修复并加入真实启动测试。
3. 当前 `main` 的后端 TOTP 接口已生成 OpenAPI/schema，但没有可用的 Web 流程；启用 TOTP 会导致浏览器登录无法完成二次验证。
4. 当前 `main` 的边缘限速默认关闭；在修复 429 语义与分类限速前不得在生产启用。
5. `/metrics` 继续作为轻量 Prometheus 基线保留；不新增 OTel 导出、可视化平台或告警模板维护责任。

## 4. 文档与实现对齐规则

- 只有已经合并、通过对应测试且满足验收项的代码，才能在文档中标记为“已实现”。
- 进行中的能力必须标记“部分实现 / 未验收”，并列出缺口；禁止描述为用户可用功能。
- M17 已取消：任何文档、环境变量模板、Compose 或部署说明都不得再要求配置 OTel、Grafana 或 Prometheus 告警模板。
- 规格变更先更新本页、[v0.5.0 规划](v0.5.0-planning.md)、[API 契约](api-contract.md)与[部署指南](deployment.md)，再修改代码。
- 每个里程碑结束必须更新本页与[发布说明](wiki/Release-Notes.md)，记录验证命令、结果和未通过项。
