# 异步复制、回收站批量与高性能清理架构（v0.9）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | v0.9 设计与实现对齐（首期已实现：文件夹异步复制、回收站批量/清空、S3 批量清理、任务治理与文件夹 purge 上传会话解绑修复） |
| 日期 | 2026-12-26 |
| 关联文档 | [设计与工程标准](design-standards.md)、[架构设计 v0.9](architecture.md)、[决策记录 v0.9](decisions.md)、[API 契约与接口规范](api-contract.md)、[文件版本架构](file-versions-architecture.md)、[运维手册](operations.md) |
| 当前实现 | 首期已实现：文件复制改用 S3 CopyObject（失败回退有界流式 GET/PUT）、文件夹异步复制 job（202/进度/取消/staging 隐藏/配额预占结算/冲突 fail|rename/同步审计/失败批量清理）、回收站批量 restore/purge/clear 与逐项结果、过期回收站 sweep 只入队、S3 `delete_objects` 批量清理、`quota_ledger` 复用、任务归档与 copy 队列/worker-copy 隔离、Web 文件夹复制进度与回收站批量 UI；失败/取消清理时重新锁定 `copy_job` 使用最新 `copied_bytes`/`quota_reserved_bytes` 精确释放配额，避免 stale 快照导致用量漂移；大目录分片/取消细粒度/对象存储 CopyObject 失败逐项重试等后续增强按需推进 |

## 1. 目标与原则

- **长操作异步化**：文件夹复制、批量回收站永久删除/清空、版本清理等通过持久化任务 + 进度/状态 API 执行，HTTP 请求快速返回，不阻塞 API/连接。
- **原子可见性/安全失败**：大复制失败/取消不留下半成品可见目录/孤儿对象/配额泄漏；回收站批量操作部分失败可追踪/重试。
- **短事务/短任务**：避免长事务持锁、避免在事务/行锁内做对象存储网络 I/O；工作拆批，幂等可重试。
- **配额优先**：复制/恢复/写入前预占或校验配额，失败/取消释放；批量清理释放配额写台账/审计。
- **高吞吐清理**：清理任务批量化、对象存储批量请求、队列隔离、Worker 并发/租约/归档/指标驱动；不急于引入外部消息队列。
- **可观测**：每个 job/task 有 id、状态、进度（已处理/总数/字节）、错误、耗时；指标+日志+死信可定位。
- **删除引用完整性**：永久删除文件夹前终止并解绑其子树内活跃 `upload_session`（释放预留配额并入队清理），避免 `upload_session_parent_same_space` 外键 RESTRICT 阻断删除。

## 2. 复制（文件已实现；文件夹复制规划）

### 2.1 文件复制现有基线

- 当前 `POST /api/v1/files/{file_id}/copy` 同步实现：校验源读取/目标 editor 权限、同租户、目标目录有效、名称冲突（409）、配额检查；读取源对象→写入新 blob→事务插入 blob/file/同步/配额/台账；失败清理新对象。
- 可改进项：使用服务端对象复制（避免下载再上传）；大文件流式复制；目录/批量复制复用 job 模型。

### 2.2 文件夹复制 API 与 Job 模型

```text
POST /api/v1/folders/{folder_id}/copy
Body: {
  targetSpaceId?: uuid,      // 省略=源空间；仅同租户；目标需 editor+
  targetParentId?: uuid|null,
  name?: string,             // 省略=源文件夹名
  conflictPolicy?: "fail" | "rename"  // 默认 fail（409）；rename 自动追加 " (1)" 等
}
Response: 202 Accepted {
  jobId, status: "pending", source: {...}, target: {...}
}

GET  /api/v1/copy-jobs/{job_id}        // 状态/进度/错误/目标节点（成功后）
POST /api/v1/copy-jobs/{job_id}/cancel // 请求取消（尽力而为，幂等）
```

- 所有文件夹复制统一走异步 job（即使小目录）；单文件复制可保持同步，或未来复用 job 以统一批量体验（按客户端需求）。
- 失败/取消后 job 保留状态与错误信息，便于排障/重试（重试可创建新 job 或幂等重试原 job，明确设计；首期失败清理后允许重新发起）。

### 2.3 数据表（规划 `copy_job`）

