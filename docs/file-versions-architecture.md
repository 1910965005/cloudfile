# 文件多版本架构设计（v0.8）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | v0.9 设计基线（首期已实现：版本表/上传/API/清理/Web 版本 UI；固定版本分享保护见 M11） |
| 日期 | 2026-12-26 |
| 关联文档 | [架构设计 v0.9](architecture.md)、[决策记录 v0.9](decisions.md)、[设计与工程标准](design-standards.md)、[共享与 WebDAV 架构](sharing-webdav-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md) |
| 已确认原则 | 恢复旧版本生成新版本；首期所有保留版本均计入空间配额；默认保留最近 10 个版本/90 天，后续支持空间级覆盖与版本固定 |

## 1. 目标与范围

### 1.1 目标

- 允许用户对已有文件上传新内容并保留历史版本，支持查看历史、下载旧版本、恢复旧版本、删除旧版本。
- 上传链路（单次/分片、中转/直传、续传）全部复用现有上传会话模型，不另造一套上传协议。
- 版本内容与 blob 引用、配额、预览、回收站、复制、同步、分享、WebDAV 写入语义一致。
- 版本历史对用户清晰可见，但不在文件主列表堆砌复杂度。

### 1.2 范围

**首期**：版本数据模型与回填、新版本上传/提交、版本列表/下载/恢复/删除、全局保留策略（默认 10 个/90 天）与清理任务、Web 版本历史 UI、审计/同步/配额/预览/回收站集成、API/OpenAPI/测试。

**后续**：空间级/文件夹级策略覆盖、版本固定/标签、版本差异/比较、批量清理、跨版本去重配额（与 BLAKE3 去重联动）、WebDAV 版本相关属性（如 `DAV:version` 不承诺完整 RFC 3253）。

## 2. 数据模型

### 2.1 `file_version` 表

```sql
CREATE TABLE file_version (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenant(id) ON DELETE CASCADE,
    file_id UUID NOT NULL,
    version_no INTEGER NOT NULL CHECK (version_no > 0),
    blob_id UUID,
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    content_type TEXT,
    checksum_algorithm TEXT,
    checksum_value TEXT,
    created_by UUID REFERENCES app_user(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    source TEXT NOT NULL DEFAULT 'upload'
        CHECK (source IN ('upload', 'restore', 'import')),
    restored_from_version_id UUID,
    is_pinned BOOLEAN NOT NULL DEFAULT FALSE, -- 后续版本固定/标签预留
    label TEXT,                               -- 后续标签预留
    UNIQUE (tenant_id, file_id, version_no),
    UNIQUE (tenant_id, id),
    CONSTRAINT file_version_file_same_tenant
        FOREIGN KEY (tenant_id, file_id) REFERENCES file (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT file_version_blob_same_tenant
        FOREIGN KEY (tenant_id, blob_id) REFERENCES blob (tenant_id, id) ON DELETE SET NULL (blob_id)
);

CREATE INDEX file_version_file_idx ON file_version (tenant_id, file_id, version_no DESC);
CREATE INDEX file_version_blob_idx ON file_version (blob_id) WHERE blob_id IS NOT NULL;
CREATE INDEX file_version_created_idx ON file_version (tenant_id, created_at);
```

说明：
- `file` 继续保留 `blob_id`、`size_bytes`、`content_type` 作为当前版本快速指针；`file_version` 包含**所有版本（含当前版本）**。当前版本即 `file.blob_id = file_version.blob_id` 且 `version_no = file` 的最新/当前版本；为强一致可增加 `file.current_version_id`（可空迁移后回填）或通过 `file.current_version_no` 维护；推荐增加 `file.current_version_id UUID`（FK 可置后/约束慎重）与 `current_version_no` 以便直接定位当前版本，`file.blob_id` 仍保持同步（兼容现有读路径/同步 payload）。
- 首次上传/旧数据回填：每个现有 `file` 生成 `version_no=1` 的 `file_version`，`file.current_version_id` 指向它；迁移需批处理/幂等，避免锁表（大表使用分批回填或后台迁移任务）。`file_version.blob_id` 可空仅支持零字节文件（与 file.blob_id 可空一致）。
- `blob` 仍按租户/对象存储路径管理；版本/当前/复制/去重引用都通过 `blob_id` 关联，清理前必须检查所有引用。

### 2.2 版本号与恢复规则

