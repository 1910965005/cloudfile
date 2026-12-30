# cloudfile 当前状态与任务规划（v0.9 + v0.10 规划）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 历史阶段交付与当前任务规划；当前状态以 [STATUS.md](STATUS.md) 为准（`v0.10.0` 方向 1 已完成 K0–K7 实施，发布验证见 [v0.10 验收](v0.10-acceptance.md)；M21-M23 冻结） |
| 日期 | 2026-12-30 |
| 对应架构 | [架构设计](architecture.md)（v0.9.1 实现基线 + v0.10 规划第 34 节） |
| 对应决策 | [决策记录](decisions.md)（含 v0.10 KD1–KD14） |
| v0.10 规划 | [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md) |
| 接口契约 | [API 契约与接口规范](api-contract.md) |
| Web 指南 | [Web 界面需求与开发指南](web-ui-guide.md) |
| 同步协议 | [变更流与增量同步协议](sync-protocol.md) |
| 实施与操作文档 | [项目详细规划](project-planning.md)、[设计与工程标准](design-standards.md)、[成本与价格](pricing-and-cost.md)、[Wiki 操作手册](wiki/Home.md)、[生产部署](deployment.md)、[运维手册](operations.md) |
| 专项设计 | [共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md) |
| 说明 | 本文档记录阶段 0-11 首期实际交付状态、v0.8 M6-M10 实现收敛、v0.9 M11 共享安全与授权管理，以及后续规划与验收标准 |

> **状态入口**：本页保留历史阶段规划，不再维护“最新代码提交/CI/当前完成度”。当前发布基线与冻结范围统一见 [STATUS.md](STATUS.md)。当前生产支持版本为 `v0.9.0`（第二阶段增强 + v0.8.1 + F4/F3/F2/F1/F0 + M18/M19/M20）；M21-M23 继续冻结。v0.10 方向 1（共享 Rust 内核/CLI 拆分/Web 平台边界）处于 K0 规划完成、K1–K7 待实施，规范与 13 PR 拆分见 [v0.10 规划](v0.10-kernel-cli-web-plan.md)，进度见 [PROGRESS.md](../PROGRESS.md)。

## 1. 历史阶段与规划总览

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
| 阶段 7（首期 + 7E） | 已完成 | 独立 `cloudfile-preview` Worker（图片 sm/md、WebP/JPEG、EXIF、输入限制）、状态/内容 API、pack 阈值封口/Range 读取/空包 GC、LRU 缓存；视频/PDF/Office 预览仍待后续 |
| 阶段 8（首期） | 已完成 | `/metrics`、`x-request-id`、分类限流/并发保护（429/503）、管理员配额读写与审计、运维摘要、统一错误与契约门禁；复杂观测性（M17）已取消；多实例共享限流当前仅部分实现、未验收 |
| 阶段 9（Phase 1-3 + v0.9 收敛） | 已完成 | 应用壳/稳定 ID 路由/Fluent 主题、文件列表/网格/预览/上传/详情/移动/复制/回收站、设置/API Token/上传偏好、管理员配额/应急模式、`upload-core` workspace 包、位置栏融合/长文件名/搜索/登录/移动端体验收敛 |
| 阶段 10（首期） | 已完成 | `sync_change`/`space_sync_state`、快照/增量游标 `v1:<generation>:<seq>`、410 reset、SSE 唤醒、`compact_space`/`prune_expired_changes`、Web SSE Query 失效联动 |
| 阶段 11 / v0.8 首批（M6-M10） | 首期已实现 | 回收站（含批量/清空）、公开只读分享与统一 `/s/{token}/download`、内部共享列表/授权边界、文件多版本、WebDAV 网关、Rust CLI、异步文件夹复制、高性能清理、文件请求 `/r/{token}`、搜索 `/search`、活动 `/activity`、Webhook；Web M9/M10 页面；仍待公开分享增强与授权管理 UI |
| CLI-1 ~ CLI-5（cloudfile-cli） | 首期已实现 | 独立 `crates/cloudfile-cli` + `cloudfile cli` 自动发现；配置/profile/临时 Token/退出码/JSON；完整 API 对齐命令；proxy/direct/CRC64NVME/分片并发/续传传输；快照+游标本地同步 pull/push/status/watch；Mock+真实 API 集成测试；Linux/Windows/Android 构建脚本/发布流程 |
| M11 共享安全与授权管理（7.1/7.2 首期） | 首期已实现 | 公开分享密码解锁/访问与下载次数/固定版本/访问统计/manifest+aria2；目录查找、节点授权编辑与管理页、团队空间成员管理 UI；水印/二维码、审核与通知渠道后续 |

