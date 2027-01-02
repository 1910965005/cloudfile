# cloudfile API 契约与接口规范（v0.9）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 当前有效接口契约规范；`v0.7.0` F3 已对齐：统一权限/批量授权、空间+个人标签、个人收藏、扁平评论、统一搜索与 `include` 聚合；`v0.6.0` F2 破坏性变更见第 13 节 |
| 日期 | 2026-12-29 |
| 架构版本 | v0.9 |
| 规范来源 | Rust 路由/DTO + utoipa 生成的 [`openapi/openapi.json`](../openapi/openapi.json)；Web 类型由契约生成的 `web/src/api/schema.d.ts` |
| 关联文档 | [架构设计](architecture.md)、[决策记录](decisions.md)、[设计与工程标准](design-standards.md)、[共享与 WebDAV 架构](sharing-webdav-architecture.md)、[API 指南（Wiki）](wiki/API-Guide.md) |

本文档定义跨模块统一的接口约定、错误码与端点目录。字段级定义、请求/响应 schema 与示例以提交的 OpenAPI 3.1 文档为准；若本文档与 OpenAPI 不一致，应视为契约漂移并修正。当前已发布的 `v0.4.0` 契约与实现一致；当前 `main` 上 v0.5 部分实现存在已知漂移（特别是 TOTP 登录联合响应与 capability 字段），已在第 12 节标注，未修正前不得验收或发布。官方命令行客户端 `cloudfile-cli` 与本地同步引擎对这些接口的使用/退出码/状态格式见 [cloudfile-cli 架构与接口规范](cli-architecture.md) 与 [CLI 指南](wiki/CLI-Guide.md)。

## 1. 基础约定

- Base URL：开发 `http://127.0.0.1:8080`，生产同源 `https://<domain>`；JSON API 前缀 `/api/v1`，公开能力 API 前缀 `/api/v1/public/...`。
- 运行时契约：`GET /api/v1/openapi.json`；健康检查 `/healthz`、`/readyz`；指标 `/metrics`（仅内网）。
- JSON 使用 camelCase；时间使用 RFC 3339 UTC；ID 使用 UUIDv7。请求与响应不包含明文密码、token 或存储密钥（创建接口一次性返回的 token/secret 除外）。
- 响应头包含 `x-request-id`，用于日志与审计定位；流式/下载响应不整对象缓冲。

## 2. 认证、授权与 scope

| 调用方 | 凭据 | 适用接口 |
| --- | --- | --- |
| 浏览器会话 | HttpOnly `SameSite=Lax` Cookie（本地登录/OIDC） | Web SPA；API Token 管理、应急模式等敏感接口只接受会话 |
| API Token | `Authorization: Bearer <token>` | CLI、脚本、WebDAV；按 scope 校验 |
| 公开能力 Token | URL 路径中的 `token`（`cfsh_...` 分享 / `cfr_...` 文件请求） | `/api/v1/public/shares/{token}/...`、`/api/v1/public/file-requests/{token}/...` |
| 分享密码访问会话（M11） | 解锁后 HttpOnly Cookie `cf_share_access` 或 `X-Share-Access: <accessToken>` | 需要密码的公开分享接口；仅访问对应分享 |

授权规则：

- 空间角色：`viewer < editor < admin < owner`；节点授权只允许 `viewer/editor/admin`，沿文件夹子树继承取最大值；显式 `deny` 覆盖普通 allow 与空间 admin/editor/viewer（空间 owner 与平台管理员保留管理能力）；`expiresAt <= now()` 的 grant 保留但不参与判定。
- 节点/空间写接口需要 `spaces:write`（若使用 API Token），读接口需要 `spaces:read`；缺少 scope 返回 `403 insufficient_scope`。
- 平台管理接口路径为 `/api/v1/admin/...`，校验 `is_platform_admin` 并写审计。
- 跨租户或无权资源统一返回 `404 not_found`（不暴露存在性）；明确权限不足可返回 `403 forbidden`。
- 能力 Token 的无效/过期/撤销/节点删除/回收站/次数耗尽统一表现为 `404 not_found`（匿名访问不区分原因）。密码错误在解锁接口返回 `401 invalid_share_password`。

### 2.1 CLI 设备授权（Device Authorization Grant，RFC 8628）

用于 `cloudfile-cli login`，只实现 Device Flow；所有响应字段为 camelCase：

- `POST /api/v1/auth/device/authorize`（公开，限流）
  - 请求：`{ "clientName": "cloudfile-cli (host)", "scopes": ["spaces:read", "spaces:write"] }`；`clientName` 1-128 字符，`scopes` 省略时默认 `spaces:read` + `spaces:write`，只允许这两个已知 scope。
  - 响应 `200`：`{ "deviceCode", "userCode", "verificationUri", "verificationUriComplete", "expiresIn": 600, "interval": 5 }`。
  - `verificationUri` 基于 `CLOUDFILE_WEB_BASE_URL` 生成 `/device` 页面；`verificationUriComplete` 带 `user_code`。
  - `deviceCode` 与 `userCode` 均只存 SHA-256 哈希；user code 使用 `ABCD-EFGH` 易读字符集；有效期 10 分钟。
