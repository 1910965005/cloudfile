# 运维 Runbook（Wiki 版）

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


更详细的设计解释与指标说明见 [运维手册](../operations.md)；本页偏向日常检查与故障处置 SOP。

> 当前生产支持版本为 `v0.10.1`（P0-1 上传/外部 I/O 事务边界修复，迁移 `0028`；见 [P0-1 验收](../p0-1-acceptance.md)）。历史 `v0.10.0` 为方向 1 基础批次（见 [v0.10.0 验收](../v0.10-acceptance.md)）；`v0.6.0` 破坏性迁移 `0018`–`0020` 与 `v0.10.1` 增量迁移 `0028` 均需按规范备份后执行；旧 `v1` 同步游标返回 `410 sync_reset_required`，CLI 旧 v1 同步状态需 `sync pull --reset`。M21-M23 仍冻结。M17 已取消。状态见 [STATUS.md](../STATUS.md)，配置见 [配置参考](../configuration.md)、[F1 验收](../f1-acceptance.md) 与 [F0 验收](../f0-acceptance.md)，记录见 [PROGRESS.md](../../PROGRESS.md)。

## 1. 日常检查（建议每日/每周）

### 每日
- [ ] 健康：`/healthz`、`/readyz` 正常；Web 深链可访问。
- [ ] 指标：`cloudfile_db_available == 1`；无死信任务增长；无持续高队列积压/429 激增。
- [ ] 任务：`cloudfile_tasks{status="dead"}` 为 0 或已知已处置；预览失败无异常增长。
- [ ] 上传：活跃/过期上传会话无异常堆积；配额漂移告警无新增。
- [ ] 磁盘：数据库/对象存储/日志卷容量与 inode 充足。
- [ ] 备份：`scripts/backup-prod.sh` 生成带 SHA256/manifest 的 PostgreSQL 备份成功；对象存储副本/快照成功（按策略）；`cloudfile db check` 无 error（warning 关注）。

### 每周/每月
- [ ] 检查审计日志异常（配额调整、应急模式、分享链接、永久删除）。
- [ ] 评估回收站保留期与过期清理运行情况。
- [ ] 抽查恢复演练/备份可读性；更新依赖安全公告（按发布流程）。
- [ ] 查看容量/流量趋势，调整配额/存储/预览 pack 阈值与实例规格。

## 2. 健康与就绪

```bash
# 开发
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/readyz

# 生产
curl -fsS http://127.0.0.1/healthz
curl -fsS http://127.0.0.1/readyz
sudo docker compose -f deploy/compose/compose.yaml -f deploy/compose/compose.http.yaml --env-file deploy/compose/.env ps
```

- `/healthz` 仅表示 API 进程存活。
- `/readyz` 检查 PostgreSQL 与对象存储（RustFS/S3）连通；返回非 200 时查看响应体中的 `database`/`storage` 状态与 API/依赖日志。

## 3. 指标抓取与告警

抓取端点（仅内网）：

```bash
sudo docker compose -f deploy/compose/compose.yaml -f deploy/compose/compose.http.yaml --env-file deploy/compose/.env exec api \
  curl -fsS http://127.0.0.1:8080/metrics
```

关键指标与建议告警：

| 指标/表达式 | 告警建议 | 处置方向 |
| --- | --- | --- |
| `sum(cloudfile_tasks{status="dead"})` | > 0 持续 5 分钟 | 查看 `/api/v1/admin/ops/summary` 死信表或数据库，修复根因后重放/重试任务 |
| `sum(cloudfile_tasks{status="available"})` | 持续高/增长 | 检查 worker/preview-worker 是否存活、队列积压原因、数据库连接/锁 |
| `cloudfile_upload_sessions{status=~"created\|uploading\|verifying"}` | 异常增长 | 检查过期上传会话清理/客户端上传卡住/对象存储慢 |
| `cloudfile_preview_assets{status="failed"}` | 持续增长 | 检查预览 Worker 日志（损坏/超大输入、内存/超时、存储错误） |
| `rate(cloudfile_rate_limit_rejected_total[5m])` | 突增 | 判断正常峰值还是攻击/客户端 bug；检查入口限流与 API 配置 |
| `cloudfile_db_available` | == 0 | 数据库不可用/连接数/查询超时；检查 PostgreSQL 与 API 日志 |
| `cloudfile_quota_used_bytes_total / quota_bytes_total` | 接近容量 | 扩容对象存储/调配额/清理回收站或过期数据 |

