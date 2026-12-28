# cloudfile 部署优化与后续演进设计架构（1-5 项，草案）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 实施中：M1（Web Phase 2）、M2（生产部署闭环首期）、M3（Web Phase 3）、M4（阶段 11 回收站/分享/复制首期）已落地；M5（性能与阶段 12/13）部分实施（`upload-core` workspace 包、Nginx gzip） |
| 日期 | 2026-12-25 |
| 架构基线 | [架构设计 v0.7](architecture.md) |
| 相关文档 | [决策记录 v0.7](decisions.md)、[任务规划 v0.7](roadmap.md)、[Web 界面指南 v0.7](web-ui-guide.md)、[同步协议 v0.7](sync-protocol.md)、[运维手册](operations.md) |
| 覆盖范围 | 优先级 1-5：Web Phase 2、生产部署闭环、Web Phase 3、阶段 11 协作与文件生命周期、性能优化与阶段 12/13 |
| 说明 | 本文档统一描述 1-5 项后续工作的目标架构、接口/数据模型方向、部署拓扑、实施顺序与验收标准；具体字段、路由与配置以实施时的 OpenAPI 契约和代码为准 |

## 1. 背景、基线与会话结论

### 1.1 当前已交付基线

cloudfile 采用 API-first 的模块化单体 + 独立后台 Worker 架构，当前主干（`main` / `80c927e`）已交付：

| 能力 | 当前实现 |
| --- | --- |
| 身份与空间 | OIDC PKCE、本地管理员/应急模式、会话 Cookie、API Token、租户/用户/团队、个人/团队空间、成员角色、节点授权 |
| 文件与传输 | 空间/目录/文件元数据 CRUD 与移动、单次/分片上传、中转/直传、分片续传、代理/预签名/Range 下载 |
| 生命周期 | 过期上传清理、文件清理、配额预占/结算/对账、任务表租约/重试/死信、运维摘要 API |
| 预览 | 独立 `cloudfile-preview` Worker、图片 `sm`/`md` WebP/JPEG、预览状态/内容 API、stale/cleanup；7E 阈值 pack 封口、Range 读取、pack GC 与 API 进程 LRU 热缓存 |
| 同步 | 持久化 `sync_change`/`space_sync_state`、快照/游标增量拉取、SSE 唤醒通知、compaction/prune 维护；Web SSE 缓存失效 |
| Web | Phase 1 应用壳、稳定 ID 路由（`/files/space/{spaceId}[/folder/{folderId}]`）、Windows Fluent 主题（light/dark/system）、文件列表/网格、搜索/排序、新建文件夹、上传抽屉、下载、缩略图、预览灯箱、基础设置/运维总览 |
| 生产加固首期 | Prometheus `/metrics`、`x-request-id`、进程内分类限流与并发槽保护、管理员空间配额读写 API、运维手册、CI（fmt/clippy/test/RustFS 兼容/契约/Web 测试构建） |

### 1.2 当前主要缺口

1. **Web 交互仍停留在 Phase 1**：没有重命名/移动/删除 UI、文件详情抽屉、预览序列导航、批量选择、Toast、拖到主区域上传、上传偏好、API Token 管理、应急模式/配额管理 UI。
2. **生产 Web 交付未闭环**：仓库目前只有 Vite 开发服务 `web-dev`，缺少生产静态镜像、SPA fallback、反向代理配置、生产 Compose profile 与部署验收 E2E。
3. **协作与生命周期能力缺失**：删除为立即释放配额并清理，尚未支持回收站/延迟清理、文件版本、复制、公开分享链接与完整共享 UI。
4. **高级内容能力缺失**：预览仅支持静态图片；无视频首帧、PDF 首页、Office 预览、内容扫描/去重、未知大小流式上传。
5. **客户端生态缺失**：没有 Rust CLI、发布策略、Tauri 桌面端；`upload-core` 仍位于 `web/src/upload-core`，续传元数据使用 `localStorage`。
6. **运维与工程门禁现状**：M17 复杂观测性（OTel/Grafana/告警模板）已取消；保留轻量 `/metrics`、请求 ID 与日志。多实例共享限流/边缘限速已完成，`cargo deny` 与当前源码镜像扫描已在 F0/v0.5.9 进入 CI；F1/v0.5.13 已完成统一配置 schema/严格校验/生成配置文档与模板；`cargo nextest`、SBOM/cosign 与 Playwright E2E 仍待后续（见 [STATUS.md](STATUS.md)）。
7. **验证注意项**：本机资源受限，Rust 全量构建耗时较长；C/B 后已运行定向测试与全 workspace clippy，下一大阶段开始前应补一次完整 `cargo test --workspace --all-targets` 基线。

### 1.3 设计原则与约束

- **API 优先、契约驱动**：Web/CLI/桌面端只消费公开 API；Rust DTO 变更先更新 OpenAPI 与 TypeScript 生成类型，运行契约漂移检查。
- **不造假能力**：后端没有可靠 API 的模块在 UI 中隐藏或标为“规划中/未启用”，不放置无作用的假按钮或假数据。
- **权限与审计贯穿**：所有文件、配额、回收站、版本、分享操作复用统一权限校验与审计；平台管理员能力单独校验。
- **数据真相单一**：PostgreSQL 是元数据/权限/索引/任务真相源；对象存储保存不可变字节；缓存只做加速，不作为真相。
- **容器内开发与运行**：继续保持全部构建、测试、部署在 Docker/Compose 中执行；不要求宿主机安装 Rust/Node/数据库。
- **资源受限环境友好**：避免无必要的重量依赖；媒体转换/内容扫描等能力放在隔离 Worker 或外部服务，按需启用并设资源上限。
- **渐进迁移**：每项能力小步交付、可回滚；Web 现有上传/下载/预览能力在扩展中保持可用。
- **稳定 ID 路由**：Web 规范 URL 继续使用稳定 ID；名称不进入 canonical path；`/home` 保留给未来工作台，`/dav/...` 保留给 WebDAV。
- **公开入口与内部管理分离**：`/metrics`、数据库、对象存储管理口、Worker 不直接暴露公网；外网仅通过反向代理/Web 静态入口访问业务 API。
- **危险操作必须确认**：删除/清空回收站/撤销分享/调整配额等操作有明确影响说明与二次确认。

### 1.4 文档范围与不范围

**范围**：优先级 1-5 的目标架构、模块边界、数据/API 方向、部署拓扑、迁移与验收。

**不范围**：具体逐行代码实现、最终 UI 视觉稿、第三方托管平台（AWS/GCP/阿里云等）的具体 Terraform、跨租户联邦共享、完整移动原生客户端。这些在对应实施阶段单独设计。

## 2. 总体目标架构

### 2.1 目标部署拓扑