- `GET /api/v1/auth/device?user_code=ABCD-EFGH`（浏览器 session，`require_browser_session`）
  - 响应 `200`：`{ "userCode", "clientName", "scopes", "status": "pending|approved|denied|expired|consumed", "expiresAt", "decidedAt" }`；不存在/已清理返回 `404 device_request_not_found`。
- `POST /api/v1/auth/device/approve`（浏览器 session + Origin 校验）
  - 请求：`{ "userCode": "ABCD-EFGH" }`；仅 pending 且未过期可批准，绑定当前登录用户；响应 `{ "status": "approved" }`；已过期返回 `400 expired_token`，已决策返回 `409 conflict`。
- `POST /api/v1/auth/device/deny`（浏览器 session + Origin 校验）
  - 请求：`{ "userCode": "ABCD-EFGH" }`；响应 `{ "status": "denied" }`。
- `POST /api/v1/auth/device/token`（公开，限流）
  - 请求：`{ "deviceCode": "..." }`。
  - 成功 `200`：`{ "token", "tokenType": "Bearer", "expiresAt", "scopes", "tokenPrefix", "name" }`；token 明文只返回一次，服务端只存哈希；默认有效期 30 天。
  - 未完成/异常返回 `400`，错误 code：`authorization_pending`、`slow_down`、`access_denied`、`expired_token`、`invalid_grant`。批准后单次消费（`consumed`），重复 poll 返回 `invalid_grant`。
  - 签发调用 `identity::create_api_token` 同一事务逻辑，写审计 `api_token.created`；approve/deny 写 `device.authorized` / `device.denied`。
- `/api/v1/auth/me` 对 API Token 认证追加可选字段：`apiScopes`（string[] | null）与 `apiTokenExpiresAt`（RFC3339 | null），供 CLI `doctor`/过期提醒使用，不返回 token 明文或哈希。

### 2.2 活跃会话管理（D1）

- `GET /api/v1/auth/sessions`（浏览器 session，`require_browser_session`）：返回当前用户未撤销/未过期会话数组：`{id, authMethod, createdAt, lastSeenAt, expiresAt, current}`；`current` 标记当前会话。
- `DELETE /api/v1/auth/sessions/{session_id}`（浏览器 session）：撤销当前用户名下指定会话，返回 `204`；不存在/不属于本人返回 `404`。
- `POST /api/v1/auth/sessions/revoke-others`（浏览器 session）：撤销除当前会话外的全部有效会话，返回 `{revokedCount}`；不撤销当前会话。
- 会话管理仅作用于 `user_session`，不删除 API Token；当前会话撤销后由前端继续调用 logout/清理 Cookie 或重新登录。

### 2.3 审计导出（D2）

- `GET /api/v1/admin/audit/export`（平台管理员，`require_platform_admin`）
  - Query：`format=json|csv`（默认 json）、`from`/`to`（RFC3339，可选）、`action`（精确 action，可选）、`limit`（默认 1000，最大 20000）。
  - JSON：`{exportedAt, count, events:[ActivityEventDto...]}`；CSV：`Content-Type: text/csv; charset=utf-8`，首行表头 `id,createdAt,action,actorUserId,actorName,targetType,targetId,metadata`，字段按 RFC 4180 转义。
  - 导出范围为当前租户 `audit_log`（排除 `webhook.created`/`webhook.deleted` 的现有活动过滤规则），按时间倒序；导出请求本身写 `audit.exported` 审计（不含过滤条件中的敏感值）。CSV 对以 `=`、`+`、`-`、`@` 等开头的单元格前置 `'` 以中和公式注入。
- 认证补充：新增迁移 `0015_search_trgm.sql`（`pg_trgm` 扩展 + `lower(name)` GIN 索引）不改变搜索 API 契约，仅优化现有 `GET /api/v1/search` 名称模糊查询。

## 3. 错误模型与状态码

```json
{ "error": { "code": "invalid_request", "message": "human-readable detail" } }
```

| HTTP | 稳定 code（示例） | 语义 |
| --- | --- | --- |
| 400 | `invalid_request`, `invalid_cursor` | 参数/格式错误、游标非法 |
| 408 | `request_timeout` | 上传请求体 idle/总时长超时（可重试状态） |
| 401 | `unauthenticated`, `invalid_credentials`, `invalid_share_password` | 未认证或密码错误 |
| 403 | `forbidden`, `insufficient_scope` | 权限或 scope 不足 |
| 404 | `not_found`, `preview_not_ready`, `preview_unavailable` | 不存在、隐藏越权、未就绪 |
| 409 | `conflict`, `quota_exceeded`, `upload_in_progress`, `upload_state_conflict` | 名称冲突、状态冲突、配额不足、同一上传会话并发写/提交或状态不允许 |
| 410 | `sync_reset_required` | 同步游标过期/换代，需重新快照 |
| 413 | `invalid_request`（消息说明上限） | 超出大小/归档上限、超限时也使用 507/413 按端点定义 |
| 416 | `invalid_request` | Range 不满足 |
| 429 | `rate_limited` | 限流，带 `Retry-After` |
| 503 | `server_busy`, `service_unavailable` | 并发槽耗尽/依赖不可用 |

- 不向客户端泄露堆栈、SQL 或内部配置；内部错误统一 `internal_error` 并记录请求 ID。
- 新端点必须声明成功与主要错误响应（`ErrorResponse`）并注册 OpenAPI。

