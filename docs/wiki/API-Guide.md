# API 指南

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


OpenAPI 契约：`openapi/openapi.json`（运行时 `GET /api/v1/openapi.json`）；Web 类型 `web/src/api/schema.d.ts` 由契约生成；跨模块统一约定与完整端点目录见 [API 契约与接口规范](../api-contract.md)。Base URL 开发为 `http://127.0.0.1:8080`，生产为同源 `https://<domain>`。

> **v0.6.0 状态**：`v0.6.0` 已发布 F2 统一 node 模型：节点分享/授权/回收站接口改为 `/api/v1/nodes/{node_id}/share-links`、`/api/v1/nodes/{node_id}/grants[/{grantee_type}/{grantee_id}]`、`/api/v1/trash/{node_id}[/restore]`；DTO 使用 `kind` + `nodeId`（移除 `nodeType`）；同步游标升级 `v2`，旧 `v1` 返回 `410 sync_reset_required`。保留 `/api/v1/files/{file_id}`、`/api/v1/folders/{folder_id}` 等文件/目录语义端点。破坏性变更与升级步骤见 [API 契约](../api-contract.md) 第 13 节与 [F2 验收](../f2-acceptance.md)。M21/M22/M23 仍冻结。

## 1. 认证方式

| 方式 | 用法 | 说明 |
| --- | --- | --- |
| 浏览器会话 Cookie | `POST /api/v1/auth/local/login` 的 `Set-Cookie`（HttpOnly, SameSite=Lax） | Web 使用；OIDC 走 `/api/v1/auth/oidc/{slug}/login` 重定向流程；API Token 管理与应急模式仅接受会话 |
| API Token | Header `Authorization: Bearer <token>` | “设置 → API Token”创建，仅创建时返回明文；受 scopes（`spaces:read`/`spaces:write`）约束 |
| 公开分享 | 路径参数 `{token}`（`cfsh_...`） | 只读能力链接，无需 Cookie；若分享设置密码，先调用 `unlock`，随后使用 HttpOnly Cookie `cf_share_access` 或 Header `X-Share-Access` |
| 文件请求 | 路径参数 `{token}` | 匿名只写提交能力，无需 Cookie，不可浏览目标目录 |

错误统一格式：

```json
{ "error": { "code": "invalid_request", "message": "..." } }
```

常见状态/错误码：`400 invalid_request` / `invalid_cursor`、`401 unauthenticated` / `invalid_credentials` / `invalid_share_password`、`403 forbidden` / `insufficient_scope`、`404 not_found`（能力 Token 无效/过期/撤销/次数耗尽也统一 404）/ `preview_not_ready` / `preview_unavailable`、`408 request_timeout`（上传流超时）、`409 conflict` / `quota_exceeded` / `upload_in_progress` / `upload_state_conflict`、`410 sync_reset_required`、`416` Range 不满足、`429 rate_limited`（带 `Retry-After`）、`503 server_busy`（含上传流并发上限，带 `Retry-After`）/ `service_unavailable`。每个响应带 `x-request-id`。

## 2. 快速 curl：登录与 Token

```bash
API=http://127.0.0.1:8080
JAR=/tmp/cloudfile.cookies

# 浏览器会话登录
curl -c "$JAR" -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"cloudfile-dev-admin-password"}' \
  "$API/api/v1/auth/local/login"

curl -b "$JAR" "$API/api/v1/auth/me"
curl -b "$JAR" "$API/api/v1/spaces"

# 创建 API Token（需要浏览器会话；明文仅返回一次）
curl -b "$JAR" -H 'Content-Type: application/json' \
  -d '{"name":"cli","scopes":["spaces:read","spaces:write"],"expiresAt":null}' \
  "$API/api/v1/auth/api-tokens"
# 后续使用：Authorization: Bearer <token>
```

## 3. 接口分组速查

### 3.1 系统/认证

| 方法/路径 | 说明 |
| --- | --- |
| `GET /healthz`、`GET /readyz` | 存活/就绪（DB + 对象存储） |
| `GET /api/v1/system/info`、`GET /api/v1/system/capabilities` | 版本/实例信息；WebDAV 真实启用状态/端点 |
| `GET /api/v1/auth/config` | 登录方式/OIDC 提供方/应急模式状态 |
| `POST /api/v1/auth/local/login`、`POST /api/v1/auth/logout` | 本地管理员登录/退出 |
| `GET /api/v1/auth/me` | 当前用户/登录方式/会话 |
| `GET /api/v1/auth/sessions`、`DELETE /api/v1/auth/sessions/{session_id}`、`POST /api/v1/auth/sessions/revoke-others` | 浏览器会话：列出活跃会话/撤销指定会话/撤销其他会话（不影响 API Token） |
| `GET /api/v1/auth/oidc/{slug}/login`、`GET .../callback` | OIDC 登录流程 |
| `GET/POST /api/v1/auth/api-tokens`、`DELETE /api/v1/auth/api-tokens/{token_id}` | API Token 管理 |