- 版本号在文件内单调递增 `1,2,3,...`，不复用/不回退；恢复旧版本不会删除中间版本。
- **恢复旧版本**：在事务内创建新版本 `version_no = max+1`，`blob_id/size/content_type/checksum` 复制目标旧版本，`source='restore'`、`restored_from_version_id=target.id`；同时更新 `file.blob_id`/当前版本指针、`updated_at`、同步 upsert、审计 `file.version_restored`/`file.version_created`。这样历史线性、可再次撤销恢复、审计清晰。
- **上传新版本**：完成提交事务中创建新版本（`source='upload'`）、更新 `file` 当前指针/大小/类型/updated_at、追加同步 upsert、入队/触发新版本预览；旧版本保持不变；失败不改变当前版本。
- 版本内容对象存储字节独立于当前版本；同一文件不同版本 blob 通常不同（即使内容相同也按版本记录/配额计算，见第 3 节）。

## 3. 配额口径（已确认：首期所有保留版本计入配额）

### 3.1 口径

- 空间已用配额 `used_bytes` = 活跃文件当前版本大小 + 历史保留版本大小 + 回收站中保留的文件（含版本）大小（+ 未来复制/版本预留等按台账）。
- 每个版本按逻辑 `size_bytes` 计入一次（即使恢复版本复用了旧 blob，仍作为新版本计费；避免无限恢复绕过配额，且台账可预测）。
- 上传新版本：完成提交时扣减/增加 `used_bytes`（增量 = 新版本大小；当前版本大小已包含在既有 used 中；版本总占用 = 所有版本大小，因此新版本提交相当于 `used += new_version.size`；旧版本仍保留则继续计费）。删除历史版本释放对应大小；永久删除文件释放当前+全部历史版本大小；清理任务释放后写 `quota_ledger` release。
- 未来引入 BLAKE3 内容指纹去重后，可评估改为“唯一 blob 计费”，必须全量对账/迁移并更新本文档/决策。

### 3.2 配额台账与对账

- 需要扩展 `quota` 模块：`release_file_quota` 等逻辑支持版本；`reconcile_quotas` 改为统计：
  ```sql
  used_bytes = SUM(active/trashed files? 按版本) :
    SELECT COALESCE(SUM(fv.size_bytes),0)
    FROM file f JOIN file_version fv ON fv.file_id=f.id
    WHERE f.tenant_id=$1 AND f.space_id=$2
      AND (f.deleted_at IS NULL OR f.trash_batch IS NOT NULL)
  ```
  （历史旧删除行无 trash_batch 且 deleted_at 非空排除；需处理回填前/零版本文件兜底。）
- `quota_ledger` 现有 `kind` 为 `reserve/settle/release`，版本新增/删除继续用 `settle`（正 delta）/`release`（负 delta），携带 metadata/审计关联 version_id（可在 ledger 增加可选 `reference_type/reference_id` 或审计记录足够；若需更细可迁移扩展 kind，如 `version_remove`，遵循迁移 expand 原则）。
- 管理员配额页面/API 展示按当前版本、历史版本、回收站分项（首期可在 API 返回或新增字段 `versionBytes`/`trashBytes` 可选扩展，保持兼容）；至少保证总量/对账正确。

## 4. 版本策略

### 4.1 全局默认

| 配置 | 默认建议 | 说明 |
| --- | --- | --- |
| `CLOUDFILE_VERSIONING_ENABLED` | `true` | 关闭时上传覆盖仍可允许但仅保留当前/不生成历史或拒绝新版本（按实现明确；建议开启） |
| `CLOUDFILE_VERSION_MAX_PER_FILE` | `10` | 每个文件最多保留版本数（含当前版本；0 表示不限制，默认不建议） |
| `CLOUDFILE_VERSION_RETENTION_DAYS` | `90` | 历史版本最长保留天数（当前版本永不按时间清理） |
| `CLOUDFILE_VERSION_MAX_TOTAL_BYTES_PER_FILE`（可选） | 0（关闭） | 单文件历史版本总字节上限保护（可选） |

### 4.2 清理判定

- 当前版本永不自动清理、不可手动删除（要删当前内容请删除文件/回收站）。
- `is_pinned = true`（后续）版本豁免自动清理，手动删除需确认。
- 自动清理候选：非当前且非固定版本，满足以下任一条件（建议）：
  - 按版本号排序后超出最近 `max_per_file` 个（当前版本计入数量）；
  - `created_at < now() - retention_days`（即超过保留期）。
