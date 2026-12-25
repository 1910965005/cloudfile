# 共享与 WebDAV 网关架构设计（v0.9）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | v0.9 设计与实现对齐（M6/M7/M8/M10 首期已实现；M11 7.1/7.2 首期增强推进中） |
| 日期 | 2026-12-26 |
| 关联文档 | [架构设计 v0.9](architecture.md)、[决策记录 v0.9](decisions.md)、[设计与工程标准](design-standards.md)、[API 契约与接口规范](api-contract.md)、[Web 指南](web-ui-guide.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md) |
| 当前实现 | 已实现：只读公开分享链接与统一 `/s/{token}/download` 文件/zip/tar.gz 流式下载、内部共享列表/授权边界路径、回收站基础与批量/异步复制、文件版本、独立 WebDAV 网关 `cloudfile-dav` + Web `/settings/webdav` + Rust CLI、文件请求 `/r/{token}`、元数据搜索 `/api/v1/search` + `/search`、活动时间线 `/api/v1/activity` + `/activity` 与 Webhook 订阅/签名/重试。M11 正在补齐 7.1/7.2 首期：公开分享密码/访问与下载次数/固定版本/访问统计/manifest+aria2；内部目录查找/授权编辑/空间成员管理 UI；水印/二维码与通知渠道后续 |

## 1. 共享模型总览

cloudfile 的共享分为两类，边界清晰、不共用同一套权限与 URL 语义：

| 维度 | 内部共享（Internal Sharing） | 公开共享（Public Link Sharing） |
| --- | --- | --- |
| 本质 | 对租户内用户/团队的权限授予 | 不可猜测 token 的能力链接 |
| 授权载体 | 团队/空间成员角色 + 节点 grant（user/team） | `share_link`（哈希 token） |
| 访问者 | 已登录的内部用户 | 任何拿到链接的匿名访问者（无需账号） |
| 可访问范围 | 授权节点及其子树（受角色与继承规则约束） | 分享根节点及其未删除子树（只读） |
| 内容浏览 URL | `/files/space/{spaceId}/folder/{folderId}` | `/s/{token}`（匿名只读页） |
| 管理入口 | `/shares?tab=received|outgoing`、文件详情/空间管理入口 | `/shares?tab=public`、文件详情“分享链接” |
| 认证 | 浏览器会话 Cookie / API Token scope | token 本身（无 Cookie/Authorization） |
| 典型操作 | 查看、编辑、上传、重命名、移动、复制、删除（按权限） | 浏览、下载、目录列举（只读） |
| 生命周期 | 随节点/成员/授权变化生效；`access_changed` 通知 | 过期/撤销/节点删除/回收站/永久删除后立即失效 |

**禁止混用：**
- 内部共享不得生成匿名 token 链接；公开链接不得赋予写权限（首期只读）。
- 公开 token 不得作为内部登录凭据；公开页面不读取浏览器 Cookie 身份、不展示应用壳/用户信息。
- 不再引入 `/share`（单数）或 `/public/share` 页面路径；统一 `/shares`（内部共享与链接管理总览）与 `/s/{token}`（公开只读能力页）。

## 2. 路由与 URL 规范

### 2.1 页面路由

| 路由 | 状态 | 说明 |
| --- | --- | --- |
| `/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}` | 已实现 | 唯一内容浏览 canonical 路径；内部共享节点也复用，权限边界由 API 决定 |
| `/shares` | 已实现（M11 增强） | 登录用户共享总览；`?tab=received`（与我共享，默认）、`?tab=outgoing`（我共享的/成员管理）、`?tab=public`（我的公开链接与统计） |
| `/s/{token}` | 已实现（M11 增强） | 公开只读页；不区分登录状态；支持密码解锁与次数耗尽提示；`?download=1` 兼容重定向至下载路径 |
| `/s/{token}/download` | 已实现 | 公开下载/归档入口（边缘/代理转发到 API 公共下载路由）；文件返回原始字节，文件夹返回流式归档 |
| `/settings/webdav` | 已实现（首期） | WebDAV 配置引导页（真实 capabilities 状态、端点、Token 快捷创建、客户端示例、真实 PROPFIND 连接检查、安全提示） |
| `/dav/...` | 已实现（首期） | WebDAV 协议命名空间，由独立 `cloudfile-dav` 服务处理；禁止 SPA fallback |
| `/home` | 保留 | 未来工作台；不用于文件/共享内容 |
| `/share`、`/public/share` | 不采用 | 避免与 `/shares`、公开 token 混淆 |

### 2.2 API 路由总览