数据库 gauge 在抓取时查询快照生成；API 进程重启后 HTTP 计数归零。多实例部署时每个 API 实例各自 `/metrics`，Prometheus 分别抓取聚合。

## 4. 日志与请求定位

- 生产日志 JSON（`CLOUDFILE_LOG_FORMAT=json`）；API 每个请求带 `x-request-id`（合法客户端值透传或生成 UUIDv7），响应头也返回该 ID。
- 按请求定位：

```bash
# 对外返回/浏览器 Network 中取 x-request-id
sudo docker compose -f deploy/compose/compose.yaml -f deploy/compose/compose.http.yaml --env-file deploy/compose/.env logs api | grep '<request-id>'
```

- 任务日志带 `task_id`、`kind`、`attempts`；死信为 error 级别日志，预览 Worker 同样记录。
- 反向代理访问日志（Caddy/Nginx）建议包含 request id、状态码、耗时、上游地址；避免记录分享 token/Authorization 明文。

## 5. 任务与 Worker 运维

- 队列/角色：
  - 生命周期 Worker 默认消费 `cleanup` 队列：`upload.cleanup`、`file.cleanup`、`file.purge` 等；
  - 预览 Worker 消费 `preview` 队列：`preview.generate`、`preview.cleanup`、`preview.pack.seal`/`preview.pack.gc` 等；
  - 复制 Worker 消费 `copy` 队列：`copy.tree`（文件夹异步复制/失败清理）；
  - 扫描/集成 Worker 消费 `scan` 队列：`webhook.deliver`（HMAC-SHA256 投递，最多 5 次重试/死信）；
  - Worker 定时 sweep：过期上传清理、配额对账、同步日志 compaction/prune、回收站过期永久清理（只入队批量 purge）、版本保留清理（跳过被活跃分享固定的版本）、任务归档、WebDAV 过期锁清理。
- 常见运维命令：

```bash
sudo docker compose -f deploy/compose/compose.yaml -f deploy/compose/compose.http.yaml --env-file deploy/compose/.env logs -f worker
sudo docker compose -f deploy/compose/compose.yaml -f deploy/compose/compose.http.yaml --env-file deploy/compose/.env logs -f preview-worker
# 单次处理（开发/排障，按实际命令）
sudo docker compose exec worker cloudfile worker --once
sudo docker compose exec preview-worker cloudfile-preview worker --once
```

- 租约/重试：任务失败按指数退避+抖动重试，超过 `max_attempts` 变 `dead` 并 error 日志；Worker 崩溃的过期租约在下次 claim 时处理（最终尝试耗尽则死信）。
- 死信排查查询：

```sql
SELECT id, kind, queue, reference_type, reference_id, attempts, max_attempts, last_error, completed_at
FROM task WHERE status = 'dead' ORDER BY completed_at DESC LIMIT 20;
```

修复根因后可将任务状态重置为 available / 清理租约字段（按需制定脚本并审计）；不要在未修复根因时盲目重放。

## 6. 上传/下载/预览故障

- **上传失败**：
  - 检查上传会话状态、配额（`quota_exceeded` 409）、对象存储连通/权限、预签名 endpoint 是否浏览器可达（模式 B）、反向代理 body/超时/缓冲配置。
  - 过期/取消会话由 Worker `upload.cleanup` 清理并释放配额；查看 dead task。
- **下载失败**：
  - 检查文件 blob 状态（`blob.status` committed）、对象存储对象是否存在、代理超时/缓冲；Range 416 为请求范围不合法。
  - 公开分享下载失败：确认链接未过期/撤销、访问/下载次数未耗尽、需要密码时已解锁（Cookie `cf_share_access` 或 `X-Share-Access`）、固定版本仍存在（活跃固定会阻止删除/清理）、文件仍在共享文件夹内且未入回收站/未删除。
- **预览失败/长时间不出图**：
  - 查看 `preview_asset.status/error` 与预览 Worker 日志；确认输入 <= 32 MiB / <= 64MP 且为支持的静态图片格式。
  - Worker 未运行或资源不足会显示 `pending/generating`；重启 Worker 后任务可重试；死信可修复后重放。
  - pack 封口/读取问题检查 `preview_pack` 记录、pack 对象存在、Range 支持与 `preview.pack.gc` 任务。