```text
                          Internet / 受信网络
                                  │
                          ┌───────▼────────┐
                          │  TLS 反向代理   │  (Caddy/Nginx/Traefik 或云 LB)
                          │  仅暴露 443     │
                          └───┬────────┬───┘
                              │        │
                 ┌────────────▼─┐   ┌──▼──────────────┐
                 │ web (静态)    │   │ /api, /healthz   │
                 │ Nginx/Caddy  │──▶│ /readyz 反向代理  │
                 │ SPA fallback │   └──┬──────────────┘
                 └──────────────┘      │
                                  ┌────▼─────────────┐
                                  │ api (Rust/Axum)  │
                                  │ 业务 API + SSE   │
                                  │ /metrics (内网)  │
                                  └─┬───────┬────────┘
                                    │       │
                      ┌─────────────▼─┐   ┌─▼──────────────┐
                      │ PostgreSQL 18 │   │ S3 兼容对象存储 │
                      │ 状态/任务/同步 │   │ RustFS/S3      │
                      └─────┬─────────┘   └───────▲────────┘
                            │                     │
                ┌───────────┴───────────┐         │
                │ cloudfile worker      │         │
                │ 生命周期/对账/同步维护  │─────────┘
                ├───────────────────────┤
                │ cloudfile-preview     │
                │ 预览生成/清理/pack     │
                └───────────────────────┘

外部可选组件：
  Dex / 企业 OIDC IdP  ◀── api 后端 OIDC 交换
  Prometheus / 日志采集 ──▶ 内网 scrape api /metrics 与容器日志
  备份任务 ──▶ PostgreSQL 逻辑备份 + 对象存储同步复制
```

### 2.2 部署单元职责

| 单元 | 职责 | 对外暴露 | 关键说明 |
| --- | --- | --- | --- |
| `web`（生产新增） | 托管 Vite 构建产物、SPA fallback、`/api`/`/healthz`/`/readyz` 反代 | 经 TLS 代理暴露 | 不代理 `/metrics`；不把 `/dav` 回退到 SPA |
| `api` | REST/SSE、认证、权限、元数据、上传下载编排、同步、配额管理 | 仅内网/反向代理 | 迁移 API 启动时执行；`/metrics` 仅内网抓取；SSE 关闭代理缓冲 |
| `worker` | 生命周期清理、过期上传、配额对账、同步 compaction/prune、后续回收站 purge/版本清理任务 | 仅内网 | 任务租约幂等，可水平扩展 |
| `preview-worker` | 图片/视频/PDF/Office 预览生成、清理、pack 封口/GC | 仅内网 | 隔离媒体解码/转换；后续外部转换器独立进程或服务 |
| `postgres` | 状态、权限、任务、同步、配额、预览索引、版本/回收站/分享元数据 | 仅内网 | 定期逻辑备份；生产不在公网暴露 5432 |
| `rustfs`/S3 | 主 blob、预览单对象/pack、后续版本/复制/分享对象 | 仅内网或通过受控签名入口 | 直传模式下 `CLOUDFILE_S3_PUBLIC_ENDPOINT` 需浏览器可达 |
| 反向代理（推荐部署组件） | TLS 终结、域名/安全头、可选边缘限流、访问日志 | 443 | 与 Web 内置代理可合并，但必须明确边界与超时/缓冲配置 |

### 2.3 同源、认证与数据流

- 浏览器只访问单一站点（`https://<domain>`），Web 静态服务将 `/api/*` 反代到 `api`，Cookie 会话天然同源，无需开放 CORS。
- OIDC 回调地址固定为 `https://<domain>/api/v1/auth/oidc/{slug}/callback`；`CLOUDFILE_WEB_BASE_URL` 指向公网域名；生产开启 `CLOUDFILE_COOKIE_SECURE=true`。
- 直传/预签名上传与预签名下载依赖浏览器可达的 `CLOUDFILE_S3_PUBLIC_ENDPOINT`；若对象存储不暴露公网，必须设置直传/直下关闭或仅允许服务端中转（按配置开关）。设计默认提供两种部署模式：
  - **模式 A（同源中转）**：浏览器只访问站点，上传/下载走 API 流式中转，对象存储完全内网，适合最简生产部署。
  - **模式 B（受控直传）**：对象存储/网关提供受控签名入口，浏览器直传/直下，节省 API 带宽；需正确配置公开 endpoint、CORS 与预签名有效期。
- 大文件流式上传/下载要求反向代理关闭请求/响应缓冲并放大 `client_max_body_size`/超时；SSE `/api/v1/sync/events` 要求 `proxy_buffering off`、长连接超时大于心跳间隔。
- Web 静态资源带内容哈希，长期缓存；`index.html` 禁止缓存，保证发布后立即加载新入口。

### 2.4 配置、密钥与运行基线

- 生产环境通过 `.env`/Compose secrets/平台 Secret 注入，不把真实密钥提交仓库；`.env.example` 维护所有非敏感变量说明。
- 必选基线：`DATABASE_URL`、`CLOUDFILE_S3_*`、`CLOUDFILE_BOOTSTRAP_*`（仅在首次初始化需要，后续可移除或保留幂等）、`CLOUDFILE_WEB_BASE_URL`、`CLOUDFILE_OIDC_*`（如启用 OIDC）、`CLOUDFILE_COOKIE_SECURE=true`。
- 生产默认建议：`CLOUDFILE_LOG_FORMAT=json`、`CLOUDFILE_RATE_LIMIT_ENABLED=true`、合理 `CLOUDFILE_MAX_CONCURRENT_REQUESTS`、Worker 队列与租约按部署实例数配置；限流多实例时在入口代理叠加共享限流。
- 后续可选：`/metrics` 由内网 Prometheus 抓取；OTLP 导出在阶段 8 后续实现后通过环境变量开关启用。
- 部署健康检查：`web` 根路径/静态资源可访问、`api /healthz` 活、`/readyz` 就绪（PostgreSQL + 对象存储）；Compose 为 `api` 提供依赖就绪检查，Worker 以进程存活 + 任务心跳/指标观察。

### 2.5 安全与可观测性基线

- 入口：仅暴露 443；HTTP 80 仅做 301 跳转；管理/指标/数据库/对象存储管理端口不暴露公网。
- 安全响应头：HSTS（在 TLS 代理/静态服务配置）、`X-Content-Type-Options: nosniff`、`Referrer-Policy`、`X-Frame-Options` 或 CSP `frame-ancestors 'none'`（如无嵌入需求）；API 错误不回显内部细节与密钥。
- 请求链路：保留 API `x-request-id` 生成/透传与 tracing span；反向代理记录 request id/耗时；任务/预览 Worker 日志继续带 `task_id` 与 `kind`。
- 指标：API `/metrics` 仅内网抓取；结合 `docs/operations.md` 中死信、队列积压、上传卡住、预览失败、限流压力、数据库抓取失败告警基线；后续根据阶段 11/12 新表增加相应 gauge。
- 审计：配额、回收站清空/恢复、版本删除、分享创建/撤销、管理员应急模式等全部写审计日志。
- 备份：PostgreSQL 逻辑备份与对象存储复制/快照同一时间窗口；恢复后执行迁移与配额/预览对账；定期演练恢复。

