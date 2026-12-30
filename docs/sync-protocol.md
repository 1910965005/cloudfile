# cloudfile 变更流与增量同步协议（v0.7）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | v0.7 架构设计基线 |
| 日期 | 2026-12-24 |
| 对应架构 | [架构设计 v0.7](architecture.md) |
| 对应决策 | [决策记录 v0.7](decisions.md)（S1-S6） |
| 任务规划 | [当前状态与任务规划 v0.7](roadmap.md) |
| 当前实现基线 | 标签 `stage7-preview`：增量同步尚未实现，本文档定义后续阶段 10 的设计与验收 |
| 说明 | 定义持久化变更日志、游标协议、通知机制、快照/压缩（checkpoint/compaction）及统一客户端同步流程；具体接口字段以最终 OpenAPI 契约为准 |

## 1. 目标与非目标

### 1.1 目标

为 Web、桌面端、移动端、未来 WebDAV/CLI 等所有客户端提供统一、可扩展的增量同步基础：

- 文件/文件夹元数据变化通过**持久化变更列表**暴露，不依赖客户端轮询全量目录。
- 客户端按**不透明游标**增量拉取，重启、断网、重连后可从断点继续。
- 服务端通过**轻量通知**提示“某个空间有新变化”，客户端再按游标拉取完整变更列表。
- 变更日志可定期 **checkpoint / compaction** 合并进新一代快照基线，控制日志规模和读取延迟。
- 通知丢失、重复、乱序或服务重启时，客户端仍能靠游标拉取与重同步最终收敛。
- 支持桌面/移动端本地缓存：重命名/移动不重新下载内容，删除可清理本地缓存，内容按需下载。
- Web 端可复用同一通知/变更接口刷新 Query 缓存，不需要自己实现完整本地同步库。

### 1.2 非目标（首版）

- 不推送文件字节内容；文件内容仍通过现有下载/直传接口按需获取。
- 不把预览缩略图、配额、审计事件塞入核心文件变更日志；这些由独立接口/通知管理。
- 不提供全局跨空间强一致事务；同步按空间维护独立游标，跨空间顺序无需全局一致。
- 不在首版实现双向实时协作/协同编辑；通知通道先采用 SSE，不引入 WebSocket 双向协议。
- 不追踪每个客户端的精确游标来做永久日志保留；超过保留窗口的离线客户端通过 410 重新全量同步。

## 2. 核心原则

1. **拉取是真相，通知只是提示**
   - 通知可以丢失、重复、合并；
   - 客户端始终按 `cursor` 拉取持久化变更列表并应用；
   - 不能把通知 payload 当作完整数据或可靠投递。
2. **同一事务追加变更**
   - 业务表修改与 `sync_change` 插入、空间序号递增在同一个 PostgreSQL 事务中完成；
   - 事务回滚时变更一起回滚，不会出现幽灵事件。
3. **空间内单调有序**
   - 每个空间维护独立的 `generation` 与 `seq`；
   - 通过 `space_sync_state` 行锁分配序号，保证同一空间提交顺序与 seq 顺序一致。
4. **快照 + 增量**
   - 新客户端先获得一致快照与 cursor，再拉取之后的变更；
   - 删除以 tombstone 表达，避免客户端残留已删除节点。
5. **分代与压缩**
   - 变更日志过大/过旧时，由后台任务生成新一代 snapshot，推进 `generation/base_seq`，裁剪旧日志；
   - 只有客户端游标仍是当前代且未落到已裁剪范围时才能增量拉取，否则返回 `410` 要求重同步。
6. **权限始终独立校验**
   - 通知过滤与拉取接口都校验当前用户/Token 权限；
   - 失去权限的空间停止推送并清理本地同步数据。
7. **紧凑事件、低体积通知**
   - 变更 payload 仅包含同步所需节点字段；
   - `NOTIFY`/SSE 只发 `spaceId` 与 `seq` 提示，不发送文件名/路径等敏感数据。

## 3. 数据模型

### 3.1 空间同步状态 `space_sync_state`