## 7. 回收站与配额故障

- 回收站条目保留期：`deleted_at + CLOUDFILE_TRASH_RETENTION_DAYS` 到期由 Worker sweep 永久清理（释放配额、清理无引用 blob/预览、写审计）。
- 回收站期间文件仍计入 `space_quota.used_bytes`；恢复不改变配额；永久删除后释放。配额对账统计“未删除文件 + 回收站中文件（trash_batch 非空）”，历史旧逻辑已删除行不计入。
- 配额漂移：Worker sweep 自动修复并写 `quota.reconciled` 审计与告警日志；若频繁漂移检查是否有绕过台账的写路径或迁移遗留数据。
- 误删恢复：用户可在 `/trash` 恢复；若父文件夹已被永久删除/仍在回收站，需先恢复父文件夹；同名冲突需先处理同名项。
- 紧急释放空间：确认业务允许后永久删除回收站条目或清理过期版本/临时上传；谨慎直接操作数据库/对象存储，优先使用 API/Worker 并保留审计。

## 8. 分享链接与安全事件

- 撤销泄露链接：文件/文件夹详情 → 分享链接 → 撤销；或调用 `DELETE /api/v1/share-links/{id}`（需 editor+ 权限/浏览器或 Token scope）。
- 直接让全部分享失效：当前无全局开关；可通过数据库更新 `share_link.revoked_at = now()`（先备份/评估），或停用对外入口；后续可加全局配置。
- 公开访问为只读且不读取登录 Cookie（仅有独立的分享访问会话 Cookie `cf_share_access`）；公开解锁/下载计入限流，访问/下载计数与最近访问时间在 `share_link`，事件写审计（`share_link.downloaded` 等）。若发现异常流量/密码爆破，检查入口访问日志、限流/封禁来源、撤销链接；密码错误为 401 `invalid_share_password`，达到次数后统一 404。
- 查看链接统计：`GET /api/v1/shares/public-links` 或 `/shares?tab=public`（`downloadCount/maxDownloads`、`viewCount/maxViews`、`passwordProtected`、`pinnedVersionId/pinnedVersionNo`、`lastAccessedAt`）；不返回明文 token/密码。`share_access_session` 过期行可定期清理（链接撤销/密码变更时同步删除）。
- Token/密钥泄露：撤销 API Token（设置页）、轮换 OIDC client secret/S3 密钥/数据库密码，并检查审计与日志。

## 8.1 WebDAV 网关故障

- **Web 显示未启用**：确认 `dav` 服务运行且 `curl http://dav:8081/readyz` 返回 `ready`，API 环境有 `CLOUDFILE_DAV_ENABLED=true` 与 `CLOUDFILE_DAV_INTERNAL_URL=http://dav:8081`，反向代理 `/dav/` 指向 `dav:8081` 且未落入 SPA；capabilities 每次按需探测，不缓存假状态。
- **401**：确认使用 API Token 而不是登录密码；Basic 用户名需匹配显示名称/邮箱/本地用户名；Token 是否撤销/过期；Cookie 会话不会被接受。
- **403**：检查 Token scope（只读 `spaces:read`，写入需 `spaces:write`）与空间角色（写操作需 editor+）；跨空间 MOVE/COPY 首期返回 403/404。
- **423 Locked**：`dav_lock` 中存在未过期锁。客户端关闭后等待 `Timeout` 到期（上限 `CLOUDFILE_DAV_LOCK_MAX_SECONDS`），或用 LOCK 返回的 `Lock-Token` 发 UNLOCK；Worker sweep 会清理已过期锁，也可手动 `DELETE FROM dav_lock WHERE expires_at <= now();`。排查：`SELECT node_path, scope, depth, owner_user_id, expires_at FROM dav_lock WHERE space_id = '<uuid>';`。
- **507**：空间配额不足；清理回收站/旧版本或调整配额。WebDAV 覆盖生成的新版本与历史版本都计入配额。
- **413**：超过 `CLOUDFILE_DAV_MAX_UPLOAD_BYTES`（默认 5 GiB）；首期不支持无 Content-Length 或超 5 GiB 分片 PUT，请改用 Web 上传/API 或拆分文件。
- **429**：超过 `CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE`；按 Token 维度限流，等待 1 分钟或调整配置后重启 `dav` 服务。
- **大文件/流式中断**：确认 Nginx `/dav/` 已关闭请求缓冲（`proxy_request_buffering off`），响应使用有界内存缓冲且不落临时文件，超时足够（默认 300s），并检查对象存储健康；外层代理保持关闭响应缓冲。失败的 PUT 会话会被中止并清理，当前版本不被破坏。
- 审计：WebDAV 写操作复用领域审计（`file.version_created`、`file.trashed`、`folder.trashed`、`file.moved` 等）与同步变更；PUT 会话记录 `upload.created`，下载记录 `file.downloaded`。