```text
# 内部共享（首期已实现；M11 增加目录/成员查询）
GET    /api/v1/shares/received?limit=&offset=
GET    /api/v1/shares/outgoing?limit=&offset=
GET    /api/v1/shares/public-links?limit=&offset=          # 我的公开分享管理列表
GET    /api/v1/grants/{node_type}/{node_id}                 # 节点当前授权列表（admin+）
PUT    /api/v1/grants/{node_type}/{node_id}/{grantee_type}/{grantee_id}   # 已实现
DELETE /api/v1/grants/{node_type}/{node_id}/{grantee_type}/{grantee_id}   # 已实现
GET    /api/v1/directory/users?q=&limit=                    # M11 最小目录查找
GET    /api/v1/directory/teams?q=&limit=                    # M11 当前用户所属团队查找
GET    /api/v1/spaces/{space_id}/members                    # M11 空间成员列表

# 公开分享（M6 首期 + M11 增强）
POST   /api/v1/nodes/{node_type}/{node_id}/share-links      # 已实现：expiresAt/password/maxDownloads/maxViews/pinnedVersionId
GET    /api/v1/nodes/{node_type}/{node_id}/share-links      # 已实现
DELETE /api/v1/share-links/{link_id}                        # 已实现
GET    /api/v1/public/shares/{token}                        # 已实现：元数据（计入访问次数）
POST   /api/v1/public/shares/{token}/unlock                 # M11：密码解锁 → 短期访问会话
GET    /api/v1/public/shares/{token}/entries?parentId=      # 已实现：目录条目（单层）
GET    /api/v1/public/shares/{token}/content                # 已实现：文件分享内容
GET    /api/v1/public/shares/{token}/entries/{file_id}/content  # 已实现：共享文件夹内文件内容
GET    /api/v1/public/shares/{token}/download               # 已实现：统一文件/目录下载（path/entry/format）
HEAD   /api/v1/public/shares/{token}/download               # 已实现：下载头语义
GET    /api/v1/public/shares/{token}/manifest?format=json|aria2  # M11：递归清单/aria2 输入

# WebDAV 网关（首期已实现，独立服务）
OPTIONS/PROPFIND/GET/HEAD/PUT/DELETE/MKCOL/MOVE/COPY/PROPPATCH/LOCK/UNLOCK
       /dav/spaces/{spaceId}/{path...}
       /dav/me/{path...}
GET    /api/v1/system/capabilities                          # 已实现：Web 识别 webdav 真实启用状态/挂载路径
```

## 3. 内部共享详细设计

### 3.1 数据与权限模型（复用现有）

- 空间成员：`space_member(space_id, user_id, role)`（`viewer/editor/admin/owner`）；团队空间成员由 `team_member` + `space_member` 控制；个人空间无成员角色，使用节点 grant。
- 节点授权：`node_grant(node_type, node_id, grantee_type, grantee_id, permission)`（`viewer/editor/admin`），支持用户/团队，沿文件夹子树继承，权限取有效最大值。
- 授权根作为**共享边界**：
  - 被授权者从 `/shares?tab=received` 看到“授权根节点/空间入口”，进入后使用 `/files/space/{spaceId}/folder/{folderId}`（或文件路由）。
  - 面包屑 API/BFF 处理必须**在访问边界处截断**：最高可访问的授权根显示为共享根（可显示“来自 <owner>/<space>”），不能继续向上展示无权访问的祖先目录名称；直接请求上层无权 ID 仍返回 404/403。
  - 节点的子节点继承授权；未授权上层空间根不可见，也不可列举。
- 回收站与共享：节点移入回收站/永久删除后从共享视图移除/不可访问；恢复后按原授权恢复可见性；撤销授权立即生效并发送 `access_changed` 提示。
- 权限变化通知：`access_changed` 仅提示刷新 `/spaces`/共享列表，不携带节点元数据。

### 3.2 内部共享视图 `/shares`

**与我共享（received）**
- 聚合“直接授权给我的节点” + “我作为成员加入的团队空间/共享空间”（可选分开展示或统一标来源）；只展示授权根，不展开整个子树。
- 每项展示：名称、类型（文件/文件夹/空间）、所属空间/所有者、权限（viewer/editor/admin/owner）、来源（成员/用户授权/团队授权）、更新时间、操作（打开/进入、如允许则取消/管理授权）。
- 进入内容：复用文件页（`/files/...`），带“共享自…”边界提示与返回 `/shares` 按钮；文件授权可直接预览/下载/查看详情。

**我共享的（outgoing）**
- 展示当前用户有管理权限的授权：节点/空间、被授权对象（用户/团队成员/团队）、权限、是否继承、创建/更新时间、撤销/调整入口。
- 支持快速更改权限/移除授权（复用现有 grant/member API，需补充列表 API）；变更写审计并发送 `access_changed`。
- 空间成员管理（团队空间 owner/admin）可作为独立 tab 或分区，展示成员角色、添加/调整/移除（复用 `set_space_member_role`/`remove_space_member`；需要用户查找接口或输入用户 ID/邮箱，当前无用户目录查询 API，需在后续规划中补充最小用户搜索能力）。