- 清理前保留最近一个非当前版本？可选安全策略：至少保留最近 1 个历史版本直到期限（默认策略清晰写入文档即可：简单按数量+年龄，若 max_per_file=1 则只保留当前）。
- 手动删除历史版本立即生效（释放配额，写审计），若 blob 无其他引用则标记清理/入队 `file.cleanup`，并触达旧预览 stale/cleanup。

### 4.3 空间级/文件级策略（后续）

- 首期全局环境变量/配置；下一阶段增加空间策略表 `space_version_policy(space_id, enabled, max_versions, retention_days)`，owner/admin 可配置，后台任务按空间策略清理；再后续支持文件级 pin/标签/自定义保留。
- 策略变更不追溯删除已清理版本（不可逆）；调大策略只影响后续/当前保留版本；文档需注明。

## 5. 上传与版本创建流程

### 5.1 新版本上传 API

复用现有上传会话，两种接口方式（推荐 A）：
- A. 现有 `POST /api/v1/spaces/{space_id}/uploads` 请求体增加可选 `targetFileId`（或 `replaceFileId`）+ `versionMode`（如省略默认创建新文件；指定 targetFileId 表示上传新版本；可选 `keepName` 强制沿用文件名）；响应/上传会话 DTO 增加 `targetFileId`、`baseVersionId`（可选）字段。
- B. 专用 `POST /api/v1/files/{file_id}/versions/uploads`。

选 A 减少端点重复，服务端在创建上传会话时校验：
- `targetFileId` 存在、未删除/不在回收站、`file.space_id == space_id`（或允许跨空间？禁止跨空间新版本）、actor 对文件/空间有 editor+ 写权限；
- 若目标为文件夹/非文件拒绝；
- 名称：新版本沿用目标文件名称（客户端无需/不得改名覆盖其他文件；如要改名用 rename API）。
- 预留配额：创建上传会话时按新版本大小预占（现有 reserve_quota 逻辑；即使已有旧版本，仍需为新版本大小预留，因为所有版本计费）。
- 直传/分片/续传：上传会话仍绑定 space/parent/name + targetFileId；完成时按 targetFileId 提交新版本，不重新创建文件；取消/过期释放预留。

### 5.2 提交事务

`complete_upload` 对 targetFileId 分支：
1. 校验上传会话/对象/校验和/大小与 blob committed（沿用现有逻辑）。
2. 行锁 `file` 与 `space_quota`；确认文件仍活跃/存在且权限/空间一致（若期间被删除/移动/回收站，失败并释放预留/清理 blob；返回 409/404，客户端可重新选择目标）。
3. 计算 `new_version_no = COALESCE(MAX(version_no),0)+1`；插入 `file_version`（source upload, created_by actor, created_at now）；更新 `file.blob_id/size_bytes/content_type/current_version_id/updated_at`；`settle_quota` 将预留转已用（当前版本旧内容仍计入所以 used 总增量为新版本大小；需要确保预留/结算台账口径一致）。
4. 写同步 upsert（文件大小/版本/更新时间）；审计 `file.version_created`（from/to version、blob、size）；入队/触发新版本预览（`preview.generate` 按新 blob 生成 sm；md 按需）；旧版本 blob 保持引用，不清理预览。
5. 更新上传会话为 committed（幂等重复 complete 返回已有结果/不重复建版本）。

### 5.3 版本相关任务与清理

- `version.cleanup`（或 `version.prune`）任务：按策略找出候选版本，分批（每批 100-500 版本或按租约）在短事务中删除 `file_version` 行、减少 `space_quota.used_bytes`、写 `quota_ledger release`、审计 `file.version_pruned`（含 reason policy/manual）；提交后对无引用 blob 执行清理（标记 blob deleted、入队 file.cleanup / preview stale/cleanup）。
- 触发方式：生命周期 Worker sweep 定期扫描到期/超量（只调度/分批处理）；上传/恢复/策略变更后按需入队；手动删除立即处理（小事务 + 异步 blob 清理）。
- 回收站/永久删除：文件移入回收站保留全部版本（仍占配额）；永久删除时删除其全部版本，释放所有版本配额并批量清理无引用 blob/预览；恢复回收站保留版本历史。
- 复制/复制 job：默认复制当前版本（`source`/新版本号从 1 开始）；未来可选“带历史复制”。
- 同步：文件内容变化以文件 upsert 变更体现（现有 SyncNodePayload 需增加 `versionNo`/`currentVersionId` 可选字段，保持向后兼容）；版本列表本身按需查询 API，不逐版本写同步日志以免膨胀（客户端打开详情时拉取）。
- 分享链接：默认指向“当前版本”（读取时最新）；规划 7.1 支持创建时固定版本（`share_link.version_id` 可空，为空=跟随当前）；固定版本被清理/删除时分享失效或明确回退（推荐失效/提示，不允许静默换内容）。
- WebDAV：PUT 覆盖已有文件→新版本（按策略）；PROPFIND `getetag`/`getlastmodified` 反映当前版本；版本历史通过 Web UI/API 查看；WebDAV 客户端删除旧版本非必须。