```sql
CREATE TABLE copy_job (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    space_id UUID NOT NULL,                 -- 源空间
    target_space_id UUID NOT NULL,
    source_node_id UUID NOT NULL,  -- folder node
    target_parent_id UUID,
    target_name TEXT NOT NULL,
    staging_node_id UUID,                  -- 隐藏/暂存目标根（folder node），成功后改名
    target_node_id UUID,                   -- 完成后可见目标根
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending','running','succeeded','failed','cancelled','cleaning')),
    total_files BIGINT NOT NULL DEFAULT 0,
    total_bytes BIGINT NOT NULL DEFAULT 0,
    copied_files BIGINT NOT NULL DEFAULT 0,
    copied_bytes BIGINT NOT NULL DEFAULT 0,
    quota_reserved_bytes BIGINT NOT NULL DEFAULT 0,
    error TEXT,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ
);
CREATE INDEX copy_job_user_idx ON copy_job (tenant_id, created_by, created_at DESC);
```

- 目标可见性：先创建 `staging_node_id`（可放在目标父目录下但使用临时唯一名/或加 `is_hidden`/用 job 关联隐藏，避免用户看到；推荐在目标父目录创建临时名 `.__copy_<job_id>` 并在 API 列表过滤/或使用 `folder` 增加 `deleted_at`? 不污染语义；简单方案：目标目录内临时名，前端列表通过 `deleted_at IS NULL` 之外还需过滤？临时名会短暂可见若有并发刷新。更干净：`folder` 增加 `visibility`/`staging_job_id` 字段，查询默认 `visibility='normal'`；完成时清空 staging 标记并重命名，失败/取消清理。需迁移评估。另一个方案：不创建可见文件，先在任务中构建 manifest/子任务，最后批量插入？会丢失大树的内存/一致性；推荐 staging 标记/临时根 + 完成后原子改名。
- 名称冲突预留：开始前检查目标名（默认 fail 立即 409；rename 在完成提交时最终确认/生成唯一名）。若源目录在复制期间被修改/删除：job 记录快照清单或按差量处理失败/跳过并报告；简单首期：启动时分别统计源树总文件/字节并锁定/记录清单（`copy_job_item` 可选明细表用于进度/重试/回滚）或按遍历分页执行并在遇到源变化时失败清理（推荐至少记录 `copy_job_item` 明细/或子任务 payload 用于幂等/回滚；大目录可分批生成 item 表/keyset 遍历）。
- 任务队列：`copy.tree` 任务（队列 `copy`，独立 Worker 池）执行 job：状态 running → 分批（如每批 100 文件夹/文件或按字节/时间预算）创建文件夹/复制文件/写同步/更新进度 → 完成原子改名/置可见 → 审计 `folder.copied`。每批短事务、幂等（manifest/item 唯一键/已存在跳过或校验）。
- 取消/失败清理：取消标志检查于批次边界；失败/取消时创建/执行清理（删除本 job 创建的节点/新 blob、释放 quota_reserved/已结算配额、清理预览/同步删除/审计 `folder.copy_failed`）；清理本身可拆任务/幂等；确保不删除用户已有节点。

### 2.4 配额预占与结算

- 建议扩展配额台账支持复制预占：
  - 复制开始前递归统计源树（活跃子节点；排除已删除/回收站）总字节/文件数；上限保护（如最大节点数/字节可配置，超限 413/400）。
  - 在目标空间锁 `space_quota`，校验 `used + reserved + total_bytes <= quota_bytes`，否则 409 `quota_exceeded`；通过则 `reserved_bytes += total_bytes` 并写 `quota_ledger`（需扩展 kind，如 `copy_reserve`/`copy_settle`/`copy_release`，或明确用现有 reserve/settle/release + metadata 标记 copy_job_id；推荐迁移扩展约束允许新 kind，或通过独立 `copy_job` 预留字段并纳入配额对账/展示）。
  - 每批复制：`reserved_bytes -= batch_bytes`, `used_bytes += batch_bytes`，台账记录；job 完成/失败/取消：释放剩余 reserved；`reconcile_quotas` 把活跃 copy_job 的 `quota_reserved_bytes` 或 reserved 纳入对账（新表的预留计入计算）。