**公开链接（public）**
- 列表展示当前用户的公开分享链接（文件/文件夹名称、前缀、创建时间、过期时间、最近访问时间、状态），支持撤销、跳转到所属文件，创建入口仍从文件详情/操作菜单进入（也可在此页通过选择器选择文件创建，二期）。
- 只显示 token 前缀/元数据，不显示明文 token（已关闭页面无法找回）。

**后端列表 API 设计原则**
- `GET /api/v1/shares/received`：返回授权根列表（含类型、节点/空间 ID、名称、space、owner、permission、source、grantId/memberId、updatedAt），游标分页，仅返回当前用户可见项，隐藏已删除/回收站节点。
- `GET /api/v1/shares/outgoing`：返回当前用户可作为授权人/空间管理员的授权项；权限过滤，分页。
- 兼容/扩展现有 `GET /api/v1/grants/{node_type}/{node_id}` 查询节点授权列表（viewer 可见自身；editor/admin 可管理）。
- 响应不含无权访问节点的名称/路径；排序稳定（如按更新时间/名称），支持 `limit` 上限。

### 3.3 Web 内部共享交互

- 侧边栏“共享”启用，路由 `/shares`（默认 `tab=received`）；tabs 使用查询参数（可分享/刷新保持）。
- 文件详情抽屉增加“共享”管理区：
  - 内部共享：查看当前节点授权、添加用户/团队授权（若具备 admin/owner 能力）、调整权限/移除；只读用户仅看到自身有效权限说明（或无管理入口）。
  - 公开链接：保留现有分享对话框（创建/复制/撤销/过期时间）。
- 所有写操作确认/Toast/错误态/空态齐全；无权限用户不显示可写按钮（但后端仍强制校验）。

## 4. 公开分享与 CLI/aria2 下载契约

### 4.1 默认页面与下载路径

- **默认访问** `GET /s/{token}`：进入 Web 只读页面。文件显示元数据与下载按钮；文件夹显示只读目录浏览/面包屑/下载按钮（可进入子目录）。
- **统一下载路径** `GET /s/{token}/download`：
  - 文件分享：返回文件原始字节（`Content-Type`、`Content-Length`、`Content-Disposition`、`ETag`、支持 `HEAD`/Range）。
  - 文件夹分享：默认返回整个共享根的 **ZIP 流式归档**（`format=zip`，默认）；支持 `format=tar.gz`。响应不缓存（`Cache-Control: private, no-store`）。
  - 查询参数：
    - `entry={entryId}`：共享根内部稳定节点 ID（文件或文件夹）；文件→字节流，文件夹→该子目录归档；
    - `path={relativePath}`：共享根相对路径（URL 编码）；与 `entry` 互斥（同时提供返回 400）；服务端规范化并拒绝 `..`/绝对路径/越界；
    - `format=zip|tar.gz`：仅对文件夹/目录归档生效，默认 `zip`；
    - 未指定 `entry/path` 时下载整个共享节点。
- **兼容参数**：`GET /s/{token}?download=1` → 边缘/Web 层返回 `302` 到 `/s/{token}/download` 并保留允许的查询参数（`entry/path/format`）；默认无该参数时仍返回 HTML。此别名便于 CLI/aria2 直接在原分享链接后追加 `?download=1`。
  - 若同时存在其他展示参数（如 `?view=`）：只保留下载相关参数；非法参数忽略或 400（明确文档）。
  - 公开链接生成 UI 显示“复制链接”（`/s/{token}`）与“复制下载链接”（`/s/{token}/download`），下载按钮直接指向 `/s/{token}/download`（当前选中子目录/文件时附带 `entry`）。

### 4.2 边缘路由与代理

```text
# 生产 Web Nginx 概念（后续实施）
location = /s/... 由 SPA 提供 HTML（token 由前端读取路由参数）
location ~ ^/s/([^/]+)/download$ { 转发到 API /api/v1/public/shares/$1/download?... }
# 或由反向代理/Web 层对 /s/{token}/download* 做 rewrite 到 API 对应路径；
# ?download=1 的 302 可在 Nginx 用 map/if 或 API/Web 边缘中间件实现。
避免把 /s/{token}/download 落到 index.html。
```

- `/s/{token}/download` 与公开 API 必须保持一致语义；API 直接暴露 `/api/v1/public/shares/{token}/download` 作为规范后端路径，Web `/s/.../download` 是稳定公开别名（可用 Nginx rewrite/代理）。
- 下载响应：
  - 文件：`Content-Disposition: attachment; filename*=UTF-8''...`、`Content-Length`、`Accept-Ranges: bytes`、`ETag`（blob 校验值）、`X-Content-Type-Options: nosniff`、`Cache-Control: private, no-store`。
  - 归档：`Content-Type: application/zip` / `application/gzip`、`Content-Disposition` 带文件夹名 + 扩展名、chunked 流式；不承诺 Range；设置归档条目数/总字节/耗时上限（可配置）。
  - 禁止把 `..`、未在共享子树中的节点、已删除/回收站节点、其他分享根内容打入归档/响应（404）。
