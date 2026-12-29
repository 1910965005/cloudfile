# cloudfile 运维、轻量指标与生产加固指南（v0.7 / 阶段 8）

| 项目 | 内容 |
| --- | --- |
| 日期 | 2026-12-29 |
| 适用范围 | 生产支持基线 `v0.6.0`（F2 统一 node 模型、F1 配置 schema、F0 数据安全网，以及 M18/M19/M20）的轻量运维：指标、请求 ID、限流/并发保护、配额管理 API、配置校验、备份恢复、完整性检查与供应链门禁；M21-M23 仍冻结 |
| 相关文档 | [当前状态](STATUS.md)、[架构设计](architecture.md)、[v0.5 规划](v0.5.0-planning.md)、[同步协议](sync-protocol.md) |

> **范围**：M17 可观测性 A 已取消，不实施 OTel/OTLP、Grafana、Prometheus 告警模板或其他复杂观测性。本页只描述保留的轻量 `/metrics`、请求 ID、结构化日志与现行运维边界。

## 1. 轻量运维与指标基线

### 1.1 Prometheus 指标端点

API 进程暴露 `GET /metrics`（`text/plain; version=0.0.4`，无需认证，建议仅在内网/抓取网络暴露）：

- `cloudfile_http_requests_total{method,route,status}`：按路由模板统计的请求数（未知路径归并为 `unmatched`，避免标签基数膨胀）。
- `cloudfile_http_request_duration_seconds_sum` / `_count`：请求耗时摘要。
- `cloudfile_rate_limit_rejected_total`：限流或并发保护拒绝次数。
- `cloudfile_quota_updates_total`：管理员配额调整次数。
- `cloudfile_build_info{version}`：构建信息。
- `cloudfile_db_available`：抓取时数据库快照是否成功（1/0）。
- `cloudfile_tasks{queue,status}`：持久化任务队列按队列/状态（含 `dead`、`leased`、`available`）的行数；覆盖生命周期 Worker 与预览 Worker。
- `cloudfile_upload_sessions{status}`：上传会话状态分布。
- `cloudfile_preview_assets{status}` / `cloudfile_preview_packs{status}`：预览资产与 pack 状态分布。
- `cloudfile_sync_changes`：保留中的变更日志行数。
- `cloudfile_quota_bytes_total` / `cloudfile_quota_used_bytes_total` / `cloudfile_quota_reserved_bytes_total`：空间配额总量与用量。

数据库类 gauge 在每次抓取时按查询快照生成；进程内 HTTP 计数器重启归零。若数据库不可用，`/metrics` 仍返回进程内计数器并标记 `cloudfile_db_available 0`。

建议告警基线：

| 告警 | 条件建议 |
| --- | --- |
| 死信任务 | `sum(cloudfile_tasks{status="dead"}) > 0` 持续 5 分钟 |
| 队列积压 | `sum(cloudfile_tasks{status="available"})` 持续高于阈值 |
| 上传卡住 | `cloudfile_upload_sessions{status=~"created\|uploading\|verifying"}` 持续增长 |
| 预览失败 | `cloudfile_preview_assets{status="failed"}` 增长 |
| 限流压力 | `rate(cloudfile_rate_limit_rejected_total[5m])` 异常升高 |
| 数据库抓取失败 | `cloudfile_db_available == 0` |

### 1.2 请求 ID 与追踪

- 每个 HTTP 请求生成 UUIDv7 `x-request-id`；若客户端提供合法 `x-request-id`（1-128 位字母数字/`-_.:`）则原样透传并写回响应头。
- 请求日志 tracing span 携带 `request_id`、`method`、`route`；任务/Worker 日志继续携带 `task_id`、`task.kind` 与 payload 关联字段，可串联 API → 任务 → Worker → 预览 Worker。
- 结构化 JSON 日志可通过 `CLOUDFILE_LOG_FORMAT=json` 开启（各服务支持），`tracing` 过滤可通过 `RUST_LOG` 调整。

## 2. 限流与并发保护

中间件在 API 进程内按客户端键（直接连接 IP，其次 `X-Forwarded-For` 首项/`X-Real-IP`）与请求类别执行令牌桶限流，并用信号量限制同时在途请求数。超限返回：

- `429 Too Many Requests`，错误码 `rate_limited`，带 `Retry-After` 头。
- `503 Service Unavailable`，错误码 `server_busy`（并发槽耗尽时）。