- 对象复制：`S3Storage` 增加 `copy_object(source_bucket, source_key, dest_bucket, dest_key)`（同桶推荐 `CopyObject`，保留/重新计算校验与内容类型）；成功后插入新 blob 记录（committed/created_by actor/大小/校验）；若跨 endpoint/不支持则流式读→流式写（不整文件内存）；失败清理 dest。
- 同步：每批创建的目标节点写对应空间 `sync_change` upsert；完成后发送 summary；失败清理写 delete/upsert 修正（同步客户端最终一致）。

### 2.5 Web 体验

- 文件夹操作菜单/详情增加“复制到…”；提交后 Toast“已开始复制”并打开/显示任务进度（侧边浮层或 `/copy-jobs` 列表，首期可在详情/Toast + 轮询 job 状态）。
- 成功后刷新目标/源目录；失败/冲突/配额不足明确提示；取消入口（尽力取消）与重试（重新发起）明确。
- 大目录复制期间允许继续浏览其他页面（全局 job 状态/通知）。

## 3. 回收站批量与清空

### 3.1 API 设计

```text
DELETE /api/v1/trash                          # 清空当前用户有权永久删除的回收站根
POST   /api/v1/trash/purge                    # Body: { entries: [{kind,nodeId}, ...] }（上限如 200/批）
POST   /api/v1/trash/restore                  # Body: { entries: [...] }（上限如 200/批）
GET    /api/v1/trash/batches/{batch_id}       # 批量操作状态/逐项结果（或统一 job API）
POST   /api/v1/trash/batches/{batch_id}/cancel? （清理类可尽力取消）
```

- 小批量 restore/purge 可选择同步返回逐项结果（适合 <= 200 项且操作轻量时），但**永久删除/清空**涉及对象清理/配额/子树，建议统一异步 batch/job：
  - `trash_batch` 表（或复用通用 `background_job` 表）：id、tenant_id、actor_id、kind（purge/restore/clear）、status、total、processed、succeeded、failed、items/result_json 或 `trash_batch_item`、created_at/finished_at；返回 `202` + batchId；`GET` 查询进度/逐项结果。
  - 清空回收站：API 在权限范围内选出根条目，创建 batch，入队分片任务（不直接删除）；Web 二次确认显示条目数/预计释放空间。
  - 批量恢复：校验父目录/同名冲突，逐项处理并返回每项成功/失败原因；不静默吞错；大量恢复走任务。
- 权限：每个条目的永久删除/恢复校验空间 editor+ 与节点是否在回收站；清空仅处理当前用户有权操作的空间回收站根；团队空间 owner/admin 范围需规则明确（首期建议与现有单条 API 一致：对该节点所在空间 editor+ 即可操作，不额外引入“仅管理员可清空”除非产品要求；文档明确）。
- 审计：批量操作记录 batch_id、actor、条数、成功/失败数、释放字节；每个根可仍保留单独 `file.purged`/`folder.purged` 审计。

### 3.2 异步执行模型

- `trash.purge` 子任务按根或按分片（例如每个任务最多 N 个根或按节点数/时间预算拆分）；每个根内部仍用现有子树批量 SQL/事务，但控制单事务规模；大文件夹子树拆成批次（按层级/keyset），避免一次删除数万行。
- 过期回收站 sweep 不再在 sweep 内直接调用大量 purge：只查询到期根（keyset/limit，例如每轮 100），为每个根/分片入队幂等任务（key `trash.purge.<root_type>.<root_id>`）；由 cleanup Worker 并发处理；sweep 记录 `scheduled` 数；指标 `trash_expired_pending`/`trash_purged_total`。
- 幂等：任务重复执行遇到 NotFound/已清理视为成功；batch item 状态幂等推进；取消检查。
- 大量对象删除：对无引用 blob/预览 key 收集后调用 `delete_objects` 批量删除（S3 每请求最多 1000 key），对象不存在视为成功；预览清理可复用 `preview.cleanup` 但批量入队/批量删除；配额释放/台账批量更新。

## 4. 高性能异步清理总体架构

### 4.1 任务队列与 Worker 拓扑

| 队列 | 任务类型示例 | Worker 配置 |
| --- | --- | --- |
| `cleanup` | `upload.cleanup`、`file.cleanup`、`trash.purge`、`file.purge`、`trash.purge_batch` | 生命周期 Worker（可水平扩展），并发可配，短任务优先 |
| `preview` | `preview.generate`、`preview.cleanup`、`preview.pack.seal`、`preview.pack.gc` | 独立预览 Worker（CPU/内存受限） |
| `copy`（规划） | `copy.tree` / 子任务/清理 | 独立/专用 Worker 并发池，避免长复制堵塞清理/预览 |
| `scan`（规划） | 内容安全扫描 | 独立/可插拔 Worker |