- CLI/aria2 示例：

```bash
# 文件分享
curl -fL -OJ "https://drive.example.com/s/TOKEN/download"
aria2c "https://drive.example.com/s/TOKEN/download"

# 兼容参数
curl -fL -OJ "https://drive.example.com/s/TOKEN?download=1"

# 文件夹内指定文件/子目录
curl -fL -OJ "https://drive.example.com/s/TOKEN/download?entry=ENTRY_ID"
curl -fL -OJ "https://drive.example.com/s/TOKEN/download?path=docs/2026"
curl -fL -OJ "https://drive.example.com/s/TOKEN/download?format=tar.gz"
```

### 4.3 清单/aria2 进阶（规划）

- `GET /api/v1/public/shares/{token}/entries?parentId=` 保留用于 CLI 递归遍历；每条返回稳定 `id/name/nodeType/sizeBytes/contentType/updatedAt`。
- 可选 `GET /api/v1/public/shares/{token}/manifest?format=json|aria2`：
  - `json`：递归文件清单（路径、大小、下载 URL），可限制深度/条目数、分页；
  - `aria2`：生成 aria2 输入文件文本（每行 URL + `out=相对路径`），便于批量下载并保留目录结构。
- 大目录默认返回归档（zip）比生成 manifests 更省内存/请求；清单生成需分页/上限。

### 4.4 公开分享安全与限制

- token 高熵随机（32 字节随机，`cfsh_` 前缀），数据库仅存 SHA-256 哈希；明文仅创建响应返回一次；日志/分析事件不记录 token。
- 统一无效响应：不存在/过期/撤销/节点删除/回收站 → `404`（不向匿名者区分原因）；Web 页面显示通用“分享链接不可用”。
- 公开下载走下载类限流（按 IP/token），并对归档生成设置并发/时长/最大条目/最大总字节限制（可配置）；归档流式中断要停止读取对象存储并关闭上游流。
- 页面响应：`Cache-Control: no-store`、`X-Robots-Tag: noindex, nofollow`、`Referrer-Policy: no-referrer`、`X-Content-Type-Options: nosniff`、`frame-ancestors 'none'`；不加载第三方追踪。
- 后续分享增强（7.1）：密码保护（存密码哈希/验证流程）、下载次数/访问次数限制、固定分享版本、分享访问分析（最近访问/次数）、水印（预览/下载可配置）、分享管理页与批量撤销、二维码/自定义别名（可选）。所有增强需在文档/契约中明确并默认安全。

## 5. 文件请求 / 投递链接（7.3 首期已实现）

> 实施状态：`file_request` / `file_request_upload` 表、`POST/GET/DELETE /api/v1/spaces/{space_id}/file-requests` 与 `/api/v1/file-requests/{id}`、公开 `GET /api/v1/public/file-requests/{token}`、`POST .../uploads`、`PUT .../uploads/{upload_id}/content`、Web `/r/{token}` 提交页已实现；Token 仅存哈希、有效期/撤销、maxFiles/maxTotalBytes/maxFileBytes/允许类型限制、目标空间 editor 校验、复用上传会话与配额、审计 `file_request.uploaded`。首期仅公开单文件代理上传（全局上限 `CLOUDFILE_FILE_REQUEST_MAX_FILE_BYTES` 默认 100 MiB），管理 UI 与可选审核/隔离目录留待后续。

与公开只读分享对称的“请外部/内部提交文件到指定目录”能力：

- `file_request` 表：id、tenant_id、space_id、folder_id（目标目录）、token_hash、name/title、description、expires_at、revoked_at、max_files、max_total_bytes、max_file_bytes、allowed_content_types（可选）、require_approval（可选）、created_by、created_at、last_used_at。
- 公开页面路由 `/r/{token}`（或 `/request/{token}`，建议 `/r/{token}` 简短且不与 `/s` 混用）：展示请求说明、上传表单/限额/有效期；只允许向目标目录上传文件，不能浏览目标目录/其他文件。
- API：`POST /api/v1/spaces/{space_id}/file-requests`、`GET/DELETE /api/v1/file-requests/{id}`、公开 `GET /api/v1/public/file-requests/{token}`、上传会话创建/提交（需专用公开上传流程/限流，配额计入目标空间并校验目标空间配额与写入权限由创建者授予的受限范围；文件仍经过上传状态机/校验/预览/审计）。
- 安全：token 哈希存储、过期/撤销、限流/防滥用（匿名上传配额/大小/并发/内容类型限制）、可选审核/隔离目录；上传者身份不暴露目标目录结构；审计记录 request id/文件名/大小。

## 6. WebDAV 网关架构（7.5，首期已实现；只做 WebDAV 网关）

