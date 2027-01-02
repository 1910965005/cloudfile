# cloudfile

基于对象存储的云盘体系，采用模块化架构，以 API 为第一设计对象，再基于 API 构建 SPA Web 端及其他客户端。

- **当前版本**：`v0.11.4`（Web 悬停选择/网格 md 预览/实心文件夹图标/完整公开资料/回收站子页面与只读预览/上传队列 toggle/标签多选/设置布局与导航稳定；无新增迁移；Release run `53144577097` 成功；历史 `v0.10.3` CLI 路径/命令体验，Release run `53016782533` 成功；历史 `v0.10.2` Web 交互/共享/回收站增强，Release run `53011779415` 成功；历史 `v0.10.1` P0-1 上传控制面/数据面分离与一致性修复，Release run `52857119699` 成功；历史 `v0.10.0`、`v0.9.0`、`v0.8.1`、F4/F3/F2/F1/F0 与 M18/M19/M20；未创建 `v0.5.0` tag；更早版本为历史版本）
- **代码基线**：`main`（`v0.11.4` 已发布，tag `2f36a95`，PR #85 merge `662a39a`，验收见 [v0.11.4 验收](v0.11.4-acceptance.md)；历史 `v0.10.3` tag `52021f9` 验收见 [v0.10.3 验收](v0.10.3-acceptance.md)；历史 `v0.10.2` tag `f53cff7` 验收见 [v0.10.2 验收](v0.10.2-acceptance.md)；历史 `v0.10.1` tag `227a6f0` 验收见 [P0-1 验收](p0-1-acceptance.md)；`v0.10.0` 验收见 [v0.10 验收](v0.10-acceptance.md)；M21-M23 保持冻结，不在发布声明中）
- **当前阶段**：`v0.11.4` Web 版本已发布（10 项 Web/API 交互与信息增强；全量 CI、Release workflow 与本地容器验收通过）；`v0.10.3` CLI 批次随后交付；M17 可观测性 A 已取消
- **唯一状态源**：[STATUS.md](STATUS.md)（记录各里程碑实际状态、已知阻断与解冻条件；本页不再维护最新 CI 提交）
- **文档入口**：[文档中心](INDEX.md) · [Wiki 首页](wiki/Home.md) · [架构总览](wiki/Architecture-Overview.md) · [API 契约与接口规范](api-contract.md) · [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md) · [P0-1 验收](p0-1-acceptance.md) · [v0.10 规划](v0.10-kernel-cli-web-plan.md)

## 当前已实现能力（v0.4.0 基线 + v0.5.x 增量）

> v0.5.1 新增：M18 Redis 共享限流（多实例/回退/重连/能力字段）与 M20 TOTP 2FA（后端安全内核、`/mfa`、`/settings/security` 本地二维码/128-bit 恢复码、`/admin/security` 管理员重置、生产 Compose 接线）。v0.5.2 新增：M19 Nginx 分类边缘限速、显式受信代理、边缘/API 429 契约、当前源码栈与外部 DB/S3/Redis overlay 真实启动冒烟。v0.5.9 新增（F0）：迁移不可变校验与旧库升级/一致性/并发测试、只读 `cloudfile db check`、生产备份恢复脚本与 CI 恢复演练、`cargo deny` 与当前源码镜像扫描门禁。v0.5.13 新增（F1）：统一环境变量 schema、严格启动校验/失败退出、capabilities 同源配置、配置文档/`.env.example` 生成与漂移检查、生产/开发/测试差异矩阵。v0.6.0 新增（F2）：单一 node 主表与 `0018`–`0020` 迁移、权限祖先继承与回收站统一、share/grant/sync/DAV/版本/上传/文件请求/复制引用统一、`/api/v1` 多态路径与 `nodeType` 破坏性清理、同步协议 v2、Web/CLI/OpenAPI/文档同步。