### 1.2 代码与数据结构现状

- 后端：`crates/cloudfile`（API、领域模块、迁移、任务 Worker、OpenAPI）、`crates/cloudfile-cli`（独立 CLI/传输/同步引擎）、`crates/cloudfile-storage`（S3 适配/流式/预签名/RustFS 兼容）、`crates/cloudfile-preview`（预览 Worker）、`crates/cloudfile-dav`（WebDAV 网关）。
- 前端：`web/`（React + TypeScript strict + Vite + pnpm + TanStack Router + TanStack Query + openapi-fetch + Radix + Tailwind + lucide + Vitest）。
- 数据库迁移（`crates/cloudfile/migrations/`）：
  - `0001_task_queue.sql`：`task`
  - `0002_identity_and_spaces.sql`：租户、用户、团队、空间、目录/文件、blob、授权、API Token、审计
  - `0003_oidc_login_flow.sql`：OIDC 登录流程
  - `0004_upload_sessions.sql`：`space_quota`、`upload_session`、`quota_ledger`
  - `0005_preview_assets.sql`：预览 pack/asset
  - `0006_sync_changes.sql`：`space_sync_state`、`sync_change`
  - `0007_trash.sql`：回收站字段与索引
  - `0008_share_links.sql`：`share_link` 哈希令牌、过期/撤销索引
  - `0009_file_versions.sql`：`file_version`、当前版本指针、上传版本目标
  - `0010_dav_locks.sql`：WebDAV 锁
  - `0011_async_copy_trash.sql`：`copy_job`、`folder.staging_job_id`、`trash_batch`/`trash_batch_item`
  - `0012_file_requests_search_activity_webhooks.sql`：`file_request`/`file_request_upload`、`webhook`/`webhook_delivery`、搜索索引
  - `0013_share_security_authorization.sql`（M11）：分享密码/次数/固定版本/访问会话表，目录与成员查询索引
  - `0014_cli_device_auth.sql`：CLI Device Flow 设备授权
  - `0015_search_trgm.sql`：`pg_trgm` 名称搜索索引（v0.4.0）
  - `0016_totp_2fa.sql`：TOTP、恢复码与 MFA challenge（M20，已随 v0.5.1 发布）
  - `0017_mfa_hardening.sql`：challenge 失败次数与认证加固（M20，已随 v0.5.1 发布）
- 后台队列与 Worker：`cleanup`（`worker`）、`preview`（`preview-worker`）、`copy`（`worker-copy`）、`scan`（`worker-scan`，Webhook 投递）；均支持 `--once` 与任务归档/死信。
- 运维：`GET /api/v1/admin/ops/summary`、`/metrics` 覆盖 HTTP/限流/配额/上传/预览/pack/同步/任务/copy/trash 指标；运维手册与 Runbook 已更新。
- 契约：`openapi/openapi.json` 与 `web/src/api/schema.d.ts` 由 Rust DTO 生成并检查漂移；跨模块约定见 [API 契约与接口规范](api-contract.md)。
- 历史验证基线（2026-12-26）：当时 GitHub Actions 全量 CI 与本地定向回归通过，记录保留在发布说明；当前状态与是否存在未验收缺口统一见 [STATUS.md](STATUS.md)。全量测试命令与已知资源约束见 §6。

### 1.3 当前边界与已知缺口

