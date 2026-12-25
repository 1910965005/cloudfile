# API 指南

OpenAPI 契约：`openapi/openapi.json`（运行时 `GET /api/v1/openapi.json`）；Web 类型 `web/src/api/schema.d.ts` 由契约生成。Base URL 开发为 `http://127.0.0.1:8080`，生产为同源 `https://<domain>`。

## 1. 认证方式

| 方式 | 用法 | 说明 |
| --- | --- | --- |
| 浏览器会话 Cookie | 登录接口 `Set-Cookie`（HttpOnly） | Web 使用；本地管理员 `POST /api/v1/auth/local/login`，OIDC 走 `/api/v1/auth/oidc/{slug}/login` 重定向流程 |
| API Token | Header `Authorization: Bearer <token>` | 在“设置 → API Token”创建，仅创建时返回明文；受 scopes 限制（如 `spaces:read`/`spaces:write`） |
| 公开分享 | URL 中的 token（路径参数） | 只读能力链接，无需 Cookie/Authorization；仅访问 `/api/v1/public/shares/{token}...` |

- 会话/令牌接口（应急模式、API Token 管理）要求浏览器会话 Cookie，API Token 不可替代。
- 错误统一格式：

```json
{ "error": { "code": "invalid_request", "message": "..." } }
```

常见状态/错误码：`400 invalid_request` / `invalid_cursor`、`401 unauthenticated` / `invalid_credentials`、`403 forbidden` / `insufficient_scope`、`404 not_found` / `preview_not_ready` / `preview_unavailable`、`409 conflict` / `quota_exceeded` / `sync_reset_required`（410）、`429 rate_limited`（带 `Retry-After`）、`503 server_busy`。

每个响应带 `x-request-id`，便于日志检索。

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

# 创建 API Token（需要浏览器会话）
curl -b "$JAR" -H 'Content-Type: application/json' \
  -d '{"name":"cli","scopes":["spaces:read","spaces:write"],"expiresAt":null}' \
  "$API/api/v1/auth/api-tokens"
# 响应 token 只显示一次；后续用 Authorization: Bearer <token>
```

## 3. 接口分组速查

### 3.1 系统/认证

| 方法/路径 | 说明 |
| --- | --- |
| `GET /healthz`、`GET /readyz` | 存活/就绪（DB + 对象存储） |
| `GET /api/v1/system/info` | 版本/实例信息 |
| `GET /api/v1/auth/config` | 登录方式/OIDC 提供方/应急模式状态 |
| `POST /api/v1/auth/local/login`、`POST /api/v1/auth/logout` | 本地管理员登录/退出 |
| `GET /api/v1/auth/me` | 当前用户/登录方式/会话 |
| `GET /api/v1/auth/oidc/{slug}/login`、`GET /api/v1/auth/oidc/{slug}/callback` | OIDC 登录流程 |
| `GET/POST /api/v1/auth/api-tokens`、`DELETE /api/v1/auth/api-tokens/{token_id}` | API Token 管理 |

### 3.2 空间、团队、授权

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/spaces`、`GET /api/v1/spaces/{space_id}` | 可见空间/角色 |
| `POST /api/v1/teams` | 创建团队（当前用户 owner） |
| `PUT/DELETE /api/v1/teams/{team_id}/members/{user_id}` | 团队成员角色（`member/admin/owner`） |
| `POST /api/v1/teams/{team_id}/spaces` | 创建团队空间（需团队 owner/admin） |
| `PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}` | 空间成员角色（`viewer/editor/admin/owner`） |
| `PUT/DELETE /api/v1/grants/{node_type}/{node_id}/{grantee_type}/{grantee_id}` | 节点授权（`viewer/editor/admin`） |

### 3.3 元数据/目录/文件

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/spaces/{space_id}/entries` | 空间条目（可选 `?parent_id=` 查询指定父目录；Web 通常用文件夹接口） |
| `POST /api/v1/spaces/{space_id}/folders` | 新建文件夹 `{ name, parentId? }` |
| `POST /api/v1/spaces/{space_id}/files` | 登记逻辑文件（需 committed blob；上传主要走上传会话） |
| `GET /api/v1/folders/{folder_id}`、`GET /api/v1/folders/{folder_id}/entries` | 文件夹信息/条目 |
| `PATCH /api/v1/folders/{folder_id}`、`PATCH /api/v1/files/{file_id}` | 重命名 `{ name }` |
| `POST /api/v1/folders/{folder_id}/move`、`POST /api/v1/files/{file_id}/move` | 移动 `{ parentId }`（当前同空间） |
| `POST /api/v1/files/{file_id}/copy` | 复制文件 `{ targetSpaceId?, targetParentId?, name? }` |
| `DELETE /api/v1/folders/{folder_id}`、`DELETE /api/v1/files/{file_id}` | 移入回收站（文件夹子树一起） |
| `GET /api/v1/files/{file_id}` | 文件元数据 |

### 3.4 上传

典型流程（单次中转）：

```bash
# 1. 创建上传会话
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"name":"hello.txt","contentType":"text/plain","sizeBytes":11}' \
  "$API/api/v1/spaces/$SPACE_ID/uploads"
