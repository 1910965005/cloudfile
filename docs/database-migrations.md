# 数据库迁移与升级规范

| 项目 | 内容 |
| --- | --- |
| 状态 | 当前有效（F0 迁移安全网 + F2/F3/v0.9/`v0.10.1` 增量迁移；`0028` 随 `v0.10.1` 发布） |
| 当前基线 | `v0.10.1` / `0001`–`0028`（`0028_upload_control_plane.sql`：上传控制面/lease 与预览 pack claim 字段）；历史 `v0.10.0` / `0001`–`0027`、`v0.7.0` / `0001`–`0025`、`v0.6.0` / `0001`–`0020`、`v0.5.13` / `0001`–`0017` |
| 迁移目录 | `crates/cloudfile/migrations/` |
| 校验脚本 | `scripts/check-migrations.sh`、`scripts/released-migrations.sha256` |
| 升级测试 | `crates/cloudfile/tests/migration_safety.rs` |

## 1. 基本原则

1. **已发布迁移不可修改**：`0001`–`0017` 已在 `v0.5.2` 发布并在 `v0.5.9`/`v0.5.13` 保持；`0018`–`0020` 随 `v0.6.0` 发布；`0021`–`0025` 随 `v0.7.0` 发布；`0026`–`0027` 随 `v0.9.0` 发布（v0.8.1、v0.10.0 无新增迁移）；`0028` 随 `v0.10.1` 发布，摘要已写入 `scripts/released-migrations.sha256`；修改或删除已发布迁移会导致已有数据库的 SQLx checksum 校验失败。
2. **只追加新迁移**：所有变更写入下一个连续编号的 `NNNN_description.sql`，不重排、不复用编号。
3. **破坏性变更使用 expand / contract**：
   - 先新增兼容结构（表/列/索引/双写）；
   - 再回填数据并验证；
   - 切换读写路径；
   - 最后在后续迁移中移除旧结构。
4. **迁移必须可在全新库和旧库升级两种路径下得到相同结构**。
5. **迁移是部署的一部分**：生产执行破坏性迁移前必须先备份；恢复和回滚步骤写入发布说明。
6. **不得在迁移中写入密钥/密码/令牌明文**。

## F2 统一 node 迁移（v0.6.0）

- `0018_unified_node_model.sql`：创建单一 `node` 主表（kind/字段/父目录约束、统一名称唯一索引、搜索/回收站/空间索引），回填旧 `file`/`folder` 并预检跨类型同名/ID 冲突；过渡期临时添加双向同步触发器与 `db check` 漂移检查。
- `0019_unify_node_references.sql`：预检并统一 `node_grant`、`share_link`、`file_version`、`upload_version_target`、`upload_session`、`file_request`、`dav_lock`、`copy_job` 引用到 `node.id`，移除活跃表多态 `node_type`，`sync_change`/`trash_batch_item` 捕获列改为 `kind`；`file_request` 引用改为可空 `node_id` 以支持撤销历史保留。
- `0020_drop_legacy_node_tables.sql`：最终移除旧 `file`/`folder` 表与过渡触发器/函数，仅保留单一 `node` 模型；最终发布 `v0.6.0`。
- 升级前必须停止旧栈并备份数据库（`scripts/backup-prod.sh`）、对象存储与 TOTP 密钥；任何预检失败会中止迁移且不留下半成品。迁移后执行 `cloudfile db check` 与配置/接口冒烟。回滚通过恢复备份 + `v0.5.13` 镜像，不支持新旧 schema 混跑。
- 查询预检示例（同目录 file/folder 同名）：
  `SELECT space_id, parent_id, lower(name), count(*) FROM (SELECT space_id,parent_id,name FROM folder WHERE deleted_at IS NULL UNION ALL SELECT space_id,parent_id,name FROM file WHERE deleted_at IS NULL) n GROUP BY 1,2,3 HAVING count(*) > 1;`

## F3 后续功能迁移（v0.7.0）

F3 全部为增量、可在线/短停机执行的 append-only 迁移，不修改既有表列语义：

- `0021_authz_enhancements.sql`：`node_grant` 增加 `effect`（`allow/deny`，默认 `allow`）与 `expires_at`，新增授权查找/过期索引。
- `0022_tags.sql`：`tag`（空间字典/个人标签，作用域一致性与大小写不敏感唯一约束）与 `node_tag`（节点标签赋值，外键级联删除）。
- `0023_favorites.sql`：`favorite`（`(user_id, node_id)` 主键，租户内用户/节点外键与列表索引）。
- `0024_node_comments.sql`：`node_comment`（扁平评论、纯文本长度/NUL 约束、硬删除、节点/作者级联）。
- `0025_search_indexes.sql`：`pg_trgm` 标签名/评论正文 GIN 索引、`node_tag` 过滤索引与统一搜索排序索引。