### 3.2 空间、团队、目录与授权

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/spaces`、`GET /api/v1/spaces/{space_id}` | 可见空间/角色 |
| `POST /api/v1/teams`、`PUT/DELETE /api/v1/teams/{team_id}/members/{user_id}`、`POST /api/v1/teams/{team_id}/spaces` | 团队创建/成员角色/创建团队空间 |
| `GET /api/v1/spaces/{space_id}/members` | 空间成员列表（displayName/email/role/createdAt） |
| `PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}` | 空间成员角色（`viewer/editor/admin/owner`；owner/admin 可管理，至少保留一个 owner） |
| `GET /api/v1/directory/users?q=&limit=`、`GET /api/v1/directory/teams?q=&limit=` | 同租户用户/当前用户所属团队最小查找，用于授权/成员选择 |
| `GET /api/v1/nodes/{node_id}/grants` | 节点授权列表（空间 admin+） |
| `PUT/DELETE /api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}` | 节点授权（`viewer/editor/admin`；写 `access_changed` 与审计） |
| `GET /api/v1/shares/received`、`/outgoing`、`/public-links` | 共享总览（`limit`/`offset`，最多 200） |
| `GET /api/v1/folders/{folder_id}/path` | 授权边界内的路径（共享根截断，不暴露无权祖先） |

### 3.3 元数据、回收站、版本与复制

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/spaces/{space_id}/entries`、`POST /api/v1/spaces/{space_id}/folders\|files` | 空间条目/新建文件夹/登记逻辑文件 |
| `GET /api/v1/spaces/{space_id}/folders/resolve?path=/a/b` | 按路径快速解析文件夹（Web 位置栏跳转） |
| `GET/PATCH/DELETE /api/v1/folders/{folder_id}` | 文件夹信息/重命名/移入回收站 |
| `GET /api/v1/folders/{folder_id}/entries`、`POST .../move`、`POST .../copy` | 条目/同空间移动/异步复制（202 + copyJobId） |
| `GET/PATCH/DELETE /api/v1/files/{file_id}`、`POST .../move`、`POST .../copy` | 文件信息/重命名/移入回收站/移动/复制 |
| `GET /api/v1/copy-jobs/{job_id}`、`POST .../cancel` | 文件夹复制进度/取消（`staging` 隐藏根） |
| `GET/DELETE /api/v1/trash`、`POST /api/v1/trash/purge\|restore`、`GET /api/v1/trash/batches/{batch_id}` | 回收站列表/清空/批量永久删除/批量恢复与逐项结果 |
| `POST /api/v1/trash/{node_id}/restore`、`DELETE /api/v1/trash/{node_id}` | 单条恢复/永久删除（文件夹子树） |
| `GET/POST/DELETE /api/v1/files/{file_id}/versions...` | 版本列表/获取/恢复（生成新版本）/下载/删除历史 |

### 3.4 上传

典型流程（单次中转）：

```bash
# 1. 创建上传会话（新版本追加 targetFileId）
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"name":"hello.txt","contentType":"text/plain","sizeBytes":11}' \
  "$API/api/v1/spaces/$SPACE_ID/uploads"
# 响应含 upload id、mode（proxy/direct）、strategy（single/multipart）、blobId 等

# 2. 中转单次上传内容
curl -X PUT -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/octet-stream' \
  -H 'Content-Length: 11' --data-binary 'hello world' \
  "$API/api/v1/uploads/$UPLOAD_ID/content"

# 3. 完成提交
curl -X POST -H "Authorization: Bearer $TOKEN" \
  "$API/api/v1/uploads/$UPLOAD_ID/complete"
```

其他上传接口：`GET/DELETE /api/v1/uploads/{upload_id}`、`POST .../content/presign`、`PUT .../parts/{part_number}`、`POST .../parts/{part_number}/presign`、`GET .../parts`。请求可指定 `preferredMode`（`proxy`/`direct`）/`allowFallback`；直传需服务端开启直传且客户端完成预签名上传。

会话状态：`preparing`/`created`/`uploading`/`verifying`/`committing`/`committed`/`failed`/`aborted`/`expired`。`preparing`（multipart 事务外创建中）与 `committing`（事务外完成校验中）按处理中处理；同一 upload ID 并发写入/提交返回 `409 upload_in_progress`，状态不允许返回 `409 upload_state_conflict`；`verifying` 重复 PUT 幂等成功且不重写对象，`committed` 重复 complete 幂等返回原文件。传输中断（策略 A）回到 `created` 并保留配额预留可重试；确定性校验失败进入 `failed` 并释放配额；请求体 idle/总时长超限返回 `408 request_timeout`。公开文件请求的 `allowedContentTypes` 非法/空数组返回 `400`，并发提交受 `maxFiles`/`maxTotalBytes` 预留与原子计数保护。