# 响应含 upload session id、mode（proxy/direct）、strategy（single/multipart）、blobId 等

# 2. 中转单次上传内容
curl -X PUT -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/octet-stream' \
  -H 'Content-Length: 11' --data-binary 'hello world' \
  "$API/api/v1/uploads/$UPLOAD_ID/content"

# 3. 完成提交
curl -X POST -H "Authorization: Bearer $TOKEN" \
  "$API/api/v1/uploads/$UPLOAD_ID/complete"
```

其他上传接口：`GET/DELETE /api/v1/uploads/{upload_id}`、`POST .../content/presign`、`PUT .../parts/{part_number}`、`POST .../parts/{part_number}/presign`、`GET .../parts`。请求可指定 `preferredMode`（`proxy`/`direct`）/`allowFallback`；直传需服务端开启直传且客户端完成预签名上传。

### 3.5 下载

| 方法/路径 | 说明 |
| --- | --- |
| `POST /api/v1/files/{file_id}/download` | 获取下载票证 `{ preferredMode?: "proxy"\|"direct", allowFallback?: bool }`，返回 URL/method/headers/mode/expiresAt/name 等 |
| `GET /api/v1/files/{file_id}/content` | 代理流式下载内容；支持 `Range: bytes=start-end`（206/416） |

### 3.6 预览

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/files/{file_id}/preview/{variant}/status` | `variant`: `sm`/`md`；`?retry=true` 重试 failed/stale；返回状态/尺寸/字节数等 |
| `GET /api/v1/files/{file_id}/preview/{variant}` | 就绪时返回图片字节（Content-Type/ETag/immutable）；未就绪 404 `preview_not_ready` |

