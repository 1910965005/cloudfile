# 架构总览

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


本页是 cloudfile 架构的 Wiki 入口，面向新开发者、评审人员与运维人员，用较短篇幅说明**系统边界、进程拓扑、核心数据流、关键不变量与文档阅读路线**。具体细节以 [架构设计](../architecture.md) 与专项设计文档为准；字段级接口以 [OpenAPI](../../openapi/openapi.json) 与 [API 契约与接口规范](../api-contract.md) 为准。

> 当前基线：`v0.10.1`（P0-1 上传/外部 I/O 事务边界修复与安全/一致性修复，迁移 `0028`；见 [P0-1 验收](../p0-1-acceptance.md)）。历史 `v0.10.0` 方向 1 基础批次（共享 Rust 客户端内核、CLI 内核/外壳拆分与同步状态 v2、Web PlatformProvider；见 [v0.10.0 验收](../v0.10-acceptance.md)），更早能力包含 v0.4 基线、F2 统一 node 模型（单一 node 表、权限/回收站/引用统一、`/api/v1` `kind`+`nodeId`、sync v2）、F1 配置 schema、F0 数据安全网、M18/M19/M20、F3/F4/v0.9.0 增强；未创建 `v0.5.0` tag。M21-M23 仍冻结；M17 已取消。状态与验证结论统一见 [STATUS.md](../STATUS.md)，记录见 [PROGRESS.md](../../PROGRESS.md)，不在本页维护 CI 摘要。

## 1. 设计原则

1. **API 优先、契约驱动**：Web SPA、CLI、WebDAV 网关与未来客户端共用公开 API/领域逻辑；OpenAPI 由 Rust DTO/utoipa 生成并提交，Web 类型由契约生成。
2. **PostgreSQL 是唯一控制面真相源**：身份、空间、权限、元数据、配额、审计、同步日志、任务、版本、回收站、分享、文件请求、Webhook 均在 PostgreSQL；对象存储只保存不可变字节。
3. **逻辑文件与物理对象分离**：`file` 指向当前 `blob`；版本/复制/分享固定版本通过引用关系管理；对象 key 为 `blobs/{blob_id}` 等不可变形式。
4. **模块化单体 + 隔离 Worker + 独立协议网关**：API 保持短请求；长复制、清理、外部 Webhook 投递、媒体解码与 WebDAV 协议处理在独立队列/进程中执行，共享领域库与数据库/对象存储。
5. **事务内一致性**：业务写路径在同一事务中完成状态变更、配额、同步变更（`sync_change` + `pg_notify`）、审计与任务入队。
6. **可恢复与可审计**：删除进入回收站保留配额与对象；永久删除/版本清理/恢复/分享访问/授权变更等均写审计；失败/取消不留下可见半成品或配额泄漏。
7. **安全默认收敛**：Token/分享 Token/访问会话只存哈希；分享密码 Argon2id；公开页面不读取登录 Cookie；能力 Token 无效/撤销/次数耗尽统一 404；未实现能力不造假。

## 2. 进程与部署拓扑

```text
浏览器 / CLI / 桌面端 / WebDAV 客户端
        │  HTTPS（生产同源反代）
        ▼
外部 TLS 反向代理（Caddy/Nginx/云 LB）
  ├── /api、/healthz、/readyz → api（Rust/Axum）
  ├── /dav/                   → cloudfile-dav（独立 WebDAV 网关）
  └── 其他                    → web（生产 Nginx 静态 SPA；开发 Vite）

api
  ├── PostgreSQL 18（状态/任务/同步/配额/审计）
  ├── S3 兼容对象存储（RustFS/S3：blob、预览单对象/pack）
  ├── cleanup 队列 ← worker（上传/文件清理、回收站批量、版本清理、sweep、任务归档、WebDAV 锁清理）
  ├── copy 队列    ← worker-copy（copy.tree 文件夹异步复制）
  ├── scan 队列    ← worker-scan（webhook.deliver 重试/死信）
  └── preview 队列 ← preview-worker（图片预览生成/pack 封口/清理）

开发环境：compose.yaml（app profile：postgres/rustfs/dex/api/worker/preview-worker/worker-copy/worker-scan/dav/web-dev）
生产环境：deploy/compose/ Compose 组（GHCR 镜像；基础模板仅内部网络；compose.http.yaml 默认 HTTP 80；compose.caddy.yaml Caddy HTTPS 80/443 并只信任独立子网；compose.build.yaml 源码构建；可选 compose.redis.yaml / compose.external-db.yaml / compose.external-s3.yaml）
客户端：Web SPA、独立 cloudfile-cli（cloudfile cli 自动发现并转交）、WebDAV 客户端；CLI 只走公开 REST API + Token，不访问数据库/对象存储 SDK
```