## 6. API 设计

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/files/{file_id}/versions?limit=&cursor=` | 版本列表（按 version_no DESC）；字段：id, versionNo, isCurrent, sizeBytes, contentType, checksumAlgorithm/Value, createdBy/displayName?, createdAt, source, restoredFromVersionId, isPinned; 游标/limit 上限；需要文件读取权限（viewer+） |
| `GET /api/v1/files/{file_id}/versions/{version_id}` | 单版本元数据 |
| `POST /api/v1/spaces/{space_id}/uploads`（`targetFileId` 扩展）或 `POST /api/v1/files/{file_id}/versions/uploads` | 创建新版本上传会话；支持中转/直传/分片/续传；需 editor+ |
| `POST /api/v1/files/{file_id}/versions/{version_id}/restore` | 恢复旧版本为新当前版本（生成新版本，需 editor+，二次确认由客户端完成；审计/同步/配额/预览） |
| `GET /api/v1/files/{file_id}/versions/{version_id}/download` | 下载旧版本（或 `POST .../download-ticket` 返回代理/直连票证；复用下载权限/审计；支持 Range/代理回退） |
| `DELETE /api/v1/files/{file_id}/versions/{version_id}` | 删除非当前/非固定旧版本；当前版本返回 409；释放配额/清理 blob（幂等/权限/审计） |
| `PATCH /api/v1/files/{file_id}/versions/{version_id}`（后续） | pin/标签/保留覆盖 |
| 空间策略 API（后续） | `GET/PUT /api/v1/spaces/{space_id}/version-policy`（owner/admin） |

错误语义：404 文件/版本不存在或无权；400 非法分页/状态；409 冲突（当前版本不可删/目标文件已被删除等）；413/507 大小/配额；需 scope `spaces:read/write`。

## 7. Web 界面设计

### 7.1 文件详情抽屉

新增“版本历史”区块（或 tab，详情抽屉内可滚动）：

```text
版本历史 (v4 当前)
┌──────────────────────────────────────────────────────────┐
│ v4  当前  2.4 MiB  2026-12-25 10:20  上傳者/来源：上传    │
│        [下载]                                         │
│ v3  历史  2.1 MiB  2026-12-24 18:02  restore ← v1      │
│        [下载] [预览(如可)] [恢复] [删除]                 │
│ v2  历史  2.0 MiB  ...                                  │
└──────────────────────────────────────────────────────────┘
```

- 每项：版本号/当前标记、大小、类型、创建时间、创建者、来源（上传/恢复）、固定标记（后续）；当前版本高亮。
- 操作：
  - 下载任意版本；
  - 预览旧图片版本（若该版本 blob 有 ready 预览；无则提示/不显示）；
  - 恢复历史版本：二次确认对话框（明确“将生成新的当前版本 vN+1，保留现有历史”）；成功后刷新详情/文件列表，Toast；
  - 删除历史版本：二次确认（说明释放空间/不可恢复）；当前版本不显示删除按钮。
- 只读权限（viewer）只显示列表/下载，不显示上传新版本/恢复/删除。
- 版本列表分页/加载更多（超过一页时），避免一次加载过多。

### 7.2 文件列表/入口

- 文件行/卡片保持简洁；可选在详情入口/文件名附近显示小 `vN` 徽标（版本数 >1），不占主操作列。
- 文件详情抽屉/操作菜单增加“上传新版本”按钮（editor+）：
  - 打开文件选择/上传抽屉，任务标题标注“新版本 · <文件名>”，目标为 fileId；
  - 上传完成 Toast：`已上传新版本 vN`；失败不影响当前版本；
  - 支持拖拽到详情/上传抽屉（与现有上传队列复用）。
- 回收站/分享/复制与版本交互：
  - 回收站列表可显示“含 N 个版本”/版本占用（可选）；恢复保留版本，永久删除清理全部版本；
  - 分享对话框可注明“链接默认始终访问最新版本”（7.1 固定版本选项后续）；
  - 复制默认复制当前版本（详情/对话框说明即可）。

### 7.3 设置/配额可见性

- 文件详情顶部显示当前版本大小与历史版本占用摘要（如“历史版本 2 个，共 4.5 MiB”）。
- 管理后台配额页/空间设置：展示版本占用（后续扩展 API 字段）；设置页/空间策略页（后续）配置版本策略。

## 8. 迁移与兼容

- 迁移（示例 `0009_file_versions.sql`）：
  1. 创建 `file_version` 表与索引；
  2. 给 `file` 增加 `current_version_id`（可空）+ 可选 `current_version_no`；外键约束按需延后；
  3. 回填：为每个现有 file 插入 version 1（blob_id/size/content_type/checksum 从 blob 获取；created_by=file.created_by；created_at=file.created_at 或 updated_at），设置 `current_version_id`；大表分批回填（SQL/后台任务）避免长锁；可先允许 `current_version_id` 为空直到回填完成，读取时兜底。
- 旧 HTTP 行为兼容：上传新文件不指定 targetFileId 行为不变，创建 file + version 1；下载/预览默认当前版本；删除进回收站保留版本；现有测试补充版本断言。
- 新版本上传/恢复/删除 API 新增；旧客户端无需改动。
- 行为说明同步更新 OpenAPI、`docs/wiki/Release-Notes.md`、`User-Guide`、`API-Guide`、成本/配额说明。

## 9. 可观测性与审计

- 指标（建议扩展）：`cloudfile_file_versions{state}` 或按版本总数/历史字节 gauge（抓取 DB 统计）、`cloudfile_version_cleanup_total`、`cloudfile_version_cleanup_bytes`、版本上传/恢复成功失败计数、清理任务耗时/死信。
- 审计动作：`file.version_created`、`file.version_restored`、`file.version_deleted`、`file.version_pruned`、`file.purged`（包含版本数/字节）、`version_policy.updated`（后续）。
- 日志/请求 ID/任务 ID 沿用现有标准；不在日志中输出内容字节。

## 10. 测试与验收

- 单元/SQLx 测试：
  - 首次上传生成 v1；上传新版本生成 v2 当前指针/大小/内容变化；中转/直传/分片/续传新版本流程；
  - 恢复旧版本生成新版本（v3，内容等于 v1，历史保留），再次恢复/删除行为；
  - 配额：新版本增加 used、删除版本/永久删除释放、failed upload 回滚清理、配额超限 409、对账覆盖版本（含回收站）；
  - 权限：viewer 不可上传新版本/恢复/删除；跨租户/无权 404/403；Token scope；
  - 清理策略：超过 max/age 清理旧版本（固定/当前保留）、`version.cleanup` 幂等、blob 无引用清理 + 预览 stale/cleanup 入队、有引用（另一版本/文件）不误删；
  - 回收站：文件入回收站保留版本/恢复；永久删除清理全部版本；
  - 同步/审计/API 契约；并发上传同一文件版本号不冲突（行锁/唯一约束）；
  - WebDAV PUT 覆盖生成版本（如 WebDAV 同批实现）。
- Web 组件测试：版本历史渲染、当前/历史标记、上传新版本入口、恢复确认与 Toast、删除旧版本确认/权限隐藏、分页/错误态、版本占用摘要。
- 验收：新旧版本内容/大小/下载/预览正确；策略清理与配额一致；无 blob/版本泄漏；现有 74 Rust + 30 Web 测试无回归。

## 11. 待确认/风险

- 版本表回填在大规模数据下的锁/耗时与是否需要后台任务（建议迁移仅建表+可空列，后台任务/脚本分批回填，支持新旧兼容读）。
- `file.current_version_id` 与现有 `file.blob_id` 双写一致性约束/触发器是否引入；应用事务保证即可，必要时对账。
- 单文件版本总字节上限是否首期启用；配额展示字段 API 兼容。
- 固定版本分享（7.1）与版本清理的交互：固定版本被手动删除后固定链接失效策略（建议 410/404 并提示创建者，清理时跳过被固定分享引用的版本或先撤销/提示）。
- 是否支持“从上传会话直接创建版本 vs 覆盖文件”的客户端 UX；WebDAV PUT 覆盖与版本策略保持同一套语义。