- Worker 配置项建议：`worker` 支持 `concurrency`（协程/并发任务数）、`batch_size`、`lease`、`retry`、每队列独立配置或独立服务实例；`preview-worker` 保持独立资源限制。
- 公平性：避免单租户大批量任务占满队列（可选按租户/队列配额/延迟公平；首期可按任务拆分+吞吐配置控制）。
- 优雅停机：停止 claim，处理/释放当前任务，等待进行中批次安全完成或租约到期重试。

### 4.2 数据库与查询优化

- 批量操作使用 `ANY($1)`/`UNNEST`/临时表/keyset 分页；避免逐行 N+1 查询（尤其子树复制/清理/配额汇总）。
- 查询/删除不在持有事务时做对象存储网络请求：步骤：
  1. 短事务：领取/锁定小批节点/blob（标记 cleaning/任务中间状态，必要时写 outbox/task）；
  2. 事务外：批量删除/复制对象存储（S3 `DeleteObjects` / `CopyObject`）；
  3. 短事务：删除/更新元数据、配额、审计、同步、入队后续任务；
  4. 失败：重试幂等；必要时对账发现孤儿/缺失对象。
- 任务表治理：
  - 定期归档/清理 `status IN ('completed','cancelled')` 且超过保留期的任务（保留天数可配置，清理时注意审计/死信保留）；
  - 保留 `dead` 直到人工处理；索引维持 claim/lease 扫描高效；
  - 可选按创建时间/状态分区表，在指标证明必要时再启用（避免早期复杂度）。
- 行锁/并发：使用 `FOR UPDATE SKIP LOCKED`、行锁顺序统一（如 file → version → blob/quota）避免死锁；唯一约束兜底幂等；避免长事务。
- 计数/对账：配额对账定时运行，覆盖版本/回收站/复制预留；孤儿对象清理任务（可选维护扫描/对象存储生命周期兜底）按指标需求。

### 4.3 对象存储优化

- `cloudfile-storage` 新增/复用能力：
  - `copy_object`（服务端复制，避免下载上传）；
  - `delete_objects(keys: &[String])`（批量删除，限制 ≤1000/批，返回逐项结果/处理 NotFound 幂等）；
  - 流式 `get_object_stream`/`put_object_stream`（大文件复制回退、归档 ZIP 读取、WebDAV PUT/GET）。
- 删除顺序：元数据引用删除并提交后删对象，避免元数据指向缺失对象；重试幂等；定期清理孤儿对象/缺失对象告警（指标/任务）。
- 预览 pack/单对象清理也按批收集 key 批量删除；pack GC 与 pack 封口避免竞态（锁/状态机）。

### 4.4 归档/大目录下载（与共享下载/复制共享流式能力）

- 公开文件夹下载的 ZIP 流式生成也遵循流式/上限/取消即停原则；大目录归档可考虑由专用 Worker/任务生成临时对象（TTL/清理）还是直接流式：首期流式 + 大小/时间上限；超限提示/建议按子目录下载；后续按需引入打包缓存（带 TTL/清理/权限撤销失效）。

### 4.5 指标、日志与告警

建议新增指标（Prometheus 文本，从 DB 抓取或任务计数）：

- `cloudfile_copy_jobs{status}`（pending/running/succeeded/failed/cancelled）、`cloudfile_copy_job_bytes_total`、复制耗时/失败计数；
- `cloudfile_trash_entries`/`cloudfile_trash_expired_pending`、`cloudfile_trash_purged_total`/释放字节；
- `cloudfile_tasks{queue,status}` 已有、最老任务年龄（各队列）、任务处理耗时摘要、批量删除对象数/失败数；
- `cloudfile_blob_cleanup_dead_total`（死信中的清理任务）等。
- 日志：job/task id、批次号、处理数量/字节、错误；不要逐条打印每文件日志（可 debug/采样）。死信 error 日志沿用 task_id/kind/attempts。

## 5. 数据库迁移规划

按实施拆分为独立迁移（不修改历史迁移）：