> 实施状态（首期）：`crates/cloudfile-dav` 独立服务、`/dav/me`、`/dav/spaces/{spaceId}`、`/dav/`、API Token Basic/Bearer（拒绝 Cookie）、PROPFIND/GET/HEAD/PUT/MKCOL/DELETE/MOVE/COPY/LOCK/UNLOCK、`dav_lock` 持久化锁、版本覆盖、回收站删除、配额 507、限流 429、capabilities 真实探测、Web `/settings/webdav`、开发/生产 Compose 与 Nginx `/dav/` 反代均已落地；Rust CLI、PROPPATCH/死属性、跨空间 MOVE/COPY、>5 GiB WebDAV 分片上传与桌面客户端手工验收仍待后续。

### 6.1 技术选型结论

**结论：新增独立 Rust 服务 `cloudfile-dav`（同一 workspace/crate）实现 WebDAV 网关，复用 `cloudfile` 领域库，与 `api`/`worker`/`preview-worker` 并列部署，由反向代理挂载 `/dav/`。**

- 协议层职责：解析 WebDAV HTTP/XML、认证提取、锁、属性、流式读写、条件请求、错误映射（HTTP/WebDAV 状态码）。
- 领域层复用：Token 认证/scope 查询、空间/节点权限、路径解析（名称→稳定 ID）、元数据查询/创建文件夹/重命名/移动/复制、上传会话/下载流、回收站删除、版本切换、配额、同步事件、审计、任务入队。
- 为什么不放进 API 进程：WebDAV 有长连接/大文件流/客户端频繁 PROPFIND/临时文件/锁语义，独立进程可独立限流、资源限制、扩缩容/重启与灰度，避免影响浏览器 API/SSE；仍共用数据库/对象存储与领域库，避免 HTTP 二次代理的重复开销与语义漂移。
- 为什么不采用纯代理/REST 网关：两跳上传/下载增加延迟与内存/超时风险；容易漏掉审计/同步/配额/版本语义。若未来采用现成 WebDAV 协议库（Rust/Go），也必须通过 cloudfile 领域层适配，不直接访问对象存储。
- **当前只实现 WebDAV 网关；不实现通用 S3 网关，也不做 SFTP/FTP/SMB/NFS 网关**（后续如有明确需求单独立项评估）。

### 6.2 部署与路由

```text
反向代理 (TLS)
  ├── /api, /healthz, /readyz → web 静态服务 → api
  ├── /dav/ → cloudfile-dav 服务（独立容器/端口，如 dav:8081）
  └── 其他 → web SPA fallback
```

- `cloudfile-dav` 启动参数/环境变量：`CLOUDFILE_DAV_BIND`（如 0.0.0.0:8081）、数据库/对象存储配置与 API 一致、`CLOUDFILE_DAV_MAX_UPLOAD_BYTES`、并发/超时/锁租约等。
- 不暴露公网端口，仅反向代理/内部网络访问；与 API/Worker 同数据库/对象存储；健康检查 `/healthz`（DAV 服务自身）、`/readyz`（DB/存储检查）；`/metrics`（独立指标，抓取方式同 API）或先复用共享指标端点约定。
- 认证完全独立于 Cookie：`Authorization: Basic base64(username:api_token)` 或 `Bearer api_token`；Token 校验复用现有 Token 哈希/过期/撤销/状态逻辑；不读取 `Cookie`。
- `GET /api/v1/system/capabilities`（或 `/api/v1/system/info` 扩展）返回 `{ webdav: { enabled: bool, mountPath: "/dav", endpoints: { spaces: "/dav/spaces/{spaceId}", me: "/dav/me" } } }`；Web `/settings/webdav` 依据此状态显示引导或“未启用”。

### 6.3 路径与权限

```text
/dav/spaces/{spaceId}/...      # 按空间 ID 访问；需空间成员/授权权限（viewer 读，editor+ 写）
/dav/me/...                    # 当前 Token 所属用户的个人空间根别名
```

- 路径到节点：按 URL path 分段 URL 解码，从目标根目录逐级按 active 名称查询文件夹/文件（`folder.parent_id`/`file.parent_id`，`lower(name)`? 注意大小写：WebDAV 客户端大小写敏感性差异，命名冲突规则与现有元数据一致，建议精确名称匹配或明确大小写策略并在文档标注）。
- 虚拟根：`/dav/spaces/{spaceId}` 列出空间根目录；`/dav/me` 列出个人空间根；上级 `/dav` 可返回最小 capabilities/空间列表（可选 PROPFIND depth 0/1），避免暴露无权空间。
- 权限：读操作需 viewer+；写操作需 editor+；文件夹授权继承与现有一致；删除进回收站；配额不足返回 `507 Insufficient Storage`；名称冲突 `409 Conflict`/`412`（按 WebDAV 语义）；不存在 `404`；锁冲突 `423 Locked`。
- WebDAV 不提供用户/团队管理；只做文件/目录协议访问。