## 3. 优先级 1：Web Phase 2 —— 文件管理交互完善

### 3.1 目标与范围

在 Phase 1 应用壳与文件列表基础上，把 Web 补齐为可日常使用的网盘文件管理界面，**不引入伪造的后端能力**。后端已支持文件/文件夹重命名、移动、删除；Phase 2 只需前端交互、状态管理与测试。

范围：
- 文件/文件夹重命名、移动到其他目录、删除（二次确认）
- 文件详情抽屉（元信息 + 快捷操作）
- 预览灯箱：组内上一张/下一张、下载、Esc/方向键、焦点恢复
- 拖拽文件到文件页主区域触发上传（保留上传抽屉队列）
- 列表/网格偏好持久化、Toast 通知、单文件“更多”菜单
- 选择框/批量操作预留（仅支持顺序单文件 API 的批量删除/移动；后端无批量 API 时明确标注“逐个执行”，不做假批量后端）
- 移动端操作布局与触控优化
- 权限集中判断：viewer 只读、editor/admin/owner 可写，API 返回 403/409/404 的错误一致呈现

### 3.2 组件与状态架构

```text
web/src/
  app/
    AppShell.tsx              # 壳、导航、上传抽屉、Toast Provider
    router.tsx                # 路由与登录/管理员守卫
    providers/
      ToastProvider.tsx
      ConfirmDialogProvider.tsx
  features/
    files/
      FilesPage.tsx           # 编排：查询、目录/操作状态
      FileToolbar.tsx         # 面包屑、搜索、排序、视图、刷新
      FileListView.tsx
      FileGridView.tsx
      FileActionMenu.tsx      # Radix DropdownMenu：预览/下载/重命名/移动到/删除/详情
      FileDetailsDrawer.tsx
      PreviewLightbox.tsx     # 复用/扩展 PreviewDialog，支持 prev/next
      FileDropOverlay.tsx     # 页面级拖拽覆盖层
      dialogs/
        RenameDialog.tsx
        MoveDialog.tsx        # 目标空间/目录选择（可复用空间+目录 API）
        DeleteConfirmDialog.tsx
      permissions.ts          # 唯一角色/能力判断入口
    previews/
      usePreviewStatus.ts     # 轮询与重试封装
    uploads/
      UploadDrawer.tsx        # 迁移自 components/UploadManager
  api/
    metadata.ts               # 现有 rename/move/delete 封装（由 workspace.ts 拆分或扩展）
```

状态与数据流原则：
- 服务端状态继续集中 TanStack Query：`["spaces"]`、`["entries", spaceId, folderId]`、`["folder-path", folderId]`、`["preview", fileId, variant]`；写操作成功后失效相关 entries/路径/空间列表（move 影响源与目标两个目录）。
- 本地 UI 状态：选中条目集合、当前预览索引、详情抽屉开关、对话框开关在 FilesPage 内提升管理，组件保持受控。
- URL 查询参数继续保存 `view=grid|list`、`sort=name|size|updatedAt`、`order=asc|desc`、`q=`；列表/网格默认偏好可用 `localStorage` 记住但 URL 参数优先；选择/预览不写 canonical URL。
- 所有变更操作采用 mutation pending/disabled 防重复提交；错误映射为稳定中文提示并展示服务端错误 message；成功后 Toast + 刷新。
- 权限判断集中在 `features/files/permissions.ts`（及后续共享权限 helper），移除页面内散落角色字符串比较。

### 3.3 现有 API 复用矩阵

| 操作 | API（已存在） | 说明 |
| --- | --- | --- |
| 重命名文件/文件夹 | `PATCH /api/v1/files/{file_id}`、`PATCH /api/v1/folders/{folder_id}` | body `{ name }`；处理 409 冲突/400 校验 |
| 移动文件/文件夹 | `POST /api/v1/files/{file_id}/move`、`POST /api/v1/folders/{folder_id}/move` | 目标空间/父目录；禁止移动文件夹到自身/后代由后端校验，前端尽量限制选择器 |
| 删除文件/文件夹 | `DELETE /api/v1/files/{file_id}`、`DELETE /api/v1/folders/{folder_id}` | 二次确认；阶段 11 前为立即删除/清理语义，文案如实说明 |
| 新建文件夹 | `POST /api/v1/spaces/{space_id}/folders` | 已存在 |
| 目录/空间列表 | `GET /api/v1/spaces`、`GET /api/v1/folders/{id}`、`GET / .../entries` | 用于移动目标选择与面包屑 |
| 上传 | 复用 `upload-core` 现有上传 API | 抽屉队列、直传/中转/分片/续传保持不变 |
| 下载 | `POST /api/v1/files/{file_id}/download` + ticket 下载 | 复用 Phase 1 逻辑 |
| 预览 | `/preview/{variant}/status` 与内容接口 | 灯箱按需请求 `md`，列表使用 `sm` |

移动目标选择器设计需避免拉取全库目录：优先允许选择当前可访问空间 + 通过面包屑/子目录逐步浏览选择目标目录，或展示当前空间目录树（按需加载子目录）。若后续需要跨空间完整目录搜索，再设计后端目录树查询 API。

### 3.4 交互、可访问性与响应式

- 列表行：单击选中，双击/Enter 打开文件夹或预览；空格切换选择；上下方向键移动焦点；操作菜单支持键盘与 Esc 关闭。
- 右键/更多按钮打开上下文菜单；破坏性操作（删除）必须确认，说明对象名、数量与当前删除语义。
- 预览灯箱：支持 Esc 关闭、左右方向键切换同目录可预览图片、下载按钮、关闭后焦点回到触发元素；图片加载失败保留下载入口。
- 拖拽覆盖整个主工作区显示“释放以上传到当前目录”；只接受有写权限角色；拖拽不改变已有队列任务的 target space/folder。
- 失败/空/加载态：首次加载骨架、切换目录 loading、403/404 明确说明、重试按钮、Toast 失败提示不阻塞浏览。
- 移动端：顶部命令栏折叠、操作菜单触控区域 ≥ 40px、卡片/列表自适应，文件详情抽屉改为底部/全屏抽屉。

### 3.5 测试与验收

- Vitest + Testing Library：列表/网格切换与持久化、搜索过滤/排序、新建文件夹、重命名/移动/删除成功与错误、viewer 禁用态、预览上一张/下一张与键盘 Esc/方向键、详情抽屉、Toast。
- 不回归 Phase 1 13 个测试；`pnpm typecheck && pnpm build && pnpm test` 通过。
- 验收：
  - editor/admin/owner 可完成重命名/移动/删除且有确认与成功/失败反馈；
  - viewer 不出现可写操作；
  - 切目录/上传/预览/下载无回归；URL 刷新仍恢复目录与视图参数；
  - 移动端/桌面端基本可用，无假按钮。