```sql
CREATE TABLE space_sync_state (
    space_id UUID PRIMARY KEY REFERENCES space(id) ON DELETE CASCADE,
    generation BIGINT NOT NULL DEFAULT 1,
    base_seq BIGINT NOT NULL DEFAULT 0,
    last_seq BIGINT NOT NULL DEFAULT 0,
    pruned_through_seq BIGINT NOT NULL DEFAULT 0,
    snapshot_ready_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

字段说明：

- `generation`：快照/日志代数；compaction 后递增。
- `base_seq`：最近一次 checkpoint/快照推进到的序号。
- `last_seq`：该空间最新分配的变更序号。
- `pruned_through_seq`：已裁剪/合并的日志序号上界；游标 `seq < pruned_through_seq` 的客户端需要重同步。
- `snapshot_ready_at`：最近一次快照/物化完成时间，便于运维观测。

### 3.2 变更日志 `sync_change`

```sql
CREATE TABLE sync_change (
    space_id UUID NOT NULL,
    seq BIGINT NOT NULL,
    generation BIGINT NOT NULL,
    tenant_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('file', 'folder')),
    node_id UUID NOT NULL,
    operation TEXT NOT NULL CHECK (operation IN ('upsert', 'delete')),
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, seq),
    CONSTRAINT sync_change_space_same_tenant
        FOREIGN KEY (tenant_id, space_id) REFERENCES space (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX sync_change_created_idx ON sync_change (created_at);
CREATE INDEX sync_change_space_generation_idx ON sync_change (space_id, generation, seq);
```

约定：

- 主键 `(space_id, seq)` 支持游标分页范围扫描。
- `operation`：
  - `upsert`：节点元数据新增/更新（创建、上传提交、重命名、移动、恢复等）。
  - `delete`：节点墓碑（删除、清除）。
- `payload`：紧凑节点快照，例如 `name`、`parentId`、`sizeBytes`、`contentType`、`blobId`、`updatedAt`；删除事件可只保留必要确认字段。
- 不包含对象存储 key、文件字节、预览缩略图数据。
- 不对 `node_id` 做硬外键，因为节点墓碑需要在业务行删除/清理后继续保留一段时间。

### 3.3 可选快照投影 `sync_snapshot_entry`

首期小规模空间可以直接从业务表 `file`/`folder` 在 REPEATABLE READ 事务中生成快照；当单空间条目规模较大或快照扫描成为瓶颈时，启用物化投影：

```sql
CREATE TABLE sync_snapshot_entry (
    space_id UUID NOT NULL,
    generation BIGINT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('file', 'folder')),
    node_id UUID NOT NULL,
    payload JSONB NOT NULL,
    PRIMARY KEY (space_id, generation, kind, node_id)
);

CREATE INDEX sync_snapshot_entry_page_idx
    ON sync_snapshot_entry (space_id, generation, kind, node_id);