## 4. 分页、筛选与排序

- 同步变更流：仅 opaque 游标 `v2:<generation>:<seq>`；旧 `v1` 游标返回 `410 sync_reset_required`，禁止 offset；返回 `hasMore`；过期/换代 `410 sync_reset_required`。
- 共享列表、管理列表、搜索、活动：使用 `limit` + `offset`，其中 `limit` 必须有默认值与最大值（1–200，默认 50；搜索/活动按端点定义）；排序稳定（时间倒序 + ID/名称兜底）。
- 搜索筛选：`q`（必填）、`spaceId`、`kind=file|folder`、`ownerId`、`updatedAfter/Before`、`minSize/maxSize`、`scope=all|name|tag|comment|favorite`、`tagIds`（全部匹配）、`favorite`、`hasComments`；统一搜索调用者可见节点（含继承 `node_grant`，排除 deny/过期/staging/回收站）的名称、可见空间/个人标签与评论正文；只检索元数据/标签/评论，不做文件内容全文检索。
- 回收站批量：单批最多 200 条，逐项返回结果，不静默吞掉失败项。

## 5. 异步 job / batch 契约（M9）

- 创建型长任务返回 `202 Accepted`，响应包含持久化 `id/status`；状态机：`pending -> running -> succeeded | failed | cancelled | partial | cleaning`（具体枚举按资源 DTO）。
- 查询端点返回进度计数、错误信息与逐项结果（若适用）；取消为尽力而为，在批次边界清理已创建节点/对象/配额。
- 失败/取消不得留下可见半成品：文件夹复制使用 `staging_job_id` 隐藏根，完成时原子改名，失败/取消清理 staging 与配额预留。
- 回调/客户端应通过查询端点或 SSE 同步通知获知进展，不依赖长连接等待。

| 资源 | 创建 | 查询 | 取消 |
| --- | --- | --- | --- |
| 文件夹复制 | `POST /api/v1/folders/{folder_id}/copy` → 202 | `GET /api/v1/copy-jobs/{job_id}` | `POST /api/v1/copy-jobs/{job_id}/cancel` |
| 回收站批量 | `POST /api/v1/trash/purge` / `restore`、`DELETE /api/v1/trash` → 202 | `GET /api/v1/trash/batches/{batch_id}` | 随批次边界取消/清空 |

## 6. 能力 Token 与公开接口

### 6.1 公开分享（M6 首期 + M11 增强）

- 创建：`POST /api/v1/nodes/{node_id}/share-links`（需 editor+），请求可含 `expiresAt`、`password`、`maxDownloads`、`maxViews`、`pinnedVersionId`（仅文件分享）；响应一次性返回明文 `token` 与 `link`。
- 列表/撤销：`GET /api/v1/nodes/{node_id}/share-links`、`DELETE /api/v1/share-links/{link_id}`、`GET /api/v1/shares/public-links`。
- 公开读取：`GET /api/v1/public/shares/{token}`（元数据，计入访问次数）、`GET .../entries?parentId=`、`GET .../content`、`GET .../entries/{file_id}/content`、`GET .../download?entry=&path=&format=zip|tar.gz`、`HEAD .../download`、`GET .../manifest?format=json|aria2`。
- 密码解锁（M11）：`POST /api/v1/public/shares/{token}/unlock { password }` → `{ accessToken, expiresAt }` 并设置 HttpOnly Cookie；解锁会话保存在 `share_access_session`（仅存哈希、短时有效、随链接撤销/密码变更清除）。
- 计数限制：`maxViews` 在元数据访问时校验/递增；`maxDownloads` 在文件内容、下载票证/归档请求开始时校验/递增；达到上限后统一 `404 not_found`。
- 固定版本：`pinnedVersionId` 必须属于文件分享节点；版本被活跃分享固定时禁止删除/自动清理（`409 conflict`），固定版本内容按该版本 blob/大小/类型返回。
- 安全：token 仅存 SHA-256 哈希与前缀；公开响应 `Cache-Control: no-store`、`nosniff`、禁止索引/Referer；下载/解锁均受分类限流。

### 6.2 文件请求（M10 首期）

- 管理：`POST/GET /api/v1/spaces/{space_id}/file-requests`、`GET/DELETE /api/v1/file-requests/{request_id}`（editor+）。
- 公开：`GET /api/v1/public/file-requests/{token}`、`POST .../uploads`、`PUT .../uploads/{upload_id}/content`；页面 `/r/{token}`，只能提交不能浏览，受数量/大小/类型/配额限制。

## 7. 同步、活动与 Webhook

- 同步：`GET /api/v1/spaces/{space_id}/sync/snapshot`、`GET /api/v1/spaces/{space_id}/changes?cursor=&limit=`、`GET /api/v1/sync/events`（SSE 提示仅含 `spaceId/seq/access_changed`，不含节点内容）。
- 活动：`GET /api/v1/activity?limit=&offset=&action=&spaceId=`，基于 `audit_log`，按可访问空间/平台管理员过滤；管理类敏感事件不向普通用户透出。
- Webhook（平台管理员）：`GET/POST /api/v1/webhooks`、`DELETE /api/v1/webhooks/{webhook_id}`、`GET /api/v1/webhooks/{webhook_id}/deliveries`；事件匹配 `*`/精确 action/`类别.*`；投递头 `X-Cloudfile-Signature: sha256=<HMAC-SHA256(secret, raw_body)>`，`scan` 队列最多 5 次重试后死信；secret 仅创建时返回一次。安全：URL 仅允许 http/https、禁止内嵌凭据，默认拒绝回环/私网/CGNAT/链路本地/保留地址与内网主机名（创建与投递双重校验，投递被阻断直接 dead）；仅开发/受信内网可设 `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS=true` 显式放开。