- 预览仅静态图片；视频首帧、PDF 首页、Office 预览尚未实现；pack 为顺序拼接。
- 公开分享水印/二维码、访问分析图表、文件请求可选审核/隔离目录与更强匿名限流、Webhook 管理 UI、邮件/IM/站内通知渠道尚未实现（M11 仅覆盖密码/次数/固定版本/统计/manifest 与内部授权管理）。
- Web 已实现批量选择/移入回收站/同空间移动与基础 PWA（v0.4.0）；尚无 TanStack Virtual 大目录、RHF/Zod 表单体系、管理员任务重放/审计检索 UI、IndexedDB 续传持久化；E2E 按决定暂缓。
- WebDAV 暂不支持 `PROPPATCH`/死属性、跨空间 MOVE/COPY、>5 GiB 分片 PUT；桌面客户端手工验收待补。
- 搜索为名称元数据 `LIKE` 查询并已启用 `pg_trgm` GIN 索引（`0015`）；全文/标签/收藏未实现。活动/搜索/共享列表为 `limit/offset`，暂无游标分页。
- 跨空间移动未开放；复制跨空间已支持且目标冲突支持 `fail`/`rename`；移动仍限同空间。
- 尚未实现未知大小流式上传、内容安全扫描、BLAKE3 去重、OpenAPI SDK、Tauri 桌面端。
- 自动化门禁为 Rust 测试 + OpenAPI/Web schema + Web Vitest + 容器冒烟；Playwright E2E 暂不纳入当前路线。
- **v0.5.2/v0.5.9 相关状态**：M18 Redis 共享限流、M19 边缘限速/Compose 启动基线与 M20 TOTP 已完成并通过验收并随 `v0.5.2` 发布；F0 迁移与数据安全网（迁移校验/升级测试、`db check`、备份恢复演练、`cargo deny`/镜像扫描）已随 `v0.5.9` 发布；F1 统一配置 schema（严格校验、capabilities 同源、配置文档/模板生成与差异矩阵）已随 `v0.5.13` 发布；F2 统一 node 模型已随 `v0.6.0` 发布（详见 [STATUS.md](STATUS.md)、[F0 验收](f0-acceptance.md)、[F1 验收](f1-acceptance.md) 与 [F2 验收](f2-acceptance.md)）；M17 已取消；组织/多组织、OIDC RBAC、Passkey 冻结。

### 1.4 v0.4 首批方向（2026-12-27 启动）

用户确认启动方向 A（Web 协作体验）、B（核心文件能力）、D 的 1/2（账号安全与 Token/权限）及 E 的 1（PWA）。首批落地范围：

- **A**：Web 文件列表/网格多选、批量移动（同空间）与批量移入回收站；后续：虚拟滚动、IndexedDB 续传、通知/管理 UI。
- **B**：`0015_search_trgm.sql` 启用 `pg_trgm` 与名称 GIN 索引；后续：全文/标签/收藏、跨空间移动、预览、去重。
- **D1**：活跃会话列表/撤销/撤销其他 + 设置页 UI；TOTP/Passkey 后续。
- **D2**：平台管理员审计 JSON/CSV 导出 + 活动页入口；`audit.exported` 审计。
- **E1**：PWA manifest、图标、静态壳 Service Worker（不缓存 API）。

接口与架构见 [API 契约](api-contract.md) 2.2/2.3、[架构设计](architecture.md) 29；实现与验证记录见 [发布说明](wiki/Release-Notes.md) 0.7。

### 1.5 v0.5.x M18/M19/M20 已完成，M21-M23 冻结（2026-12-28）