```

快照投影只读；新一代快照生成完成后原子切换 `space_sync_state.generation/base_seq`，旧代在宽限期后清理。

## 4. 写路径与事务接入

### 4.1 统一追加函数

领域层提供统一入口，禁止在 HTTP Handler 中零散手写变更日志：

```text
append_space_change(
    tx,
    space_id,
    tenant_id,
    kind,
    node_id,
    operation,
    payload
) -> seq
```

事务内步骤：

1. 确保 `space_sync_state` 行存在（`INSERT ... ON CONFLICT DO NOTHING`）。
2. `UPDATE space_sync_state SET last_seq = last_seq + 1, updated_at = now() WHERE space_id = $1 RETURNING last_seq, generation`。
   - 该行锁持有到事务提交，保证同一空间内事务提交顺序与 seq 顺序一致；
   - 避免“seq 11 先提交、seq 10 后提交导致游标漏事件”的问题。
3. 插入 `sync_change`。
4. `SELECT pg_notify('cloudfile_sync', json_build_object('spaceId', $space_id, 'seq', $seq)::text)`。
   - PostgreSQL 在事务提交后才投递通知，回滚不会误通知；
   - payload 保持极小（远低于 NOTIFY 约 8000 字节限制）。

### 4.2 需要接入的写操作

| 业务操作 | 变更事件 |
| --- | --- |
| 文件夹创建 | folder `upsert` |
| 文件夹重命名/移动/排序属性 | folder `upsert` |
| 文件夹删除 | folder `delete` 墓碑 |
| 文件元数据创建 | file `upsert` |
| 上传完成提交文件 | file `upsert` |
| 文件重命名/移动 | file `upsert` |
| 文件删除 | file `delete` 墓碑 |
| 后续复制/回收站恢复/版本切换 | 对应 node `upsert`/`delete` |
| 回收站 purge/硬删除 | 墓碑保留至日志保留期 |

权限与空间成员关系变化不属于节点内容变更：第一阶段通过独立的 `access_changed` 通知 + 客户端重新拉取 `/api/v1/spaces` 处理；未来实现共享给“非空间成员”的节点级视图时，应增加用户/授权范围同步流，不能把未授权空间元数据写入公共空间日志。

## 5. 游标与协议

### 5.1 游标格式

游标对外不透明：

```text
v2:<generation>:<seq>
```

- 客户端只保存、回传，不解析；服务端未来可升级版本格式。
- v0.6.0 起使用 `v2`；旧 `v1` 游标格式合法但不可原地升级，返回 `410 sync_reset_required`，客户端清理本地空间缓存并重新 snapshot。
- 游标绑定空间；客户端为每个已同步空间保存独立游标。
- 无效格式/不属于当前空间：`400 invalid_cursor`。
- 过期或需要重同步：`410 sync_reset_required`，响应可附带新 `generation` 提示。

### 5.2 快照接口

```text
GET /api/v1/spaces/{space_id}/sync/snapshot?limit=1000&pageToken=...
```

语义：

- 返回当前空间在一致视图下的全部节点（files + folders），以及对应的不透明游标。
- 实现：
  - 在 `REPEATABLE READ READ ONLY` 事务内读取 `space_sync_state`（generation/last_seq）与统一 `node` 行（kind/name/parent/size/contentType/blobId/updatedAt）；
  - 返回 `cursor = v2:<generation>:<snapshotSeq>`；
  - 页面使用 `pageToken` 传递 keyset 位置；快照期间如果 compaction 推进 generation，旧 pageToken 返回 `410` 要求重新开始；
  - 大空间可分页，客户端按页保存/应用并在完整获取后使用最终 cursor 增量拉取。
- 后续优化：从 `sync_snapshot_entry` 读取当前 generation 物化快照，避免高并发快照扫描业务表。

响应示例：

```json
{
  "spaceId": "...",
  "generation": 1,
  "cursor": "djI6MTo0MjE=",
  "entries": [
    {
      "kind": "folder",
      "nodeId": "...",
      "parentId": null,
      "name": "Docs",
      "updatedAt": "..."
    },
    {
      "kind": "file",
      "nodeId": "...",
      "parentId": "...",
      "name": "photo.png",
      "sizeBytes": 2048,
      "contentType": "image/png",
      "blobId": "...",
      "updatedAt": "..."
    }
  ],
  "nextPageToken": null
}
```

### 5.3 增量拉取接口

```text
GET /api/v1/spaces/{space_id}/changes?cursor=v2:1:421&limit=500
```

响应：

```json
{
  "spaceId": "...",
  "generation": 1,
  "changes": [
    {
      "seq": 422,
      "kind": "file",
      "nodeId": "...",
      "operation": "upsert",
      "payload": {
        "name": "report.pdf",
        "parentId": "...",
        "sizeBytes": 10240,
        "contentType": "application/pdf",
        "blobId": "...",
        "updatedAt": "..."
      }
    },
    {
      "seq": 423,
      "kind": "file",
      "nodeId": "...",
      "operation": "delete"
    }
  ],
  "nextCursor": "djI6MTo0MjM=",
  "hasMore": false
}
```

规则：

- `limit` 有上限（建议默认 200–500，最大 1000），客户端循环处理 `hasMore`。
- 返回 `generation` 必须匹配游标 generation；不匹配返回 `410`。
- 按 `(space_id, seq)` 升序读取 `seq > cursor.seq`，无 offset 分页。
- 若 `cursor.seq < pruned_through_seq` 或游标 generation 过旧/不存在：`410 sync_reset_required`。
- 未变更时返回空 `changes` 和相同 cursor（或规范化 cursor）。
- 所有接口先校验登录/Token scope `spaces:read` 与空间访问权限；发布与拉取均不可绕过权限。

### 5.4 错误码约定

| HTTP | code | 含义 | 客户端行为 |
| --- | --- | --- | --- |
| 400 | `invalid_cursor` | 游标格式非法/不属于空间 | 使用 snapshot 重新初始化 |
| 403 | `insufficient_scope` / `forbidden` | Token 无 `spaces:read` 或无空间权限 | 重新登录/刷新权限，停止同步 |
| 404 | `not_found` | 空间不存在/不可见 | 从本地移除该空间 |
| 410 | `sync_reset_required` | 游标过期、generation 变化、快照 pageToken 失效 | 清理本地该空间数据并重新 snapshot |
| 429 | `rate_limited`（后续） | 拉取/连接过频 | 指数退避重试 |

## 6. 通知机制

### 6.1 通道选择：SSE 优先

推荐第一版使用服务端推送 **SSE**：

```text
GET /api/v1/sync/events
Accept: text/event-stream
```

事件示例：

```text
event: change
data: {"spaceId":"...","seq":423}