队列隔离避免长复制、外部 Webhook、清理与媒体解码互相阻塞；所有 Worker 通过租约、幂等键、重试/死信与优雅停机运行。

## 3. 代码与模块地图

| 路径/模块 | 职责 | 关键文档 |
| --- | --- | --- |
| `crates/cloudfile/src/http/` | Axum 路由、DTO、认证/scope、错误映射、OpenAPI 注解 | [API 契约](../api-contract.md) |
| `crates/cloudfile/src/metadata.rs` | 目录/文件元数据、权限、移动/路径解析、节点授权 | [架构 §3-6](../architecture.md) |
| `upload.rs` / `download.rs` / `preview.rs` | 上传状态机与配额、下载/Range/预签名、预览元数据 | [架构 §6-7](../architecture.md) |
| `copy.rs` / `copy_job.rs` | 文件复制、文件夹异步复制 job | [异步复制与清理架构](../async-copy-cleanup-architecture.md) |
| `trash.rs` / `trash_batch.rs` | 回收站软删除/恢复/永久删除、批量与过期清理 | [异步复制与清理架构](../async-copy-cleanup-architecture.md) |
| `version.rs` | 文件版本、恢复、删除、配额与清理、固定版本保护 | [文件版本架构](../file-versions-architecture.md) |
| `share.rs` | 公开分享、密码解锁/访问会话、次数、固定版本、manifest、共享/授权查询 | [共享与 WebDAV 架构](../sharing-webdav-architecture.md) |
| `spaces.rs` | 租户/团队/空间、角色、目录查找、空间成员列表 | [架构 §5](../architecture.md) |
| `file_request.rs` / `search.rs` / `activity.rs` / `webhook.rs` | 文件请求、搜索、活动时间线、Webhook 投递 | [API 契约 §6-7](../api-contract.md) |
| `sync.rs` / `task.rs` / `worker.rs` / `quota.rs` / `metrics.rs` / `rate_limit.rs` | 同步日志、任务队列、生命周期 Worker、配额、指标、限流 | [同步协议](../sync-protocol.md)、[运维手册](../operations.md) |
| `crates/cloudfile-storage/` | S3 适配、流式传输、预签名、校验、RustFS 兼容 | [RustFS 兼容性](../rustfs-compatibility.md) |
| `crates/cloudfile-preview/` | 独立预览 Worker（图片解码/缩放、EXIF、pack 封口/GC） | [架构 §7](../architecture.md) |
| `crates/cloudfile-dav/` | 独立 WebDAV 网关（Token、锁、流式、版本/回收站） | [共享与 WebDAV 架构 §6](../sharing-webdav-architecture.md) |
| `crates/cloudfile-cli/` | 独立官方 CLI `cloudfile-cli`：配置/profile/临时 Token、API 客户端、传输引擎（proxy/direct/分片并发/CRC64NVME/续传）、本地同步引擎（pull/push/status/watch）、集成测试 | [cloudfile-cli 架构](../cli-architecture.md) |
| `web/` | React SPA + `@cloudfile/upload-core` + Vitest | [Web 界面指南](../web-ui-guide.md) |
| `crates/cloudfile/migrations/0001..0017` | 数据库迁移（只追加；0014 设备授权、0015 搜索索引、0016/0017 M20 TOTP 与加固） | [项目规划 §2.3](../project-planning.md) |

