# F3 后续功能与统一权限增强验收（v0.7.0）

| 项目 | 内容 |
| --- | --- |
| 状态 | F3-A–F3-F 已完成并合并；`v0.7.0` 已发布并完成 Release workflow 验证 |
| 版本 | `v0.7.0`（非破坏性增量；统一 `v0.6.0` 的 `node` 模型、`/api/v1` 路径与 sync v2） |
| 基线 | `v0.6.0`；新增 append-only 迁移 `0021`–`0025` |
| 验收记录 | [PROGRESS.md](../PROGRESS.md)、[STATUS.md](STATUS.md) |
| 发布验证 | `v0.7.0` Release workflow run `52467649714` 成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）与单实例 HTTP/HTTPS Compose 冒烟全部通过 |
| 决策记录 | 中间批次保留独立分支与 PR merge commit 供复核，不创建中间 tag；仅最终发布 `v0.7.0` |

## 1. 目标与范围

F3 在 F2 统一 `node` 模型之上交付后续协作能力，并先将权限判定收敛到单一内核：

1. **F3-A 统一权限内核与权限增强**：`authz` 模块统一空间角色、节点祖先链 allow/deny、团队/用户 grant 与过期时间；显式 deny 覆盖普通 allow 与空间 admin/editor/viewer，平台管理员/空间 owner 不被 deny 锁死；单节点 grant 支持 `effect`/`expiresAt`；原子批量授权/撤销；有效权限解释 API；修复搜索纳入 node grant 共享/继承节点。
2. **F3-B 标签**：空间级标签字典 + 个人标签；空间 viewer+ 读取/给节点打个人标签、editor+ 创建空间标签并分配空间标签、admin/owner 改删空间标签；个人标签仅本人可见；`PUT /api/v1/nodes/{node_id}/tags` 按组批量替换；复制节点复制标签（目标空间同名复用/创建，复制操作者个人标签）；同空间移动保留标签；回收站保留、恢复恢复、purge 级联。
3. **F3-C 个人收藏**：仅个人收藏，支持 file/folder；viewer+ 活跃节点可收藏；回收站/无权访问隐藏，恢复后可见，purge 级联删除；收藏列表分页。
4. **F3-D 扁平评论**：首期扁平结构、硬删除；viewer+ 可评论；作者可编辑/硬删除自己的评论；空间 admin/owner 与平台管理员可删除任意评论；审计保留 `comment.created/updated/deleted`；回收站隐藏、恢复恢复、purge 删除。
5. **F3-E 统一搜索与读取聚合**：`/api/v1/search` 保留原查询参数与响应字段，追加 `scope`、`tagIds`、`favorite`、`hasComments` 与 `tags`/`favorite`/`commentCount`/`matchedFields`/`commentSnippet`；匹配节点名称、当前用户可见空间标签、自己的个人标签、可见节点评论正文；按字段优先级 name > tag > comment，再按 `updatedAt DESC, nodeId DESC`；文件/目录列表与详情支持 `include=tags,favorite,commentCount` 批量聚合，不逐行查询。
6. **F3-F 客户端/文档/发布**：Web/CLI 对齐新 API，OpenAPI/TS schema 重新生成，文档与验收更新，统一版本 `0.7.0`，最终发布 `v0.7.0`。

**明确不做**：文件内容/OCR 全文检索（当前及未来均不规划）；标签/收藏/评论不进入公共 `sync_change` 变更流；匿名/公开分享评论、评论提及/通知、评论回复树；个人收藏集合（仅个人收藏）；评论软删除。

## 2. 批次验收矩阵

| 批次 | 交付物 | 自动化验证 |
| --- | --- | --- |
| F3-A | `0021_authz_enhancements.sql`（`node_grant.effect/expires_at` 与索引）；`authz` 内核；`getEffectivePermission`；单 grant `effect/expiresAt`；`POST/DELETE /api/v1/grants/bulk`（≤200 原子）；搜索统一 authz visible CTE | `f3_authz`：deny/expiry/owner 不可锁/共享节点搜索/批量回滚/有效权限解释；`db check` 过期 grant warning |
| F3-B | `0022_tags.sql`（`tag`/`node_tag`）；空间/个人标签 CRUD 与节点标签读取/批量替换；复制/移动/回收站生命周期 | `f3_tags`：权限矩阵、个人标签保密、HTTP 批量替换、复制到目标空间建同名标签、移动/回收站/恢复/purge；`db check` 空间标签不匹配 |
| F3-C | `0023_favorites.sql`（`favorite`）；`GET /api/v1/favorites`、`PUT/DELETE /api/v1/nodes/{node_id}/favorite` | `f3_favorites`：viewer/共享继承/deny 隐藏/回收站隐藏恢复/purge 级联/分页与 HTTP |
| F3-D | `0024_node_comments.sql`（`node_comment`）；评论列表/创建/编辑/删除 API；审计与生命周期 | `f3_comments`：权限矩阵、跨租户隐藏、纯文本校验、编辑 `editedAt`、硬删除与审计、管理员删除、回收站/恢复/purge |
| F3-E | `0025_search_indexes.sql`（标签/评论 trigram 与组合索引）；统一搜索单 SQL + 批量标签聚合；`include` 批量聚合 | `f3_search`：名称/空间标签/个人标签/评论命中、字段优先级、scope/favorite/hasComments/tagIds、共享可见性、include 列表/详情与未知字段 400 |
| F3-F | Web（标签/收藏/评论/搜索筛选/列表 include）、CLI（tags/favorites/comments/search 扩展）、OpenAPI/TS schema、文档、版本 `0.7.0` | 全量 CI（Rust/OpenAPI+Web/边缘/供应链/当前源码/overlay/备份恢复）；`v0.6.0` 种子升级到 `0025`、schema parity、幂等/并发；`v0.7.0` Release workflow |

