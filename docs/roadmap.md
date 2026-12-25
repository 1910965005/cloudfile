# cloudfile 当前状态与任务规划（v0.8）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | v0.7 规划基线，随架构 v0.7 生效 |
| 日期 | 2026-12-24 |
| 对应架构 | [架构设计 v0.7](architecture.md) |
| 对应决策 | [决策记录 v0.7](decisions.md) |
| Web 指南 | [Web 界面需求与开发指南](web-ui-guide.md) |
| 同步协议 | [变更流与增量同步协议](sync-protocol.md) |
| 实施与操作文档 | [项目详细规划](project-planning.md)、[设计与工程标准](design-standards.md)、[成本与价格](pricing-and-cost.md)、[Wiki 操作手册](wiki/Home.md)、[生产部署](deployment.md)、[运维手册](operations.md) |
| v0.8 专项设计 | [共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md) |
| 已交付基线 | `main`（含 `stage10-sync`、`stage9-web`、`stage7e-pack`、`stage8-hardening`、`stage11-collab`；2026-12-25 全量 74 Rust + 30 Web 测试通过） |
| 说明 | 本文档记录阶段 0-7 首期的实际交付状态、已确认的架构收敛决策，以及阶段 8-13（含 Web 界面优化与阶段 10 增量同步协议）的任务规划与验收标准 |

## 1. 当前状态总览

### 1.1 已交付阶段

| 阶段 | 状态 | 已交付能力 |
| --- | --- | --- |
| 阶段 0 | 已完成 | Rust workspace、Docker Compose 开发环境、OpenAPI 3.1 契约与 TypeScript 生成、PostgreSQL 任务表、RustFS 兼容性测试套件 |
| 阶段 1 | 已完成 | OIDC Authorization Code + PKCE 登录、本地管理员、应急模式、会话 Cookie、API Token、租户/用户/团队/个人与团队空间、成员角色、目录与文件元数据、节点 grant 授权 |
| 阶段 2 | 已完成 | 统一上传会话状态机、空间配额预占/结算/释放与台账、单次/分片流式中转上传、`ListParts` 续传、完成校验与元数据提交、取消/过期/失败清理任务 |
| 阶段 3 | 已完成 | 预签名单次直传与分片直传、预签名 URL 短期签发、分片 CRC64NVME 校验头、直传/中转共享会话与提交逻辑、公开 endpoint 与内网 endpoint 分离 |
| 阶段 4 | 已完成 | 代理流式下载、单区间 Range/416、预签名下载、原始文件名 `Content-Disposition`、读取权限校验与下载审计 |
| 阶段 5 | 已完成 | Web 登录与工作区、空间/目录浏览、新建文件夹、下载入口、统一上传管理器；浏览器端 CRC64NVME、分片并发、失败重试、取消、会话持久化与刷新后续传 |
| 阶段 6 | 已完成 | `cloudfile worker` 生命周期 Worker、`upload.cleanup`/`file.cleanup` 幂等清理、过期上传扫描、删除文件配额返还与无引用 blob 清理、配额对账、平台管理员运维摘要 API、死信结构化错误日志 |
| 阶段 7（首期 + 7E） | 已完成 | 预览数据模型与单对象 `PreviewStore`、独立 `cloudfile-preview` 预览 Worker（图片 `sm`/`md`、WebP/JPEG、EXIF 处理与输入限制）、预览状态/内容 API、上传异步触发、删除后 stale 与 `preview.cleanup`、Web 缩略图与预览弹窗；7E 增加 `preview.pack.seal` 阈值封口任务、pack Range 读取、`preview.pack.gc` 空包回收与可选 API 进程 LRU 预览缓存 |
| 阶段 10（首期） | 已完成 | 持久化 `sync_change`/`space_sync_state`、写路径同事务变更追加与 `pg_notify`、快照/增量游标 API、`410 sync_reset_required`、SSE 通知、`compact_space`/`prune_expired_changes` 维护任务、Web SSE Query 失效联动；同节点折叠/分区等按指标后续优化 |
| 阶段 9（Phase 1-3） | 已完成 | Phase 1：TanStack Router 应用壳、稳定 ID 目录路由、Fluent 主题、文件列表/网格、上传抽屉/下载/预览；Phase 2：重命名/移动/删除确认、文件详情抽屉、灯箱上一张/下一张与键盘、拖拽上传覆盖层、操作菜单、Toast、视图偏好；Phase 3：API Token 创建（一次性明文）/撤销、上传偏好、管理员配额/应急模式页面与空间配额列表 API |
| 阶段 11（首期） | 已完成（部分） | 回收站（软删除/恢复/永久删除/保留期清理、文件夹子树批量、保留期配额语义、审计）、只读公开分享链接（仅存 SHA-256 哈希、过期/撤销、文件/文件夹公开只读 API 与 `/s/{token}` 页面）、文件复制（同租户目标目录/空间、配额与 blob 复制）；文件版本、回收站清空全部/UI 批量、跨租户分享仍待后续 |
| 阶段 8（首期） | 已完成 | Prometheus `/metrics` 端点（HTTP/限流/配额计数 + 任务/上传/预览/pack/同步/配额数据库 gauge）、`x-request-id` 请求 ID 与 tracing span、请求限流与并发保护（429/503 + Retry-After）、管理员空间配额读写 API（`/api/v1/admin/spaces/{id}/quota` + 审计）、运维手册 `docs/operations.md`；OTel OTLP 导出、Playwright E2E 与多实例共享限流仍为后续项 |