## 4. 核心数据流

### 4.1 认证与授权
- 浏览器：本地管理员登录或 OIDC Authorization Code + PKCE（后端换 token）→ HttpOnly `SameSite=Lax` Cookie；敏感接口（API Token 管理/应急模式）只接受会话。
- 机器/协议：API Token（`spaces:read`/`spaces:write`，仅存哈希）通过 `Authorization: Bearer`；WebDAV 使用 Basic/Bearer Token，拒绝 Cookie。
- 授权：空间角色 `viewer < editor < admin < owner` + 节点授权（user/team，继承取最大）；授权根作为共享边界，路径/面包屑不暴露无权祖先；越权/跨租户统一 404/403。

### 4.2 上传与下载
- 统一上传会话状态机（`created → uploading → verifying → completed/failed/aborted/expired`）；空间配额在创建时预占、提交时结算、失败/过期释放；支持单次/分片、中转/直传、`ListParts` 续传、上传新版本（`targetFileId`）。
- 提交事务内切换 `file` 当前指针/版本、写同步事件、审计、预览任务；对象存储网络 I/O 不在长事务/行锁内。
- 下载通过票证（代理/预签名回退）或内容流（Range 206/416、ETag、`Content-Disposition`），流式读取不整读内存。

### 4.3 异步复制、回收站与版本
- 文件夹复制：`POST /folders/{id}/copy` → 202 + `copy_job` → `copy` 队列 Worker；staging 隐藏根完成时原子改名；配额预占/逐文件结算/失败或取消释放；目标冲突支持 `fail`/`rename`。
- 回收站：删除为软删除（保留配额/blob/版本直到永久删除）；批量 purge/restore/清空返回 batch，逐项结果可查询；过期 sweep 只发现并入队；永久删除文件夹前终止/解绑引用该文件夹的活跃上传会话，避免 `upload_session_parent_same_space` 外键 RESTRICT 阻断。
- 版本：所有保留版本计入配额；恢复旧版本生成新版本；当前版本不可删；被活跃公开分享固定的版本禁止手工删除/自动清理；Worker 按数量/天数策略清理并释放配额。

### 4.4 公开分享安全（M11）
- `share_link` 仅存 token 哈希、密码 Argon2id 哈希、次数上限/计数、固定版本外键；创建响应一次性返回明文 token。
- 访问顺序：有效能力 token → 节点活跃且未删除/在回收站 → 如有密码校验访问会话 → 校验次数上限 → 返回。密码解锁 `POST /public/shares/{token}/unlock` 创建 30 分钟（`CLOUDFILE_SHARE_ACCESS_MINUTES`）访问会话（仅存哈希；按分享区分 HttpOnly Cookie `cf_share_<prefix>` 或 `X-Share-Access`）；密码错误 401 `invalid_share_password`，次数耗尽/失效统一 404。
- 元数据读取原子消耗访问次数；文件/归档/子项下载开始原子消耗下载次数；固定版本按版本 blob/大小/类型返回；manifest 仅递归读取元数据。
- `/s/{token}` 独立只读页不读登录 Cookie；`/s/{token}/download` 经边缘代理到 API；公开响应 `private, no-store`/`nosniff`，禁止索引/Referer；公开解锁/下载受分类限流。

### 4.5 内部共享与成员（M11）
- 目录查找 `GET /api/v1/directory/users|teams`（同租户活跃用户/当前用户所属团队；用户 email 可空）；`GET /api/v1/spaces/{space_id}/members`（成员可见）。
- 写操作复用领域函数：节点授权 `PUT/DELETE /api/v1/grants/...`（空间 admin+）、空间成员 `PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}`（owner/admin，至少保留一名 owner）；均写审计并发送 `access_changed`。