## 4. 优先级 2：生产部署闭环

### 4.1 生产 Web 静态服务设计

新增生产 Web 镜像（建议多阶段构建）：
- `docker/prod/web.Dockerfile`：
  - build 阶段使用现有 Node/pnpm 版本，`pnpm install --frozen-lockfile` + `pnpm build`，产物 `web/dist`；
  - runtime 阶段使用非 root Nginx（或 Caddy）静态服务，仅包含 `dist` 与站点配置。
- 站点配置（概念如下，实施时根据所选服务器落地）：

```nginx
server {
  listen 8080;
  root /usr/share/nginx/html;

  location /api/ {
    proxy_pass http://api:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_request_buffering off;   # 大文件流式上传
    proxy_buffering off;           # 下载流式转发
    proxy_read_timeout 300s;
    client_max_body_size 0;
  }
  location = /healthz { proxy_pass http://api:8080; }
  location = /readyz  { proxy_pass http://api:8080; }

  # 静态资源长缓存；index.html 不缓存
  location /assets/ { add_header Cache-Control "public, max-age=31536000, immutable"; try_files $uri =404; }
  location / { add_header Cache-Control "no-cache"; try_files $uri /index.html; }
}
```

需要特别注意：
- `/metrics` 默认不通过 Web 暴露，仅内网 API 端口/网络抓取；如确需域名路径需额外访问控制，不纳入默认配置。
- `/dav/...` 未来由独立 WebDAV 服务路由，不进入 SPA fallback；当前 `/api/*` 未匹配路径应返回 API/代理 404，不返回 `index.html`。
- SSE 需要关闭缓冲并配置足够读超时（大于 `/api/v1/sync/events` 心跳周期）；静态配置需测试 `/files/...`、`/settings`、`/admin/overview` 深链刷新均返回 `index.html`。
- 上传大文件不能受 Nginx 默认 1m body 限制；同时限制过大请求/超时由 API 层配额/策略处理。

### 4.2 Compose 生产 profile 设计

保留现有开发 `app` profile 与 `web-dev` 不破坏开发体验；新增 `prod`/`production` profile 或 `deploy/compose/compose.yaml`：

| 服务 | 生产配置要点 |
| --- | --- |
| `web` | 构建生产镜像；内部端口 8080；仅反向代理可访问；健康检查根路径/`/healthz` |
| `api` | 不发布 8080 到宿主公网（可绑定 `127.0.0.1` 供本机调试或仅内网）；启动迁移；`restart: unless-stopped`；资源限制 |
| `worker` | 不发布端口；同数据库/对象存储/配置；与 API 分开部署与重启 |
| `preview-worker` | 不发布端口；受限资源；不挂载宿主敏感目录；非 root（若镜像支持） |
| `postgres` | 命名卷 + 备份挂载；仅内网；强随机密码（非默认 dev 密码） |
| `rustfs`/S3 | 仅内网或受控网关；强随机密钥；持久卷；备份策略 |
| `dex`（可选） | 仅需要内置测试/开发 OIDC 时启用；生产通常对接外部 IdP，关闭 Dex profile |

反向代理作为部署文档的推荐组件（可由云 LB/现有 Nginx/Caddy 提供），不强行绑定单一供应商；compose 内部 Web 也可直接作为内网静态服务由外部代理终止 TLS。

### 4.3 部署模式与配置清单

**模式 A：同源中转（默认最简）**
- 默认关闭直传直下或在无公网 S3 endpoint 时自动回退代理；对象存储完全内网；
- 反向代理/Web 配置放宽客户端 body 限制、关闭缓冲、长超时；
- 适用于资源有限、对象存储不暴露公网的部署。

**模式 B：受控直传**
- 为对象存储配置仅签名访问的公开域名/反向代理与 CORS，`CLOUDFILE_S3_PUBLIC_ENDPOINT` 指向浏览器可达地址；
- 预签名 URL TTL 保持短时（默认 15 分钟可配置）；限制允许的 method/headers；
- 反向代理不暴露 bucket 管理面/读取任意对象；只允许签名 URL 或专用只读路径。

**生产必须检查配置**：
- `CLOUDFILE_WEB_BASE_URL=https://<domain>`、OIDC redirect URI 一致；
- `CLOUDFILE_COOKIE_SECURE=true`；
- 非默认数据库/对象存储凭据；非默认本地管理员密码或生产禁用本地管理员（保留应急流程需评估）；
- `CLOUDFILE_LOG_FORMAT=json`；Worker 队列/租约/sweep 间隔；
- 限流开启并配置入口代理限流（多实例共享）；
- 备份任务/存储卷已配置；`/metrics` 仅内网可访问。

### 4.4 发布、回滚与运维流程

- 构建版本化镜像（tag/commit）；发布前健康检查依赖、运行迁移（向后兼容迁移优先：先加列/表再切换读写，破坏性清理延后）。
- 发布顺序：数据库迁移兼容 → `api` → `worker`/`preview-worker` → `web`；反向代理切换流量前验证 `/readyz`。
- 回滚：镜像回退；数据库迁移坚持 expand/contract 原则，避免单步不可回滚；对象存储 key 不可变，避免原地覆盖。
- 备份与恢复遵循 `docs/operations.md`；发布前做 PostgreSQL + 对象存储同一时间窗口备份；恢复后检查 `cloudfile_db_available`、任务死信与预览状态。
- 运维可见性：反向代理访问日志、API JSON 日志（含 `x-request-id`）、`/metrics`、`/api/v1/admin/ops/summary`。

### 4.5 Playwright 基础 E2E 与 CI 门禁

- 新增 Playwright 配置与核心旅程：登录（本地管理员/OIDC 至少本地管理员）、进入空间目录、新建文件夹、上传文件、预览图片、重命名/移动/删除、刷新深链、退出登录；管理员查看运维摘要与配额接口/页面。
- E2E 环境通过 Compose 启动（PostgreSQL + RustFS + API + Worker + 预览 Worker + 生产 Web 静态服务），使用专用测试数据与清理策略；不依赖宿主安装浏览器之外的系统工具（容器内运行）。
- CI 在现有 backend + contract-and-web 基础上增加：
  - 生产 Web 镜像构建与 SPA fallback 冒烟；
  - Playwright E2E 任务（可先手动触发/独立 job，避免拉长每次 PR 时间）；
  - 后续补 `cargo nextest`、SBOM/cosign；`cargo deny` 与镜像扫描已在 F0/v0.5.9 接入。
- `web/package.json` 增加契约与前端质量脚本（如 `validate:api` 生成类型漂移检查），与 CI 对齐。

### 4.6 验收