### 1.2 代码与数据结构现状

- 后端：`crates/cloudfile`（API、领域模块、迁移、任务 Worker）与 `crates/cloudfile-storage`（S3 适配、流式上传/下载、预签名与 RustFS 兼容测试）。
- 前端：`web/`（React + TypeScript strict + Vite + pnpm + TanStack Router + TanStack Query + openapi-fetch + Radix + Tailwind CSS + lucide + Vitest）。
- 数据库迁移：
  - `0001_task_queue.sql`：`task`
  - `0002_identity_and_spaces.sql`：租户、用户、团队、空间、目录/文件、blob、grant、API Token、审计
  - `0003_oidc_login_flow.sql`：OIDC 登录流程
  - `0004_upload_sessions.sql`：`space_quota`、`upload_session`、`quota_ledger`
  - `0005_preview_assets.sql`：`preview_pack`、`preview_asset`
  - `0006_sync_changes.sql`：`space_sync_state`、`sync_change`
  - `0007_trash.sql`：回收站 `trash_batch`/`deleted_by` 与索引
  - `0008_share_links.sql`：`share_link` 哈希令牌、过期/撤销索引
- 后台任务：`cargo run -p cloudfile -- worker`（生命周期）与 `cargo run -p cloudfile-preview -- worker`（预览）；Compose `app` profile 提供 `worker` 与 `preview-worker` 服务，均支持 `--once`。
- 运维摘要：`GET /api/v1/admin/ops/summary`（平台管理员）返回任务状态计数、死信任务、活跃/过期上传会话。
- 预览：`0005_preview_assets.sql` + `preview.rs` + 独立 `cloudfile-preview` Worker + 预览状态/内容 API + Web 缩略图/预览弹窗；支持静态图片单对象预览首期；7E 已支持阈值 pack 封口、Range 读取、空 pack GC 与 API 进程 LRU 热缓存。
- 当前验证基线：2026-12-25 全量验证通过——`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --all-targets`（74 passed / 0 failed / 1 ignored，需覆盖 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000`）、RustFS 兼容套件（1 passed）、OpenAPI/Web schema 无漂移、Web 类型检查/构建/30 个 Vitest 测试、生产 Compose 配置与生产 Web 镜像 SPA/headers 冒烟。详见 [Wiki 发布说明](wiki/Release-Notes.md)。

### 1.3 当前边界与已知缺口

- 预览支持静态图片（JPEG/PNG/WebP/GIF）；单对象 + 阈值 pack 后端与 LRU 热缓存已实现，视频首帧/PDF 首页/Office 预览尚未实现；pack 当前为顺序拼接且无压缩/索引头。
- 阶段 11 首期已实现回收站、分享链接与文件复制；文件版本（`file_version`/上传新版本）、回收站“清空全部”、跨空间移动与公开文件夹分享的密码保护等尚未实现。
- Web Phase 1-3 已交付：除基础应用壳/路由/主题/文件列表外，已补齐重命名/移动/删除、详情抽屉、预览灯箱导航、拖拽上传覆盖层、API Token/上传偏好/配额/应急模式页面，`upload-core` 已抽为 `web/packages/upload-core` workspace 包 `@cloudfile/upload-core`；尚未完成批量选择、文件版本 UI、TanStack Virtual、Zod/RHF 表单及 IndexedDB 续传持久化。Web 需求与实施拆分见 [web-ui-guide.md](web-ui-guide.md)。
- 认证采用服务端 HttpOnly 会话 Cookie + 后端 OIDC PKCE，未使用浏览器端 `oidc-client-ts` 令牌存储；这是有意的安全收敛。
- 生命周期 Worker 与 API 共用同一 Rust 二进制和镜像；预览处理尚未拆分独立 Worker 镜像。
- 可观测性已有结构化 `tracing` 日志、请求/任务 ID、管理员摘要 API 与 Prometheus `/metrics`；OpenTelemetry OTLP 导出、告警规则部署与多实例共享限流仍为后续项，详见 [operations.md](operations.md)。
- 删除文件当前会立即释放配额并在无引用时标记 blob 删除、排队清理对象；尚未引入回收站或延迟删除保留期。
- 对象存储当前为单配置 bucket + 可选公开签名 endpoint；尚无数据库中的多后端/能力矩阵表。
- 阶段 10 首期已实现核心变更流/游标同步/SSE 通知/compaction/prune；后续优化项（同节点变更折叠、分区表/旧分区清理、快照物化、桌面/移动端完整本地同步库）按指标推进，设计见 [sync-protocol.md](sync-protocol.md)。
- 尚未实现分享链接、文件版本、复制、回收站恢复、未知大小流式上传上限、字节级断点续传、内容扫描、去重与 Office 预览。
- 自动化测试已有 GitHub Actions CI（fmt/clippy/test/RustFS 兼容/契约/Web 测试与构建）；尚无 Playwright E2E、`cargo nextest` 与 `cargo deny`。

## 2. 既有规划决策（P1-P7，v0.5）

| 编号 | 决策 | 结论与理由 |
| --- | --- | --- |
| P1 | Web 工程渐进升级 | 保留当前可运行的 React + TypeScript + 手写 CSS 基线；在阶段 8/9 逐步引入 TanStack Router/Virtual、统一组件与样式体系（Tailwind/shadcn 或等价轻量方案）与组件测试，不在阶段 7 前做全量重写 |
| P2 | `upload-core` 包化时机 | 先保持 `web/src/upload-core` 独立模块边界；阶段 9 抽为 workspace 包并加入 IndexedDB 持久化，供 SPA 与后续 Tauri 复用 |
| P3 | 认证保持服务端会话 | 继续使用服务端 HttpOnly Cookie、SameSite/Origin 校验与后端 PKCE；不把 OIDC token 放入浏览器存储，`oidc-client-ts` 不再作为必选依赖 |
| P4 | Worker 拆分策略 | 生命周期 Worker 继续以 `cloudfile worker` 子命令提供；预览处理必须拆为独立预览 Worker 进程/镜像与受限子进程，不与 API/生命周期 Worker 共享解码进程 |
| P5 | 可观测性分步落地 | 阶段 7 保持结构化日志与操作摘要；阶段 8 增加 Prometheus 指标、OTel 导出、request ID 贯穿与限流/告警 |
| P6 | 存储后端保持单实例 | 当前保留单 bucket + `CLOUDFILE_S3_PUBLIC_ENDPOINT`；多存储后端与能力矩阵在需要时引入 `storage_backend` 表和选择策略，不在阶段 7 提前泛化 |
| P7 | 删除语义与回收站 | 当前删除为逻辑删除并立即清理无引用 blob；阶段 11 引入回收站时改为延迟清理（保留期后 purge），并允许恢复未过期文件 |

### 2.1 v0.6 Web 界面与主题决策（W1-W8）

| 编号 | 决策 | 结论 |
| --- | --- | --- |
| W1 | Web 路由 | 稳定 ID 目录路由 `/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}`；`view`/`sort`/`q` 作为查询参数；`/home` 预留，不以目录名/`?dir=` 作为 canonical URL |
| W2 | 应用壳 | Nextcloud 式一站式应用壳；`/login`、`/files`、`/settings`、`/admin/*` 分离；角色与平台管理员驱动导航 |
| W3 | 文件界面 | Proton Drive 视觉/留白 + Microsoft OneDrive 命令栏、列表/网格、详情与操作交互 |
| W4 | 主题系统 | 必须支持 light/dark/system；默认 Windows Fluent；语义 Token 模块化，预留 Material 3 / Apple HIG 主题包 |
| W5 | 前端工程 | Tailwind + shadcn/Radix + TanStack Router/Query/Virtual + RHF/Zod + lucide；渐进迁移已有上传/预览能力 |
| W6 | 能力边界 | 权限感知 UI；后端未完成的共享/回收站/配额/用户/审计/搜索/批量等只预留不造假 |
| W7 | WebDAV | 独立 `/dav/...` 协议入口与认证；按路径解析到稳定 ID 并复用领域服务，不影响 SPA 路由 |
| W8 | 预览收敛 | 首期独立 Worker + 纯 Rust `image` 库 + 单对象存储；pack、热缓存、视频/PDF 与 libvips/ffmpeg/poppler 按指标后续引入 |

### 2.2 v0.7 变更流与增量同步决策（S1-S6）

| 编号 | 决策 | 结论 |
| --- | --- | --- |
| S1 | 持久化变更日志 | `space_sync_state` + `sync_change`；所有节点写操作同事务追加 upsert/delete 墓碑、行锁分配空间单调 seq、事务性 `pg_notify`；payload 紧凑不含字节/预览 |
| S2 | 游标与快照协议 | opaque 游标 `v1:<generation>:<seq>`；snapshot + changes 游标分页（无 offset）；非法 400，过期/换代 `410 sync_reset_required` |
| S3 | 通知只作唤醒 | PostgreSQL LISTEN/NOTIFY + SSE `/api/v1/sync/events` 仅推 `spaceId/seq`/access 提示；心跳/重连/慢客户端背压；丢失由轮询/重连补拉 |
| S4 | Checkpoint/Compaction | 后台 `sync.compact_space` 折叠日志为新一代快照，推进 generation/base_seq，清理旧代与过期日志；首版旧游标统一 410 重同步；`sync.prune_changes` 按窗口清理 |
| S5 | 高性能治理 | 可配置保留窗口/阈值；后续按指标启用同节点折叠、分区/旧分区清理、快照物化/分页缓存、通知合并、客户端 debounce、监控指标 |
| S6 | 统一客户端同步 | snapshot → SSE hint → debounce pull → 本地事务应用+cursor；幂等；重命名/移动不重新下载内容；权限变化刷新 `/spaces`；Web 可只做 Query 缓存失效 |

## 3. 目标架构调整（v0.7 更新）

### 3.1 进程与部署形态

```text
Web SPA / CLI / 后续客户端
          │ API（同源 Cookie 或 API Token）
          v
   API 服务（Rust/Axum）
     ├── 身份/空间/元数据/上传会话/下载/配额/审计/运维摘要
     ├── PostgreSQL（状态、任务表、预览索引、配额台账）
     ├── S3 兼容对象存储（主 blob、预览单对象/pack）
     └── 任务表
            ├── cloudfile worker（生命周期：过期会话、清理、配额对账）
            └── 预览 Worker（独立镜像/进程：图片/视频/文档解码与派生生成）
```

### 3.2 预览与缩略图目标

- 数据表：`preview_pack`（打包对象元数据与封口状态）与 `preview_asset`（源 blob、变体、规格/生成器版本、状态、内容类型、宽高、长度、校验值、单对象 key 或 pack 偏移）。
- `PreviewStore` 抽象：API 与生成器只通过统一接口读字节；首个实现为单对象对象存储后端（`previews/{blob_id}/{variant}`），后续在阈值触发时切换 pack 后端。
- 异步生成：支持图片首批，视频首帧与 PDF 首页随后；`sm` 长边约 256 px、`md` 按需 1024 px，优先 WebP，必要时 JPEG。
- 安全：严格限制输入大小、解码像素、耗时与内存；识别实际格式而非扩展名；剥离 EXIF 并处理方向；预览 Worker 非 root、隔离容器、无外网访问、有限并发。
- 读路径：先校验文件/节点读取权限，再读取预览字节；设置不可变缓存头与 ETag；缺失时可触发按需生成并返回 202/占位，失败回退文件类型图标。
- 生命周期：源 blob 无引用或失效时标记预览 `STALE` 并排队清理；pack 与预览单对象清理均通过任务表幂等执行。

### 3.3 数据与任务扩展原则

- 迁移前向兼容；新增预览能力使用独立迁移（预计 `0005_preview_assets.sql`），不破坏已有上传/下载/配额表。
- 新任务类型遵循现有 `task` 表：`preview.generate`、`preview.cleanup`、后续 `preview.pack.seal`，均需幂等键、重试退避与死信日志。
- 审计事件覆盖预览生成完成/失败/清理，以及阶段 8 后的配额管理、限流拒绝等关键动作。

### 3.4 变更流与增量同步目标（v0.7）

```text
业务写操作事务
  ├── 更新 file/folder/upload 等状态
  ├── append_space_change（行锁 last_seq++、插入 sync_change）
  └── pg_notify 提示（提交后投递）
             │
             ▼
     API 实例 LISTEN cloudfile_sync
             │
     SSE /sync/events（仅 spaceId/seq 唤醒）
             │
             ▼
客户端按 cursor 拉取 /spaces/{id}/changes
  → 本地事务应用 upsert/delete + 保存 cursor
  → 410 cursor_reset_required 时重新 snapshot

后台 compaction:
  日志过大/过久 → 生成 generation+1 快照 → 推进 base_seq → 清理旧日志/旧快照
```

- 数据表与协议细节见 [sync-protocol.md](sync-protocol.md)。
- 通知只是优化提示，客户端最终一致依赖持久化变更列表与游标；checkpoint/compaction 控制日志规模与长期性能。

## 4. 分阶段任务规划

### 阶段 7：预览与缩略图（7A-7E 已交付）

**目标**：在隔离预览 Worker 中异步生成图片缩略图，API 提供受权限保护的预览读取，不影响上传/下载主链路。

交付状态：7A-7E 已完成并集成到 Web 缩略图/预览弹窗；7E 的 pack 阈值封口、Range 读取、空 pack GC 与 LRU 缓存已实现并通过测试。

已拆分的提交周期：

1. **7A 预览数据模型与存储抽象**
   - 新增迁移 `0005_preview_assets.sql`：`preview_asset`（唯一键 `(source_blob_id, variant, spec_version, generator_version)`、状态 `pending/generating/ready/failed/stale`、定位字段、字节长度、校验值、时间戳）与 `preview_pack` 基础表。
   - 定义 `PreviewStore` 抽象与单对象后端；在 `cloudfile-storage` 增加预览对象写入/删除（复用 S3 适配与幂等语义）。
   - 单元/SQLx 测试覆盖唯一键、状态流转与单对象读写。
2. **7B 隔离预览 Worker**
   - 新建独立预览 Worker（`crates/cloudfile-preview`）与 Compose 服务；首期采用纯 Rust `image` 库（JPEG/PNG/WebP/GIF），后续视频/PDF 再按需引入 `ffmpeg`/`poppler`/`libvips`。
   - 实现图片解码与缩放：输入大小 32 MiB/64MP 上限、格式识别、EXIF 方向修正与重编码剥离元数据、`sm` 256/`md` 1024、WebP lossless 优先/JPEG 回退。
   - 由任务表消费 `preview.generate`：幂等生成、失败重试/死信、任务租约与超时；资源限制与非 root 运行。
3. **7C 预览 API 与触发链路**
   - 上传提交成功后对支持的 MIME 入队 `preview.generate`（不阻塞提交）。
   - 新增 `GET /api/v1/files/{file_id}/preview/{variant}` 与 `/preview/{variant}/status`（变体 `sm`/`md`）：复用文件读取权限；`ready` 返回字节与 `Content-Type`/`ETag`/`Cache-Control`；状态端点返回 `pending/generating/ready/failed/stale` 并支持 `?retry=true` 重试；内容未就绪返回 `404 preview_not_ready`，不支持文件返回 `404 preview_unavailable`。
   - 列表元数据可按需返回预览状态，便于 Web 显示缩略图或类型图标。
4. **7D 预览生命周期与验收**
   - 源文件删除/无引用时标记预览 `stale` 并入队 `preview.cleanup`；清理任务幂等删除单对象并更新索引。
   - 集成测试：上传图片→生成→权限拒绝→重复任务幂等→损坏/超大输入失败→删除清理→Worker 重试死信。
   - 更新 `docs/rustfs-compatibility.md` 与接口文档。
5. **7E pack 后端与缓存（已完成）**
   - 当租户 ready 单对象预览达到阈值时由 `preview.pack.seal` 任务生成顺序拼接 pack，写入 `preview_asset.pack_id/pack_offset/pack_length` 并清理原单对象；读取走对象存储 Range 请求。
   - `preview.cleanup` 与 `preview.pack.gc` 回收无引用 pack 行与对象；API 进程提供可选内存 LRU 缓存（`CLOUDFILE_PREVIEW_CACHE_MAX_BYTES`），不改变 DB/对象存储真相源。

**阶段验收标准**：图片缩略图端到端可用；API 进程不直接运行图片解码；权限与审计覆盖；失败可观测且不阻塞上传/下载；测试与契约检查通过；容器资源与磁盘占用可控。7A-7E 验收已通过。

### 阶段 8：生产加固与可观测性（首期已完成）

- **首期已交付**：Prometheus `/metrics`（HTTP/限流/配额计数与任务、上传、预览、pack、同步、配额数据库 gauge）；`x-request-id` 请求 ID 与结构化日志/任务 ID 关联；按客户端与类别的令牌桶限流（429 + `Retry-After`）与同时请求并发保护（503）；管理员空间配额读写 API 与 `quota.updated` 审计；运维/备份/告警手册 [operations.md](operations.md)；CI 已覆盖 fmt/clippy/测试/RustFS 兼容/契约/Web 构建测试。
- **后续项**：OpenTelemetry OTLP 导出、多实例共享限流/网关规则、`cargo nextest`/`cargo deny`、Playwright 基础 E2E 与告警规则自动化部署。
- 验收：核心指标可抓取告警；死信与失败任务可定位；配额可审计调整；关键路径具备 CI 回归（E2E 后续补充）。

### 阶段 9：Web 界面全面优化与 upload-core 包化

按 [Web 界面需求与开发指南](web-ui-guide.md) 分阶段实施：

- **Phase 1（已完成）**：TanStack Router + 应用壳 + `/login`、`/files`、`/settings`、`/admin` 路由；稳定 ID 目录路由与面包屑；Windows Fluent 主题（light/dark/system）；空间切换、列表/网格、搜索/排序、新建文件夹、上传抽屉、下载、预览灯箱。
- **Phase 2（已完成）**：重命名/移动/删除 UI、文件详情抽屉、拖拽上传、预览灯箱导航、单文件操作菜单、Toast/错误态、移动端适配；批量选择仍可后续补充。
- **Phase 3（已完成）**：个人设置（API Token、外观主题、上传偏好）、管理后台（运维总览/死信/活跃上传/配额/应急模式）与管理员路由守卫。
- **Phase 4**：依赖后端 API 的配额管理、任务重放、用户/团队/审计 UI、共享/回收站、搜索、批量操作；Material 3 / Apple HIG 主题包；`upload-core` 抽离 workspace 包 + IndexedDB。
- 验收：URL 刷新恢复、主题切换无闪烁、已有上传/下载/预览无回归、权限 UI 与 E2E 覆盖。

### 阶段 10：变更流与增量同步协议（首期已完成）

详细协议、数据表、API 示例与失败场景见 [sync-protocol.md](sync-protocol.md)。核心目标：以持久化变更列表作为同步真相，通知只做唤醒，支持所有客户端按游标高效增量同步并在日志增长时通过 checkpoint/compaction 保持性能。

- **10A 数据模型与写路径接入**
  - 迁移 `space_sync_state`、`sync_change`（以及大规模可选 `sync_snapshot_entry`）。
  - 统一 `append_space_change`：同事务行锁分配空间单调 seq、插入 upsert/delete 墓碑与紧凑 payload、事务性 `pg_notify`。
  - 接入文件/文件夹创建、上传提交、重命名、移动、删除等所有写操作；权限/空间成员变化独立 access 提示。
  - 测试：事务回滚不产生事件、同空间并发提交顺序与 seq 一致、墓碑、payload 正确性。
- **10B 快照与增量拉取 API**
  - `GET /api/v1/spaces/{space_id}/sync/snapshot`（一致快照、分页、游标）。
  - `GET /api/v1/spaces/{space_id}/changes?cursor=&limit=`（opaque `v1:<generation>:<seq>`、无 offset 分页、`hasMore`）。
  - 错误语义：`400 invalid_cursor`、`410 sync_reset_required`、权限 403/404；OpenAPI 契约与生成类型。
  - 测试：快照+增量无重复无遗漏、分页、过期游标、权限隔离。
- **10C 通知通道**
  - PostgreSQL `LISTEN cloudfile_sync` 多实例广播 + SSE `GET /api/v1/sync/events`（仅 `spaceId/seq` 或 `access_changed` 提示，不携带元数据）。
  - 心跳、断线重连、连接/队列限制、慢客户端断开与重连补拉、权限过滤；无 SSE 客户端支持定时轮询兜底。
- **10D Checkpoint / Compaction 与清理**
  - 后台任务 `sync.compact_space`（触发阈值可配置）生成新一代快照/推进 `generation/base_seq`、清理旧代日志/快照并推进 `pruned_through_seq`；首版旧游标统一 410 重同步。
  - `sync.prune_changes` 按保留窗口（默认 30 天）清理过期日志/旧代快照。
  - 后续按指标启用同节点变更折叠、分区表/旧分区清理、快照物化/分页缓存、通知合并与客户端 debounce、慢客户端背压。
- **10E 统一客户端同步与 Web 集成**
  - 统一同步状态机与类型：snapshot → SSE hint → debounce pull → 本地事务应用 upsert/delete+cursor → 410 重同步；权限变化刷新 `/spaces`。
  - Web 端接入通知做 TanStack Query 缓存失效/目录实时刷新；桌面/移动端同步库按同一协议实现（SQLite/IndexedDB）。
  - 测试：漏通知补拉、断线重连、游标过期重同步、本地幂等、权限撤销清理；监控日志量/最老时间/compaction 耗时/410 次数/SSE 连接/延迟。
- 验收：所有写路径原子记录变更；并发提交不漏事件；快照+增量正确；compaction 后旧游标 410 并可恢复；通知丢失仍最终收敛；性能与监控指标可观测。

### 阶段 11：协作与文件生命周期

- 回收站：将删除流程改为延迟清理（保留期后 `file.purge`），支持恢复未过期文件；配额与清理任务一致。
- 文件版本、复制、公开分享链接与更完整协作权限 UI（跨租户共享按后续专项评估）。
- 验收：删除/恢复/过期清理闭环，配额正确，审计完整。

### 阶段 12：高级传输与内容服务

- 未知大小代理上传（带 `max_bytes` 上限与流式限额）、字节级断点续传/`tus` 评估、持续追加会话 O7。
- 内容安全扫描钩子、可选内容指纹/去重（BLAKE3 扩展位）、Office 文档预览独立转换 Worker。
- 验收：每项能力有明确上限、配额/TTL/清理策略与独立开关。

### 阶段 13：客户端与生态

- Rust CLI（基于 OpenAPI 契约与 API Token）、OpenAPI SDK 发布策略、Tauri 2 桌面端（复用 SPA、upload-core 与统一同步协议）、移动端 PWA 评估。
- 验收：核心 API 契约兼容，CLI/桌面端完成上传、下载、续传、预览与增量同步基础流程。

### 阶段 11 后续 / v0.8 已确认近期范围（优先完善 7.1-7.6 与 1-6 已确认事项）

| 优先项 | 内容 | 专项设计 | 状态 |
| --- | --- | --- | --- |
| 共享与下载契约（1-2/7.1/7.2） | 内部共享 `/shares` received/outgoing/public + 授权边界面包屑/授权列表 API/成员 UI；公开 `/s/{token}` 默认 Web、`/s/{token}/download` 文件/归档（zip/tar.gz、`entry`/`path`）、`?download=1` 兼容 302、manifest/aria2、安全限流；7.1 密码保护/次数限制/固定版本/管理页/水印增强 | [共享与 WebDAV 架构](sharing-webdav-architecture.md) | 首期已实现；7.1 增强/限流/manifest 待续 |
| 文件版本（3） | `file_version` 表（含当前版本）、新版本上传复用上传会话（`targetFileId`）、恢复生成新版本、所有保留版本计入配额、默认保留 10 个/90 天、`version.cleanup` 分批清理、Web 版本历史 UI | [文件版本架构](file-versions-architecture.md) | 待实施 |
| WebDAV 网关（4/7.5） | 只做 WebDAV：独立 Rust `cloudfile-dav` 服务复用领域库，`/dav/spaces/{spaceId}`、`/dav/me`，API Token/应用密码认证，锁/流式/回收站/版本/配额/审计；Web `/settings/webdav` 配置引导；Rust CLI；暂不做 S3/SFTP/FTP/SMB/NFS 网关 | [共享与 WebDAV 架构](sharing-webdav-architecture.md) | WebDAV 网关/Web 引导/反代与 Rust CLI 首期已实现；PROPPATCH/跨空间 MOVE/COPY/客户端手工验收待续 |
| 异步复制与清理（6） | 文件夹异步复制 job（202+进度/临时根原子改名/配额预占/S3 CopyObject/失败清理）；回收站清空/批量 purge/restore（batch/job、逐项结果、sweep 只入队）；高性能清理（拆批短事务、S3 批量删除、引用查询、队列隔离/Worker 并发/归档任务表/指标） | [异步复制与清理架构](async-copy-cleanup-architecture.md) | 待实施 |
| 文件请求/投递链接（7.3） | `/r/{token}` 匿名受限上传到指定目录（token 哈希、过期/撤销、限额/配额/审计/防滥用/可选审核） | [共享与 WebDAV 架构](sharing-webdav-architecture.md) | 首期已实现（管理 UI/审核/更强匿名限流待续） |
| 后端搜索（7.4） | 名称/类型/大小/时间/所有者/空间过滤 + PostgreSQL 索引；OCR/内容索引后续按需 | 实现前补充搜索 API 设计 | 待实施 |
| 活动与通知（7.6） | 文件/共享/配额/版本活动时间线、Webhook（签名/重试/死信/事件类型）、站内/邮件/IM 可插拔通知、权限过滤 | 实现前补充事件/通知 API 设计 | 待实施 |
| E2E（5） | Playwright 等 E2E 暂不纳入当前路线，按用户决定后续恢复排期 | — | 暂缓 |

> 实施顺序建议：共享与下载契约 → 文件版本 → WebDAV 网关/Web 引导/CLI → 文件夹复制/回收站批量/高性能清理 → 文件请求 → 搜索 → 活动/通知；所有实现遵循 [设计与工程标准](design-standards.md)。

## 5. 近期执行计划与下一步候选

### 阶段 7 已完成清单

| 顺序 | 任务 | 状态 | 主要产出 |
| --- | --- | --- | --- |
| 1 | 预览格式/限制与单对象策略 | 已完成 | 图片 JPEG/PNG/WebP/GIF、源上限 32 MiB/64MP、`sm`/`md` 变体与版本号 |
| 2 | 7A 预览迁移与单对象预览存储 | 已完成 | `0005_preview_assets.sql`、`preview.rs` 元数据与状态机 |
| 3 | 7B 预览 Worker | 已完成 | `crates/cloudfile-preview`、Compose `preview-worker`、WebP lossless/JPEG、EXIF 处理 |
| 4 | 7C 预览 API 与上传触发 | 已完成 | `/preview/{variant}`、`/preview/{variant}/status`、Web 缩略图与预览弹窗 |
| 5 | 7D 清理与文档 | 已完成 | 删除后 stale、`preview.cleanup`、测试与契约更新 |

### 下一步候选（由项目负责人决定排序）

| 候选项 | 内容 | 依赖 | 适用目标 |
| --- | --- | --- | --- |
| A. Web UI Phase 1（已完成） | 应用壳、稳定 ID 路由、Windows Fluent 主题、文件主界面（Proton + OneDrive 风格） | 现有 API 足够，不需要先补后端 | 尽快交付完整 Web 网盘体验、便于你进行界面验收 |
| B. 阶段 8 生产加固与可观测性（首期已完成） | 指标/请求 ID/限流/配额管理 API/运维手册；OTel/E2E 后续 | 现有生命周期与预览 Worker | 面向生产部署与运维监控 |
| C. 阶段 7E pack 后端（已完成） | 预览 pack 阈值封口、Range 读取、pack GC 与 LRU 热缓存 | 需要先评估单对象数量/延迟指标 | 预览对象规模增长后的性能优化 |
| D. 阶段 10 变更流与增量同步协议（首期已完成） | 持久化变更日志、快照+游标拉取、SSE 通知、checkpoint/compaction、Web SSE 失效联动；后续客户端同步库/性能优化按指标推进 | 已交付后端与 Web SSE 联动 | 所有客户端增量同步与性能基础 |

说明：A/C/B/D 已按 D → A → C → B 顺序交付首期；后续优先项为 Web Phase 2/3、OTel/E2E 与按指标推进的同步/pack 性能优化。

### 阶段 8 近期迭代清单（下一阶段起点）

| 顺序 | 任务 | 主要涉及模块 | 验收 |
| --- | --- | --- | --- |
| 1 | Prometheus 指标与 `/metrics`（已完成） | API 指标模块 + 数据库抓取快照 | 指标可抓取，覆盖任务/上传/预览/pack/同步/配额 |
| 2 | 请求/任务追踪 ID（已完成首期，OTel 后续） | `tracing` span、`x-request-id`、任务 payload 关联 | 日志可按 request/task 检索 |
| 3 | 限流与并发保护（已完成） | API 中间件、上传/下载/预览分类限流配置 | 超限返回稳定 429/503 并记录指标 |
| 4 | 管理员配额管理 API（已完成） | 空间配额读写、审计 | 管理员可调整 quota 并记录审计 |
| 5 | 工程门禁与 E2E（CI 已有；Playwright E2E 按用户决定暂缓，nextest/deny 后续） | nextest/cargo-deny | 流水线门禁通过（E2E 另行排期） |

## 6. 质量门禁与协作约束

- 所有开发、构建、测试在容器内执行；Docker 使用 `sudo docker` / `sudo docker compose`；不在宿主机安装 Rust/Node/pnpm/RustFS。
- 每个提交保持小步可回滚；阶段实现不随意提升架构版本，仅架构策略变化时更新 `docs/architecture.md`、`docs/decisions.md` 并创建 `arch-vX.Y` 标签。
- 每阶段合并前执行：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --all-targets`、`make COMPOSE="sudo docker compose" contract-check`、Web `pnpm typecheck && pnpm build && pnpm test`。
- 涉及存储适配变更时运行 RustFS 兼容性测试并更新 `docs/rustfs-compatibility.md`。
- 关注 2 核/低内存/磁盘限制：避免并行执行多个 Cargo 任务，新增媒体处理依赖前先评估镜像体积与构建时间。

## 7. 风险与待确认事项

- **媒体依赖与镜像体积**：阶段 7 首期已使用纯 Rust `image` 库，无需系统媒体包；后续视频/PDF 引入 `libvips`/`ffmpeg`/`poppler` 前需评估镜像体积与构建成本。
- **不可信输入安全**：图片解压炸弹、畸形文件、超大尺寸与 EXIF 泄露必须在 Worker 资源限制与超时内失败；不得在 API 进程内解码。
- **pack 时机**：单对象缩略图实现简单，但百万级小对象会带来对象存储请求与元开销；先以指标验证再切 pack。
- **前端升级范围**：框架迁移与预览功能并行时注意保持现有上传/下载可用；优先补测试再迁 UI 依赖。
- **回收站与保留策略**：回收站需要在引入时调整删除清理时序，当前立即清理语义不能直接支持恢复。
- **测试耗时**：全量 Rust 测试当前耗时较长，阶段 8 引入 nextest/CI 后需拆分快慢测试。
- **观察指标**：限流与告警阈值需结合部署规模压测确定，不提前写死生产参数。
- **同步日志膨胀与 compaction**：必须接入日志保留/阈值 compaction 与监控；客户端离线超窗口需通过 410 重新 snapshot，接受这一明确语义。
- **通知多实例与背压**：SSE/PG LISTEN 连接断开、慢客户端或通知风暴不能影响 API 主路径；通知仅作提示，客户端必须实现重连/轮询补拉。