## 8. 内部共享与目录（M6 首期 + M11 增强）

- 共享总览：`GET /api/v1/shares/received|outgoing|public-links`（分页）；`GET /api/v1/nodes/{node_id}/grants`（admin+）。
- 授权写入：`PUT/DELETE /api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}`（空间 admin+；变更写 `access_changed` 与审计）。
- 目录查找（M11）：`GET /api/v1/directory/users?q=&limit=`、`GET /api/v1/directory/teams?q=&limit=`，仅当前租户活跃用户/当前用户所属团队，返回最小字段（ID、显示名、邮箱/团队名；`email` 可为 `null`，如本地管理员无邮箱）；需 `spaces:read`。
- 空间成员（M11）：`GET /api/v1/spaces/{space_id}/members`（成员可见，返回用户 ID/显示名/邮箱/角色/加入时间）；写入复用 `PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}`（owner/admin 权限边界、至少保留一个 owner）。
- `/shares` 页面提供 outgoing 权限调整、节点授权对话框（文件详情创建/调整/移除）与团队空间成员管理；后端始终强制校验。

## 9. 端点目录（实现态，按模块）

> **路由覆盖校验（2026-12-27）**：在 v0.9 基线 90 个路由基础上，v0.4 首批新增 4 个认证/管理端点（`GET /api/v1/auth/sessions`、`DELETE /api/v1/auth/sessions/{session_id}`、`POST /api/v1/auth/sessions/revoke-others`、`GET /api/v1/admin/audit/export`），全部登记在 `openapi/openapi.json` 并由 `crates/cloudfile/tests/api.rs` 契约测试校验；仅 `/metrics` 与 `/api/v1/openapi.json` 两个运维/契约端点不在 OpenAPI schema 中。契约漂移由 GitHub Actions `OpenAPI contract + Web` job 检查；该检查只能证明生成物一致，不能替代行为与安全验收，当前 v0.5 缺口见 [STATUS.md](STATUS.md)。

### 9.1 系统/认证
`GET /healthz`、`GET /readyz`、`GET /api/v1/system/info`、`GET /api/v1/system/capabilities`、
`GET /api/v1/auth/config`、`POST /api/v1/auth/local/login`、`POST /api/v1/auth/logout`、`GET /api/v1/auth/me`、
`GET /api/v1/auth/oidc/{slug}/login`、`GET /api/v1/auth/oidc/{slug}/callback`、
`GET/POST /api/v1/auth/api-tokens`、`DELETE /api/v1/auth/api-tokens/{token_id}`、
`POST /api/v1/auth/device/authorize`、`POST /api/v1/auth/device/token`、`GET /api/v1/auth/device`、`POST /api/v1/auth/device/approve`、`POST /api/v1/auth/device/deny`、
`GET/POST/DELETE /api/v1/admin/emergency-mode`。

### 9.2 空间、团队、目录与授权
`GET /api/v1/spaces`、`GET /api/v1/spaces/{space_id}`、`POST /api/v1/teams`、
`PUT/DELETE /api/v1/teams/{team_id}/members/{user_id}`、`POST /api/v1/teams/{team_id}/spaces`、
`GET /api/v1/spaces/{space_id}/members`（M11）、`PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}`、
`GET /api/v1/directory/users` / `teams`（M11）、
`GET/PUT/DELETE /api/v1/nodes/{node_id}/grants[/{grantee_type}/{grantee_id}]`、`GET /api/v1/shares/received|outgoing|public-links`。

### 9.3 元数据、回收站、版本与复制

- `GET /api/v1/files/{id}` 的 `FileDto` 增加可选 `versionCount`（`file_version` 保留版本计数，由详情端点填充）；其他写入/列表响应的 `versionCount` 省略；`stat --json` 透传该字段。
`GET /api/v1/spaces/{space_id}/entries`、`POST /api/v1/spaces/{space_id}/folders`、`GET /api/v1/spaces/{space_id}/folders/resolve`、`POST /api/v1/spaces/{space_id}/files`、
`GET/PATCH/DELETE /api/v1/folders/{folder_id}`、`GET /api/v1/folders/{folder_id}/entries`、`GET /api/v1/folders/{folder_id}/path`、`POST /api/v1/folders/{folder_id}/move`、`POST /api/v1/folders/{folder_id}/copy`、
`GET/PATCH/DELETE /api/v1/files/{file_id}`、`POST /api/v1/files/{file_id}/move`、`POST /api/v1/files/{file_id}/copy`、
`GET /api/v1/copy-jobs/{job_id}`、`POST /api/v1/copy-jobs/{job_id}/cancel`、
`GET/DELETE /api/v1/trash`、`POST /api/v1/trash/purge`、`POST /api/v1/trash/restore`、`GET /api/v1/trash/batches/{batch_id}`、`POST /api/v1/trash/{node_id}/restore`、`DELETE /api/v1/trash/{node_id}`、
`GET /api/v1/files/{file_id}/versions`、`GET/DELETE /api/v1/files/{file_id}/versions/{version_id}`、`POST .../restore`、`GET .../download`。