- `docker compose --profile prod up`（或文档指定命令）后，仅通过反向代理/站点域名即可完成登录、浏览、上传、下载、预览、SSE 同步刷新；刷新任意 `/files/...`、`/settings`、`/admin/*` 不 404。
- 数据库/对象存储/Worker/指标不暴露公网；生产配置无默认开发密钥。
- 模式 A 与模式 B 至少各完成一次上传/下载冒烟验证。
- 备份恢复演练与回滚路径有文档记录；CI 中 E2E 核心流程可运行。
- 部署手册与 `.env.example` 完整同步。

## 5. 优先级 3：Web Phase 3 —— 设置与管理后台完善

### 5.1 路由与页面

| 路由 | 页面 | 权限 | 依赖 API |
| --- | --- | --- | --- |
| `/settings` | 个人设置：账户、外观（已有）、API Token、上传偏好、会话 | 登录用户 | 已有 auth API + 前端本地偏好 |
| `/admin/overview` | 运维总览：任务计数、死信、活跃/过期上传（已有） | 平台管理员 | `GET /api/v1/admin/ops/summary` |
| `/admin/quota` | 空间配额查询/调整 | 平台管理员 | 已有 `GET/PUT /api/v1/admin/spaces/{space_id}/quota`；需要管理员空间查询能力（见 5.3） |
| `/admin/emergency` | 应急模式状态/激活/解除 | 平台管理员（按现有 API 规则，本地管理员操作约束由后端校验） | 已有 `/api/v1/admin/emergency-mode` |
| `/admin/tasks` | 任务查询/死信重放 | 平台管理员 | 依赖新增任务管理 API（本阶段先隐藏/禁用入口，不造假） |
| `/admin/uploads` | 上传会话明细 | 平台管理员 | 依赖新增上传管理查询 API（后续） |
| `/admin/users` | 用户/团队管理 | 平台管理员 | 依赖管理 API（后续） |
| `/admin/audit` | 审计日志检索 | 平台管理员 | 依赖审计查询 API（后续） |

导航显示规则：平台管理员可见 `/admin/*` 有效入口；普通用户直接访问返回 403/无权限状态；未具备 API 的模块不显示或明确标注“暂未开放/依赖后续 API”，不渲染假数据。

### 5.2 个人设置设计

- **账户**：显示名称、邮箱、登录方式、平台角色（已有）。会话为 HttpOnly Cookie，不展示/存储 OIDC token。
- **API Token**：
  - 列表：名称、前缀、scopes、createdAt/expiresAt/lastUsedAt/revokedAt/状态（使用现有 `GET /api/v1/auth/api-tokens` 返回字段，具体以 schema 为准）；
  - 创建：名称、scopes（按后端允许值选择）、可选过期时间；提交后服务端仅返回一次明文 token，页面用一次性对话框展示并提供复制按钮，关闭后不再显示；明文不写入 localStorage/query/log；
  - 撤销：二次确认，成功后刷新列表；错误/过期 token 场景提示清晰。
- **外观**：保留 Fluent/Material/Apple 主题包与 light/dark/system 切换、持久化与无闪烁。
- **上传偏好**：默认上传方式（自动/中转/直传）与并发数；保存在浏览器本地偏好，传入 `upload-core` 的上传调用；默认受服务端直传开关/能力约束，直传不可用时有明确回退/禁用提示。
- **会话**：退出登录；如处于应急模式会话则显示状态提示。

### 5.3 管理后台设计

- **运维总览**：保留现有摘要卡片/死信表/手动与自动刷新；增加最近更新时间及链接到配额/应急模式页面。
- **配额管理**：
  - 现有后端已有按 `space_id` 查询/更新接口；但平台管理员当前没有列出所有空间的 API。若 `GET /api/v1/spaces` 只返回当前用户可见空间，无法支撑完整管理界面。
  - 方案：新增管理员空间列表 API（例如 `GET /api/v1/admin/spaces?limit=&cursor=&q=`，返回 `spaceId/name/tenant/kind/owner/quotaBytes/usedBytes/reservedBytes`，仅平台管理员），并复用/扩展现有配额 PUT 接口；OpenAPI 与生成类型同步更新。若暂不新增列表 API，页面只能提供按 spaceId 查询/调整或从当前管理员可见空间中选择，不能伪造全量空间列表。
  - UI：空间列表/搜索、配额与用量/预留进度展示、调整配额对话框（展示当前用量与风险提示）、成功/失败 Toast、审计提示。
- **应急模式**：读取当前状态、显示激活原因/时间/范围，按后端规则提供激活/解除操作与二次确认；说明影响范围与审计。
- **管理员守卫**：路由 beforeLoad / 页面级双重校验平台管理员身份；API 403 统一错误态；非管理员不显示管理后台导航。
- **状态与测试**：令牌/配额/应急模式 mutation 后刷新对应 query key；错误 400/403/404 展示服务端消息；组件测试覆盖 token 仅显示一次、撤销确认、配额调整校验、非管理员拒绝。

### 5.4 验收

- 平台管理员可查看并安全创建/撤销 API Token（明文仅展示一次），非管理员不可访问管理后台。
- 管理员可查看/调整空间配额并看到最新用量与审计结果（依赖管理员空间列表 API）。
- 应急模式状态可查看并按权限操作；未实现模块不出现假按钮/假数据。
- 主题/显示模式/上传偏好持久化生效；`pnpm typecheck/build/test` 与契约检查通过。

## 6. 优先级 4：阶段 11 协作与文件生命周期

### 6.1 目标

将当前“删除即释放配额并清理候选”的简单生命周期，演进为可恢复、可版本化、可分享的协作体系；所有能力都有明确权限、配额、审计、清理与同步语义。

### 6.2 回收站（Trash）

**数据模型方向**（新增迁移，例如 `0007_trash_versions_shares.sql`，最终拆分以实施为准）：
- `file` / `folder` 增加或复用 `deleted_at` 语义，并补充 `deleted_by`、`purge_after`、`deleted_from_parent_id` 等字段；或独立 `trash_entry` 索引表记录被回收的根节点与原始位置。
- 删除文件夹时采用子树一并进入回收站：记录被删除的根节点与 `deleted_at`；子项继承不可见（普通列表过滤祖先删除的子树），避免对海量子节点逐行写额外字段；子节点恢复时依赖祖先状态校验。
- 回收站保留期由配置 `CLOUDFILE_TRASH_RETENTION_DAYS`（默认如 30 天，可配置）决定，到期由 `trash.purge` 任务物理清理。

**语义决策（需要评审确认）**：
- 进入回收站后，文件数据仍占用对象存储与空间配额，直到 purge 才释放配额并清理 blob/预览；这符合“可恢复”保证，但会改变当前删除即释放配额的行为。迁移时需在发布说明明确，并调整旧测试/用户预期。
- 恢复时若原父目录已删除或目标父目录不存在，恢复失败并给出明确原因（或恢复到空间根目录由产品确认，默认不静默改变位置）。
- 配额保护：恢复不新增字节占用（配额已计入）；若未来 purge 释放后再恢复不可能，无需额外配额校验。若删除期间管理员调低配额导致 used > quota，允许恢复但不允许新上传（由上传预占校验处理）。