## 8.2 异步文件夹复制与回收站批量

- 文件夹复制默认进入 `copy` 队列，由 `worker-copy`（`CLOUDFILE_WORKER_QUEUES=copy`）消费；任务进度通过 `GET /api/v1/copy-jobs/{job_id}` 查看，失败/取消后会在 staging 根下清理并释放配额。
- 复制创建时递归统计源树（活跃文件当前大小），校验并预占目标空间配额；`CLOUDFILE_COPY_MAX_FILES` 默认 100000；完成时原子改名并写同步/审计；`folder.staging_job_id` 非空的 folder 不会出现在普通目录列表中。
- 常见问题：
  - job 长时间 `pending`：确认 `worker-copy` 服务运行且 `CLOUDFILE_WORKER_QUEUES=copy`；也可临时让主 worker 消费 `copy` 队列。
  - `conflict`：目标已有同名文件/文件夹时默认 `fail`，可用 `conflictPolicy: rename` 生成 `name (1)`。
  - `quota_exceeded`：复制开始时即预占目标空间总字节，需要清理回收站/版本或调整配额。
  - 取消后仍占用配额：取消请求由 worker 在批次边界执行清理；检查任务是否被消费及 `task` 是否出现死信。
- 回收站批量：`POST /api/v1/trash/purge`、`POST /api/v1/trash/restore` 最多 200 项/批，`DELETE /api/v1/trash` 清空当前用户可见根；返回 batchId，通过 `GET /api/v1/trash/batches/{batch_id}` 看逐项结果；过期根由 sweep 入队 `trash.purge`（幂等 key 防止重复）。
- 批量清理在短事务中删除元数据并收集无引用 blob，再通过 S3 `DeleteObjects` 每批 ≤1000 删除；若对象删除失败会自动入队 `file.cleanup` 重试。可用指标 `cloudfile_copy_jobs{status}`、`cloudfile_trash_batches{status}`、`cloudfile_trash_entries`、`cloudfile_trash_purged_bytes_total` 观察。
- 任务归档：sweep 会删除超过 `CLOUDFILE_TASK_RETENTION_DAYS`（默认 7 天）的 completed/cancelled 任务，保留 `dead` 等待人工处理/重放。

## 8.3 搜索、活动与 Webhook 运维

- 搜索：`GET /api/v1/search?q=...` 基于文件/文件夹名称的 `lower(name) LIKE` 与成员空间过滤；当前未启用 trigram/全文索引，数据量增大后再评估迁移与索引策略。`/search` Web 页面使用同一 API，结果按类型显示图标/类型列并支持进入目录/打开文件详情。
- 活动时间线：`GET /api/v1/activity` 直接读取 `audit_log` 并按租户/用户/可访问空间过滤；`webhook.created/deleted` 不出现在活动时间线。
- Webhook：端点由平台管理员创建/删除，secret 仅创建时返回一次；`audit::record` 在同一事务写入 `webhook_delivery` 并入队 `webhook.deliver`（`scan` 队列，最大重试 5 次）。确认 `worker-scan` 运行（`CLOUDFILE_WORKER_QUEUES=scan`）；投递失败查看 `webhook_delivery.last_error/last_status_code/attempts/status`；`dead` 需修复目标或重建端点。接收方验签：取 `X-Cloudfile-Signature: sha256=<hex>` 与原始请求体用共享 secret 做 HMAC-SHA256 比对。
- 文件请求：公开提交页 `/r/{token}`；token 哈希存 `file_request.token_hash`，撤销后公开 API 统一 404；`maxFiles/maxTotalBytes/maxFileBytes/allowed_content_types` 在创建会话与完成前都会校验；`file_request_upload` 关联上传会话，失败/超限会中止并清理会话；默认公开单文件上限 `CLOUDFILE_FILE_REQUEST_MAX_FILE_BYTES=104857600`。