升级 `v0.6.0` → `v0.7.0` 无需数据回填；既有 grant 默认等价 allow 且无过期。`scripts/released-migrations.sha256` 在发布时追加 `0021`–`0025` 摘要。

## P0-1 上传控制面/数据面迁移（`v0.10.1`，`0028`）

`0028_upload_control_plane.sql` 为增量/短事务兼容迁移，不修改 `0001`–`0027`：

- 扩展 `upload_session.status` 为 `preparing`/`created`/`uploading`/`verifying`/`committing`/`committed`/`failed`/`aborted`/`expired`；multipart `preparing`/失败终态允许 `multipart_upload_id` 为空，其余仍要求非空；既有行数据保持兼容。
- `upload_session` 增加 `control_token`、`control_lease_expires_at`、`control_started_at` 与一致性约束/过期索引；旧行控制字段为 NULL。
- `preview_asset` 增加 `pack_claim_token`/`pack_claim_lease_expires_at`，`preview_pack` 增加 `claim_token`/`claim_lease_expires_at` 与一致性约束/索引，用于预览 pack 封口短事务 claim/finalize。
- 迁移只做轻量 DDL/索引/约束；无需数据回填。升级前仍按 F0 流程备份数据库与对象存储；回滚使用备份 + `v0.10.0` 镜像，不支持新旧 schema 混跑。`0028` 摘要已在 `v0.10.1` 发布准备写入 `scripts/released-migrations.sha256`。

## 2. 已发布迁移校验

`scripts/check-migrations.sh` 在 CI 中执行：

- 检查文件名格式 `NNNN_snake_case.sql`
- 检查编号从 `0001` 连续递增，无缺号/重号
- 使用 `scripts/released-migrations.sha256` 校验所有已发布迁移内容未变化

新版本发布（tag）后，将新发布的迁移文件摘要追加到 `scripts/released-migrations.sha256`：

```bash
cd crates/cloudfile/migrations
sha256sum 0018_unified_node_model.sql 0019_unify_node_references.sql 0020_drop_legacy_node_tables.sql \
  0021_authz_enhancements.sql 0022_tags.sql 0023_favorites.sql 0024_node_comments.sql 0025_search_indexes.sql \
  0026_share_link_token.sql 0027_user_profile.sql 0028_upload_control_plane.sql \
  >> ../../../scripts/released-migrations.sha256
```

## 3. 升级测试

`crates/cloudfile/tests/migration_safety.rs` 覆盖：

- 先用 `v0.5.2` 的 `0001`–`0017` 创建旧库
- 写入 `tests/fixtures/v052_seed.sql` 的代表性数据
- 执行最新完整迁移，验证旧数据保留、关系完整
- 对比“旧库升级后的 schema”与“全新库 schema”
- 重复执行迁移验证幂等
- 并发执行迁移器验证 PostgreSQL advisory lock 下不会出现竞争错误

后续新增 `0021+` 迁移时，必须同步更新：

- `tests/fixtures/v052_seed.sql`（如新增约束需要新数据形态）
- 升级测试中的断言
- 发布说明与备份/回滚说明

## 4. 启动迁移行为

- API、Worker、DAV、Preview 启动时都可执行 `cloudfile migrate`/`db::migrate`。
- SQLx `Migrator` 默认启用数据库锁；并发启动回归测试确保多个进程不会同时重复建表。
- 迁移失败时进程启动失败，不允许在 schema 未就绪时提供服务。
- 多进程部署建议优先由发布脚本先执行 `cloudfile migrate`，再滚动启动应用容器；应用启动时的迁移仍是幂等保护。

## 5. 破坏性迁移检查清单

- [ ] 是否保留已发布迁移文件未修改
- [ ] 是否新增连续编号迁移
- [ ] 是否有旧库升级测试与种子数据
- [ ] 是否验证全新安装与升级结构一致
- [ ] 是否评估锁表/索引创建/大表回填耗时
- [ ] 是否提供备份、恢复和失败回滚步骤
- [ ] 是否更新 OpenAPI/Web/CLI 的兼容性策略
- [ ] 是否记录到 `PROGRESS.md` 与发布说明

## 6. 本地轻量检查

本地不需要编译，可运行：

```bash
bash scripts/check-migrations.sh
git diff --check
```

Rust 迁移升级测试由 GitHub Actions `Rust workspace + integration` 执行。