`/healthz`、`/readyz`、`/metrics` 不参与限流与并发槽限制。`v0.5.1` 起 M18 Redis 共享限流已发布（多实例部署要求 Redis）；M18 只做限流，Redis SSE Pub/Sub 不纳入范围，跨实例 SSE 仍使用 PostgreSQL `LISTEN/NOTIFY`。历史 `v0.4.0` 的限流为单进程内存实现。

| 环境变量 | 默认 | 说明 |
| --- | --- | --- |
| `CLOUDFILE_RATE_LIMIT_ENABLED` | `true` | 设为 `false/0/off` 可整体关闭 |
| `CLOUDFILE_RATE_LIMIT_PER_MINUTE` | `1200` | 一般 API 每分钟每客户端请求数（0 关闭该类别） |
| `CLOUDFILE_RATE_LIMIT_AUTH_PER_MINUTE` | `60` | 登录/OIDC/令牌等认证接口（防爆破） |
| `CLOUDFILE_RATE_LIMIT_UPLOAD_PER_MINUTE` | `600` | 上传会话、内容与分片接口 |
| `CLOUDFILE_RATE_LIMIT_DOWNLOAD_PER_MINUTE` | `600` | 下载票据与代理内容接口 |
| `CLOUDFILE_RATE_LIMIT_PREVIEW_PER_MINUTE` | `1200` | 预览状态与内容接口 |
| `CLOUDFILE_MAX_CONCURRENT_REQUESTS` | `256` | 同时在途请求槽位（0 关闭） |

## 3. 管理员配额管理 API

仅平台管理员可用（Cookie 会话或平台管理员 API Token）：

- `GET /api/v1/admin/spaces/{space_id}/quota`：读取空间配额与 `usedBytes`/`reservedBytes`；若空间尚无配额台账行，按当前文件/上传会话用量与部署默认配额惰性初始化。
- `PUT /api/v1/admin/spaces/{space_id}/quota`，请求体 `{ "quotaBytes": 123456 }`：调整配额（必须为非负整数），返回最新台账并记录 `quota.updated` 审计日志（包含前后配额与用量）。调低配额不会中断已开始的在途上传结算，但会阻止后续新上传预占。
- 空间不存在返回 404；非平台管理员返回 403；负数返回 400。

配额漂移仍由生命周期 Worker 定期对账（`quota.reconciled` 审计与告警日志）。

## 4. 预览 pack 与热缓存（阶段 7E）

- 默认单对象路径不变：图片预览生成后写入 `previews/{blobId}/{variant}.{ext}`。
- 当某租户 ready 且未打包的单对象预览数量达到阈值时，预览 Worker 通过任务 `preview.pack.seal` 将多个预览顺序拼接为一个 pack 对象 `previews/packs/{tenantId}/{packId}.pack`，在 `preview_asset` 写入 `pack_id/pack_offset/pack_length`，随后尽力删除原单对象。读取使用对象存储 Range 请求按偏移读取；封口失败或中断可幂等重试。
- 删除源文件后 `preview.cleanup` 删除索引与单对象，并在 pack 无引用时删除 pack 行与对象（空 pack 也可由 `preview.pack.gc` 任务/维护函数回收）。
- API 进程提供可选内存 LRU 热缓存（仅缓存，PostgreSQL/对象存储仍是真相源），按资产 revision/更新时间隔离并在内容更新后自动失效。

| 环境变量 | 默认 | 说明 |
| --- | --- | --- |
| `CLOUDFILE_PREVIEW_PACK_MIN_ASSETS` | `32` | 触发 pack 封口的 ready 单对象阈值；`0` 关闭打包 |
| `CLOUDFILE_PREVIEW_PACK_MAX_ASSETS` | `256` | 单个 pack 最多包含的预览数量 |
| `CLOUDFILE_PREVIEW_PACK_MAX_BYTES` | `67108864` | 单个 pack 目标字节上限（约 64 MiB） |
| `CLOUDFILE_PREVIEW_CACHE_MAX_BYTES` | `16777216` | API 进程预览 LRU 缓存上限（约 16 MiB）；`0` 关闭 |

## 4.1 回收站、分享链接、授权管理与复制