**API 方向**：
- `DELETE /api/v1/files/{file_id}`、`DELETE /api/v1/folders/{folder_id}`：默认移入回收站（不再立即物理清理）；从回收站彻底删除使用专用接口。
- `GET /api/v1/trash?limit=&cursor=`：列出当前用户可见/管理的回收站条目（按权限过滤；管理员/所有者可见团队空间回收站范围需规则明确）。
- `POST /api/v1/trash/{entry_id}/restore` 或 `POST /api/v1/files/{file_id}/restore`、`POST /api/v1/folders/{folder_id}/restore`：恢复。
- `DELETE /api/v1/trash/{entry_id}` / `DELETE /api/v1/trash`：单个永久删除/清空回收站（需确认，写审计）。
- 任务：`trash.purge`（按保留期/手动永久删除触发 `file.purge`/`blob.cleanup`/`preview.cleanup`），幂等；配额 `release` 台账在 purge 时记录。
- 同步与权限：删除事件继续以 delete/墓碑同步给普通目录消费者；回收站变化需要明确同步语义（新增 `trashed`/`restored` 事件类型或独立 trash 查询刷新），并处理权限撤销时清理回收站可见性；共享/成员变更继续 `access_changed`。

**Web**：
- 侧边栏“回收站”入口启用；路由建议 `/trash`（独立应用视图，不占用 `/files` 稳定 ID 路由）。
- 列表展示名称/原位置/删除时间/剩余保留天数/大小；支持恢复、永久删除、清空回收站；viewer/权限规则：仅拥有源位置写权限或空间管理权限的用户可恢复/删除，后端强制校验。
- 删除确认文案区分“移入回收站”和“永久删除”；Toast/错误态/空态完整。

**清理任务与成本**：purge 删除 blob 时需检查是否仍被文件/版本/复制/分享引用；预览清理继续复用 `mark_blob_previews_stale`/`preview.cleanup`；批量清空回收站时分批入队避免大事务。

### 6.3 文件版本

**目标**：支持覆盖更新文件内容并保留历史版本，可查看/下载/恢复/删除旧版本；配额与清理逻辑一致。

**数据模型方向**：
- `file_version` 表：`id`、`tenant_id`、`file_id`、`version_number`（文件内单调递增）、`blob_id`、`size_bytes`、`content_type`、`checksum_*`、`created_by`、`created_at`、`is_current`/或由 `file.blob_id` 指向当前版本。
- 当前 `file.blob_id` 保持指向当前内容，减少读路径改造；版本表保存历史/全部版本引用。上传新版本需创建新 blob 并原子切换 `file.blob_id` + 版本记录 + 同步事件 + 配额结算（配额按各版本占用计费还是仅当前版本计费为待评审决策；默认建议所有保留版本占用空间配额，避免无限版本绕过配额；超过保留数量/天数由 `version.prune` 策略处理）。
- 保留策略：可配置每文件保留最近 N 个版本/保留天数；旧版本过期由 `version.cleanup` 任务清理，清理时释放版本占用配额并回收无引用 blob/预览。

**API 方向**（需在实施前补 OpenAPI）：
- 列表：`GET /api/v1/files/{file_id}/versions`
- 上传新版本：复用上传会话模型，增加替换/新版本目标参数（如 `fileId` + `mode=replace`），仍支持中转/直传/分片/续传，完成时校验文件权限并提交新版本；
- 下载历史版本：`POST /api/v1/files/{file_id}/versions/{version_id}/download` 或带 `versionId` 的下载参数，复用下载票证/权限/审计；
- 恢复旧版本：`POST /api/v1/files/{file_id}/versions/{version_id}/restore`（将旧版本内容作为新版本或切换当前版本，策略明确）；
- 删除旧版本：`DELETE /api/v1/files/{file_id}/versions/{version_id}`（当前版本不可直接删除，需通过文件删除/回收站）。

**Web**：文件详情抽屉显示版本列表/历史，支持下载/恢复；文件行操作增加“上传新版本”；不展示未接通的旧版本清理假按钮。

**同步与配额**：新版本提交/恢复需追加同步 upsert（文件大小/更新时间变化）并触发预览重新生成（旧预览 stale/cleanup）；配额台账记录 version 相关结算/释放；空间用量口径最终以 `space_quota.used_bytes` 与对账任务为准。

### 6.4 复制

**目标**：同空间或跨可访问空间复制文件/文件夹，权限校验与冲突命名策略明确。

- 文件复制：新文件元数据 + 新 blob 引用/对象复制；可异步 `file.copy` 任务处理大文件/对象复制，完成后写元数据/同步事件/配额结算；失败回滚/清理中间对象。
- 文件夹复制：递归复制子树（创建新 folder/file 节点与 blob 引用），大目录使用任务批处理/进度查询；目标路径冲突按策略自动重命名或返回 409（产品决策，默认返回可读冲突/或提供 overwrite 参数，不静默覆盖）。
- 配额：复制目标空间需预占/校验配额；若对象存储支持服务端 copy 可避免重复传输，但空间计费按逻辑大小；blob 引用计数必须保证删除/回收站 purge 安全。
- 同步：复制产生新节点 upsert 变更；父目录 seq 单调；跨空间复制分别触发目标空间变更。
- API 方向：`POST /api/v1/files/{file_id}/copy`、`POST /api/v1/folders/{folder_id}/copy`，body 包含目标 `spaceId`/`parentId`/可选 `name`/`conflictPolicy`；大目录可返回任务/操作 ID 并支持状态查询。
- Web：操作菜单提供“复制到…”，复用移动目标选择器（目标选择限制可写空间/目录）；冲突反馈清晰。

### 6.5 公开分享链接与更完整协作

- **空间内协作者/授权 UI**：复用已有空间成员角色 API（`/api/v1/spaces/{space_id}/members/{user_id}`）与节点 grant API（`/api/v1/grants/{node_type}/{node_id}/{grantee_type}/{grantee_id}`），在文件详情/空间设置中提供成员管理、授权/撤销 UI（按角色权限显示）；跨租户共享默认不放开，后续专项评估。
- **公开分享链接**（外部只读访问）：
  - 表 `share_link`：`id`、`tenant_id`、`node_type/node_id`、`token_hash`（仅存哈希，不明文落库）、`permission`（read/download 等）、`expires_at`、`revoked_at`、`created_by`、`created_at`、`last_accessed_at`、可选 `password_hash`（若后续支持密码，首期可仅支持过期/撤销）。
  - API：`POST /api/v1/nodes/{node_type}/{node_id}/share-links` 创建（返回一次性 token/URL）、`GET .../share-links` 列表（不含明文 token）、`DELETE /api/v1/share-links/{link_id}` 撤销；公开只读访问接口（如 `GET /api/v1/public/shares/{token}` 元数据、`GET /api/v1/public/shares/{token}/content` 或下载票证）使用独立限流/审计，不复用浏览器 Cookie 鉴权，不暴露其他节点。
  - 分享内容：文件只读下载/预览；文件夹分享只读浏览/下载（是否需要递归 listing 分页与单文件下载 token 需设计）。禁止上传/删除/修改；撤回立即生效；过期/撤销返回稳定 404/410 语义。
  - 安全：token 高熵随机、URL 不进入日志明文（代理/应用日志脱敏）、限流与防枚举、下载审计记录 `share_link_id`、内容安全策略不用域名泄露 Referer。
