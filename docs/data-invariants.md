# 数据库数据不变量与 `db check`

| 项目 | 内容 |
| --- | --- |
| 状态 | 当前有效（F0-B + F2 统一 node 模型 + F3 权限/标签/评论增强） |
| 实现 | `crates/cloudfile/src/integrity.rs`、`cloudfile db check` |
| 测试 | `crates/cloudfile/tests/integrity_check.rs` |
| 原则 | 只读检查，不自动修改数据 |

## 1. 使用方式

```bash
# 人类可读输出
cloudfile db check

# 机器可读 JSON
cloudfile db check --json
```

退出码：

- `0`：没有 `error` 级 finding
- 非 `0`：存在 `error` 级 finding

`warning` 不会使命令失败，但需要运维关注或在后续清理流程处理。

CI/源码栈冒烟会在启动并完成关键流程后通过 API 容器执行：

```bash
docker compose ... exec -T api cloudfile db check --json
```

## 2. 检查项

### 错误级（需要修复）

| Code | 含义 | 修复建议 |
| --- | --- | --- |
| `orphan_active_share_link_node` | 活跃分享链接指向不存在的文件/文件夹 | 撤销/清理链接，排查节点删除流程 |
| `orphan_node_grant_node` | 节点授权指向不存在的节点 | 清理授权，排查节点清理事务 |
| `orphan_node_grant_grantee` | 节点授权指向不存在或跨租户的用户/团队 | 清理授权，检查租户约束 |
| `orphan_active_dav_lock_node` | 未过期 WebDAV 锁引用不存在的节点 | 清理锁记录或修复节点 |
| `node_tag_space_mismatch` | 空间标签被分配到其他空间的节点 | 检查标签复制/移动/授权逻辑并清理错误赋值 |
| `orphan_node_comment` | 评论引用的节点或作者缺失/跨租户 | 排查节点/用户删除级联并清理异常评论 |
| `file_current_version_invalid` | 文件当前版本指针缺失、不属于该文件、版本号/大小/blob 不一致 | 核对 `file` 与 `file_version` 数据，必要时从备份恢复 |
| `file_blob_invalid` | 有字节文件缺少已提交 blob，或 blob 跨租户/已删除 | 核对 blob 状态与文件引用 |
| `file_version_blob_invalid` | 历史版本有字节但缺少 blob，或 blob 已删除/跨租户 | 核对版本与对象存储 |
| `quota_used_drift` | `space_quota.used_bytes` 与文件/版本汇总不一致 | 由 Worker `reconcile_quotas` 修复并审计 |
| `quota_reserved_drift` | `space_quota.reserved_bytes` 与活跃上传/复制任务不一致 | 由 Worker 对账/清理过期上传后修复 |
| `sync_change_ahead_of_state` | `sync_change` 的 seq/generation 超过 `space_sync_state` | 暂停同步写入并检查同步事务 |
| `share_link_pinned_version_invalid` | 分享固定版本不存在、不属于分享节点或跨租户 | 撤销/修正分享链接 |

### 警告级（清理/观察）

| Code | 含义 | 建议 |
| --- | --- | --- |
| `orphan_committed_blob` | `committed` blob 没有任何文件/版本/上传会话引用 | 检查清理任务和对象存储对账 |
| `expired_active_upload_session` | 活跃上传会话（含 `preparing`/`committing`）已过期但尚未清理 | 确认 Worker 运行，等待/触发清理；Worker 同时回收过期 lease 与孤儿 multipart |
| `expired_task_lease` | 任务 lease 已过期 | 确认 Worker 运行与任务恢复 |
| `expired_node_grant` | 存在已过期的节点授权（保留行但默认忽略） | 可按需清理，不影响有效权限判定 |
| `webhook_delivery_state_invalid` | Webhook 投递状态与时间戳不一致 | 检查投递逻辑与历史数据 |
| `expired_mfa_challenge` | 过期 MFA challenge 尚未清理 | 等待/触发清理，检查挑战过期逻辑 |

## 3. 约束与修复边界

- `db check` 只读取数据，不执行 UPDATE/DELETE。
- 修复应通过领域/Worker 逻辑完成并写审计，例如：
  - 配额漂移：`quota::reconcile_quotas`
  - 过期/遗留上传：`upload::expire_stale_uploads`（终态过期、清理 stale `preparing` 的孤儿 multipart、将过期 `uploading` lease 恢复为 `created`、将过期 `committing` lease 恢复为 `verifying`）
  - 对象清理：`file.cleanup`/`upload.cleanup` 任务
- 如果 `db check` 失败，不建议直接手工删除行；先备份并定位是哪条业务路径破坏了不变量。

## 4. 测试

`crates/cloudfile/tests/integrity_check.rs` 验证：

- 空数据库为 clean
- `v0.5.2` 代表性种子数据库升级到 v0.6.0 统一 node 模型后为 clean
- 注入孤儿引用、版本/blobs 异常、配额漂移、过期上传、任务 lease、同步 seq、分享固定版本、Webhook 状态、MFA challenge 等异常可被对应 Code 检出
- F3 新增 `node_tag_space_mismatch`、`orphan_node_comment` 与 `expired_node_grant` 检查（见 `integrity.rs`）