## 8.4 共享安全与授权管理（M11）

- **目录/成员查询**：`GET /api/v1/directory/users?q=&limit=`（同租户活跃用户）、`GET /api/v1/directory/teams?q=&limit=`（当前用户所属团队）、`GET /api/v1/spaces/{space_id}/members`（空间成员）；均为只读且需登录 + `spaces:read`，不返回敏感凭据。
- **授权/成员写入**：`PUT/DELETE /api/v1/grants/...` 与 `/api/v1/spaces/{space_id}/members/{user_id}`；失败排查 403（非 admin/owner 或调整 owner）、409（至少保留一个 owner）、404（跨租户/用户不存在）；成功发送 `access_changed` 并写审计 `grant.set/removed`、`space.member_set/removed`。
- **固定版本保护**：手工删除被活跃分享固定的历史版本返回 409 `conflict`；Worker 清理自动跳过；如需删除先撤销链接或重新创建未固定分享。数据库核对：`SELECT id, node_id, pinned_version_id, revoked_at FROM share_link WHERE pinned_version_id IS NOT NULL AND revoked_at IS NULL;`。
- **清单接口**：`GET /api/v1/public/shares/{token}/manifest?format=json|aria2` 仅文件夹分享，受条目/字节上限、密码访问会话与限流；只查元数据不读对象存储。

## 8.5 边缘限速故障（M19，v0.5.2）

- **默认未启用**：所有 `CLOUDFILE_EDGE_*` 默认关闭；未设置时不应出现边缘生成的 429。确认 `.env` 与 web 容器环境一致。
- **非预期 429**：检查分类阈值（API/AUTH/DOWNLOAD/DAV）与 burst/连接/带宽配置；边缘 429 为统一 `rate_limited` JSON + `Retry-After: 1`。若 API 自身返回 429，其原始 body 与 `Retry-After` 应原样透传，不应被改写。
- **客户共享桶/真实 IP 错误**：确认 `CLOUDFILE_EDGE_TRUSTED_PROXIES` 只包含实际覆盖或追加 `X-Forwarded-For` 的代理 IPv4 地址/CIDR（默认空）；Caddy overlay 默认只信任独立 Compose 子网 `172.30.0.0/24`，冲突时同时调整 `CLOUDFILE_NETWORK_SUBNET` 与受信代理。HTTP 直连模式不信任客户端转发头。
- **SSE/上传/WebDAV 异常**：SSE 不应进入连接/带宽限制；上传不做响应带宽限制；下载/分享与 DAV 使用有界内存响应缓冲使 `limit_rate` 生效且不落临时文件。检查 web 容器 `/etc/nginx/edge/*.inc` 与启动日志；配置非法时容器应启动失败。
- **回归与定位**：CI `Edge limits config + container regression`、`Current-source Compose + overlays` 覆盖配置矩阵、429 透传、真实 IP 与端到端流程；本地可运行 `scripts/smoke-current-compose.sh source-edge`（需先有当前源码镜像）或在 CI 重跑。

## 8.6 配置校验与生成（F1，v0.5.13）

- 启动前或排障时执行 `cloudfile config check --role api --json`（角色：`api`/`worker`/`dav`/`preview-worker`/`migrate`/`db-check`/`admin-reset-totp`/`all`；`--strict` 将未知变量 warning 视为错误）。
- 非法已声明变量会在启动前聚合报错并退出非 0；TOTP/OIDC/Redis/URL/范围/跨字段规则均由同一 schema 校验；secret 在 Debug/错误/JSON 中脱敏。
- 配置文档与模板由 schema 生成：`cloudfile config docs --output docs/configuration.md`、`cloudfile config example --profile dev|prod|test`；CI 检查 `docs/configuration.md`、根 `.env.example`、`deploy/compose/.env.example` 漂移。完整变量/差异矩阵见 [配置参考](../configuration.md)。