### 9.4 上传、下载、预览与同步
`POST /api/v1/spaces/{space_id}/uploads`、`GET/DELETE /api/v1/uploads/{upload_id}`、`PUT .../content`、`POST .../content/presign`、`GET .../parts`、`PUT .../parts/{part_number}`、`POST .../parts/{part_number}/presign`、`POST .../complete`、
`POST /api/v1/files/{file_id}/download`、`GET /api/v1/files/{file_id}/content`、
`GET /api/v1/files/{file_id}/preview/{variant}`、`GET .../preview/{variant}/status`、
`GET /api/v1/spaces/{space_id}/sync/snapshot`、`GET /api/v1/spaces/{space_id}/changes`、`GET /api/v1/sync/events`。

- 上传会话 `UploadSessionDto.status` 支持 `preparing`、`created`、`uploading`、`verifying`、`committing`、`committed`、`failed`、`aborted`、`expired`；`preparing`/`committing` 表示服务端正在事务外执行 S3 创建/完成校验，客户端应视为处理中并可重试/轮询。
- 代理单文件上传与提交使用短事务 CAS/lease：同一 upload ID 并发写入返回 `409 upload_in_progress`；状态不允许返回 `409 upload_state_conflict`；`verifying` 下重复 PUT 幂等返回当前会话且不重写对象；已提交会话重复 complete 幂等返回原文件。
- 传输中断可按策略 A 回到 `created` 并保留配额预留重试；确定性校验/策略错误进入 `failed` 并释放配额；请求体 idle/总时长超限返回 `408 request_timeout`，并发上传流超限返回 `503 server_busy`（带 `Retry-After`）。
- 所有上传/外部 S3 I/O 均在 PostgreSQL 事务/连接/行锁之外执行；最终文件元数据、blob、配额结算、文件请求计数与预览入队在短事务中提交。

### 9.5 发现、文件请求、Webhook 与管理
`GET /api/v1/search`、`GET /api/v1/activity`、`GET/POST /api/v1/webhooks`、`DELETE /api/v1/webhooks/{webhook_id}`、`GET /api/v1/webhooks/{webhook_id}/deliveries`、
`GET/POST /api/v1/spaces/{space_id}/file-requests`、`GET/DELETE /api/v1/file-requests/{request_id}`、公开文件请求 3 个端点（`allowedContentTypes` 显式传入空数组/非法 pattern 返回 400，不静默放宽；并发创建按请求行锁预留 `maxFiles`/`maxTotalBytes`，失败/abort/expire 释放预留，提交与文件元数据/计数原子落库；重复完成幂等）、
公开分享端点（见 6.1）、
`GET /api/v1/admin/ops/summary`、`GET /api/v1/admin/audit/export`（D2 审计导出）、`GET /api/v1/admin/spaces`、`GET/PUT /api/v1/admin/spaces/{space_id}/quota`、`GET /metrics`、`GET /api/v1/openapi.json`。

### 9.6 F3 权限、标签、收藏、评论与统一搜索（v0.7.0）

- 权限：`GET /api/v1/nodes/{node_id}/permissions/effective`；`POST/DELETE /api/v1/grants/bulk`（≤200 项，事务原子；`entries` 内 `nodeId/granteeType/granteeId/permission/effect/expiresAt`）；单节点 grant `PUT` 请求体追加可选 `effect`（`allow|deny`）与 `expiresAt`（RFC3339，未来时间）。
- 标签：`GET/POST /api/v1/spaces/{space_id}/tags`、`GET/POST /api/v1/tags/personal`、`PATCH/DELETE /api/v1/tags/{tag_id}`、`GET/PUT /api/v1/nodes/{node_id}/tags`（`PUT` 体 `{spaceTagIds?, personalTagIds?}` 按组批量替换；viewer+ 读/个人标签，editor+ 建空间标签/分配空间标签，admin/owner 改删空间标签）。
- 收藏：`GET /api/v1/favorites?limit=&offset=`、`PUT/DELETE /api/v1/nodes/{node_id}/favorite`（仅个人收藏；回收站/无权节点隐藏，restore 后恢复，purge 级联）。
- 评论：`GET/POST /api/v1/nodes/{node_id}/comments`（`limit/offset`，创建体 `{body}` 1–4000 纯文本）、`PATCH/DELETE /api/v1/comments/{comment_id}`（仅作者可编辑；作者/空间 admin/owner/平台管理员可硬删除，审计 `comment.deleted`）。
- 统一搜索：`GET /api/v1/search` 保留原参数/字段，响应追加 `tags[]`、`favorite`、`commentCount`、`matchedFields[]`（`name|spaceTag|personalTag|comment`）、可选 `commentSnippet`；排序名称命中优先于标签、标签优先于评论，同级 `updatedAt DESC, nodeId DESC`；评论/收藏/标签不写入公共 `sync_change`。
- 读取聚合：`GET /api/v1/files/{file_id}`、`GET /api/v1/folders/{folder_id}`、`GET /api/v1/folders/{folder_id}/entries`、`GET /api/v1/spaces/{space_id}/entries` 支持 `include=tags,favorite,commentCount`（逗号分隔；省略时字段不序列化），后端按批聚合不逐行查询；评论正文按页加载 `/nodes/{node_id}/comments`。