event: access_changed
data: {"reason":"spaces_changed"}

: ping
```

- 服务端 → 客户端单向提示，足够同步场景；
- 基于 HTTP，易通过代理/网关，浏览器原生 `EventSource` 自动重连；
- 桌面/移动客户端可使用同一 SSE，或在受限网络退化为定时拉取；
- 未来若引入双向实时协作，再评估 WebSocket，不提前复杂化。

### 6.2 多实例广播

- 每个 API 实例使用独立 PostgreSQL 连接执行 `LISTEN cloudfile_sync`（以及后续 `cloudfile_access`）。
- 业务事务中的 `pg_notify` 会在提交后广播给所有监听实例。
- API 实例内的 SSE Hub 只向本机连接转发；按已认证用户的可见空间过滤。
- 监听连接断开时自动重连；断线期间客户端依靠重连补拉/定时轮询收敛。

### 6.3 推送约束

- 通知只携带 `spaceId` + `seq` 或 access 变化提示，不发送节点元数据/文件名/内容。
- 单用户连接数、单连接队列、发送超时需限制；慢客户端断开连接并依靠 cursor 补拉。
- 心跳间隔建议 25 秒（注释行 `: ping`）；客户端断线退避重连（1s/2s/5s/…封顶）。
- SSE 连接建立后（或重连后），客户端应立即对所有本地同步空间执行一次按 cursor 拉取，弥补断线期间可能丢失的通知。
- 无法使用 SSE 的客户端使用低频定时拉取兜底（建议 30–60 秒，可配置）；通知只是降低延迟，正确性来自拉取。

## 7. Checkpoint、Compaction 与高性能策略

### 7.1 为什么要 compaction

`sync_change` 会持续增长。若无限保留：

- 查询和索引变大，vacuum/存储成本上升；
- 离线很久的客户端仍被残留历史拖累；
- 单空间日志越来越大，影响增量延迟。

通过定期 checkpoint/compaction，将旧日志折叠进新一代快照，可以保持：

- 增量日志只覆盖近期变化；
- 旧客户端明确触发重新 snapshot（`410`）；
- 新客户端快照稳定可预测。

### 7.2 触发条件（可配置）

满足任一条件可触发 `sync.compact_space` 后台任务：

- 单空间 `sync_change` 行数超过阈值，例如 `CLOUDFILE_SYNC_COMPACT_ROWS=100000`；
- 最老日志超过时间阈值，例如 `CLOUDFILE_SYNC_COMPACT_AFTER_HOURS=24`；
- 定时扫描发现日志保留超限。

### 7.3 合并流程

```text
sync.compact_space(space_id):
  1. 事务锁定 space_sync_state
  2. 读取当前 last_seq = S、generation = G
  3. 生成新一代快照/投影 generation = G + 1，对应 base_seq = S
       - 首期：从业务 file/folder 当前状态在一致事务中物化（或后续读取旧快照 + 日志重放）
       - 记录 snapshot_ready_at
  4. 原子更新 space_sync_state:
       generation = G + 1, base_seq = S
  5. 在安全窗口后删除：
       - 旧 generation 的 sync_change
       - 旧 generation 的 sync_snapshot_entry
  6. 更新 pruned_through_seq（至少推进到 S）