- **共享视图/回收站视图**：侧边栏“共享”入口在 API 完成后接入：列出我创建/收到的分享链接与可访问权限范围；回收站见 6.2。
- **任务、同步与审计**：新增 `file.purge`/`trash.purge`/`version.cleanup`/`copy`/`share.cleanup` 任务类型遵循现有任务表；所有操作审计 action 命名统一（如 `file.trashed`/`file.restored`/`file.purged`/`share_link.created`/`share_link.revoked`）。

### 6.6 迁移、兼容与验收

- 迁移采用 expand/contract：先加表/列与后台回填，再切换删除/下载/预览读逻辑；旧客户端创建/删除语义在过渡期明确（默认删除转为移入回收站可能导致旧测试/客户端预期变化，需要在发布说明与 OpenAPI 文档标注）。
- 保留现有 blob 引用完整性约束；删除/恢复/版本清理/分享撤销后运行配额对账与预览 stale/cleanup；同步日志/快照测试覆盖 trash/restore/version/copy 变更。
- 验收：
  - 文件/文件夹删除可恢复，过期/手动永久删除后才释放配额与清理对象；回收站权限隔离正确；审计完整。
  - 历史版本可创建、列出、下载、恢复、删除；分片/直传新版本与续传保持可用；配额与 blob 清理无泄漏。
  - 复制/分享链接在权限、配额、撤销与限流下行为正确；非授权访问不可枚举/读取。
  - 相关 SQLx 集成测试、OpenAPI/生成类型、Web 组件测试通过。

## 7. 优先级 5：性能优化与阶段 12/13

### 7.1 指标驱动的性能基线

- 以 `/metrics`（HTTP、任务、上传、预览、pack、配额、限流）和 `admin/ops/summary` 建立基线；为同步/回收站/版本/分享新增 gauge 与任务耗时摘要（如需要，可扩展 HTTP/任务耗时指标，但避免高基数标签）。
- 性能工作必须先有可复现基准/观测指标，再决定阈值；不在没有指标时引入重量组件。
- 关注指标：任务 available/leased/dead、最老可用任务年龄、上传过期/卡住、配额漂移次数、预览 failed 比例/生成耗时、pack 封口对象数与大小、同步日志增长/compaction 次数、HTTP 5xx/429、存储错误。

### 7.2 同步与预览 pack 性能演进

**同步优化候选**（在 `docs/sync-protocol.md` 与指标基础上逐步启用）：
- 同节点短时间多次变更折叠（upsert 合并）与 tombstone 清理策略；
- `sync_change` 大规模分区/旧分区归档清理、索引优化、快照物化/分页缓存；
- 通知合并/去抖与慢客户端背压，客户端拉取去抖；
- 多实例 SSE 通知扩展（若 LISTEN/NOTIFY 连接/扇出成为瓶颈，再评估共享广播层）。

**预览 pack 演进**：
- 为 pack 增加明确头部/索引（magic、version、asset 数、偏移/长度、校验），便于校验、诊断与未来随机访问；当前顺序拼接受 `preview_asset` 索引即可读取，头部索引不是首期必需。
- 调整阈值/最大 pack 大小/清理策略；pack 级指标（数量、大小、读取延迟）驱动；
- 热缓存 key/revision 失效继续保证正确性；评估缓存内存上限与命中率，不把缓存作为唯一真相。

### 7.3 阶段 12：高级传输与内容服务

- **视频首帧 / PDF 首页预览**：保持在 `cloudfile-preview` 隔离 Worker 或独立转换进程；引入受控媒体工具链前先评估镜像体积/构建时间/沙箱资源限制；输入大小/时长/页数/像素上限；失败回退类型图标；状态机复用 `preview_asset`（扩展 variant/规格版本）与 `preview.cleanup`。
- **Office 文档预览**：独立转换 Worker（LibreOffice headless/等价）异步转 PDF/HTML 后再生成预览；严格资源/超时限制、无外网、非 root、任务幂等；不阻塞上传/下载；按部署可选启用。
- **未知大小流式上传**：按原决策与架构 6.4，支持带 `max_bytes` 上限的流式追加/中转上传；配额按实际写入限额预占/结算；超限中断与清理；OpenAPI 契约与 Web upload-core 适配。
- **字节级断点续传 / `tus` 评估**：当前逻辑分片在对象存储 Multipart 上续传；评估客户端字节级断点/`tus` 协议是否必要，优先保持 API 统一与对象存储原生分片，不重复造两套会话。
- **内容安全扫描钩子**：上传完成后异步任务调用可插拔扫描器（ClamAV/外部 ICAP/自研接口），记录扫描状态（pending/clean/infected/error）与隔离/阻断策略；扫描失败可观测且不影响主链路上传可用性（按策略可延迟可见）；Web 显示扫描状态/下载拦截说明。
- **内容指纹与去重**：可选 BLAKE3 内容指纹字段（O2 扩展位）；新上传与已有 blob 匹配时复用 blob（引用计数安全），但保持逻辑文件大小计费/配额语义清晰；去重只做跨同租户/受控范围，避免跨租户侧信道。
- **WebDAV**：独立入口 `/dav/...` 与独立认证（API Token/应用专用密码），按路径解析到稳定 ID 并复用元数据/权限/上传/下载/审计；不复用浏览器 Cookie；按依赖与优先级后续阶段实施。

### 7.4 阶段 13：客户端与生态

- **`upload-core` 独立包化 + IndexedDB**：从 `web/src/upload-core` 抽为 workspace 包（无 React 依赖），续传元数据由 `localStorage` 升级为 IndexedDB（配额/事务/清理策略），供 SPA 与 Tauri 共用；测试覆盖续传恢复、并发、取消、直传回退。
- **Rust CLI**：基于 OpenAPI 契约与 API Token，提供登录/配置、上传（分片/续传/直传）、下载、目录操作、回收站/版本/分享管理、同步增量基础、脚本友好的输出/退出码；不在 CLI 内置浏览器 Cookie。
- **OpenAPI SDK 发布策略**：以提交的 `openapi/openapi.json` 为单一源生成/维护 RN/TS 类型与 Rust/其他语言 SDK（按需求逐步）；契约兼容检查纳入 CI。
- **Tauri 2 桌面端**：复用 SPA、`upload-core` 与统一同步协议（snapshot → SSE/轮询 → 拉取 → 本地事务应用 + cursor）；桌面端本地同步库/缓存独立于服务端；支持离线浏览/队列/重试，安全存储 API Token。
- **移动端 PWA 评估**：利用现有响应式 Web + Web Push/后台同步限制评估；原生移动端按需求后续再启动。