### 6.4 WebDAV 协议能力

| 方法 | 行为 |
| --- | --- |
| `OPTIONS` | 返回 `DAV: 1, 2`（按锁支持级别）、`Allow`、`MS-Author-Via: DAV` |
| `PROPFIND` | Depth 0/1；Infinity 默认拒绝（或配置允许且限制）；返回 `207 Multi-Status` XML：`displayname`、`resourcetype`（collection/file）、`getcontentlength`、`getcontenttype`、`getlastmodified`、`getetag`、`creationdate` 等；大目录分页/上限或流式避免内存爆炸 |
| `PROPPATCH` | 规划中：首期未支持，网关返回 `405 Method Not Allowed`；属性均由元数据派生 |
| `GET`/`HEAD` | 文件内容流式读取，支持 Range/条件请求（ETag/If-None-Match 可选）；目录 GET 可返回 405/列表（按客户端惯例） |
| `PUT` | 新建/覆盖文件：复用上传逻辑（先创建/复用上传会话，流式写入，提交）；覆盖按文件版本策略生成新版本；中断/失败不破坏当前版本；配额预占；目录不存在返回 409/404 |
| `MKCOL` | 创建文件夹（父存在、权限/命名冲突校验）；请求体不支持返回 415 |
| `DELETE` | 移入回收站（文件/文件夹子树）；不存在 404；写审计/同步 |
| `MOVE` | `Destination` 头解析到同空间/允许目标；复用移动逻辑（当前同空间）；`Overwrite: T/F` 处理冲突；跨空间移动未实现前返回 403/409（明确）；写审计/同步 |
| `COPY` | 首期已实现：文件复制复用 `copy::copy_file`；文件夹按 `Depth: 0/infinity` 同步递归复制，受 `CLOUDFILE_DAV_COPY_MAX_RESOURCES`（默认 500 节点）限制，超限返回 507；仅同空间，跨空间返回 403/404；失败可能留下部分副本。异步复制任务接入见第 7 节 M9 |
| `LOCK`/`UNLOCK` | 已实现 `dav_lock` 持久化锁（token 仅存哈希、scope exclusive/shared、depth、owner、expires_at），支持 `Timeout: Second-N`/Infinite（上限 `CLOUDFILE_DAV_LOCK_MAX_SECONDS`）、If 刷新、Lock-Token 解锁；锁冲突 423；过期锁懒惰清理并纳入 Worker sweep；支持对不存在子资源加锁（lock-null） |
| `PROPFIND` 等 | 记录 WebDAV 访问日志/审计（可聚合，避免日志爆炸；至少记录写操作与认证失败/限流） |

**流式与错误语义**
- PUT/GET 内容不整文件读入内存；流式读取/写入对象存储；PUT 客户端断开时中止/清理上传会话/临时 blob。
- 单请求体/对象大小受配额与部署上限限制；超限 413/507；并发/速率限制 429/503；服务异常 5xx 不泄露内部细节。
- 客户端常见临时文件（如 `~$xxx`、`.DS_Store`、`Thumbs.db`）按普通文件处理（可配置忽略？首期按普通文件，避免误删用户数据；文档提示）。

### 6.5 Web UI WebDAV 配置引导（`/settings/webdav`）

用户要求在 Web 界面提供 WebDAV 配置引导；设计如下：

- 入口：`/settings` 页面新增“WebDAV 连接”卡片/链接，或侧边栏设置下子项；路由 `/settings/webdav`。
- 读取 `GET /api/v1/system/capabilities`：
  - **未启用**（部署未启动 DAV 服务）：显示说明“当前部署未启用 WebDAV 网关，请联系管理员启用 `cloudfile-dav` 服务”，不显示假连接成功/无效表单。
  - **已启用**：展示：
    1. **连接地址**：`https://<当前站点域名>/dav/me`（个人空间）及 `/dav/spaces/{spaceId}`（当前空间/可复制）；提供复制按钮（使用当前 origin，不硬编码域名）。
    2. **认证方式说明**：用户名（登录邮箱/显示名/用户名任选其一或固定说明，按后端实现的 Basic 校验规则明确）+ 密码使用 **API Token/应用专用密码**（不是登录密码）。说明 API Token 可在设置页创建/撤销，建议为 WebDAV 单独创建 Token 并设置有效期/权限（如 `spaces:read`/`spaces:write` 或专用 `webdav:read`/`webdav:write`，按实现落地）。
    3. **快捷创建/管理 Token**：按钮跳转/内嵌创建 API Token（创建成功后仅显示一次，可复制作为密码），或链接到设置页 Token 区块；禁止在页面明文持久化 Token。
    4. **客户端配置示例（Tabs/折叠）**：
       - Windows 文件资源管理器：映射网络驱动器 → `https://host/dav/me` → 使用其他凭据 → 用户名 + API Token；
       - macOS Finder：前往 → 连接服务器 → `https://host/dav/me`；
       - rclone：`rclone config` → WebDAV → URL `https://host/dav/me` → vendor/other → 用户名/密码（Token）；
       - Cyberduck / Office（打开/保存到 WebDAV）等简要说明；
       - CLI `curl` 示例（`curl -u user:TOKEN -X PROPFIND ...` 或 Bearer）。
    5. **连接检查/诊断**（可选只读测试）：调用网关/API 的受保护探测（如 `PROPFIND Depth: 0` 到 `/dav/me` 或 API `GET /api/v1/webdav/status`）确认 Token/网关可用；失败显示明确原因（未启用/证书/认证/权限/限流），不伪造成功。
    6. **安全提示**：必须 HTTPS；勿使用主密码；Token 泄露后立即撤销；公共/共享电脑勿保存凭据；WebDAV 删除的文件进入回收站（按策略保留配额/可恢复）；若未启用/网络不允许请联系管理员。
    7. **部署/管理员说明链接**（如果当前用户是平台管理员，可显示简要启用/反代要点或跳转运维文档）；普通用户仅看到连接指引。