- 回收站：`DELETE /api/v1/files/{id}` / `/folders/{id}` 将文件或文件夹子树移入回收站；保留期内文件行、blob 与预览保留，空间配额继续占用。`GET /api/v1/trash` 列出回收站根条目，`POST /api/v1/trash/{id}/restore` 恢复，`DELETE /api/v1/trash/{id}` 永久删除并释放配额/清理无引用 blob 与预览；生命周期 Worker 按 `CLOUDFILE_TRASH_RETENTION_DAYS`（默认 30 天）自动清理过期条目。
- 分享链接：只读公开分享，`share_link` 仅保存 token 的 SHA-256 哈希与分享密码 Argon2id 哈希；支持过期时间、访问/下载次数限制、固定文件版本（活跃分享固定的版本禁止删除/自动清理）、访问/下载计数与最近访问、manifest/aria2 清单与撤销。公开访问路由 `/api/v1/public/shares/{token}`、`/unlock`、`/entries`、`/content`、`/download`、`/manifest`，Web 页面为 `/s/{token}`。密码解锁生成 30 分钟（`CLOUDFILE_SHARE_ACCESS_MINUTES`）访问会话（`share_access_session` 仅存哈希，HttpOnly Cookie 或 `X-Share-Access`）；公开访问不读取登录 Cookie，走下载/解锁分类限流；创建/撤销/解锁/失败/下载写审计，次数耗尽/失效统一 404。
- 复制：`POST /api/v1/files/{file_id}/copy` 在目标目录创建新文件并复制 blob、扣除/校验目标空间配额；文件名冲突或配额不足返回 409。
- 指标抓取快照新增 `preview_*`/配额/任务 gauge；回收站与分享状态可在 `/api/v1/admin/ops/summary` 之外结合数据库/审计查询排障。

## 5. 备份、恢复与日常运维

- **PostgreSQL**：优先使用 `scripts/backup-prod.sh` 生成带 SHA256 与迁移版本 manifest 的 `pg_dump --format=custom` 备份；恢复前停止 API/Worker 写入，使用 `scripts/restore-prod.sh` 并在恢复后启动 API 执行迁移、运行 `cloudfile db check`（见 5.2）。
- **对象存储**：定期复制 bucket 全量对象；由于对象 key 不可变且索引在 PostgreSQL，数据库与对象存储备份应尽量取同一时间窗口；恢复后可用 Worker 对账/重新生成缺失预览。
- **Worker**：生命周期 Worker 负责过期上传清理、配额对账、同步日志维护；预览 Worker 负责预览生成/清理/pack 封口。两者均幂等且可水平扩展（任务租约 `FOR UPDATE SKIP LOCKED`）。
- **故障排查顺序**：
  1. `/healthz`、`/readyz` 与 `/metrics` 查看控制面/依赖状态与队列积压。
  2. 使用响应头 `x-request-id` 在 API 日志检索请求；任务日志使用 `task_id` / `kind`。
  3. `/api/v1/admin/ops/summary` 查看死信任务、活跃与过期上传会话。
  4. 核对 `cloudfile_tasks{status="dead"}` 与 `cloudfile_preview_assets{status="failed"}`，修复依赖后重试对应任务。

## 5.1 v0.8 规划中的运维关注项（待实施）

- **文件版本**：`file_version` 清理任务/保留策略（默认最近 10 个/90 天）、版本配额与对账统计；需要监控历史版本占用、清理任务死信与存储增长（见 [文件版本架构](file-versions-architecture.md)）。
- **WebDAV 网关**：独立 `cloudfile-dav` 容器，独立 `/healthz`/`/readyz`/`/metrics`、令牌认证（无 Cookie）、锁表 `dav_lock` 过期清理、独立限流与反向代理 `/dav/` 路由（不落 SPA）；未启用时 Web `/settings/webdav` 显示未启用（见 [共享与 WebDAV 架构](sharing-webdav-architecture.md)）。
- **内部共享与成员管理**：`GET /api/v1/shares/{received,outgoing,public-links}`、`GET/PUT/DELETE /api/v1/grants/...`、`GET /api/v1/directory/{users,teams}`、`GET/PUT/DELETE /api/v1/spaces/{space_id}/members[/{user_id}]`；授权/成员变化发送 `access_changed` 并写审计，至少保留一名 owner/admin 边界由领域函数校验。
- **异步复制/回收站批量/清理**：`copy_job`/batch 进度、`copy` 队列 Worker 并发、S3 批量 `delete_objects`/`copy_object`、任务表归档清理、清理失败/死信与最老任务年龄指标（见 [异步复制与清理架构](async-copy-cleanup-architecture.md)）。
- **公开下载/文件请求**：下载类限流、归档 ZIP 条目/字节/时间上限、token 撤销/过期审计、`/r/{token}` 匿名上传限额与滥用控制。