- **当前状态**：`v0.6.0` 已发布并作为当前生产支持版本（F2 + F1 + F0 + M18 + M19 + M20；未创建 `v0.5.0` tag）。F2/F1/F0 与 M18/M19/M20 已完成验收（记录见 [PROGRESS.md](../PROGRESS.md)）；M21-M23 仍冻结且不在发布声明中。完整事实见 [STATUS.md](STATUS.md)。
- **本次重整**：暂停所有新功能开发，先对齐文档、接口、架构、部署与 Wiki；**取消 M17 可观测性 A 全部内容**（不做 OTel/Grafana/告警模板），仅保留轻量 `/metrics`、请求 ID 与结构化日志。
- **M18 范围收敛**：只做 Redis 共享限流；Redis SSE Pub/Sub 移出 v0.5.0，跨实例 SSE 继续使用 PostgreSQL `LISTEN/NOTIFY`。组织/多组织、OIDC 角色 RBAC、Passkey 冻结，需另行评审。
- **后续**：F2 已随 `v0.6.0` 发布（F1 随 `v0.5.13`、F0 随 `v0.5.9`）；M21-M23 继续冻结，等待确认后再单独评审。
- 完整决策、架构/API/验收见 [v0.5.0 规划与设计](v0.5.0-planning.md)；Wiki 摘要见 [v0.5.0 规划（Wiki）](wiki/v0.5.0-Plan.md)。

## 2. 既有规划决策（P1-P7，v0.5）

| 编号 | 决策 | 结论与理由 |
| --- | --- | --- |
| P1 | Web 工程渐进升级 | 保留当前可运行的 React + TypeScript + 手写 CSS 基线；在阶段 8/9 逐步引入 TanStack Router/Virtual、统一组件与样式体系（Tailwind/shadcn 或等价轻量方案）与组件测试，不在阶段 7 前做全量重写 |
| P2 | `upload-core` 包化时机 | 先保持 `web/src/upload-core` 独立模块边界；阶段 9 抽为 workspace 包并加入 IndexedDB 持久化，供 SPA 与后续 Tauri 复用 |
| P3 | 认证保持服务端会话 | 继续使用服务端 HttpOnly Cookie、SameSite/Origin 校验与后端 PKCE；不把 OIDC token 放入浏览器存储，`oidc-client-ts` 不再作为必选依赖 |
| P4 | Worker 拆分策略 | 生命周期 Worker 继续以 `cloudfile worker` 子命令提供；预览处理必须拆为独立预览 Worker 进程/镜像与受限子进程，不与 API/生命周期 Worker 共享解码进程 |
| P5 | 可观测性分步落地 | 阶段 7 保持结构化日志与操作摘要；阶段 8 增加轻量 Prometheus 指标、request ID 贯穿与限流/并发保护；M17 复杂观测性（OTel/Grafana/告警模板）已取消，不再实施 |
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
- **后续项**：多实例共享限流/边缘限速已完成并发布；`cargo deny` 与镜像扫描已在 F0/v0.5.9 进入 CI；仍待后续：`cargo nextest`、SBOM/cosign 与 Playwright 基础 E2E（暂缓）；M17 观测性导出与告警模板自动化已取消。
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
| 共享与下载契约（1-2/7.1/7.2） | 内部共享 `/shares` received/outgoing/public + 授权边界面包屑/授权列表 API/成员 UI；公开 `/s/{token}` 默认 Web、`/s/{token}/download` 文件/归档（zip/tar.gz、`entry`/`path`）、`?download=1` 兼容 302、manifest/aria2、安全限流；7.1 密码保护/次数限制/固定版本/管理页；水印/二维码后续 | [共享与 WebDAV 架构](sharing-webdav-architecture.md) | M11 首期已实现：密码/次数/固定版本/统计/manifest + 目录/授权/成员 UI；水印/二维码后续 |
| 文件版本（3） | `file_version` 表（含当前版本）、新版本上传复用上传会话（`targetFileId`）、恢复生成新版本、所有保留版本计入配额、默认保留 10 个/90 天、版本清理、Web 版本历史 UI | [文件版本架构](file-versions-architecture.md) | 首期已实现（空间级策略覆盖/标签待后续） |
| WebDAV 网关（4/7.5） | 只做 WebDAV：独立 Rust `cloudfile-dav` 服务复用领域库，`/dav/spaces/{spaceId}`、`/dav/me`，API Token/应用密码认证，锁/流式/回收站/版本/配额/审计；Web `/settings/webdav` 配置引导；Rust CLI；暂不做 S3/SFTP/FTP/SMB/NFS 网关 | [共享与 WebDAV 架构](sharing-webdav-architecture.md) | WebDAV 网关/Web 引导/反代与 Rust CLI 首期已实现；PROPPATCH/跨空间 MOVE/COPY/客户端手工验收待续 |
| 异步复制与清理（6） | 文件夹异步复制 job（202+进度/临时根原子改名/配额预占/S3 CopyObject/失败清理）；回收站清空/批量 purge/restore（batch/job、逐项结果、sweep 只入队）；高性能清理（拆批短事务、S3 批量删除、引用查询、队列隔离/Worker 并发/归档任务表/指标） | [异步复制与清理架构](async-copy-cleanup-architecture.md) | 首期已实现（含文件夹 purge 上传会话解绑修复） |
| 文件请求/投递链接（7.3） | `/r/{token}` 匿名受限上传到指定目录（token 哈希、过期/撤销、限额/配额/审计/防滥用/可选审核） | [共享与 WebDAV 架构](sharing-webdav-architecture.md) | 首期已实现（管理 UI/审核/更强匿名限流待续） |
| 后端搜索（7.4） | 名称/类型/大小/时间/所有者/空间过滤 + PostgreSQL 索引；OCR/内容索引后续按需 | [API 契约与接口规范](api-contract.md) | 首期已实现（trigram/全文/OCR 待后续） |
| 活动与通知（7.6） | 文件/共享/配额/版本活动时间线、Webhook（签名/重试/死信/事件类型）、站内/邮件/IM 可插拔通知、权限过滤 | [API 契约与接口规范](api-contract.md) | 活动与 Webhook 首期已实现；通知渠道/管理 UI 待后续 |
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
| B. 阶段 8 生产加固与可观测性（首期已完成） | 轻量指标/请求 ID/限流/配额管理 API/运维手册；M17 复杂观测性已取消，E2E 暂缓 | 现有生命周期与预览 Worker | 面向生产部署与运维监控 |
| C. 阶段 7E pack 后端（已完成） | 预览 pack 阈值封口、Range 读取、pack GC 与 LRU 热缓存 | 需要先评估单对象数量/延迟指标 | 预览对象规模增长后的性能优化 |
| D. 阶段 10 变更流与增量同步协议（首期已完成） | 持久化变更日志、快照+游标拉取、SSE 通知、checkpoint/compaction、Web SSE 失效联动；后续客户端同步库/性能优化按指标推进 | 已交付后端与 Web SSE 联动 | 所有客户端增量同步与性能基础 |

