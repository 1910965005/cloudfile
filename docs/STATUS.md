# cloudfile 当前状态（唯一状态源）

| 项目 | 内容 |
| --- | --- |
| 更新日期 | 2026-12-29 |
| 代码基线 | `main`（F1 统一配置 schema 已完成并随 `v0.5.13` 发布；验证证据见 [PROGRESS.md](../PROGRESS.md)） |
| 最新正式版本 | `v0.5.13`（F1 统一配置 schema 版本；`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 为历史版本；未创建 `v0.5.0` tag） |
| 当前阶段 | F1 统一配置 schema 完成；下一阶段 `v0.6.0` 统一节点模型尚未开始；M21-M23 保持冻结 |
| 发布验证 | `v0.5.13` Release run `52414375948` 成功：CLI 三平台归档、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）、单实例 HTTP 与 HTTPS/Caddy Compose 冒烟全部通过；历史 `v0.5.9` Release run `52337521370` 成功，`v0.5.2` Release run `52298063064` 成功，`v0.5.1` Release run `52270783162` 成功 |
| 说明 | 本页是项目唯一“当前状态”来源；其他文档只描述各自主题，不再重复维护最新提交、CI 结果或完成度 |

## 1. 版本与发布边界

- **可部署版本**：`v0.5.13`（包含 `v0.5.9` F0 数据安全网、F1 统一配置 schema，以及 `v0.5.2` 的 M18 Redis 共享限流、M19 边缘限速与 Compose 启动基线、M20 TOTP 安全中心）。`v0.5.9`、`v0.5.2`、`v0.5.1` 与 `v0.4.0` 保留为历史版本；未创建 `v0.5.0` tag。
- **冻结范围**：M21 组织/多组织、M22 OIDC RBAC、M23 Passkey 继续冻结，不在 `v0.5.13` 发布声明中。
- **F1 状态（2026-12-29 完成）**：统一环境变量 schema、严格启动校验/失败退出、capabilities 同源配置、生成/检查配置文档与 `.env.example`、生产/开发/测试差异矩阵已完成；详见 [F1 验收](f1-acceptance.md) 与 [配置参考](configuration.md)。
- **F1 边界**：不新增业务 API（仅新增本地运维命令 `cloudfile config check|schema|docs|example`）、不新增数据库迁移（仍为 `0001`–`0017`），不包含统一节点模型实现；`v0.6.0` 统一节点模型尚未开始。
- **F0 状态（2026-12-29 完成并随 `v0.5.9` 发布）**：迁移规范/旧库升级测试、只读 `cloudfile db check`、生产备份恢复脚本与 CI 恢复演练、`cargo deny` 与当前源码镜像扫描门禁；详见 [F0 验收](f0-acceptance.md)。
- **M17 状态**：已取消并从仓库移除。不实施 OTel/OTLP、Grafana Dashboard 或 Prometheus 告警规则模板，也不引入其他复杂观测性组件。保留现有 `/healthz`、`/readyz`、`/metrics`、请求 ID 和结构化日志。
- **M18/M19/M20 状态**：均已完成验收并随 `v0.5.1`/`v0.5.2` 发布；`v0.5.13` 完整包含这些能力。验证证据见 [PROGRESS.md](../PROGRESS.md)。

## 2. 里程碑状态（v0.5.x）

| 里程碑 | 状态 | 已落地内容 | 未完成 / 不能验收的原因 |
| --- | --- | --- | --- |
| F1 统一配置 schema | **已完成并通过验收，随 v0.5.13 发布** | 单一配置 schema 覆盖运行时/edge/compose/script/test/client；API/Worker/DAV/Preview/Migrate/DB check/Admin reset 启动严格校验并失败退出；`ConfigSource` 纯解析与角色必填矩阵；capabilities 从同一配置派生；`docs/configuration.md`、根 `.env.example`、`deploy/compose/.env.example` 生成与 CI 漂移检查；生产/开发/测试差异矩阵 | 无当前阶段遗留；不引入热加载/配置中心或运行时 profile 开关；edge 容器仍保留 shell 严格解析，变量/默认值纳入 schema 文档与漂移测试 |
| F0 迁移与数据安全网 | **已完成并通过验收，随 v0.5.9 发布** | 已发布迁移不可变校验与 v0.5.2 升级/新旧 schema 一致/幂等/并发迁移测试；只读 `cloudfile db check [--json]` 与异常注入测试；PostgreSQL 备份/恢复脚本（SHA256+manifest、非空库保护）与 CI 真实恢复演练；`cargo deny` 与当前源码 `cloudfile`/`cloudfile-web` Trivy HIGH/CRITICAL 扫描；F0 验收/供应链/备份文档 | 无当前阶段遗留；`db check` 只读不自动修复，备份仅覆盖内置 PostgreSQL，对象存储与 TOTP 密钥需独立备份与演练 |
| M17 可观测性 A | **已取消** | 无；`deploy/observability/` 与 OTel 环境变量模板已移除 | 不纳入验收，不占用后续排期 |
| M18 Redis 共享限流 | **已实现并通过验收** | Redis 令牌桶（使用 Redis 服务端时间）、Redis 故障回退与重连、多实例启动守卫、Redis 指标、Compose Redis overlay、`/system/capabilities` 限流字段；CI 覆盖共享桶/跨实例 HTTP 429/回退/恢复/转发头安全 | 无当前阶段遗留；Redis SSE Pub/Sub 移出范围，跨实例 SSE 继续使用既有 PostgreSQL `LISTEN/NOTIFY` |
| M19 边缘限速与 Compose 启动基线 | **已完成并通过验收，随 v0.5.2 发布** | Nginx 按 API/认证/下载分享/DAV 分类的 `limit_req`、下载/分享与 DAV 的连接数/带宽限制、SSE 流式特例、边缘 429 与 API 429 原样透传、显式受信代理 CIDR 与 Caddy 子网、真实容器回归、当前源码栈与外部 DB/S3/Redis overlay 真实启动冒烟 | 无当前阶段遗留；边缘限速仍默认关闭，生产开启需按部署指南配置受信代理与阈值 |
| M20 TOTP 与安全中心 | **已实现并通过验收，随 v0.5.1/v0.5.2 发布** | 后端安全内核（迁移 `0017`、事务化消费、失败限流、128-bit 恢复码、登录联合契约、break-glass 审计与测试）；Web `/mfa`、`/settings/security` 本地二维码与恢复码流程；`/admin/security` 用户搜索与 TOTP 重置入口及组件测试；生产 API 注入 TOTP 配置、缺失密钥启动失败测试、Release Compose 冒烟 TOTP 断言 | 无当前阶段遗留 |
| M21 组织/多组织/组织管理员 | **未开始（冻结）** | 无 | 需单独重新立项；不与 M19 并行 |
| M22 OIDC 角色 RBAC | **未开始（冻结）** | 无 | 依赖 M21 的身份/组织模型决策 |
| M23 Passkey | **未开始（冻结）** | 无 | 需单独排期 |
| M24 文档与发布 | **v0.5.2 已发布；F0 随 v0.5.9、F1 随 v0.5.13 发布** | M18/M19/M20 文档、版本、镜像与 Compose 冒烟；v0.5.0 未创建；Release run `52298063064` 通过；F0 随 v0.5.9、F1 随 v0.5.13 发布 | 无当前阶段遗留；`v0.5.13` Release run `52414375948` 已通过 |
| v0.6.0 统一节点模型 | **未开始** | 计划将文件/文件夹及授权/分享/同步/功能引用统一到 `node.id`，作为下一个主要破坏性变更 | 需沿用 F0/F1 的迁移规范、升级测试、备份恢复、不变量检查与配置 schema 流程 |

**完成度结论**：F1 统一配置 schema 已完成并统一为 `v0.5.13`；F0 数据安全网已完成并随 `v0.5.9` 发布；M18、M19、M20 已完成验收并随 `v0.5.1`/`v0.5.2` 发布；M21-M23 继续冻结；`v0.6.0` 统一节点模型尚未开始。`v0.5.0` 未创建 tag。

## 3. 当前部署与安全注意事项

1. 生产使用已发布的 `v0.5.13` 镜像与 Compose 模板；`v0.5.9`/`v0.5.2` 为历史版本，未创建 `v0.5.0` tag。
2. 配置入口统一为 `crates/cloudfile/src/config/schema.rs`；修改或新增环境变量必须同步 schema 并重新生成 [配置参考](configuration.md)、根 `.env.example` 与 `deploy/compose/.env.example`。已声明变量非法会在启动前失败退出，未知 `CLOUDFILE_*` 默认 warning（`config check --strict` 失败）。
3. 部署前/排障时可运行 `cloudfile config check --role api --json`（或 `worker`/`dav`/`preview-worker`/`migrate`/`db-check`/`admin-reset-totp`/`all`）；生产/开发/测试差异见 [配置参考](configuration.md) 矩阵。
4. TOTP 密钥通过生产 Compose 仅注入 API 容器；`CLOUDFILE_TOTP_ENCRYPTION_KEY` 缺失、格式错误或无法解密已有密文时 API 启动失败；请将密钥与数据库备份分开保管。生产 `.env.example` 的 `CHANGE_ME*` 占位符必须替换。
5. TOTP 全流程（登录挑战、`/mfa`、安全中心、恢复码、管理员重置、break-glass）已发布；生产启用前仍需按照部署指南配置有效密钥。
6. M19 边缘限速默认全部关闭，不改变默认部署行为；开启前应只配置显式受信代理（默认空）、按分类设置阈值，并参考 `deploy/compose/.env.example` 与部署指南。`limit_rate` 是单连接响应带宽；上传与直传 S3 不做限速。
7. `/metrics` 继续作为轻量 Prometheus 基线保留；不新增 OTel 导出、可视化平台或告警模板维护责任。
8. 数据库升级前执行已发布迁移校验与备份；升级后运行 `cloudfile db check`。备份/恢复步骤见 [备份、恢复与恢复演练](backup-restore.md)，迁移规范见 [数据库迁移与升级规范](database-migrations.md)。
9. 供应链门禁已进入 CI：`cargo deny check` 与当前源码 `cloudfile`/`cloudfile-web` 镜像 Trivy HIGH/CRITICAL（可修复项）扫描；策略与豁免见 [供应链与镜像安全门禁](supply-chain.md)。

## 4. 文档与实现对齐规则

- 只有已经合并、通过对应测试且满足验收项的代码，才能在文档中标记为“已实现”。
- 进行中的能力必须标记“部分实现 / 未验收”，并列出缺口；禁止描述为用户可用功能。
- M17 已取消：任何文档、环境变量模板、Compose 或部署说明都不得再要求配置 OTel、Grafana 或 Prometheus 告警模板。
- 规格变更先更新本页、[v0.5.0 规划](v0.5.0-planning.md)、[API 契约](api-contract.md)与[部署指南](deployment.md)，再修改代码。
- 每个里程碑结束必须更新本页与[发布说明](wiki/Release-Notes.md)，记录验证命令、结果和未通过项。