### 4.6 同步、活动与 Webhook
- 所有节点写操作同事务追加 `sync_change`（空间单调 seq）并 `pg_notify`；客户端通过 `/sync/snapshot` + `/changes?cursor=` 拉取，SSE `/sync/events` 仅作唤醒提示；compaction 换代后旧游标 410 重同步。
- `audit::record` 写 `audit_log`；活动 API 按可访问空间过滤；平台管理员可按事件模式订阅 Webhook，`audit` 同事务写 `webhook_delivery` 并入队 `webhook.deliver`（`scan` 队列，HMAC-SHA256 签名，最多 5 次重试/死信）。

## 5. 数据模型速览

| 领域 | 关键表/对象 | 不变量 |
| --- | --- | --- |
| 身份/空间 | `tenant`, `app_user`, `team`, `team_member`, `space`, `space_member`, `api_token`, `local_credential`, `user_session`, `emergency_mode` | 同租户约束；至少保留一个团队/空间 owner；Token/会话仅存哈希 |
| 节点/权限 | `folder`, `file`, `blob`, `node_grant`, `audit_log` | 活跃节点名称唯一；`blob` 不可变；授权跨租户隔离；写操作审计 |
| 配额/上传 | `space_quota`, `upload_session`, `quota_ledger` | `used_bytes/reserved_bytes` 非负；配额预占/结算/释放可对账 |
| 版本 | `file_version`, `upload_version_target` | 文件内 `version_no` 唯一；`file` 当前指针；保留版本计配额 |
| 回收站/复制 | `trash_batch`, `trash_batch_item`, `copy_job`, `folder.staging_job_id` | staging 目录对普通列表/路径解析隐藏；batch 逐项结果 |
| 分享 | `share_link`, `share_access_session` | token/密码/访问会话哈希；次数原子校验；固定版本引用 |
| 请求/集成 | `file_request`, `file_request_upload`, `webhook`, `webhook_delivery` | Token 哈希；公开上传复用上传状态机/配额；投递重试/死信 |
| 同步/预览/DAV | `space_sync_state`, `sync_change`, `preview_asset`, `preview_pack`, `dav_lock` | 同步 seq 单调；预览按源 blob 派生；DAV 锁过期可清理 |

迁移 `0001..0016` 只追加不修改历史；`0016_totp_2fa.sql` 属于未验收的 v0.5 部分实现；详见 [项目详细规划 §2.3](../project-planning.md) 与各迁移文件。

## 6. 安全与运维边界

- **秘密**：密码/分享密码用 Argon2id；API Token、分享 Token、访问会话、WebDAV 锁 Token 仅存哈希；secret/明文只在创建响应返回一次；日志/URL 不记录 token/密码/密钥。
- **公开面**：`/s/*`、`/r/*` 与 `/api/v1/public/*` 独立限流；不携带登录身份；`/metrics` 仅内网；生产强制 HTTPS + Cookie Secure。
- **可观测**：所有响应带 `x-request-id`；结构化日志带 request/task id；`/metrics` 提供 HTTP/限流/配额/任务/上传/预览/同步/copy/trash gauge；Worker 死信可在管理员运维摘要与指标查看。
- **部署**：生产 Compose 默认仅绑定本地 Web 端口，由外部 TLS 反代暴露；PostgreSQL/RustFS 管理面不公网；备份/恢复流程见 [部署指南](../deployment.md) 与 [运维 Runbook](Operations-Runbook.md)。

## 7. 接口契约与契约流程

- 统一约定（认证、错误码、分页、202 异步 job/batch、能力 Token、Webhook、SSE）见 [API 契约与接口规范](../api-contract.md)。
- OpenAPI 路径覆盖：当前 `openapi/openapi.json` 生成 103 个路径（含 M18/M20 已发布能力）；`/metrics` 与 `/api/v1/openapi.json`（运维/契约端点）不在 schema 中。状态见 [STATUS.md](../STATUS.md)。
- 修改流程：Rust DTO/utoipa → 生成 `openapi/openapi.json` → `pnpm generate:api` → 提交 `schema.d.ts`；CI 执行契约漂移检查、Web 测试/构建、全量 Rust 测试与 RustFS 兼容套件。
- 兼容性：优先新增可选字段/新端点；行为变更写入 [发布说明](Release-Notes.md) 与 [决策记录](../decisions.md)。