### 3.7 同步

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/spaces/{space_id}/sync/snapshot` | 一致快照 + opaque 游标（支持分页 token，详见 [同步协议](../sync-protocol.md)） |
| `GET /api/v1/spaces/{space_id}/changes?cursor=&limit=` | 增量变更（游标分页，无 offset；过期/换代 410 `sync_reset_required`） |
| `GET /api/v1/sync/events` | SSE 轻量通知（`change`/`access_changed`/`resync`），只做唤醒提示；客户端仍需按游标拉取 |

### 3.8 回收站

| 方法/路径 | 说明 |
| --- | --- |
| `GET /api/v1/trash` | 当前用户可见回收站根条目（含 `purgeAfter`） |
| `POST /api/v1/trash/{node_type}/{node_id}/restore` | 恢复文件/文件夹子树 |
| `DELETE /api/v1/trash/{node_type}/{node_id}` | 永久删除（释放配额/清理无引用 blob/预览） |

### 3.9 分享链接

| 方法/路径 | 说明 |
| --- | --- |
| `POST /api/v1/nodes/{node_type}/{node_id}/share-links` | 创建只读分享 `{ expiresAt?: RFC3339 }`，响应含一次性 `token` 与 `link`；需 editor+ |
| `GET /api/v1/nodes/{node_type}/{node_id}/share-links` | 列出未撤销链接（不含明文 token） |
| `DELETE /api/v1/share-links/{link_id}` | 撤销 |
| `GET /api/v1/public/shares/{token}` | 公开元数据（无需认证） |
| `GET /api/v1/public/shares/{token}/entries?parentId=` | 共享文件夹目录条目 |
| `GET /api/v1/public/shares/{token}/content` | 下载文件分享内容 |
| `GET /api/v1/public/shares/{token}/entries/{file_id}/content` | 下载共享文件夹内文件 |

### 3.10 管理/运维

| 方法/路径 | 权限 | 说明 |
| --- | --- | --- |
| `GET /api/v1/admin/ops/summary` | 平台管理员 | 任务状态/死信/活跃与过期上传 |
| `GET /api/v1/admin/spaces?q=&limit=&offset=` | 平台管理员 | 空间配额列表（`limit` 1-200 默认 50） |
| `GET/PUT /api/v1/admin/spaces/{space_id}/quota` | 平台管理员 | 查询/调整空间配额（写审计 `quota.updated`） |
| `GET/POST/DELETE /api/v1/admin/emergency-mode` | 平台管理员 + 浏览器会话 | 查询/激活/解除应急模式 |
| `GET /metrics` | 无（仅内网暴露） | Prometheus 文本指标 |
| `GET /api/v1/openapi.json` | 无 | OpenAPI 文档 |

## 4. 限流与并发响应

- 分类限流：一般 API、auth、upload、download（含公开分享）、preview；超限 `429 rate_limited` + `Retry-After` 头；并发槽耗尽 `503 server_busy`。
- 系统路径 `/healthz`、`/readyz`、`/metrics` 不受限流/并发槽限制。
- 客户端应尊重 `Retry-After` 并实现指数退避；大量上传/下载请使用直传/分片并控制并发。

## 4.1 规划中的 v0.8 API（尚未实现，设计见专项文档）

- 共享/公开下载：`GET /api/v1/public/shares/{token}/download`（文件字节/文件夹 zip/tar.gz；`entry`/`path`/`format`）；`GET /api/v1/shares/received|outgoing|public-links`；节点授权列表；分享增强字段（密码/次数/固定版本）。
- 文件版本：`GET /api/v1/files/{file_id}/versions`、版本上传（上传会话 `targetFileId`）、`POST .../versions/{version_id}/restore`、版本下载/删除。
- WebDAV（首期已实现）：独立服务 `/dav/spaces/{spaceId}/...`、`/dav/me/...`（非 `/api/v1`），API Token Basic/Bearer 认证；`GET /api/v1/system/capabilities` 返回真实探测的启用状态、端点与限制；协议支持 OPTIONS/PROPFIND/GET/HEAD/PUT/MKCOL/DELETE/MOVE/COPY/LOCK/UNLOCK，`PROPPATCH` 暂未支持。
- 异步复制/回收站：`POST /api/v1/folders/{folder_id}/copy`（202 + copyJobId）、`GET /api/v1/copy-jobs/{id}`；`DELETE /api/v1/trash` 与批量 purge/restore batch/job。
- 文件请求：`/api/v1/public/file-requests/{token}` 等与 `/r/{token}` 页面。

详见 [共享与 WebDAV 架构](../sharing-webdav-architecture.md)、[文件版本架构](../file-versions-architecture.md)、[异步复制与清理架构](../async-copy-cleanup-architecture.md)。

## 5. 契约与 SDK

- 生成 OpenAPI：`cargo run -q -p cloudfile -- openapi --output openapi/openapi.json`
- 生成 Web 类型：`cd web && pnpm generate:api`
- 当前无正式发布的多语言 SDK；可使用 OpenAPI Generator 或基于契约自建客户端。Rust CLI 首期已实现（`cloudfile cli`，见 [Rust CLI 使用指南](CLI-Guide.md)）；SDK 发布规划见 [项目详细规划](../project-planning.md)。


## M9/M10 新增接口摘要（首期）
- 异步复制：`POST /api/v1/folders/{folder_id}/copy`、`GET /api/v1/copy-jobs/{job_id}`、`POST /api/v1/copy-jobs/{job_id}/cancel`
- 回收站批量：`DELETE /api/v1/trash`、`POST /api/v1/trash/purge`、`POST /api/v1/trash/restore`、`GET /api/v1/trash/batches/{batch_id}`
- 文件请求：`POST/GET /api/v1/spaces/{space_id}/file-requests`、`GET/DELETE /api/v1/file-requests/{request_id}`；公开 `GET /api/v1/public/file-requests/{token}`、`POST .../uploads`、`PUT .../uploads/{upload_id}/content`；Web 页面 `/r/{token}`
- 目录路径解析：`GET /api/v1/spaces/{space_id}/folders/resolve?path=/a/c/dd`（快速跳转目录，返回 FolderDto）
- 搜索：`GET /api/v1/search?q=&spaceId=&kind=&ownerId=&updatedAfter=&updatedBefore=&minSize=&maxSize=&limit=&offset=`
- 活动：`GET /api/v1/activity?limit=&offset=&action=&spaceId=`
- Webhook（平台管理员）：`GET/POST /api/v1/webhooks`、`DELETE /api/v1/webhooks/{id}`、`GET /api/v1/webhooks/{id}/deliveries`