## 3. 权限与数据语义

- 空间角色基线 `viewer < editor < admin < owner`；节点 grant 仅 `viewer/editor/admin`。有效角色 = 基线/最大 allow grant，若祖先链存在有效 deny 则无权限；`expires_at <= now()` 的 grant 保留行但不参与判定。空间 owner 忽略节点 deny；平台管理员对评论删除保留租户级管理能力。
- 空间标签按 `space_id` 唯一（大小写不敏感），个人标签按 `owner_user_id` 唯一；`node_tag` 外键级联删除。标签权限：viewer+ 读/个人标签；editor+ 创建空间标签并分配空间标签；admin/owner 更新/删除空间标签。
- 收藏按 `(user_id, node_id)` 唯一，引用节点删除级联；列表仅返回当前仍可访问且不在回收站的节点。
- 评论纯文本 1–4000 字符（标准化换行、剥离首尾空白、拒绝控制字符），硬删除并写审计；编辑仅作者，删除为作者/空间 admin/owner/平台管理员。
- 复制节点复制空间标签与操作者个人标签；移动保留标签/评论；回收站保留收藏/标签/评论但隐藏，恢复后恢复可见，purge 级联删除。
- 搜索和 `include` 聚合使用统一 `ACCESSIBLE_NODES_CTE`/批量查询，不逐节点/逐行 HTTP 或 SQL 查询；评论正文仅在命中时返回截断片段。

## 4. 数据库迁移与升级

- `0021`–`0025` 均为 append-only 增量迁移：现有 `node_grant` 默认 `allow` 且 `expires_at=NULL`，兼容 `v0.6.0` 数据；不修改既有已发布迁移。
- 新增表：`tag`、`node_tag`、`favorite`、`node_comment`；新增 `pg_trgm` GIN 索引（标签名、评论正文）与搜索/过滤索引。
- 升级步骤：停止旧栈 → 按 [备份恢复](backup-restore.md) 备份数据库/对象存储/TOTP 密钥 → 启动 `v0.7.0` 执行 `0021`–`0025` → 运行 `cloudfile db check`、`cloudfile config check --role api --json` 与冒烟。`v0.7.0` 无破坏性 API/同步协议变更，可回滚到恢复备份 + `v0.6.0` 镜像；不支持旧二进制与已升级 schema 混跑（标准迁移回滚策略）。
- 新增 `db check` 不变量：错误级 `node_tag_space_mismatch`、`orphan_node_comment`；警告级 `expired_node_grant`。

## 5. 测试与发布验证

- 自动化测试：`f3_authz`、`f3_tags`、`f3_favorites`、`f3_comments`、`f3_search` 集成测试；`migration_safety` 旧库升级/schema parity/幂等/并发；`integrity_check` 不变量；Web Vitest/typecheck/build；CLI mock/真实 API 测试。
- CI 要求：每个 F3 中间 PR 全量绿灯后合并；保留分支、PR 号与 merge commit SHA 供复核，不创建中间 tag。
- 发布验证：`v0.7.0` tag 指向 `7f1b55d`；Release workflow run `52467649714` 成功完成 CLI 三平台归档与 `SHA256SUMS`（Linux x86_64、Windows x86_64、Android arm64-v8a）、`cloudfile`/`cloudfile-web` 正式镜像推送、GitHub Release 4 assets 上传与单实例 HTTP/HTTPS Caddy Compose 冒烟；F3 中间批次不创建 tag，PR #42–#47 合并记录见 PROGRESS。

## 6. 已知边界

- 不做文件内容/OCR 全文检索与评论回复树/提及/通知；收藏仅个人、不共享。
- 标签/收藏/评论不写入公共 `sync_change`；客户端通过独立 API/搜索/`include` 刷新。
- `v0.6.0` 的破坏性契约（`kind`+`nodeId`、`/nodes/{node_id}` 路由、sync v2）保持不变；旧 v1 同步游标仍返回 `410 sync_reset_required`。