## 5.1 数据库完整性检查（F0）

- `cloudfile db check` 执行只读数据不变量检查；`--json` 输出机器可读报告。存在 error finding 时退出非 0，warning 不阻断。
- 覆盖活跃分享/节点授权/DAV 锁孤儿引用、文件当前版本与 blob、配额漂移、过期上传、任务 lease、同步 seq、固定版本分享、Webhook 投递状态与过期 MFA challenge。
- 检查项和修复边界见 [数据库数据不变量与 db check](data-invariants.md)；修复应通过 Worker/领域逻辑并写审计，不直接手工改行。
- 迁移规范与 `v0.5.2` 基线旧库升级测试见 [数据库迁移与升级规范](database-migrations.md)。

## 5.2 备份、恢复与演练（F0）

- 生产备份：`scripts/backup-prod.sh` 生成 `pg_dump --format=custom`、SHA256 与 manifest（迁移版本/cloudfile 版本），不包含密码或 TOTP 密钥。
- 恢复：`scripts/restore-prod.sh <dump> [--force]` 先校验 checksum，拒绝默认覆盖非空库；恢复后重启 API 执行迁移并运行 `cloudfile db check`。
- 对象存储、TOTP 密钥、OIDC/S3/DB 凭据需独立备份；外部 PostgreSQL/S3 使用服务商原生备份工具。
- CI 演练见 `scripts/test-backup-restore.sh`；完整步骤与边界见 [备份、恢复与恢复演练](backup-restore.md)。

## 5.3 Nginx 边缘限速运维要点（M19，随 v0.5.2 发布）

- 全部 `CLOUDFILE_EDGE_*` 默认关闭；开启前按 `deploy/compose/.env.example` 配置分类请求/连接/带宽阈值，并仅将真正覆盖/追加 `X-Forwarded-For` 的代理地址写入 `CLOUDFILE_EDGE_TRUSTED_PROXIES`（默认空，默认不信任任何转发头）。
- Caddy overlay 默认使用独立 Compose 子网 `172.30.0.0/24` 并只信任该网段；与既有网络冲突时同时覆盖 `CLOUDFILE_NETWORK_SUBNET` 与 `CLOUDFILE_EDGE_TRUSTED_PROXIES`。直接 HTTP 模式不信任客户端转发头。
- 边缘 429 返回统一 `rate_limited` JSON + `Retry-After`；API 自身 429 的 body 与 `Retry-After` 原样透传。`/healthz`、`/readyz`、静态资源不受限；SSE 不受连接/带宽限制；上传不做带宽限制。
- 调整阈值或配置后需重启 web 容器并检查 `nginx -t`/容器启动日志；排查时先确认生成配置 `/etc/nginx/edge/{http,api,auth,download,dav,bandwidth-*}.inc` 与受信代理列表。
- 回归：`docker/prod/test-edge-config.sh`、`docker/prod/test-edge-runtime.sh` 与 `scripts/smoke-current-compose.sh source-edge` 均由 CI 执行。

## 5.5 供应链与镜像门禁（F0-D）

- CI `Supply chain gates` 执行 `cargo deny check`；策略在 `deny.toml`，当前 advisory 豁免与依赖升级复核要求见 [供应链与镜像安全门禁](supply-chain.md)。
- CI `Current-source Compose + overlays` 构建当前源码 `cloudfile` 与 `cloudfile-web` 镜像后执行 Trivy `HIGH,CRITICAL` 扫描（仅忽略未修复项），失败阻断并上传 `trivy-image-reports` artifact。
- 修复漏洞优先升级固定基础镜像/系统包，不通过放宽阈值绕过；SBOM/cosign 后置。

## 5.4 TOTP 运维要点（M20，随 v0.5.1 发布）