## 8. 文档阅读路线

| 目的 | 推荐顺序 |
| --- | --- |
| 第一次接触项目 | [项目说明](../PROJECT.md) → [快速开始](Getting-Started.md) → [架构总览](Architecture-Overview.md) → [用户手册](User-Guide.md) |
| 开发后端/API | [设计与工程标准](../design-standards.md) → [架构设计](../architecture.md) → [API 契约](../api-contract.md) → [开发指南](Development-Guide.md) → [专项设计](../sharing-webdav-architecture.md) |
| 开发/修改 Web | [Web 界面指南](../web-ui-guide.md) → [开发指南](Development-Guide.md) → [API 指南](API-Guide.md) → 组件测试 |
| 部署与运维 | [部署指南](Deployment-Guide.md) → [运维 Runbook](Operations-Runbook.md) → [管理员手册](Admin-Guide.md) → [故障排查](Troubleshooting-FAQ.md) |
| 评审架构决策 | [架构设计](../architecture.md) → [决策记录](../decisions.md) → [设计与工程标准](../design-standards.md) → [路线图](../roadmap.md) |

## 9. 架构演进与文档维护

- 策略性架构变化需更新 [架构设计](../architecture.md)、[决策记录](../decisions.md)、[设计与工程标准](../design-standards.md) 与本页/相关 Wiki 页面，并按约定创建 `arch-vX.Y` 标签。
- 功能实现后同步更新 OpenAPI、API 契约、迁移说明、测试/CI 记录、运维/部署文档与 [发布说明](Release-Notes.md)；明确区分“已实现/规划中/待实施”，不得把规划能力描述为已上线。
- 根目录与 `docs/` 不保留 `README.md`；项目说明维护在 [docs/PROJECT.md](../PROJECT.md)。


## F3（v0.7.0）模块补充

新增 `authz`（统一权限/deny/过期解释与可见节点 CTE）、`tags`（空间字典+个人标签+node_tag）、`favorites`、`comments` 模块，并重构 `http::search` 为名称/标签/评论统一搜索与批量聚合；`http::metadata` 支持 `include=tags,favorite,commentCount`。标签/收藏/评论与搜索索引通过 append-only 迁移 `0021`–`0025` 引入；公共同步流不承载标签/收藏/评论。不做文件内容/OCR 全文检索。

## v0.12 大 A+B 架构演进规划（规划中，未实现）

> 状态：**规划中（AB-0 文档已确认，AB-1–AB-5 待实施，尚未上线）**。详见 [v0.12 大 A+B 规划](../v0.12-preview-web-closure-plan.md)。

- **零迁移、零重媒体依赖**：保持 `0001`–`0028` 数据库迁移不变；A2（后端 `ffmpeg`/`poppler` 缩略图）延后，维持轻量 `cloudfile` 主镜像。
- **后端增量边界**：下载与公开分享单文件端点增加严格白名单 `?disposition=inline`（`nosniff` + PDF/文本 `CSP: sandbox`；HTML/SVG 等永远强制 `attachment`）与公开单字节 `Range` 206（中段不计次）；新增只读 `GET /api/v1/admin/audit` 与导出端点解耦。
- **前端预览与闭环**：统一 `PreviewDialog` 支持音视频/PDF/Markdown/文本/代码（源码模式防 XSS + 1 MiB Range 上限）；补齐 `/shares?tab=requests`、`QrCodeDialog`（复用 `qrcode.react`）、`/admin/webhooks`、`/admin/audit`；`FilesPage` 对 `>100` 条目录启用 `@tanstack/react-virtual` 虚拟滚动，`upload-core` 引入 `IndexedDbUploadSessionStore`（三级降级与 24h 清理）。