## 10. 契约变更流程与兼容性

1. 修改 Rust DTO/路由/utoipa 注解 → `cargo run -q -p cloudfile -- openapi --output openapi/openapi.json` → `pnpm generate:api`。
2. 添加/更新 SQLx/Web 测试并检查 `openapi/openapi.json`、`web/src/api/schema.d.ts` 无未提交漂移。
3. 兼容性：优先新增可选字段/新端点；删除/重命名字段、改变状态码或语义需在 [发布说明](wiki/Release-Notes.md) 与 [决策记录](decisions.md) 记录，必要时版本化。
4. 异步/能力 Token/错误码等跨模块约定变更同步更新本文档与 [设计与工程标准](design-standards.md)。

## 11. 质量门禁

- CI 与本地必须通过：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、受影响 Rust 测试、OpenAPI/Web schema 漂移检查、Web `typecheck && test && build`。
- 契约测试检查关键路径（系统、认证、空间、上传、下载、版本、分享、回收站、搜索/活动/Webhook、公开文件请求、管理）均已注册在 OpenAPI 中；新增路由必须同步加入 `crates/cloudfile/src/openapi.rs` 与契约测试。

## 12. v0.5.x API 增量（M18、M19、M20 已随 v0.5.2 发布；F0 随 v0.5.9、F1 随 v0.5.13 发布，无业务 API 变更）

状态以 [STATUS.md](STATUS.md) 为准，完整设计与验收见 [v0.5.0 规划与设计](v0.5.0-planning.md) 与 [F0 验收](f0-acceptance.md)。M18 Redis 共享限流与 M20 TOTP（含登录联合响应、`/mfa`、`/settings/security`、`/admin/security` 与部署接线）已通过验收并随 `v0.5.1` 发布；M19 Nginx 边缘限速与部署冒烟已通过验收并随 `v0.5.2` 发布；F0 数据安全网随 `v0.5.9` 发布，不新增业务 API；F1 配置 schema 随 `v0.5.13` 发布，不新增业务 API，仅新增本地运维命令 `cloudfile config check/schema/docs/example`（配置文档见 [配置参考](configuration.md)，验收见 [F1 验收](f1-acceptance.md)；数据不变量见 [数据不变量](data-invariants.md)）。任何后续变更必须先修正本节与 OpenAPI/schema；禁止以“OpenAPI 有条目”替代行为验证。

### 12.1 系统能力与指标

- `GET /api/v1/system/capabilities` **M18 已实现并通过验收**：兼容追加：
  - `rateLimitBackend`：`"memory" | "redis"`；有效 `CLOUDFILE_REDIS_URL` 创建 Redis 后端时为 `"redis"`，未配置或单实例 URL 非法时为 `"memory"`；
  - `multiInstance`：boolean；来自启动时解析的 `CLOUDFILE_MULTI_INSTANCE`；
  - `redisConfigured`：boolean；有效非空 Redis URL 已创建后端时为 `true`（不表示当前连接健康）。
  - 以上字段表达配置选择；单实例运行中断连回退内存限流时仍报告已配置的 `"redis"`/`true`，通过 `cloudfile_rate_limit_fallback_total`、`cloudfile_redis_errors_total` 和日志观察降级。
  - M20 追加：`totpEnabled`（全局功能开关是否启用）、`totpConfigured`（当前进程 TOTP 加密密钥是否合法可用）；全局关闭时已有用户配置仍保留，但登录绕过 TOTP。
- M18 的 `GET /metrics` 约定：保留现有轻量 Prometheus 指标与 `cloudfile_rate_limit_fallback_total`、`cloudfile_redis_errors_total`；已移除无调用方的 `cloudfile_sse_pubsub_*` 占位指标（Redis SSE 已移出范围）。不新增 OTel 导出、Grafana 或告警模板。
- 限流行为：Redis Lua 令牌桶使用 Redis 服务端时间；键为 `{prefix}:rl:{category}:{client}`；保持 `429 rate_limited` + `Retry-After`；并发槽仍为进程内保护。Redis URL 中的密码不得进入启动错误、日志或指标。
- 不新增 OTel 相关 HTTP 端点或环境变量依赖。

### 12.2 TOTP / MFA（M20 已随 v0.5.1 发布）