- `CLOUDFILE_TOTP_ENABLED=false` 可临时停用二次验证并保留用户原有配置，用于密钥事故应急；恢复后原配置继续生效。
- `CLOUDFILE_TOTP_ENCRYPTION_KEY` 必须是 32 字节密钥（base64 或 64 位 hex）；缺失、格式错误或与已有密文不匹配时 API 拒绝启动，需恢复原密钥或临时禁用后重置用户重新绑定。
- 失败登录 challenge 每个最多 5 次错误，随后返回 `429 mfa_challenge_rate_limited` 与 `Retry-After`；启动、日志与审计不记录密钥、验证码和恢复码明文。
- 平台管理员在 `/admin/security` 重置本租户用户 TOTP 必须填写原因并写 `user.totp_reset` 审计；唯一管理员事故使用 `cloudfile admin reset-totp`（服务器 shell，审计标记 `source=break_glass`）。

## 5.6 配置校验与生成（F1，v0.5.13 起）

- 统一配置 schema 位于 `crates/cloudfile/src/config/schema.rs`；API/Worker/DAV/Preview/Migrate/DB check/Admin reset 启动时执行严格校验，非法已声明变量会聚合报错并退出非 0；未知 `CLOUDFILE_*` 默认输出 warning。
- 启动前预检：`cloudfile config check --role api --json`（可用 `worker`/`dav`/`preview-worker`/`migrate`/`db-check`/`admin-reset-totp`/`all`；`--strict` 将 warning 视为错误）。
- 配置文档与模板生成：`cloudfile config schema`、`cloudfile config docs --output docs/configuration.md`、`cloudfile config example --profile dev|prod|test`；CI 检查 `docs/configuration.md`、根 `.env.example`、`deploy/compose/.env.example` 漂移。
- 变量表、默认值/范围/角色、生产/开发/测试差异矩阵与兼容性说明见 [配置参考](configuration.md) 与 [F1 验收](f1-acceptance.md)；新增/修改环境变量必须更新 schema 并重新生成模板，禁止在业务代码直接读取 `CLOUDFILE_*`。

## 6. 已知边界

- `v0.6.0` 起使用单一 `node` 表与 `0018`–`0020` 迁移；升级前停止旧栈并备份，升级后执行 `cloudfile db check`；多态 API 路径与 `nodeType` 字段已清理为 `nodeId` + `kind`，同步游标为 v2（旧 v1 返回 410 reset）；
- `v0.4.0` 限流为单进程内存实现；`v0.5.1` 起 M18 Redis 共享限流已发布，多实例部署需要共享 Redis 或边缘限流；`v0.5.2` 起 M19 Nginx 边缘分类限速可用但默认关闭；`v0.5.9` 起 F0 迁移/不变量/备份恢复/供应链门禁生效；`v0.5.13` 起 F1 统一配置 schema/严格校验/生成模板生效；`v0.6.0` 起 F2 统一 node 模型/破坏性 API 清理/sync v2 生效。Redis 只用于限流，不承载 SSE 或缓存。
- 指标抓取快照查询为轻量聚合；超大规模下建议引入 Prometheus 抓取间隔调优或持久化指标。
- `preview_pack` 目前为顺序拼接 + 范围读取，尚未实现 pack 内压缩或索引头；按指标与预览访问模式继续演进。
- 不引入 OTel/OTLP、Grafana、Prometheus 告警模板等复杂观测性（M17 已取消）；当前以结构化日志、请求/任务 ID 与轻量 Prometheus 指标为最终运维基线。Playwright E2E 按决定暂缓。


## 5.7 F3 运维要点（v0.7.0）

- 新增 `db check` 检查：`node_tag_space_mismatch`、`orphan_node_comment`（错误级）与 `expired_node_grant`（警告级）；过期 grant 保留行但不参与权限判定，可观察后清理。
- 标签/收藏/评论/搜索索引为新迁移 `0021`–`0025`；升级后运行 `cloudfile db check` 与冒烟。回收站恢复会恢复标签/收藏/评论可见性，purge 会级联删除赋值/收藏/评论；文件请求、分享与同步逻辑不变。
- 审计可检索 `tag.created/updated/deleted`、`node.tags_updated`、`favorite.added/removed`、`comment.created/updated/deleted`；评论硬删除后正文不保留，仅审计元数据保留 `comment.deleted`。
- 评论/收藏/标签不写入 `sync_change`，故障排查/一致性核对应通过领域 API 与 `db check`。