- 与 `/shares` 的关系：共享只读下载走 `/s/{token}`；WebDAV 用于已认证用户挂载自己的/有权限的空间；公开分享不通过 WebDAV 匿名访问（除非未来另行设计）。

### 6.6 WebDAV 数据表与安全

- `dav_lock`：`id`, `tenant_id`, `space_id`, `node_path`（或解析到 node_id + depth）, `lock_token_hash`/token, `owner_user_id`, `scope`（exclusive/shared）, `depth`（0/infinity）, `timeout_seconds`, `expires_at`, `created_at`；索引 `(space_id, expires_at)`；过期清理（懒清理或 Worker sweep）；锁校验在写操作/MOVE/COPY/DELETE 事务中检查。
- `dav` 访问审计：写操作与认证失败/限流/公开分享下载等记录审计或结构化日志，避免记录文件内容/Token 明文。
- Token scope：建议支持专用 `webdav:read`/`webdav:write` 或复用 `spaces:read`/`spaces:write`（首期实现时为最小改动可复用现有 scope，但在 WebDAV 文档/引导中写明所需 scope；后续放宽/细分）。所有 Token 管理复用现有哈希/过期/撤销/最后使用时间。
- 限流：独立于 API 的 DAV 限流配置（按 Token/客户端 IP/并发连接/PROPFIND 频率/PUT 并发）；反向代理/服务自身双重保护。

### 6.7 测试与验收（WebDAV）

- 集成测试（不依赖外部 WebDAV 客户端也可发 HTTP 方法）：OPTIONS/PROPFIND depth0/1、MKCOL、PUT 新文件/覆盖生成新版本（版本功能落地后）、GET/HEAD/Range、MOVE/COPY 文件、DELETE 进回收站、LOCK/UNLOCK/过期/423、权限 viewer/editor、跨租户/越界路径 404、配额 507、冲突 409、目录树/ETag/LastModified、Token 撤销/过期、Cookie 被拒绝、限流 429/503、流式大文件不整读内存。
- 客户端手工验收：Windows Explorer、macOS Finder、rclone、Cyberduck/Office 至少 2-3 个；Web `/settings/webdav` 启用/未启用状态、复制端点/Token、示例正确。
- 生产 Compose/反向代理：`/dav/` 路由到 DAV 服务、不落 SPA、HTTPS/Basic 安全；未部署 DAV 服务时 `/dav/` 返回 404 且 Web 引导显示未启用。

## 7. 7.1-7.6 共享/发现方向的设计衔接

| 规划项 | 设计要点 | 当前状态 |
| --- | --- | --- |
| 7.1 公开分享增强 | 密码保护（Argon2 哈希 + 短期解锁会话）、访问/下载次数限制、固定版本分享（版本删除/清理保护）、访问计数/最近访问/审计、管理页统计、递归 manifest/aria2；水印/二维码/自定义别名后续 | M11 首期实现；水印/二维码后续 |
| 7.2 内部共享完善 | `/shares` received/outgoing 权限调整/撤销、节点授权写入 UI（从文件详情发起）、目录用户/团队查找、团队空间成员列表/添加/调整/移除、授权边界路径、`access_changed` 审计 | M6 首期 + M11 首期实现 |
| 7.3 文件请求/投递链接 | `file_request` 模型、`/r/{token}` 匿名提交页、受限上传会话/配额/审计/防滥用、可选审核 | 首期已实现公开单文件提交与限制/撤销/审计；管理 UI、可选审核与匿名并发限流增强待续 |
| 7.4 搜索 | 后端名称/类型/大小/时间/所有者/空间过滤，PostgreSQL 索引；后续 trigram/全文/OCR 独立评估；Web `/search` 页面 | 首期已实现元数据搜索；trigram/全文索引待数据量证明后启用 |
| 7.5 WebDAV + CLI | WebDAV 网关（第 6 节）+ Web `/settings/webdav` 引导；Rust CLI 复用 API/Token/OpenAPI | 首期已实现；PROPPATCH/跨空间 MOVE/COPY/>5 GiB PUT/桌面手工验收待后续 |
| 7.6 活动与通知 | 活动时间线、Webhook（签名/重试/死信/事件类型）、站内通知/邮件/IM（可插拔）、权限过滤 | 活动与 Webhook 首期已实现；通知渠道/管理 UI 待后续 |