- `GET /api/v1/auth/totp`（浏览器会话）：`{enabled, enabledAt, recoveryCodesRemaining}`；全局关闭时用户已有配置保留，安全中心结合 capabilities 的 `totpEnabled` 展示临时停用说明。
- `POST /api/v1/auth/totp/setup`（浏览器会话）：返回 `{secret, otpauthUri, expiresAt}` 并写 pending secret；已启用 409；pending secret 5 分钟后失效，过期由 `enable` 返回 `400 totp_setup_expired`。
- `POST /api/v1/auth/totp/enable`（浏览器会话）：`{code}`，成功返回 `{enabled:true, recoveryCodes:[...]}`；必须校验 pending secret 未过期；恢复码为 128-bit 随机熵（Base32 分组展示），仅存哈希且只返回一次。
- `POST /api/v1/auth/totp/disable`（浏览器会话）：`{code}`（TOTP 或恢复码），成功 204。
- `POST /api/v1/auth/local/login`：联合响应已写入 OpenAPI/TypeScript：未启用 TOTP 返回 `AuthMeResponse`；启用 TOTP 时返回 `200 MfaRequiredResponse {mfaRequired:true, expiresAt}` 并设置 `cloudfile_mfa` HttpOnly Cookie，不设置会话 Cookie。
- `POST /api/v1/auth/mfa/verify`（`cloudfile_mfa` challenge Cookie）：`{code}`（6 位 TOTP 或恢复码）；成功返回 `AuthMeResponse`、设置正常会话 Cookie 并清除 challenge；挑战、验证码和恢复码消费在同一事务内原子完成；过期 401；每个 challenge 最多 5 次失败，后续返回 `429 mfa_challenge_rate_limited` + `Retry-After`。
- OIDC 回调需要 MFA 时设置 `cloudfile_mfa` Cookie 并重定向 `${CLOUDFILE_WEB_BASE_URL}/mfa`；Web `/mfa` 页面已在 v0.5.1 提供。
- `POST /api/v1/admin/users/{user_id}/totp/reset`（平台管理员，本租户）：`{reason}` 1–500 字符，成功 204，写 `user.totp_reset` 审计；break-glass 写 `source=break_glass` 且不伪造用户 actor；Web `/admin/security` 管理入口已在 v0.5.1 提供。
- 错误码：`mfa_required`、`invalid_mfa_code`、`mfa_challenge_expired`、`mfa_challenge_rate_limited`、`totp_setup_expired`。

### 12.3 组织、多组织切换与管理后台（冻结，未实现）

以下仅为后续设计占位，**不纳入当前 v0.5.0 验收且没有对应 API 实现**：

- `GET /api/v1/organizations`、`POST /api/v1/auth/organizations/{organization_id}/switch`；
- `GET/POST /api/v1/admin/organizations`、`GET/PATCH /api/v1/admin/users/{user_id}`、团队管理补全、`GET /api/v1/admin/roles`；
- `GET/POST/PUT/DELETE /api/v1/admin/oidc-role-mappings`。

这些接口必须在身份/组织模型重新评审通过、进入实现排期后，才可加入本节与 OpenAPI。

### 12.4 错误与限流

- Nginx 边缘限流与 API 统一 429 结构：`{"error":{"code":"rate_limited","message":"too many requests; retry later"}}`，边缘生成的 429 带 `Retry-After`；**上游 API 429 的状态码、body 与 `Retry-After` 原样透传**。M19 已随 `v0.5.2` 发布，分类路由/变量与受信代理契约见 [部署指南](deployment.md) 与 [规划](v0.5.0-planning.md)。
- MFA 错误码如上；组织/OIDC 映射错误码待该功能解冻后定义。

## 13. v0.6.0 F2 破坏性变更与升级步骤

`v0.6.0` 是统一 `node` 数据的破坏性发布：数据库从 `file`/`folder` 双表与多态 `(node_type, node_id)` 引用切换为单一 `node` 主表，所有活跃引用统一为 `node_id`，`kind` 由 `node.kind` 派生。旧二进制不能与新 schema 混跑，也不提供旧 schema 回退兼容。

### 13.1 API 与协议破坏性变更

| 旧契约 | v0.6.0 契约 |
| --- | --- |
| `/api/v1/nodes/{node_type}/{node_id}/share-links` | `/api/v1/nodes/{node_id}/share-links`（类型由节点派生） |
| `/api/v1/grants/{node_type}/{node_id}`、`/api/v1/grants/{node_type}/{node_id}/{grantee_type}/{grantee_id}` | `/api/v1/nodes/{node_id}/grants`、`/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}` |
| `/api/v1/trash/{node_type}/{node_id}`、`/api/v1/trash/{node_type}/{node_id}/restore` | `/api/v1/trash/{node_id}`、`/api/v1/trash/{node_id}/restore` |
| Share/Grant/Search/Trash/Sync DTO 的 `nodeType` 字段 | 统一为 `kind`（`file`/`folder`）+ `nodeId`；批量回收站请求条目 `TrashEntryRef` 也使用 `{kind, nodeId}` |
| 同步游标 `v1:<generation>:<seq>` | `v2:<generation>:<seq>`；旧 `v1` 游标返回 `410 sync_reset_required`，客户端清理本地空间状态后重新 snapshot |
| 同步快照 `pageToken` 内 `afterType` | `afterKind`；旧 pageToken 返回 `400 invalid_page_token`，重新开始 snapshot |
| 永久删除文件夹时的文件请求 | `file_request` 记录和上传历史保留，置 `revoked_at`、解除目标节点引用，公开接口统一返回 `404 not_found` |
| 节点永久删除后的关联数据 | `node_grant`/`share_link`/`dav_lock`/`file_version` 随节点删除；`sync_change` 墓碑保留 kind；`upload_session` 解除 `parent_id` 并中止活跃会话；`copy_job` 保留历史 |

保留的文件/目录语义化端点与字段不在此次清理范围内：`/api/v1/files/{file_id}`、`/api/v1/folders/{folder_id}` 及其内容/版本/预览/复制等端点、`FileRequestDto.folderId`（可为 `null`）与 `CopyJobDto.sourceFolderId` 等目录专属语义字段继续保留，仅不再接受/返回多态 `nodeType` 路径参数。HTTP API 仍位于 `/api/v1`，不提供 `/api/v2` 双路由。