## 9. 备份与恢复演练

1. **备份**：使用 `scripts/backup-prod.sh` 生成 `pg_dump --format=custom`、SHA256 与迁移版本/cloudfile 版本 manifest（默认权限 0600）；对象存储卷/桶按策略复制，`CLOUDFILE_TOTP_ENCRYPTION_KEY` 与数据库凭据独立备份；备份文件加密并异机保存。完整边界见 [备份、恢复与恢复演练](../backup-restore.md)。
2. **恢复**：使用 `scripts/restore-prod.sh <dump> [--force]`；脚本先校验 checksum，默认拒绝覆盖非空库；恢复后重启 API 执行迁移，运行 `cloudfile db check` 并抽样验证登录/文件/分享。
3. **恢复演练（建议每季度）**：
   - 在隔离环境恢复 PostgreSQL 与对象存储快照（CI 演练脚本为 `scripts/test-backup-restore.sh`，覆盖备份→清空 PG 卷→恢复→API 验证）；
   - 启动 API/Worker/Preview Worker，检查 `/readyz`、迁移状态、`/metrics`、死信与 `cloudfile db check`；
   - 抽样验证登录、目录列表、下载、预览；执行配额对账；
   - 记录 RPO/RTO 与问题。
4. 注意：数据库与对象存储恢复时间点不一致时，可能出现元数据指向缺失对象或孤儿对象；用预览 cleanup/配额对账/对象清理流程修复并记录。

## 10. 常见故障速查

| 现象 | 优先检查 | 处理 |
| --- | --- | --- |
| `/readyz` 503（database unavailable） | PostgreSQL 容器/磁盘/连接数/密码 | 恢复数据库、等待健康、检查迁移与连接池 |
| `/readyz` 503（storage unavailable） | RustFS/S3 端点/凭据/bucket/网络 | 恢复对象存储/修正 endpoint 与密钥；bucket 启动时自动 ensure |
| 登录失败/OIDC 不可用 | IdP 可达性、回调 URL、client secret/时钟 | 修正配置；必要时受控启用/解除应急模式（最小有效期） |
| 429 rate_limited / 503 server_busy | 客户端异常、攻击、并发配置过低 | 检查入口限流/请求来源；调整 `CLOUDFILE_RATE_LIMIT_*`/`CLOUDFILE_MAX_CONCURRENT_REQUESTS` |
| 上传大文件 413/502 | 反向代理 body/缓冲/超时 | 设置 `client_max_body_size 0`、关闭请求缓冲、增大超时 |
| SSE 不实时刷新 | 代理缓冲/读超时 | 关闭 `proxy_buffering`，读超时 > 心跳（默认 25s） |
| 死信任务增长 | `/api/v1/admin/ops/summary`、Worker 日志、存储/DB | 修复根因、重放死信、监控指标 |
| 磁盘满 | 数据卷/日志/备份/临时上传 | 清理旧日志/过期备份、Worker 清理过期上传/回收站、扩容卷；勿直接删数据库文件 |
| 页面 404/刷新失败（生产） | Web Nginx SPA fallback/代理路由 | 确认 `/files/*`/`/settings`/`/admin/*` 回退 `index.html`；`/api` 不被 SPA 捕获 |

更多 FAQ 见 [故障排查与 FAQ](Troubleshooting-FAQ.md)。


## F3 运维补充（v0.7.0）

- 升级 `v0.6.0` → `v0.7.0` 执行增量迁移 `0021`–`0025`，无数据回填；升级前仍按 [备份恢复](../backup-restore.md) 备份，升级后运行 `cloudfile db check` 与 `config check --role api --json`。
- `db check` 新增 `node_tag_space_mismatch`、`orphan_node_comment`（错误）与 `expired_node_grant`（警告）；过期 grant 不参与有效权限，可按需清理。
- 回收站恢复会恢复标签/收藏/评论可见性；purge 会级联删除标签赋值、收藏与评论。标签/收藏/评论不进入公共 `sync_change`，审计检索 action：`tag.*`、`node.tags_updated`、`favorite.*`、`comment.*`。
- 搜索新增标签名/评论正文 trigram 索引与统一搜索排序索引；评论正文仅命中时返回截断片段，不做文件内容全文检索。