### 3.5 下载与预览

| 方法/路径 | 说明 |
| --- | --- |
| `POST /api/v1/files/{file_id}/download` | 下载票证 `{ preferredMode?: "proxy"\|"direct", allowFallback?: bool }` |
| `GET /api/v1/files/{file_id}/content` | 代理流式下载；支持单区间 `Range`（206/416） |
| `GET /api/v1/files/{file_id}/preview/{variant}/status` | `sm`/`md`，`?retry=true` 重试 failed/stale |
| `GET /api/v1/files/{file_id}/preview/{variant}` | 就绪时返回图片字节（Content-Type/ETag/immutable）；未就绪 404 |

### 3.6 同步

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/spaces/{space_id}/sync/snapshot` | 一致快照 + opaque 游标（分页 token，详见 [同步协议](../sync-protocol.md)） |
| `GET /api/v1/spaces/{space_id}/changes?cursor=&limit=` | 增量变更（无 offset；过期/换代 410 `sync_reset_required`） |
| `GET /api/v1/sync/events` | SSE 轻量通知（`change`/`access_changed`/`resync`），只作唤醒 |

### 3.7 公开分享与文件请求

| 方法/路径 | 说明 |
| --- | --- |
| `POST /api/v1/nodes/{node_id}/share-links` | 创建只读分享：`{ expiresAt?, password?, maxDownloads?, maxViews?, pinnedVersionId? }`；响应一次返回 `token` + `link`；需 editor+；固定版本仅文件分享 |
| `GET /api/v1/nodes/{node_id}/share-links` | 列出未撤销链接（含密码/次数/固定版本/统计元数据，不含明文 token/密码） |
| `DELETE /api/v1/share-links/{link_id}` | 撤销；立即清除解锁会话 |
| `GET /api/v1/shares/public-links` | 我的公开链接管理列表（含访问/下载计数与上限、最近访问） |
| `GET /api/v1/public/shares/{token}` | 公开元数据；计入访问次数；需密码时未解锁返回 401 |
| `POST /api/v1/public/shares/{token}/unlock` | `{ password }` → `{ accessToken, expiresAt }` + HttpOnly Cookie；错误 401 `invalid_share_password` |
| `GET /api/v1/public/shares/{token}/entries?parentId=` | 共享文件夹目录条目 |
| `GET /api/v1/public/shares/{token}/content`、`.../entries/{file_id}/content` | 文件分享/共享文件夹内文件内容（固定版本时返回固定版本） |
| `GET/HEAD /api/v1/public/shares/{token}/download` | 文件字节或文件夹流式归档（`entry` 与 `path` 互斥，`format=zip\|tar.gz`） |
| `GET /api/v1/public/shares/{token}/manifest?format=json\|aria2` | 递归清单/aria2 输入（仅文件夹分享） |
| `POST/GET /api/v1/spaces/{space_id}/file-requests`、`GET/DELETE /api/v1/file-requests/{request_id}` | 文件请求管理（editor+） |
| `GET /api/v1/public/file-requests/{token}`、`POST .../uploads`、`PUT .../uploads/{upload_id}/content` | 公开文件请求与单文件代理提交 |

### 3.8 搜索、活动与 Webhook

| 方法/路径 | 权限 | 说明 |
| --- | --- | --- |
| `GET /api/v1/search` | 登录 + `spaces:read` | `q`（必填）+ `spaceId/kind/ownerId/updatedAfter/updatedBefore/minSize/maxSize/limit/offset`；仅成员/授权空间元数据 |
| `GET /api/v1/activity` | 登录 + `spaces:read` | `limit/offset/action/spaceId`，按可访问空间过滤；管理类敏感事件不向普通用户透出 |
| `GET/POST /api/v1/webhooks`、`DELETE /api/v1/webhooks/{id}`、`GET .../deliveries` | 平台管理员 | 事件匹配 `*`/精确 action/`类别.*`；secret 仅创建时返回一次；HMAC-SHA256 `X-Cloudfile-Signature: sha256=...`；`scan` 队列最多重试 5 次后死信 |

### 3.9 管理/运维

| 方法/路径 | 权限 | 说明 |
| --- | --- | --- |
| `GET /api/v1/admin/ops/summary` | 平台管理员 | 任务状态/死信/活跃与过期上传、队列摘要 |
| `GET /api/v1/admin/audit/export` | 平台管理员 | 审计导出：`format=json\|csv`、`from`/`to`、`action`、`limit`（默认 1000，最大 20000）；CSV 为 RFC 4180；写 `audit.exported` |
| `GET /api/v1/admin/spaces?q=&limit=&offset=` | 平台管理员 | 空间配额列表（`limit` 1-200 默认 50） |
| `GET/PUT /api/v1/admin/spaces/{space_id}/quota` | 平台管理员 | 查询/调整空间配额（写审计 `quota.updated`） |
| `GET/POST/DELETE /api/v1/admin/emergency-mode` | 平台管理员 + 浏览器会话 | 查询/激活/解除应急模式 |
| `GET /metrics` | 无（仅内网） | Prometheus 文本指标 |
| `GET /api/v1/openapi.json` | 无 | OpenAPI 文档 |

## 4. 异步任务与限流

- 文件夹复制创建返回 `202` + `copyJobId`；`GET /api/v1/copy-jobs/{id}` 查看 `pending/running/succeeded/failed/cancelled` 与进度；取消在批次边界清理 staging、对象与配额。回收站批量请求返回 `batchId`，通过 `/api/v1/trash/batches/{id}` 查看逐项结果（单批 ≤200 条）。
- 分类限流：一般 API、auth、upload、download（含公开分享与解锁）、preview；超限 `429 rate_limited` + `Retry-After`，并发槽耗尽 `503 server_busy`；系统路径不受限流。
- 公开分享密码解锁默认 30 分钟会话；多次错误请遵守 429/Retry-After；访问/下载次数耗尽与失效统一 404。

## 5. 契约与 SDK

- 生成 OpenAPI：`cargo run -q -p cloudfile -- openapi --output openapi/openapi.json`
- 生成 Web 类型：`cd web && pnpm generate:api`
- 当前无正式发布的多语言 SDK；可使用 OpenAPI Generator 或基于契约自建客户端。Rust CLI 首期已实现（`cloudfile cli`，见 [Rust CLI 使用指南](CLI-Guide.md)）；SDK 发布规划见 [项目详细规划](../project-planning.md)。
- 更多细节：[API 契约与接口规范](../api-contract.md)、[共享与 WebDAV 架构](../sharing-webdav-architecture.md)、[文件版本架构](../file-versions-architecture.md)、[异步复制与清理架构](../async-copy-cleanup-architecture.md)。


## F3 新端点（v0.7.0）

- 权限：`GET /api/v1/nodes/{node_id}/permissions/effective`、`POST/DELETE /api/v1/grants/bulk`；单节点 grant `PUT` 体支持 `effect=allow|deny` 与 `expiresAt`。
- 标签：`GET/POST /api/v1/spaces/{space_id}/tags`、`GET/POST /api/v1/tags/personal`、`PATCH/DELETE /api/v1/tags/{tag_id}`、`GET/PUT /api/v1/nodes/{node_id}/tags`。
- 收藏：`GET /api/v1/favorites`、`PUT/DELETE /api/v1/nodes/{node_id}/favorite`。
- 评论：`GET/POST /api/v1/nodes/{node_id}/comments`、`PATCH/DELETE /api/v1/comments/{comment_id}`。
- 搜索：`GET /api/v1/search` 追加 `scope/tagIds/favorite/hasComments`，响应追加 `tags/favorite/commentCount/matchedFields/commentSnippet`。
- 聚合：文件/目录详情与列表支持 `include=tags,favorite,commentCount`。

## v0.12.0 规划接口预告（未实现）

> 状态：**规划中（未实现）**，将于 AB-1 实施并通过 CI `generated-api-contract` artifact 同步 OpenAPI/TS schema；完整契约见 [API 契约第 14 节](../api-contract.md#14-v0120-大-ab-api-增量规划规划中未实现) 与 [v0.12 大 A+B 规划](../v0.12-preview-web-closure-plan.md)。

- 内容内联参数：`GET /api/v1/files/{file_id}/content`、`GET /api/v1/public/shares/{token}/content`、`GET /api/v1/public/shares/{token}/entries/{file_id}/content` 新增 `?disposition=inline`（仅安全 MIME 白名单生效，附 `nosniff` 与 PDF/文本 `CSP: sandbox`；HTML/SVG 等永远强制 `attachment`）。
- 公开分享 Range 206：上述两个公开分享单文件端点补齐单字节 `Range` 支持，仅无 Range 或 `start == 0` 计入下载次数。
- 只读管理员审计分页：`GET /api/v1/admin/audit`（平台管理员 + `spaces:read`，支持 `from`/`to`/`action`/`actorUserId`/`limit`/`offset`），**不写入 `audit.exported`**；文件导出继续使用 `GET /api/v1/admin/audit/export`。