### 13.2 升级前检查、停机与回滚

1. 停止旧版本 API/Worker/DAV/Preview/Web 栈，禁止旧二进制连接新 schema。
2. 使用 F0 备份脚本备份 PostgreSQL（`scripts/backup-prod.sh`）并独立备份对象存储与 TOTP 加密密钥；保留备份 manifest/SHA256。
3. 预检旧库（迁移本身也会在冲突时中止，不产生半成品）：
   - 同目录跨类型同名：`SELECT space_id, parent_id, lower(name), count(*) FROM (SELECT space_id,parent_id,name FROM folder WHERE deleted_at IS NULL UNION ALL SELECT space_id,parent_id,name FROM file WHERE deleted_at IS NULL) n GROUP BY 1,2,3 HAVING count(*) > 1;`
   - 关键孤儿/跨租户引用可用 `cloudfile db check` 先排查；`0019` 会在 `node_grant`、`share_link`、`dav_lock`、`file_version`、`upload_session`、`file_request`、`upload_version_target`、`copy_job` 发现缺失/跨租户/kind 不匹配时中止迁移并报错，需先修复数据。
4. 启动 `v0.6.0`（执行 append-only 迁移 `0018`→`0019`→`0020`），随后执行 `cloudfile db check`、`cloudfile config check --role api --json` 与 HTTP/HTTPS/WebDAV/分享/回收站/sync 冒烟。
5. 回滚：停止 `v0.6.0`，恢复升级前的数据库备份与对象存储，再启动 `v0.5.13` 镜像；不支持 `v0.6.0` 数据直接降级到旧 schema。

## 14. v0.12.0 大 A+B API 增量规划（规划中，未实现）

> 状态：**规划中（未实现）**。以下契约将在 AB-1 分支落地，并通过 CI `generated-api-contract` artifact 同步 `openapi/openapi.json` 与 `web/src/api/schema.d.ts`；本轮**零数据库迁移**（维持 `0001`–`0028`）。详见 [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md)。

### 14.1 内容安全内联预览（`?disposition=inline`）

- 适用端点：
  - `GET /api/v1/files/{file_id}/content`
  - `GET /api/v1/public/shares/{token}/content`
  - `GET /api/v1/public/shares/{token}/entries/{file_id}/content`
- 查询参数：`disposition`（可选，`attachment` 默认或 `inline`；非法值返回 `400 bad_request`）。
- 安全白名单：仅当文件有效 `content_type` 属于以下列表时返回 `Content-Disposition: inline`：
  - `application/pdf`
  - `video/mp4`、`video/webm`、`video/ogg`
  - `audio/mpeg`、`audio/mp4`、`audio/ogg`、`audio/wav`、`audio/webm`、`audio/flac`
  - `image/jpeg`、`image/png`、`image/webp`、`image/gif`
  - `text/plain`
- 安全响应头：
  - 返回 `inline` 时强制附带 `X-Content-Type-Options: nosniff`；
  - 对 `application/pdf` 与 `text/plain` 强制附带 `Content-Security-Policy: sandbox`；
  - `text/html`、`image/svg+xml`、`application/javascript`、`application/xhtml+xml`、`text/xml` 等不在白名单内的类型**永远强制返回 `attachment`**（并附带 `nosniff`），防止同源 XSS。

### 14.2 公开分享单文件单字节 `Range` 支持

- 适用端点：`GET /api/v1/public/shares/{token}/content` 与 `GET /api/v1/public/shares/{token}/entries/{file_id}/content`。
- 行为：复用 `download::parse_range_header`；支持单字节范围 `Range: bytes=<start>-<end>`，返回 `206 Partial Content`、`Accept-Ranges: bytes`、`Content-Range` 与 `Content-Length`；非法范围返回 `400`/`416`。
- 下载计数保护：仅在无 `Range` 头或 `range.start == 0` 时累加公开分享下载次数，避免音视频拖拽进度条的多段请求误耗尽次数上限。

### 14.3 只读管理员审计分页查询 `GET /api/v1/admin/audit`

- 权限：平台管理员（`require_platform_admin`）+ `spaces:read` scope。
- 职责边界：**只读查询，不写入 `audit.exported`**；CSV/JSON 文件导出继续使用既有 `GET /api/v1/admin/audit/export`（保留 `audit.exported` 审计）。
- 查询参数：
  - `from`（可选 `DateTime<Utc>`）：起始时间（含）
  - `to`（可选 `DateTime<Utc>`）：结束时间（含；晚于 `from` 约束校验，`from > to` 返回 `400`）
  - `action`（可选 `String`）：精确动作名过滤
  - `actorUserId`（可选 `Uuid`）：操作者过滤
  - `limit`（可选 `i64`，默认 `50`，范围 `1..=200`）
  - `offset`（可选 `i64`，默认 `0`，`>= 0`）
- 响应 `200 AdminAuditListResponse`（`camelCase`）：`{ items: ActivityEventDto[], total: number, limit: number, offset: number }`；限定当前租户并排除 `webhook.created`/`webhook.deleted` 敏感元数据事件，按 `created_at DESC, id DESC` 排序。