| 领域 | 已实现能力 |
| --- | --- |
| 身份与空间 | 本地管理员、OIDC Authorization Code + PKCE、API Token（哈希存储/scope/撤销）、会话 Cookie、应急模式；租户/用户/团队、个人/团队空间、空间成员角色、节点授权（用户/团队）与授权边界路径 |
| 文件与传输 | 统一 `node` 主表（文件/文件夹同表与统一名称约束、祖先授权、回收站子树）、空间/目录/文件元数据、重命名、同空间移动、文件复制与文件夹异步复制（`copy_job`/staging/配额预占/进度/取消）、单次/分片/中转/直传上传、续传、代理/预签名下载（Range）、图片缩略图与预览灯箱、pack 封存/GC/LRU 缓存 |
| 生命周期 | 回收站软删除/恢复/永久删除、批量 purge/restore/清空（`trash_batch`/`trash_batch_item` 异步逐项结果）、保留期清理、文件多版本（上传新版本/历史下载/恢复/删除/清理）、配额预占/结算/释放/对账 |
| 共享与安全 | 公开只读分享 `/s/{token}` 与统一 `/s/{token}/download`（文件/zip/tar.gz、`entry`/`path`、`?download=1`）；M11 密码保护（Argon2id + 30 分钟访问会话）、最大访问/下载次数、固定版本保护、访问/下载统计、JSON/aria2 manifest；内部共享 `received/outgoing/public-links`、目录查找、节点授权/团队空间成员管理 UI |
| 协议与客户端 | 独立 WebDAV 网关 `cloudfile-dav`（`/dav/`、Token Basic/Bearer、锁/版本/回收站/配额/限流）、Web `/settings/webdav` 引导、独立 Rust CLI **`cloudfile-cli`**（配置/profile/临时 Token、路径解析、目录/文件操作、proxy/direct/分片并发/续传传输、完整分享/回收站/版本/搜索/活动/文件请求、快照+游标本地同步引擎 pull/push/status/watch；`cloudfile cli` 自动发现转交；Windows/Linux/Android 构建支持）、Web SPA |
| 发现与集成 | 文件请求 `/r/{token}`（公开单文件受限提交）、搜索 `/api/v1/search` + `/search`、活动时间线 `/api/v1/activity` + `/activity`、Webhook（HMAC-SHA256、重试/死信、`scan` 队列） |
| 同步 | 持久化 `sync_change`/`space_sync_state`、快照/增量游标 `v2:<generation>:<seq>`（旧 v1 返回 410 reset）、`kind` + `nodeId` 事件、SSE 唤醒提示、compaction/prune、Web SSE 查询缓存失效 |
| 运维与安全 | `/metrics`、`x-request-id`、分类限流/并发保护、M18 Redis 共享限流、M19 Nginx 边缘限速（默认关闭、显式受信代理、统一 429/透传）、M20 TOTP 安全中心、`/healthz`/`/readyz`、管理员运维摘要/空间配额/应急模式、审计日志、多队列 Worker 隔离（cleanup/copy/scan/preview）、生产 Compose 与 Nginx Web 镜像、当前源码/外部 overlay 冒烟 |
| 质量门禁 | Rust fmt/clippy/全量测试（含 SQLx 集成测试与 cloudfile-cli 真实 API 集成测试）、F2 旧库升级/最终 node schema/schema parity/幂等/并发/冲突测试、配置 schema/严格校验/未知变量与 secret 脱敏测试、RustFS 兼容套件、OpenAPI/Web schema 漂移检查、配置文档/`.env.example` 生成 diff 检查、Web Vitest 与生产构建、Nginx 边缘配置/容器回归、当前源码栈与外部 overlay 真实启动、生产 Compose 组模板校验、`cargo deny`、当前源码镜像 Trivy 扫描、`db check` 与备份恢复演练（见 [F2 验收](f2-acceptance.md)、[F1 验收](f1-acceptance.md) 与 [F0 验收](f0-acceptance.md)） |
| 发布与部署 | 当前生产发布 [`v0.11.4`](https://github.com/1910965005/cloudfile/releases/tag/v0.11.4)（Web 体验/回收站/公开资料增强，无新增迁移；Release run `53144577097` 成功）；历史 [`v0.10.3`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.3)（CLI 路径/命令体验）、[`v0.10.2`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.2)（Web 交互/共享/回收站增强）、[`v0.10.1`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.1)（P0-1，迁移 `0028`）、[`v0.10.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.0)（方向 1 基础批次）、[`v0.9.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.9.0)、[`v0.8.1`](https://github.com/1910965005/cloudfile/releases/tag/v0.8.1)、[`v0.8.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.8.0)、[`v0.7.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.7.0)、[`v0.6.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.6.0)、[`v0.5.13`](https://github.com/1910965005/cloudfile/releases/tag/v0.5.13)、[`v0.5.9`](https://github.com/1910965005/cloudfile/releases/tag/v0.5.9) 等；统一 `vX.Y.Z` tag 发布 CLI（Linux/Windows x86_64、Android arm64-v8a）、公开 GHCR 镜像（`cloudfile`、`cloudfile-web`，linux/amd64）与 GitHub Release；生产 Compose 组位于 `deploy/compose/`（基础内部网络 + HTTP/Caddy HTTPS/源码构建/Redis/外部 DB/S3 overlay），`scripts/init-prod-env.sh` 生成密钥 |

## 架构一句话

```text
Web SPA / CLI / WebDAV 客户端
        │  HTTPS / 同源 Cookie 或 API Token
        ▼
api（Rust/Axum：认证/空间/元数据/上传/下载/配额/版本/分享/搜索/活动/Webhook/管理）
  ├── PostgreSQL：元数据/权限/配额/审计/同步/任务/版本/回收站/分享/文件请求/Webhook
  ├── S3 兼容对象存储（RustFS）：不可变 blob、预览单对象/pack
  ├── cleanup 队列 ← worker（清理/回收站批量/版本清理/sweep）
  ├── copy 队列    ← worker-copy（文件夹异步复制）
  ├── scan 队列    ← worker-scan（Webhook 投递）
  ├── preview 队列 ← preview-worker（缩略图生成/pack/清理）
  └── cloudfile-dav（独立 WebDAV 网关，复用领域库/Token/锁）
```

设计原则：PostgreSQL 是元数据/权限/任务/配额唯一真相源；对象存储只存不可变字节；业务写路径在事务内完成状态变更、同步事件、审计与任务入队；长操作/外部 I/O 异步化；公开链接与能力 Token 只存哈希；未实现能力不造假。

## 技术选型

- **后端**：Rust（Axum + Tokio + SQLx + aws-sdk-s3 + utoipa），PostgreSQL 18，S3 兼容对象存储（开发/测试使用 RustFS 1.1.0）。
- **协议网关**：独立 `cloudfile-dav` crate/容器，挂载 `/dav/`。
- **Worker**：`cloudfile worker`（cleanup）、`worker-copy`、`worker-scan`、`cloudfile-preview worker`（preview）。
- **Web**：React + TypeScript strict + Vite + pnpm + TanStack Router/Query + openapi-fetch + Radix + lucide + Vitest；独立 workspace 包 `@cloudfile/upload-core`。
- **契约**：OpenAPI 3.1 由 Rust DTO/utoipa 生成并提交；`web/src/api/schema.d.ts` 由契约生成，不手改。
- **部署**：开发 Compose（根 `compose.yaml` app profile）与生产 Compose 组（`deploy/compose/`：GHCR 镜像基础模板 + 可选 HTTP/Caddy HTTPS/源码构建 overlay；默认内部网络，不发布宿主机端口；`scripts/init-prod-env.sh` 生成 `.env`）。

## 仓库结构

| 路径 | 内容 |
| --- | --- |
| `crates/cloudfile/` | API、领域模块、数据库迁移 `0001..0028`（`0018`–`0020` F2 统一 node 模型；`0028` P0-1 上传控制面/预览 claim）、任务队列/Worker、OpenAPI 生成 |
| `crates/cloudfile-cli/` | 独立 CLI `cloudfile-cli`（配置/传输/同步引擎/命令/集成测试） |
| `crates/cloudfile-storage/` | S3 适配、流式上传/下载、预签名、校验、RustFS 兼容套件 |
| `crates/cloudfile-preview/` | 独立预览 Worker |
| `crates/cloudfile-dav/` | 独立 WebDAV 网关 |
| `web/` | React SPA、组件测试、`packages/upload-core/` |
| `openapi/openapi.json` | 提交的 OpenAPI 契约（当前 103 个已生成路径，含 M18/M20 已发布能力；`/metrics` 与 `/api/v1/openapi.json` 为运维/契约端点不纳入 schema） |
| `docs/`、`docs/wiki/` | 架构、API 契约、决策、规划、运维、部署与 Wiki 操作手册 |
| `.github/workflows/ci.yml` | GitHub-hosted 全量 CI（fmt/clippy/全量后端测试/RustFS 兼容/OpenAPI 与 Web schema 漂移/Web 测试与构建/边缘容器回归/当前源码与外部 overlay 冒烟） |

## 快速开始（低内存开发环境）

当前主机为 2 核 2 GiB + 2 GiB Swap：**本地禁止编译，所有 Rust/Web 编译、测试和镜像构建都交给 GitHub Actions；本地只编辑源码并按需启动不编译的依赖容器**。完整规则与 Actions 产物获取方式见 [低内存开发环境](development-environment.md)。

```bash
# 只启动轻量依赖容器（PostgreSQL/RustFS/Dex），带内存上限；不构建源码
docker compose -f compose.yaml -f compose.lowmem.yaml up -d postgres rustfs dex
docker stats --no-stream
docker compose -f compose.yaml -f compose.lowmem.yaml down

# 质量门禁由 PR 的 GitHub Actions 执行（Rust/Web/契约/Compose）
gh pr checks --watch
```

禁止在本地执行 `make api`、`make tools`、`cargo build/test`、`pnpm build/test`、`docker compose build` 或完整 app profile。开发管理员：`admin` / `cloudfile-dev-admin-password`；Dex 测试账号：`admin@cloudfile.local` / `password`（仅开发环境，需依赖容器运行）。

## 文档地图

| 文档 | 说明 |
| --- | --- |
| [文档中心](INDEX.md) | 按角色/用途导航全部设计、决策、规划、运维与 Wiki 文档 |
| [Wiki 首页](wiki/Home.md) | 用户/管理员/集成/开发操作手册入口、功能状态与安全提示 |
| [架构总览（Wiki）](wiki/Architecture-Overview.md) | 架构、数据流、模块/队列/安全边界与文档阅读路线 |
| [架构设计](architecture.md) | 总体架构、模块边界、各子系统、v0.9 实现收敛、F2 统一 node 模型与 v0.10 客户端内核规划（第 31/34 节） |
| [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md) | 全格式在线预览（A1）、安全 `inline`/只读审计 API、文件请求中心、二维码、Admin Webhooks/Audit、大目录虚拟滚动与 IndexedDB 续传（规划中，未实现） |
| [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)、[v0.10.0 验收](v0.10-acceptance.md)、[P0-1 验收](p0-1-acceptance.md) | 共享 Rust 内核 crate/依赖边界、CLI 内核+外壳拆分与 v2 同步状态、Web `PlatformProvider`、13 PR 拆分与验收证据；v0.10.1 P0-1 上传事务边界与一致性修复验收 |
| [API 契约与接口规范](api-contract.md) | 认证/错误/分页/202 异步/能力 Token/Webhook 约定与端点目录 |
| [cloudfile-cli 架构与接口规范](cli-architecture.md) | CLI 拆分/自动发现、配置与 Token、命令/API 映射、传输/同步引擎、退出码、三平台构建与测试 |
| [OpenAPI 契约](../openapi/openapi.json) | 字段级可机读契约 |
| [决策记录](decisions.md) | D/O/T/P/W/S/SH/RV/GW/AJ/R、v0.9 C1-C7 与 v0.10 KD1-KD14 决策 |
| [设计与工程标准](design-standards.md) | 架构/URL/API/DB/存储/任务/安全/前端/测试/文档统一标准 |
| [共享与 WebDAV 架构](sharing-webdav-architecture.md) | 内部/公开共享、M11 分享安全与授权管理、WebDAV 网关 |
| [文件版本架构](file-versions-architecture.md) | `file_version`、恢复语义、配额、清理与固定版本保护 |
| [异步复制与清理架构](async-copy-cleanup-architecture.md) | 文件夹异步复制、回收站批量/清空、高性能清理 |
| [变更流与增量同步协议](sync-protocol.md) | 快照/游标/SSE/compaction 协议 |
| [Web 界面需求与开发指南](web-ui-guide.md) | 路由、应用壳、文件页、主题与交互标准 |
| [项目详细规划](project-planning.md)、[当前状态与任务规划](roadmap.md) | 当前基线、路线图、任务拆分、里程碑与风险 |
| [配置参考](configuration.md)、[F2 验收](f2-acceptance.md)、[F1 验收](f1-acceptance.md)、[生产部署指南](deployment.md)、[运维手册](operations.md) | 统一配置 schema、严格校验/差异矩阵、生产 Compose/TLS/备份恢复、指标/告警/排障 |
| [Wiki 操作手册](wiki/Home.md) | 快速开始、用户/管理员/共享/WebDAV/CLI/运维/开发/API/FAQ/发布说明 |
| [RustFS 兼容性测试记录](rustfs-compatibility.md) | RustFS 1.1.0、CRC64NVME、预签名与 CORS 实测结果 |

> 根目录与 `docs/` 均不保留 `README.md`（避免 GitHub 自动展示旧内容）；本文件 `docs/PROJECT.md` 为项目说明。

## 当前边界（未实现/后续讨论项）

- **v0.12.0 大 A+B（规划中，AB-0 文档先行，尚未上线）**：已确认按 AB-1–AB-6 分批交付全格式在线预览（A1：音视频/PDF/文本/Markdown/代码，含公开分享）、文件请求中心、复用 `qrcode.react` 的二维码分享、`/admin/webhooks`、`/admin/audit`、大目录 `>100` 虚拟滚动与 IndexedDB 续传持久化（零新迁移；A2 后端 `ffmpeg`/`poppler` 缩略图延后）；详见 [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md)。
- **v0.11.4 已发布（Web 体验/回收站/公开资料）**：悬停复选框、内联批量栏、网格 md 预览、实心文件夹图标、完整公开资料、回收站独立子页面/只读预览、上传队列 toggle、标签搜索多选、设置布局与导航稳定；详见 [v0.11.4 验收](v0.11.4-acceptance.md)。
- **v0.10.3 已发布（CLI 路径/命令体验）**：默认个人空间与 `default:` 别名、位置目标 upload、目录语义 download/自动建目录/`--output-file`、自动父目录 mkdir/`--parent-id`、Windows shell 路径与帮助示例；详见 [v0.10.3 验收](v0.10.3-acceptance.md)。
- **v0.10.2 已发布（Web 交互/共享/回收站增强）**：文件单击选中/双击打开、网格缩略图铺满、标签新建即应用、共享来源路径/共享者资料页、回收站只读详情、设置导航选中态修复；详见 [v0.10.2 验收](v0.10.2-acceptance.md)。
- **v0.10.1 已发布（P0-1）**：上传/外部 S3 I/O 移出 PostgreSQL 事务/连接/行锁，CAS/lease + 短事务最终提交、Worker/崩溃恢复、预览 pack claim/finalize、上传流超时/并发与 DB pool 防护、P0-2/P0-5/P0-6 同批修复；新增迁移 `0028`；详见 [P0-1 验收](p0-1-acceptance.md)。
- **v0.10 方向 1 已发布（随 `v0.10.0`）**：共享 Rust 客户端内核（`cloudfile-sdk`/`transfer`/`store`/`sync` + `cloudfile-client`）、CLI「内核库 + 外壳」拆分（同步状态升级为 `version: 2` 干净 JSON，旧 v1 不兼容需 `sync pull --reset`）、Web `PlatformProvider` 平台边界（13 张视觉基线零变化）；K0–K7 共 13 个 PR 已收口；SQLite/内容缓存仅定义 trait/DDL/文档，不引入 `sqlx`/`rusqlite`；无新增服务端 API/迁移。详见 [v0.10 规划](v0.10-kernel-cli-web-plan.md)、[v0.10.0 验收](v0.10-acceptance.md) 与 [STATUS.md](STATUS.md)。
- CLI 后续（历史记录，部分纳入 v0.10 规划）：`sync watch` SSE/文件事件、后台守护进程/FUSE 挂载、凭据 keyring、多平台自动发布流水线扩展；
- 公开分享水印/二维码、访问分析图表、分享设置修改 API；文件请求管理 UI/可选审核与更强匿名限流；Webhook 管理 UI 与站内/邮件/IM 通知渠道。
- 视频/PDF/Office 预览、未知大小流式上传、内容扫描/去重；搜索 trigram/全文索引；WebDAV `PROPPATCH`/跨空间 MOVE/COPY/>5 GiB PUT 与桌面客户端手工验收。
- **v0.5.2 已发布范围**：M18 Redis 共享限流、M19 Nginx 边缘限速与 Compose 启动基线、M20 TOTP 安全中心均已完成验收并发布（记录见 [PROGRESS.md](../PROGRESS.md)）；Redis SSE Pub/Sub 仍移出，跨实例 SSE 继续使用 PostgreSQL `LISTEN/NOTIFY`。
- **v0.5.9 已发布范围（F0）**：迁移不可变校验/旧库升级/一致性/并发测试、只读 `db check`、备份恢复脚本与 CI 演练、`cargo deny` 与当前源码镜像扫描门禁；详见 [F0 验收](f0-acceptance.md)。无新增数据库迁移。
- **v0.6.0 已发布范围（F2）**：单一 `node` 主表、引用统一、权限/回收站统一、`/api/v1` 破坏性清理（路径 `node_id` + DTO `kind`）、sync v2 游标、`file_request` 撤销保留历史、`0018`–`0020` 迁移与完整升级/恢复测试；详见 [F2 验收](f2-acceptance.md)。
- **v0.5.13 已发布范围（F1）**：统一配置 schema、严格启动校验/失败退出、capabilities 同源配置、配置文档/`.env.example` 生成与 CI 漂移检查、生产/开发/测试差异矩阵；详见 [F1 验收](f1-acceptance.md) 与 [配置参考](configuration.md)。无新增业务 API/数据库迁移。
- **冻结/不在当前发布声明**：M21 组织/多组织、M22 OIDC RBAC、M23 Passkey 未开始，保持冻结，不在发布声明中。详见 [STATUS.md](STATUS.md)。
- **已取消**：M17 可观测性 A（OTel、Grafana、Prometheus 告警模板及其他复杂观测性）；仅保留既有轻量 `/metrics`、请求 ID 与结构化日志。
- **尚未实现**：Web TanStack Virtual、管理员任务重放/审计检索 UI、IndexedDB 续传持久化、OpenAPI SDK、Tauri 2 桌面端；`cargo nextest`、SBOM/cosign 与自动化告警未进入 CI；`cargo deny` 与当前源码镜像扫描已在 v0.5.9 进入 CI；Playwright E2E 暂缓。PWA 与批量操作已在 v0.4.0 交付。

后续大进程将在文档整理与全量测试完成后另行讨论。
