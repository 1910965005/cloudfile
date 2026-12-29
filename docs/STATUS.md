# cloudfile 当前状态（唯一状态源）

| 项目 | 内容 |
| --- | --- |
| 更新日期 | 2026-12-29 |
| 代码基线 | `main`（F4 Web/CLI 体验与质量优化已实现并随 `v0.8.0` 发布；F4 验收见 [F4 验收](f4-acceptance.md)；F3 验收见 [F3 验收](f3-acceptance.md)；验证证据见 [PROGRESS.md](../PROGRESS.md)） |
| 最新正式版本 | `v0.8.0`（F4 Web/CLI 体验与质量优化；`v0.7.0`、`v0.6.0`、`v0.5.13`、`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 为历史版本；未创建 `v0.5.0` tag） |
| 当前阶段 | v0.8.1 Web 体验修复开发与验证中（纯前端，不改 API/迁移）；F4 已随 `v0.8.0` 发布；M21-M23 保持冻结 |
| 发布验证 | `v0.8.0` Release workflow run `52493020672`（第 2 次尝试）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets：3 平台归档 + `SHA256SUMS`）与单实例 HTTP/HTTPS Compose 冒烟全部通过（首次 HTTPS 冒烟因 runner 宿主 443 端口占用失败，仅重跑失败 job 后通过）；历史 `v0.7.0` Release run `52467649714`、`v0.6.0` `52453346243`、`v0.5.13` `52414375948`、`v0.5.9` `52337521370`、`v0.5.2` `52298063064`、`v0.5.1` `52270783162` 均成功 |
| 说明 | 本页是项目唯一“当前状态”来源；其他文档只描述各自主题，不再重复维护最新提交、CI 结果或完成度 |

## 1. 版本与发布边界

- **可部署版本**：`v0.8.0`（当前生产基线；F4 全站 Web 重做与 CLI 质量优化，基于 `v0.7.0` F3 标签/收藏/评论/统一搜索/权限增强，并包含 `v0.6.0` F2 统一 node 模型、F1 配置 schema、F0 数据安全网、M18/M19/M20）。`v0.7.0`、`v0.6.0`、`v0.5.13`、`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 保留为历史版本；未创建 `v0.5.0` tag。
- **升级要求**：`v0.8.0` 无新增数据库迁移（保持 `0001`–`0025`）、无 API/数据库契约变更，可从 `v0.7.0` 正常升级并支持回滚镜像至 `v0.7.0`；升级前仍建议停止旧栈并备份数据库、对象存储与 TOTP 密钥；升级后运行 `cloudfile db check` / `cloudfile config check` 与冒烟。`v0.7.0` 的增量迁移 `0021`–`0025`（权限过期/deny、标签、收藏、评论、搜索索引）已包含在 `v0.8.0` 基线中；`v0.6.0` 是历史破坏性版本（F2 升级说明保留在 [API 契约第 13 节](api-contract.md#13-v060-f2-破坏性变更与升级步骤)）；不支持旧二进制与新 schema 混跑。
- **冻结范围**：M21 组织/多组织、M22 OIDC RBAC、M23 Passkey 继续冻结，不在 `v0.6.0` 发布声明中。
- **v0.8.1 状态（开发中）**：针对 `v0.8.0` 巡查反馈做纯前端体验修复（全局字号/密度、详情抽屉二级 Tab、版本徽章、搜索/收藏视图与缩略图、活动分段加载、上传队列/目录上传、共享来源导航、设置二级页）；详见 [v0.8.1 规范](v0.8.1-web-experience.md)。第二大阶段（公开链接加密/编辑、API Token 编辑/删除、头像/状态、个人配额）已记录为 v0.8.1 完成后再讨论。
- **F4 状态（已完成并随 `v0.8.0` 发布）**：Web 全站统一重做为 WinUI 3 + OneDrive 单设计系统（仅保留一套 token 的 light/dark + 跟随系统）、品牌/PWA、异步状态/乐观更新/评论确认/共享分页（20/50/100/200 默认 50）/搜索 URL 筛选/无障碍/响应式与 CLI 输出质量优化；新增独立 Web/CLI 测试与 Playwright 视觉回归门禁；验收见 [F4 验收](f4-acceptance.md)，规范见 [F4 体验优化规范](f4-web-cli-optimization.md)。
- **F3 状态（2026-12-29）**：统一权限内核/deny/过期/批量授权、有效权限解释、空间+个人标签、个人收藏、扁平评论（硬删除）、统一搜索（名称/可见标签/评论/收藏，不做内容全文检索）与 `include=tags,favorite,commentCount` 批量聚合已完成；迁移 `0021`–`0025`；验收见 [F3 验收](f3-acceptance.md)。
- **F2 状态（2026-12-29 完成）**：单一 `node` 主表与引用统一、权限/回收站统一、`/api/v1` 多态路径与 `nodeType` 清理、同步协议 v2、`file_request` 撤销保留历史、`0018`–`0020` 迁移与最终旧表移除已完成；验收见 [F2 验收](f2-acceptance.md)。
- **F1 状态（随 `v0.5.13` 发布）**：统一环境变量 schema、严格启动校验/失败退出、capabilities 同源配置、生成配置文档与 `.env.example`、生产/开发/测试差异矩阵；详见 [F1 验收](f1-acceptance.md) 与 [配置参考](configuration.md)。
- **F0 状态（随 `v0.5.9` 发布）**：迁移规范/旧库升级测试、只读 `cloudfile db check`、备份恢复脚本与 CI 恢复演练、`cargo deny` 与当前源码镜像扫描门禁；详见 [F0 验收](f0-acceptance.md)。
- **M17 状态**：已取消并从仓库移除。不实施 OTel/OTLP、Grafana Dashboard 或 Prometheus 告警规则模板；保留 `/healthz`、`/readyz`、`/metrics`、请求 ID 和结构化日志。
- **M18/M19/M20 状态**：均已完成验收并随 `v0.5.1`/`v0.5.2` 发布；`v0.6.0` 完整包含这些能力。

## 2. 里程碑状态

| 里程碑 | 状态 | 已落地内容 | 未完成 / 不能验收的原因 |
| --- | --- | --- | --- |
| F3 后续功能与统一权限增强 | **已完成并通过验收，随 v0.7.0 发布（Release run `52467649714`）** | `authz` 统一权限/deny/过期/批量授权/有效权限解释；`0021`–`0025` 迁移；空间+个人标签、个人收藏、扁平评论硬删除、统一搜索与 `include` 聚合；Web/CLI/OpenAPI/文档同步 | 不做文件内容/OCR 全文检索；标签/收藏/评论不进入公共 `sync_change`；M21-M23 继续冻结 |
| F2 统一 node 模型 | **已完成并通过验收，随 v0.6.0 发布（Release run `52453346243`）** | `0018` 单一 node 表/回填/预检/过渡触发器；`0019` 引用统一与多态列移除；`0020` 移除旧 `file`/`folder` 与过渡触发器；权限祖先递归、统一回收站、file_request 撤销、share/grant/sync/DAV/版本/上传/复制统一；`/api/v1` 路径与 DTO `kind` 清理、sync v2；Web/CLI/OpenAPI/文档同步 | 无当前阶段遗留；旧 v1 同步游标需 410 后重新 snapshot；不支持旧二进制与新 schema 混跑 |
| F1 统一配置 schema | **已完成并通过验收，随 v0.5.13 发布** | 单一配置 schema、严格校验/失败退出、capabilities 同源、配置文档/`.env.example` 生成与差异矩阵 | 无当前阶段遗留；不引入热加载/配置中心或运行时 profile 开关 |
| F0 迁移与数据安全网 | **已完成并通过验收，随 v0.5.9 发布** | 已发布迁移不可变校验与旧库升级/一致性/幂等/并发测试；只读 `db check` 与异常注入；备份/恢复脚本与 CI 恢复演练；`cargo deny` 与镜像扫描 | 无当前阶段遗留；`db check` 只读不自动修复，备份仅覆盖内置 PostgreSQL |
| M17 可观测性 A | **已取消** | 无；相关模板与变量已移除 | 不纳入验收，不占用后续排期 |
| M18 Redis 共享限流 | **已实现并通过验收** | Redis 令牌桶、回退/重连、多实例启动守卫、指标、Compose overlay、capabilities 限流字段 | 无当前阶段遗留 |
| M19 边缘限速与 Compose 启动基线 | **已完成并通过验收，随 v0.5.2 发布** | Nginx 分类限速、受信代理、429 透传、SSE 特例、边缘回归、当前源码/overlay 冒烟 | 无当前阶段遗留；边缘限速默认关闭 |
| M20 TOTP 与安全中心 | **已实现并通过验收，随 v0.5.1/v0.5.2 发布** | TOTP/MFA 安全内核、恢复码、Web 安全中心、管理员重置、生产 Compose 接线与冒烟 | 无当前阶段遗留 |
| M21 组织/多组织/组织管理员 | **未开始（冻结）** | 无 | 需单独重新立项 |
| M22 OIDC 角色 RBAC | **未开始（冻结）** | 无 | 依赖 M21 |
| M23 Passkey | **未开始（冻结）** | 无 | 需单独排期 |
| F4 Web/CLI 体验与质量优化 | **已完成并通过验收，随 v0.8.0 发布（Release run `52493020672`）** | WinUI/OneDrive 单设计系统、light/dark/system 主题、品牌/PWA、全站页面重做、异步/乐观/确认/分页/URL 筛选、无障碍/响应式、CLI 质量与独立测试、Playwright 视觉回归 | 无当前阶段遗留；不新增业务功能/API/DB 迁移；不做文件内容/OCR 全文检索，标签/收藏/评论不进入公共 `sync_change`；M21-M23 继续冻结 |
| M24 文档与发布 | **v0.8.0 已发布（Release run `52493020672`）** | F4 文档、验收、版本、视觉回归基线、镜像与 Compose 冒烟；历史 v0.7.0/v0.6.0/v0.5.x 发布记录见 Release Notes | 无当前阶段遗留 |

**完成度结论**：F4 已完成并统一为 `v0.8.0`；F3 随 `v0.7.0`、F2 随 `v0.6.0`、F1 随 `v0.5.13`、F0 随 `v0.5.9` 发布；M18/M19/M20 已发布；M21-M23 继续冻结；`v0.5.0` 未创建 tag。

## 3. 当前部署与安全注意事项

1. 生产使用已发布的 `v0.8.0` 镜像与 Compose 模板；`v0.7.0` 及更早版本为历史版本。
2. 配置入口统一为 `crates/cloudfile/src/config/schema.rs`；修改环境变量须同步 schema 并重新生成 [配置参考](configuration.md)、根 `.env.example` 与 `deploy/compose/.env.example`。启动严格校验，非法已声明变量失败退出，未知 `CLOUDFILE_*` 默认 warning。
3. 部署前/排障时可运行 `cloudfile config check --role api --json`（或 `worker`/`dav`/`preview-worker`/`migrate`/`db-check`/`admin-reset-totp`/`all`）。
4. TOTP 密钥仅注入 API 容器；缺失/格式错误/无法解密已有密文时 API 启动失败。密钥与数据库备份分开保管；生产 `.env.example` 的 `CHANGE_ME*` 占位符必须替换。
5. M19 边缘限速默认全部关闭；开启前只配置显式受信代理，并按分类设置阈值。
6. `/metrics` 保持轻量 Prometheus 基线；不新增 OTel/可视化平台/告警模板维护责任。
7. 数据库升级前执行迁移校验与备份，升级后运行 `cloudfile db check`；`v0.8.0` 无新增迁移（保持 `0001`–`0025`，包含 `v0.7.0` 的增量迁移 `0021`–`0025`），详见 [数据库迁移规范](database-migrations.md)、[F4 验收](f4-acceptance.md)、[F3 验收](f3-acceptance.md) 与 [备份恢复](backup-restore.md)。
8. 供应链门禁：`cargo deny check` 与当前源码镜像 Trivy HIGH/CRITICAL 扫描；策略见 [供应链与镜像安全门禁](supply-chain.md)。
9. 同步客户端必须使用 v2 游标与 `kind` 字段；旧 `v1` 游标返回 `410 sync_reset_required`，按客户端状态机重新 snapshot。

## 4. 文档与实现对齐规则

- 只有已合并、通过测试且满足验收项的代码才能标记“已实现”。
- 进行中的能力必须标记“部分实现 / 未验收”；禁止描述为生产可用。
- M17 已取消：不得再要求配置 OTel/Grafana/Prometheus 告警模板。
- 规格变更先更新本页、[API 契约](api-contract.md)、[数据库迁移规范](database-migrations.md) 与 [部署指南](deployment.md)，再修改代码。
- 每个里程碑结束更新本页与 [发布说明](wiki/Release-Notes.md)，记录验证命令、结果和未通过项。