说明：A/C/B/D 已按 D → A → C → B 顺序交付首期；后续优先项为 Web Phase 2/3、按指标推进的同步/pack 性能优化与冻结项单项验收（不再包含 M17 观测性，E2E 暂缓）。

### 阶段 8 近期迭代清单（下一阶段起点）

| 顺序 | 任务 | 主要涉及模块 | 验收 |
| --- | --- | --- | --- |
| 1 | Prometheus 指标与 `/metrics`（已完成） | API 指标模块 + 数据库抓取快照 | 指标可抓取，覆盖任务/上传/预览/pack/同步/配额 |
| 2 | 请求/任务追踪 ID（首期完成，最终基线） | `tracing` span、`x-request-id`、任务 payload 关联；不引入 OTel | 日志可按 request/task 检索 |
| 3 | 限流与并发保护（已完成） | API 中间件、上传/下载/预览分类限流配置 | 超限返回稳定 429/503 并记录指标 |
| 4 | 管理员配额管理 API（已完成） | 空间配额读写、审计 | 管理员可调整 quota 并记录审计 |
| 5 | 工程门禁与 E2E（CI 已有；`cargo deny`/镜像扫描已在 F0 完成；Playwright E2E 暂缓，nextest/SBOM 后续） | nextest/SBOM | 流水线门禁通过（E2E 另行排期） |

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