### 7.5 验证与验收

- 性能优化每项以指标前后对比和回归测试证明收益，不降低正确性/一致性。
- 视频/PDF/Office 预览满足输入/资源/超时/安全隔离约束，失败不影响主链路上传下载。
- 未知大小上传/去重/扫描各有功能开关、上限、配额/TTL/清理策略与审计。
- CLI/桌面端可完成核心上传、下载、续传、预览与增量同步流程；`upload-core` 包测试独立通过。

## 8. 实施阶段、依赖与质量门禁

### 8.1 建议里程碑

| 里程碑 | 内容 | 依赖 | 主要交付 |
| --- | --- | --- | --- |
| M1 | Web Phase 2 文件管理交互 | 现有 API | 重命名/移动/删除、详情抽屉、灯箱导航、Toast、拖拽、测试 |
| M2 | 生产部署闭环 + 基础 E2E | M1 建议先完成（也可并行静态服务部分） | 生产 Web 镜像/配置、Compose prod profile、部署文档、Playwright 核心流程、CI |
| M3 | Web Phase 3 设置与管理后台 | M2/管理员空间列表 API 决策 | API Token UI、配额 UI、应急模式 UI、权限守卫、测试 |
| M4 | 阶段 11 协作与生命周期 | 数据迁移与语义决策 | 回收站、版本、复制、分享链接、成员/授权 UI、相关 API/任务/同步/审计/Web |
| M5 | 性能优化 + 阶段 12/13 | 指标与 M4 数据模型稳定（部分可并行） | 同步/pack 调优、视频/PDF/Office、流式上传、扫描/去重、upload-core 包、CLI/桌面端评估与实现 |

### 8.2 开工前门禁与每阶段门禁

- 开工前：运行一次完整 `cargo test --workspace --all-targets`（资源受限环境可分后台执行）、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、OpenAPI 契约检查、Web 检查，确认当前 `main` 基线。
- 每阶段合并前：
  - Rust：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、受影响测试/最终全量测试；
  - 契约：`make COMPOSE="sudo docker compose" contract-check`（或等价容器内命令），更新 `openapi/openapi.json` 与 `web/src/api/schema.d.ts` 并检查漂移；
  - Web：`pnpm typecheck && pnpm build && pnpm test`；
  - 涉及容器/部署：Compose 配置校验、生产镜像构建、SPA fallback 与健康检查冒烟；
  - 涉及数据迁移：expand/contract 可回滚、SQLx 迁移测试、备份/恢复注意项更新。

### 8.3 主要风险与缓解

| 风险 | 缓解 |
| --- | --- |
| 回收站改变删除即释放配额语义，旧测试/客户端预期变化 | 迁移前明确决策并写发布说明/OpenAPI 文档；分阶段加表与切换；测试覆盖配额对账与清理任务 |
| 文件夹回收站/复制/版本递归操作过大导致长事务 | 批量/异步任务、幂等键、分批处理、进度/状态查询，避免阻塞请求 |
| 版本/复制/去重造成 blob 引用与配额泄漏 | 统一 blob 引用计数/引用查询、清理前校验、定期配额对账与审计测试 |
| 分享链接泄露/枚举 | 高熵 token、只存哈希、日志脱敏、独立限流、撤销即时生效、审计 |
| 媒体/Office 转换依赖体积与安全 | 隔离 Worker/转换进程、非 root/无外网/资源限制、按需启用、不阻塞主链路 |
| 生产部署对象存储直传网络复杂 | 默认提供同源中转模式 A；直传模式 B 明确公开 endpoint/CORS/签名限制与验收 |
| 多实例限流/SSE 扩展性 | 入口代理限流、按指标评估共享广播层，先保持单实例正确性 |
| 2 核环境构建耗时导致回归发现滞后 | 小步提交、定向测试先行、最终全量门禁；关键阶段使用后台任务与增量缓存 |

## 9. 待确认决策清单

在进入 M1-M5 实施前，建议项目负责人确认：

1. **生产反向代理与 Web 静态服务选型**：Nginx（unprivileged）还是 Caddy；TLS 是否由外部代理/云 LB 终止；是否需要仓库内提供反向代理容器。
2. **生产直传默认策略**：默认同源中转模式 A，还是默认配置受控直传模式 B。
3. **回收站配额语义**：确认回收站保留期间继续占用配额、purge 时释放；保留期默认值与管理员是否可配置。
4. **版本配额与保留策略**：所有历史版本计入配额还是仅当前版本；默认保留版本数量/天数与自动清理策略。
5. **管理员空间列表 API**：是否在 M3 增加 `GET /api/v1/admin/spaces` 以支撑配额管理 UI；任务/上传/审计等扩展管理 API 的优先级。
6. **分享链接范围**：首期只读文件/文件夹 share link 是否需要密码保护；跨租户共享仍不开放。
7. **E2E 与 CI 资源策略**：Playwright 是否放在每次 PR 还是定时/手动 job；`nextest`/`cargo deny` 引入时间。
8. **阶段 12 媒体链**：视频/PDF/Office 预览的启用优先级与可接受镜像体积/外部服务依赖；内容扫描是否对接外部扫描器。

## 10. 文档维护

- 本文档为 1-5 项工作的设计架构草案；随决策确认进入实施后，将相应决策补充到 `docs/decisions.md`、更新 `docs/roadmap.md` 状态与阶段标签，并在架构策略变化时更新 `docs/architecture.md` 与版本标签。
- 任何 API/数据模型/部署拓扑变更都必须同步更新 OpenAPI、生成类型、`docs/operations.md`（运维相关）与本文档对应章节。

## 11. 实施进展快照（2026-12-25）

- 已完成：M1 Web Phase 2 文件管理交互；M2 生产 Web 镜像/Nginx SPA fallback 与 `deploy/compose/compose.yaml` + 部署文档（Playwright E2E 待后续）；M3 Web Phase 3 设置/管理后台与管理员空间配额列表 API；M4 首期回收站（含文件夹子树、保留期 Worker 清理）、文件与文件夹只读分享链接、文件复制与 `/s/{token}` 公开只读页。
- 历史剩余项：M5 `upload-core` 已抽为 `web/packages/upload-core` workspace 包、生产 Nginx 启用 gzip；文件版本与 CLI 后续已交付。视频/PDF/Office 预览、未知大小流式上传、内容扫描/去重与桌面端仍未实现；M17 复杂观测性已取消；Playwright E2E 暂缓。当前实际状态见 [STATUS.md](STATUS.md)。
- 需要补跑：完整 `cargo test --workspace --all-targets` 与 Playwright E2E 门禁。