1. `0009_file_versions.sql`：版本表/字段/索引/回填支持（见文件版本架构）。
2. `0010_async_copy_trash.sql`：
   - `copy_job` + 可选 `copy_job_item`；
   - `folder` 可见性/staging 字段（或 copy job 临时根机制）；
   - `trash_batch`/`trash_batch_item`（或通用 `background_job` 表）；
   - `quota_ledger` kind 扩展（copy_reserve/copy_settle/copy_release 等）或等价预留字段/对账更新；
   - `dav_lock` / WebDAV 相关（如与 WebDAV 同批或单独迁移）；
   - 任务表清理/归档索引评估。
3. `0011_share_enhancements.sql`（7.1 规划）：分享密码/下载次数/固定版本/访问统计等字段（按首期范围确认）。
4. `0012_file_requests.sql`（7.3 规划）：文件请求/投递链接表。
5. `0013_search_activity.sql`（7.4/7.6 规划）：搜索索引/活动/webhook 等（按范围确认）。

所有迁移遵循 expand/contract，有 SQLx 测试与旧数据兼容策略。

## 6. API 与错误语义汇总（规划）

- 异步操作返回 `202 Accepted` + `jobId/batchId`，提供 `GET` 状态/进度；任务完成后的目标节点 ID 在结果中返回；失败返回状态/错误与已清理说明。
- 幂等：客户端重试创建 job 可带 `Idempotency-Key` 或服务端基于请求内容/会话生成去重键（按实现设计）；批量操作重复提交相同条目幂等成功/跳过已处理。
- 权限与 scope：copy 需源读取权限 + 目标 editor+（同租户）；trash 批量需回收站条目所在空间 editor+；Token 需 `spaces:write`；跨租户禁止（404/403）。
- 取消：`cancel` 仅对 pending/running 有效，尽力取消并在批次边界生效；已开始清理的对象删除不可逆（状态/响应明确）；job 清理完成前状态 `cleaning`/`cancelled`。

## 7. 测试与验收

### 7.1 文件夹复制
- 小/深/多文件树复制：目标目录结构/文件字节/大小/校验/权限正确；对象存储 `copy_object` 路径与回退路径；进度/完成/失败/取消状态。
- 冲突（fail 409 / rename 结果）、目标配额不足 409 `quota_exceeded` 且无残留节点/blob/配额；源/目标跨租户/无权 404/403；复制期间源被删除/改名/移动处理明确；失败/取消清理幂等；配额预留/结算/对账正确；同步事件/审计/指标；并发复制同一源/目标不破坏唯一约束。
- 大目录上限/节点数/字节数超限拒绝；任务死信/重试；数据库事务不长时间持锁。

### 7.2 回收站批量/清空
- 批量恢复/永久删除/清空权限、逐项结果、部分失败（父目录缺失/同名冲突）不吞错；清理释放配额/对象/预览；批量任务幂等/重试/取消；过期 sweep 只入队不阻塞；大子树分批清理无长事务；审计/指标完整。
- 已有单条恢复/永久删除/保留期测试无回归。

### 7.3 清理性能/可靠性
- 批量 `delete_objects` 分块 ≤1000、NotFound 幂等、部分失败重试；blob 引用（file/version）不误删；预览清理与 pack GC 竞态/幂等；Worker 并发/优雅停机/租约过期重试/死信日志；任务表归档清理不影响未完成任务/死信；指标可抓取。
- 负载/基准（可在测试/预发）：大量过期条目/大目录 purge 的时间、内存、DB 锁等待、S3 请求数；与单条逐处理对比验证批量化收益。

## 8. 分阶段实施建议

1. **11-F4/F5 基础**：先做回收站批量/清空 API + batch/任务 + 异步 purge（不阻塞 sweep）；同时做版本清理任务（依赖版本表）。
2. **文件夹复制 job**：数据表/API/任务/配额预留/服务端 copy/临时根原子可见/Web 进度；先默认 fail 冲突，再支持 rename。
3. **清理性能优化**：S3 `delete_objects`/`copy_object`、批量 SQL/引用查询、任务表归档、队列隔离/并发配置、指标；压测调参。
4. **与版本/WebDAV 对接**：版本清理纳入生命周期任务；WebDAV 大目录 COPY 使用 copy job 或明确限制。