```

并发一致性：

- compaction 事务与写入事务通过 `space_sync_state` 行锁串行化；
- 所有旧 generation 的客户端游标在 compaction 后按 `410 sync_reset_required` 处理；
- 首版采用“简化正确策略”：旧游标统一重同步，不维护多代长期并存（可在观察指标后增加宽限窗口/双代并存）。

### 7.4 保留与过期

- 日志保留窗口可配置，默认建议 30 天（`CLOUDFILE_SYNC_RETENTION_DAYS`）；
- cleanup 任务删除超过窗口的旧日志/旧代快照，并推进 `pruned_through_seq`；
- 客户端离线超过保留期或遇到 compaction 换代时，收到 `410` 后重新 snapshot 即可；
- 不追踪每个离线设备的精确游标，避免陈旧设备无限阻止日志清理。

### 7.5 进一步性能优化（按指标启用）

- **同节点变更折叠**：在安全窗口 compaction 时，将同一节点多个历史 `upsert` 合并为最终状态一条，可保留 tombstone；允许 seq 不连续，客户端只按 `seq > cursor` 拉取。
- **表分区**：数据量大时按空间 hash 或时间分区，清理使用 `DROP PARTITION` 替代批量 DELETE。
- **快照物化/分页缓存**：大空间使用 `sync_snapshot_entry` 或分块快照缓存，避免快照重复扫描业务表；同一 generation 快照只读稳定。
- **事件 payload 紧凑化**：只存同步所需字段；文件内容、预览、配额、审计不进入核心变更日志。
- **通知合并与防抖**：服务端/客户端均可合并同一空间短时间通知；客户端 debounce 100–300ms 后拉取一次。
- **拉取批量与索引**：禁止 OFFSET 分页；使用 `(space_id, seq)` 范围扫描，合理 `limit`；按客户端能力返回 `hasMore`。
- **慢客户端背压**：SSE 发送缓冲区/连接数限制，超限断开；客户端重连后补拉。
- **监控指标**：同步日志行数/最老时间/compaction 耗时、410 次数、SSE 连接数/断线率、通知延迟、pull 批次数与耗时。

## 8. 客户端统一同步流程

### 8.1 状态机

```text
1. GET /api/v1/spaces → 本地空间列表与角色
2. 对每个未初始化空间:
     GET /spaces/{id}/sync/snapshot（分页）
     → 本地事务写入快照节点 + 保存 cursor
3. 建立 GET /api/v1/sync/events SSE
4. 收到 change/access_changed、重连成功、进入前台或兜底轮询:
     → 标记 dirty space
     → 按空间 GET /changes?cursor=...
     → 本地事务应用整批变更并更新 cursor
     → hasMore 则继续拉取
5. 收到 410 sync_reset_required:
     → 删除本地该空间同步数据
     → 重新 snapshot
6. 权限变化:
     → 刷新 /spaces；移除不可访问空间本地数据