## 8. M11 分享安全与授权管理首期契约（设计）

### 8.1 公开分享安全

- **扩展字段**（`share_link`）：`password_hash`、`max_downloads`、`download_count`、`max_views`、`view_count`、`pinned_version_id`（可空外键 `file_version(id) ON DELETE SET NULL`）。
- **密码解锁**：`POST /api/v1/public/shares/{token}/unlock { "password": "..." }`；校验 Argon2id 哈希后创建 `share_access_session`（仅存会话 token 的 SHA-256，默认 30 分钟有效，随链接撤销/密码变更清除），响应 `{ accessToken, expiresAt }` 并设置 `Set-Cookie: cf_share_access=<token>; Path=/api/v1/public/shares/{token}; HttpOnly; SameSite=Lax`；非浏览器客户端可使用 `X-Share-Access` 头。密码错误 401 `invalid_share_password`，分享不存在/失效 404。
- **访问控制顺序**：能力 token 存在且未撤销/未过期 -> 节点仍活跃且不在回收站 -> 若设置密码则校验访问会话 -> 校验次数上限 -> 分支返回。次数耗尽与无效链接统一 404。
- **计数**：`GET /api/v1/public/shares/{token}` 成功读取元数据计一次访问（`view_count`）；文件内容/目录归档/子项下载请求开始时计一次下载（`download_count`）；`last_accessed_at` 更新；计数以单条 `UPDATE ... WHERE max IS NULL OR count < max RETURNING` 原子校验，避免并发超发。
- **固定版本**：仅文件分享可设 `pinnedVersionId`，创建时校验版本属于该文件；公开元数据/内容按固定版本大小/类型/blob 返回；`version::delete_version_tx` 与 `prune_versions` 排除被活跃分享固定的版本（手工删除返回 409 conflict）；文件永久删除/回收站清空后分享自然失效（外键 SET NULL，不阻断文件生命周期）。
- **访问统计/管理页**：`GET /api/v1/shares/public-links` 返回 `passwordProtected/downloadCount/maxDownloads/viewCount/maxViews/lastAccessedAt/pinnedVersionId/pinnedVersionNo`；列表不返回明文 token/密码。
- **清单**：`GET /api/v1/public/shares/{token}/manifest?format=json|aria2` 仅文件夹分享；JSON 返回递归条目（路径/大小/类型/更新时间/下载 URL）；aria2 返回 `url` + `out=<relativePath>` 行；受条目/字节上限、密码访问会话与限流约束；不读取对象内容。

### 8.2 内部共享与成员管理

- **目录查找**：`GET /api/v1/directory/users?q=&limit=` 返回当前租户活跃用户（id/displayName/email，去重、`q` 匹配显示名/邮箱，limit 1–50 默认 20）；`GET /api/v1/directory/teams?q=&limit=` 仅返回当前用户所属团队（id/name/role）。均需登录 + `spaces:read`。
- **空间成员**：`GET /api/v1/spaces/{space_id}/members` 返回成员用户（id/displayName/email/role/createdAt），需空间成员身份；写入继续复用 `PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}` 的 owner/admin 与最后 owner 保护。
- **Web 管理入口**：
  - `/shares?tab=outgoing`：节点授权表支持调整权限（viewer/editor/admin）与撤销；“添加节点授权”表单通过目录查找选择用户/团队并指定权限，输入节点方式由文件详情共享对话框承担。
  - 文件详情/分享对话框：内部授权区（admin+ 可见）列出/添加/调整/移除节点授权（已有 `GET/PUT/DELETE /api/v1/grants`）。
  - 团队空间成员区：选择当前用户可管理的团队空间，列出成员并通过目录查找添加/调整/移除；至少保留一个 owner 的冲突以表单错误提示。
- 所有授权/成员写操作继续调用既有领域函数，发送 `access_changed` 并写审计（`grant.set/removed`、`space.member_set/removed`），不新增绕过路径。

## 9. 待确认/后续检查

1. 公开分享水印/二维码、访问分析图表与自定义别名的后续优先级。
2. WebDAV `PROPPATCH`/死属性、跨空间 MOVE/COPY 与 >5 GiB 分片 PUT 的排期。
3. `/shares` 是否扩展为完整用户/团队创建与管理后台（当前仅最少目录查找与授权/成员管理）。
4. 文件请求审核流程、隔离目录与更强匿名限流策略。
