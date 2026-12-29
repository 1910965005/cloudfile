# F2 统一 node 模型验收（v0.6.0）

| 项目 | 内容 |
| --- | --- |
| 状态 | 已完成（F2-A–F2-E）；`v0.6.0` 已发布并验证 |
| 版本 | `v0.6.0`（统一 node 模型；破坏性 schema/API 版本） |
| 基线 | `v0.5.13`；新增迁移 `0018`–`0020` |
| 验收记录 | [PROGRESS.md](../PROGRESS.md)、[STATUS.md](STATUS.md) |
| 发布验证 | `v0.6.0` Release workflow run `52453346243` 成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）、单实例 HTTP 与 HTTPS/Caddy Compose 冒烟全部通过 |

## 1. 目标与范围

F2 将文件/文件夹元数据统一到单一 `node` 主表，并统一授权、分享、同步、版本、上传、文件请求、复制、WebDAV 锁与回收站引用：

1. 单一 `node` 表（`kind`、字段约束、父节点 folder 约束、统一名称唯一索引、搜索/回收站索引）；
2. 回填旧 `file`/`folder`，保留既有节点 UUID 与所有业务数据；
3. 活跃引用统一到 `node.id`，移除活跃表多态 `node_type`（历史 tombstone/审计保留 kind）；
4. 权限沿 `node` 祖先链统一继承；回收站按 `trash_batch` 统一子树软删除/恢复/永久删除；
5. `/api/v1` 直接破坏性清理多态路径与 `nodeType` 字段，统一 `nodeId` + `kind`；同步协议升级游标 `v2`（旧 `v1` 返回 `410 sync_reset_required`）；
6. `file_request` 在节点永久删除时保留请求/上传历史，置 `revoked_at`、解除节点引用，公开接口 404；
7. 升级测试覆盖 v0.5.13 旧库 → 最新 schema、数据保留、schema parity、幂等、冲突中止与最终旧表清理；
8. Web/CLI/OpenAPI/Wiki/部署/运维/发布说明同步更新并完成 `v0.6.0` 发布验证。

不在范围：组织/多组织、OIDC 角色 RBAC、Passkey（继续冻结）；不新增 `/api/v2` 双路由。

## 2. 验收矩阵

| 批次 | 交付物 | 自动化验证 |
| --- | --- | --- |
| F2-A schema 扩展与迁移安全网 | `0018_unified_node_model.sql`：单一 node 表、约束/索引、旧表回填、同名/ID 冲突预检、临时双向触发器；`node_model` 测试、升级断言、`db check` 过渡同步检查 | PR #36/#37 全量 CI；`migration_safety` 升级/幂等/并发/schema parity；触发器与冲突中止测试 |
| F2-B 领域核心/权限/回收站 | `metadata`/`quota`/`version`/`upload`/`copy`/`copy_job`/`file_request`/`search`/`trash` 改用 node；授权祖先递归统一；回收站子树统一与配额/blob/版本/预览/锁/请求清理；file_request 撤销保留历史 | PR #38 全量 CI；trash/version/upload/copy/async_jobs/share/sync/WebDAV 集成测试；`db check` 统一 node 不变量 |
| F2-C 引用统一与迁移 | `0019_unify_node_references.sql`：移除多态列，统一 FK/kind 校验触发器；share/grant 派生 kind；sync kind + v2；DAV lock node_id；复制/文件请求保留历史语义 | PR #38 全量 CI；旧库升级到 0019 预检与数据保留；分享固定版本/同步/DAV/文件请求回归 |
| F2-D API/协议破坏性清理 | `/api/v1/nodes/{node_id}/share-links`、`/api/v1/nodes/{node_id}/grants[/{grantee_type}/{grantee_id}]`、`/api/v1/trash/{node_id}[/restore]`；DTO `nodeType`→`kind`；sync v2 与旧 v1 410；Web/CLI/OpenAPI/文档/冒烟脚本更新 | PR #39 全量 CI（Rust/OpenAPI+Web/边缘/供应链/当前源码+overlay+备份恢复）；API 契约测试、Web Vitest、CLI 真实 API 与 mock 测试 |
| F2-E 契约清理、验收与发布 | `0020_drop_legacy_node_tables.sql`：移除 file/folder 与临时触发器/函数；最终升级/回归/恢复演练；版本 `0.6.0`；文档/Wiki/Release Notes/F2 验收；tag `v0.6.0` 与 Release workflow | PR #40 全量 CI；`migration_safety`/`node_model`/`db check`/备份恢复演练/Compose 冒烟；Release run `52453346243` 成功 |

## 3. 最终验收清单

- [x] 单一 `node` 表、kind/字段约束、父节点必须为 folder、统一名称唯一索引与搜索/回收站/空间索引
- [x] 旧 `file`/`folder` 数据完整回填，节点 UUID/名称/父子/时间/回收站/staging/版本/blob 保留
- [x] 迁移前预检跨类型同名/ID 重叠/非法跨租户/kind 不匹配引用并明确失败，不产生半成品
- [x] 权限消费 `node_grant.node_id` + node 祖先链递归，统一用户/团队/空间角色语义
- [x] 回收站统一 node 子树 trash/restore/purge；配额/blob/版本/预览/授权/分享/DAV/上传会话清理一致；sync tombstone 保留
- [x] 永久删除节点时 `file_request` 保留记录与上传历史、置 `revoked_at`、解除节点引用、公开接口 404
- [x] `/api/v1` 多态路径与 `nodeType` 字段清理，统一 `nodeId` + `kind`；文件/目录语义化端点保留
- [x] 同步协议 v2 游标与 `kind` 字段；旧 `v1` 游标返回 `410 sync_reset_required`
- [x] Web、CLI、OpenAPI、API/sync/迁移/部署/运维/Wiki/Release Notes 文档同步
- [x] `0018`–`0020` append-only 迁移、最终 `file`/`folder` 表与临时触发器/函数移除
- [x] v0.5.13 种子升级到最新 schema、数据/引用保留、fresh/upgrade schema parity、幂等、并发与冲突中止测试
- [x] 全量 CI（Rust/OpenAPI+Web/边缘/供应链/当前源码/overlay/备份恢复）通过
- [x] 创建 `v0.6.0` tag，Release workflow run `52453346243` 验证 CLI 三平台归档/镜像/GitHub Release（4 assets）/HTTP+HTTPS Compose 冒烟并回填记录

## 4. 破坏性升级与回滚

- 升级前停止旧栈，使用 `scripts/backup-prod.sh` 备份 PostgreSQL 并独立备份对象存储与 TOTP 密钥；预检 SQL 与步骤见 [API 契约第 13 节](api-contract.md#13-v060-f2-破坏性变更与升级步骤) 与 [数据库迁移规范](database-migrations.md)。
- 不支持旧二进制与新 schema 混跑；回滚通过恢复备份 + `v0.5.13` 镜像完成。
- 旧数据库若存在同目录 file/folder 同名或关键孤儿/跨租户引用，迁移会中止并给出错误，需先人工修复而非自动改名/静默丢引用。

## 5. 已知边界

- 组织/多组织、OIDC RBAC、Passkey 仍冻结，不包含在 `v0.6.0`。
- 旧客户端/脚本必须使用 `kind` + `nodeId` 与 v2 同步游标；`v1` 游标需重新 snapshot。
- `FileRequestDto.folderId`（nullable）与 `CopyJobDto.sourceFolderId` 等目录语义字段保留，避免无必要的文件/目录专属端点重写。