```

### 8.2 本地应用规则

- `upsert` 按 `nodeId` 幂等覆盖（`kind` 为节点类型）；`delete` 删除本地节点及其派生文件缓存/缩略图。
- `seq <= localCursor` 的重复事件可安全忽略。
- “应用整批变更 + 推进 cursor”放在同一个本地事务（SQLite/IndexedDB/等价存储）中。
- 文件内容只在节点新增或内容实际变化时按需下载；重命名、移动、元数据修改不重新下载内容。
- 没有本地修改冲突能力前，桌面/移动端保持只读镜像或明确区分本地上传操作；本地写操作仍通过 API 完成后再由变更流回流。
- 空间成员/授权变化由 access 提示触发重新拉取 `/spaces`，不依赖节点 tombstone。

### 8.3 不同客户端复用方式

- **Web SPA**：可只消费 SSE/变更提示，用于 invalidate TanStack Query 相关 `entries`/`preview`/`spaces`；无需完整本地同步库。
- **桌面端 / 移动端**：实现同一序列化协议与游标状态机，本地存储使用 SQLite/IndexedDB；共享 OpenAPI 生成类型。
- **CLI / 自动化**：可按需轮询 `changes`；长驻进程可订阅 SSE。
- **未来 WebDAV / 客户端 SDK**：复用同一变更日志与游标语义，不重复造同步协议。

## 9. 访问控制与安全

- 拉取/快照/SSE 均校验认证（Cookie 或 API Token）与 scope `spaces:read`。
- 按空间校验当前成员/授权；无权限空间返回 404/403，不泄露存在性。
- 通知只发给当前有权访问空间的连接；用户权限被移除后推送应停止（服务端连接重验或后续 access 事件触发断开）。
- 通知 payload 不含敏感内容；pg_notify payload 仅含 `spaceId/seq`。
- 对拉取/SSE 连接做速率与并发限制，防滥用。
- 变更日志按保留策略清理；跨租户严格隔离（`tenant_id/space_id` 复合约束与查询条件）。

## 10. 失败场景与处理

| 场景 | 处理 |
| --- | --- |
| 业务事务回滚 | 变更日志与通知一起回滚，不产生幽灵事件 |
| 并发提交导致乱序 | `space_sync_state` 行锁分配 seq，保证同空间提交顺序与 seq 一致 |
| 通知丢失/SSE 断开 | 重连/前台恢复/定时轮询按 cursor 补拉，最终一致 |
| 通知重复 | 客户端按 cursor 去重，幂等应用 |
| 客户端重复应用同批数据 | upsert/delete 按 node id 幂等，本地事务保存 cursor |
| 游标格式非法 | 返回 400 `invalid_cursor`，客户端重新 snapshot |
| 日志过期/compaction 换代 | 返回 410 `sync_reset_required`，客户端清空空间缓存并重新 snapshot |
| 服务端重启/多实例 | 变更日志在 PostgreSQL；SSE 重连 + 补拉；多实例通过 LISTEN/NOTIFY 广播 |
| 慢客户端/大量连接 | 服务端限制队列/连接并断开慢连接，客户端重连后补拉 |
| 权限被撤销 | 拉取/推送校验失败，客户端刷新空间列表并清理无权空间 |
| 快照过程中发生 compaction | pageToken 代不一致返回 410，重新开始 snapshot |

## 11. 配置建议

| 环境变量 | 建议默认 | 说明 |
| --- | --- | --- |
| `CLOUDFILE_SYNC_RETENTION_DAYS` | `30` | 变更日志保留天数 |
| `CLOUDFILE_SYNC_COMPACT_ROWS` | `100000` | 单空间日志行数 compaction 阈值 |
| `CLOUDFILE_SYNC_COMPACT_AFTER_HOURS` | `24` | 日志最老时间阈值 |
| `CLOUDFILE_SYNC_SSE_HEARTBEAT_SECONDS` | `25` | SSE 心跳间隔 |

## 12. 实施阶段（阶段 10）与验收

建议作为独立阶段 **阶段 10：变更流与增量同步协议** 实施，拆分为：

### 10A 数据模型与写路径接入

- 迁移 `space_sync_state`、`sync_change`（以及可选 `sync_snapshot_entry`）。
- `append_space_change` 统一封装与空间行锁序列分配。
- 接入文件/文件夹创建、重命名、移动、删除、上传提交等所有写路径。
- 测试：事务回滚不记录、同空间并发顺序、墓碑、payload。

### 10B 快照与增量拉取 API

- `GET /spaces/{space_id}/sync/snapshot`（分页、一致游标）
- `GET /spaces/{space_id}/changes?cursor=&limit=`
- `410 sync_reset_required`、`400 invalid_cursor`、权限校验、OpenAPI 契约。
- 测试：快照+增量无重复无遗漏、分页、游标过期、权限隔离。

### 10C SSE 通知与多实例广播

- PostgreSQL `LISTEN/NOTIFY` Hub（连接重连）
- `GET /api/v1/sync/events` SSE（认证、心跳、过滤、限流、慢连接处理）
- 客户端补拉/轮询兜底验证。
- 测试：提交后通知、回滚不通知、多实例/重连、权限过滤。

### 10D Checkpoint / Compaction 与清理

- 后台任务 `sync.compact_space` / `sync.prune_changes`（挂接生命周期 Worker）
- 触发阈值、generation/base_seq 推进、旧日志/旧快照清理、`pruned_through_seq` 更新。
- 测试：并发 compaction 与写入、旧游标 410、保留窗口、幂等重跑。

### 10E 客户端同步协议与 Web 集成

- 统一同步状态机/类型定义（OpenAPI 复用）。
- Web 端接入 SSE/变更事件用于 Query 缓存失效与目录实时刷新。
- 桌面/移动同步库实现前置契约与集成测试（本地事务、cursor 持久化、410 重同步）。
- 验收：漏通知补拉、断线重连、游标过期重同步、权限变化清理；监控指标可观测。

### 阶段验收标准

- 所有文件/文件夹写操作在同一事务产生变更记录，回滚无事件；
- 同空间并发提交顺序与 seq 一致，客户端不会漏事件；
- 快照+增量衔接无重复/遗漏，分页可恢复；
- 日志 compaction 后旧游标稳定返回 410，重新 snapshot 可恢复；
- SSE 丢失/断开时依靠重连补拉/轮询最终收敛；
- 权限隔离、日志保留清理、监控指标与测试通过。

## 13. v0.10 客户端同步内核与 SSE 消费（规划）

> 状态：K0 规划已确认，K4a/K4b 实施；协议服务端不变，客户端状态格式与 watch 消费方式按 [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md) 与 [decisions.md](decisions.md) KD5/KD8/KD9 执行。

- **统一客户端状态机落地**：`cloudfile-sync` 实现 snapshot 分页 → cursor changes → 410 `sync_reset_required` 全量重建 → push 冲突 `skip|overwrite|rename`/`--delete`/`--dry-run`；状态经 `cloudfile-store` 的 `StateStore` 抽象读写；`LocalFs`/`Clock` 可注入以便测试与后续平台适配。
- **SSE 消费**：`cloudfile-sdk` 提供 `GET /api/v1/sync/events` 客户端，解析 `change`/`access_changed`/`resync` 事件与心跳；`cloudfile-sync` 的 `watch` 采用「SSE 唤醒 + 固定轮询兜底」：收到事件触发 debounce pull（内部固定 250ms），轮询周期沿用现有参数；`--once` 不建立 SSE；SSE 404/断开/网络失败自动降级纯轮询并在 stderr 告警一次，不使命令失败；重连指数退避 1s→30s + 抖动；Ctrl-C/取消优雅退出；输出 JSON 保持 `cycles/stopped/lastSummary`，`cycles` 按成功 pull 周期计数。
- **CLI 同步状态 v2（破坏性）**：`.cloudfile-sync.json` 升级为干净的 `version: 2` 格式（`spaces[spaceId]` 含 `remoteRootId`/`remoteRootPath`/`generation`/`cursor`/`lastSyncAt`/`nodes[nodeId]`/`localFiles[relativePath]`；节点含 `nodeId`/`kind`/`name`/`parentId`/`sizeBytes`/`contentType`/`blobId`/`versionNo`/`updatedAt`；本地文件含 `nodeId`/`sizeBytes`/`modifiedSecs`/`modifiedNanos`）。移除 v1 `nodeType` 别名；检测到 v1 报错并提示 `sync pull --reset` 重新初始化，不自动迁移/不静默覆盖旧文件；原子写/未知字段忽略/损坏不覆盖行为保持。
- **预留接口**：选择性同步范围（空间/根目录/节点集合，CLI 本批次保持整空间）、离线写回队列模型（`pending_op`/`PendingOp`）、`SyncEvent` 订阅与后续 SQLite/内容缓存 DDL 仅定义 trait/模型/文档，不在本批次实现行为；SQLite 驱动与缓存实现不引入。
- **测试**：v2 状态读写/原子写/v1 拒绝/损坏文件、410 重建、冲突/删除/dry-run、SSE 解析/重连/降级/取消、watch 输出/退出；保持既有真实 API 同步集成测试与 CLI 回归。
