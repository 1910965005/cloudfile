# cloudfile

基于对象存储的云盘体系，采用模块化架构，以 API 为第一设计对象，再基于 API 构建 SPA Web 端及其他客户端。

## 当前阶段

架构设计已确定技术选型，阶段 0 已完成工程骨架、容器化开发环境、OpenAPI 契约、PostgreSQL 任务表与 RustFS 兼容性验证。

阶段 1 已完成：身份/团队/空间/目录与文件元数据、本地管理员登录、会话、API Token、应急模式、Dex OIDC 登录 API，以及空间/团队/目录/文件元数据与节点授权 API；Web 首页已提供本地管理员与 OIDC 登录入口、登录状态与退出登录。

阶段 2 已完成：中转上传会话状态机、单次/分片流式上传、分片续传查询、完成校验与元数据提交、取消/过期清理以及空间配额预占与结算 API。

阶段 3 已完成：预签名单次直传与分片直传、分片级续传查询、短时预签名签发及与中转共享的上传会话、配额和提交校验。

阶段 4 已完成：代理流式下载、单区间 Range 与 416 语义、预签名下载、原始文件名响应头以及统一权限校验与下载审计 API。

阶段 5 已完成：Web SPA 已接入空间与目录浏览、新建文件夹、下载入口和统一上传管理器；上传管理器支持单次/分片上传、中转/直传模式、4 路分片并发、失败重试、取消、会话持久化与基于服务端 `ListParts` 的刷新后续传，并在浏览器端计算 CRC64NVME 分片校验值。

阶段 6 已完成：新增后台 Worker 与生命周期任务调度，处理 `upload.cleanup`/`file.cleanup` 幂等清理任务、过期上传会话扫描与配额释放、软删除文件配额返还与无引用 blob 清理、配额对账修复，以及平台管理员运维摘要 API（任务队列/死信/活跃与过期上传）和死信结构化错误日志。

阶段 7 首期与 7E 已完成：新增预览数据模型（`preview_asset`/`preview_pack`）、`PreviewStore` 单对象存储路径、独立 `cloudfile-preview` 预览 Worker（Rust `image` 解码、严格尺寸/像素/大小限制、EXIF 方向处理与元数据剥离、`sm` 256px/`md` 1024px、无损 WebP 优先/JPEG 回退）、预览状态与内容 API、上传完成异步触发、文件删除后 stale 标记与 `preview.cleanup` 清理任务，以及 Web 端图片缩略图与按需预览弹窗。7E 增加阈值触发的 `preview.pack.seal` 封口任务（顺序拼接 pack + `preview_asset` 偏移索引）、对象存储 Range 按偏移读取、`preview.cleanup`/`preview.pack.gc` 空 pack 回收，以及 API 进程可选 LRU 预览热缓存。

阶段 9 Web Phase 1 已完成：Web 端升级为 TanStack Router 应用壳，提供独立登录页、`/files` 稳定 ID 目录路由（`/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}`）、`/settings` 与 `/admin/overview` 管理后台；实现 Windows Fluent 语义 Token 主题（浅色/深色/自动、首屏无闪烁，预留 Material 3 / Apple HIG 主题包）、空间切换、列表/网格、搜索/排序、新建文件夹、上传抽屉、下载、缩略图与预览灯箱、移动端导航和基于角色的权限禁用态。重命名/移动/删除、文件详情抽屉与 API Token 界面在 Phase 2/3 继续补齐。

阶段 10 首期已完成：新增持久化空间变更日志（`space_sync_state`/`sync_change`）、所有文件/文件夹写路径同事务追加 upsert/墓碑与事务性 `pg_notify`、快照分页与 opaque 游标 `v1:<generation>:<seq>` 增量拉取、PostgreSQL LISTEN/NOTIFY + SSE `/api/v1/sync/events` 轻量通知、后台 compaction/prune 分代快照与日志清理，以及 Web 端 SSE 查询缓存失效联动。后续同节点折叠、分区表等高性能优化按指标启用。

Web 后续阶段与协作能力已继续落地：Web 完成 Phase 2/3（重命名/移动/删除、文件详情抽屉、预览灯箱序列导航、拖拽上传覆盖层、Toast、API Token 管理、上传偏好、配额管理/应急模式管理页）；新增回收站（软删除/恢复/永久删除/保留期清理，回收站期间保留配额与内容）、只读公开分享链接（哈希存储、过期/撤销、文件与文件夹公开只读页面）、文件复制（同租户跨目录/空间、配额与对象复制）以及管理员空间配额列表 API；`upload-core` 已抽离为 `web` 内的 workspace 包 `@cloudfile/upload-core`。文件版本、视频/PDF/Office 预览、OTel 与 Playwright E2E 仍为后续项。

阶段 8 首期已完成：新增 Prometheus `GET /metrics`（HTTP 请求/耗时、限流拒绝、配额调整计数，以及任务队列、上传会话、预览资产、preview pack、同步日志、空间配额的数据库抓取 gauge）、`x-request-id` 请求 ID 与 tracing span、按客户端/类别的令牌桶限流（支持 `Retry-After`）与并发槽保护、平台管理员空间配额读写 API（`GET/PUT /api/v1/admin/spaces/{space_id}/quota`，带 `quota.updated` 审计）以及运维手册 [docs/operations.md](docs/operations.md)。OpenTelemetry OTLP 导出、多实例共享限流与 Playwright E2E 列为后续项。

架构规划已升级至 **v0.7**：在 v0.6 Web 应用壳/稳定 ID 路由/主题系统之外，新增全客户端**变更流与增量同步协议**——持久化空间变更日志、opaque 游标 `v1:<generation>:<seq>`、快照+增量拉取、PostgreSQL LISTEN/NOTIFY + SSE 唤醒通知、checkpoint/compaction 分代快照与日志清理，以及统一客户端同步状态机。Web 指南见 [Web 界面需求与开发指南](docs/web-ui-guide.md)，同步协议见 [变更流与增量同步协议](docs/sync-protocol.md)，整体阶段与下一步候选见 [当前状态与任务规划](docs/roadmap.md)。

开发环境 API 启动时会幂等创建本地管理员（Compose 默认用户名 `admin`，密码 `cloudfile-dev-admin-password`，仅用于本地开发）；OIDC 使用 Dex 测试账号 `admin@cloudfile.local` / `password`。

## 容器化开发

开发、构建、测试和运行全部在容器内完成，不在宿主机安装 Rust、Node.js、PostgreSQL 或 RustFS。需要 Docker Engine 与 Docker Compose v2。

```bash
# 首次构建工具镜像并启动依赖：PostgreSQL、RustFS、Dex
make tools
make up

# 运行完整开发栈（API + Web + 依赖）
make api          # Web 在 http://127.0.0.1:5173 ，API 在 http://127.0.0.1:8080，同时启动生命周期 Worker 与预览 Worker

# 常用质量检查
make rust-fmt
make rust-lint
make rust-test
make rust-compat  # RustFS 兼容性套件（需先 make up）
make contract-check
make web-build
make web-test

# 停止；make clean 会连同数据卷一起删除
make down
```

如果当前用户没有 Docker 权限，可覆盖 Compose 命令，例如：`make up COMPOSE="sudo docker compose"`。

生产部署使用独立的 `compose.prod.yaml`（生产 Web 静态镜像 + Nginx SPA fallback/反代、生产 Rust 镜像、独立凭据与健康检查），变量模板见 `.env.production.example`，完整步骤、TLS 反代示例、同源中转/受控直传模式与备份恢复见 [生产部署指南](docs/deployment.md)。

```bash
cp .env.production.example .env   # 修改强密码/公网 URL
sudo docker compose -f compose.prod.yaml --env-file .env up -d --build
```

Compose 默认提供以下开发服务：

| 服务 | 地址 | 说明 |
| --- | --- | --- |
| `postgres` | `127.0.0.1:5432` | PostgreSQL 18.6，用户/密码/库名均为 `cloudfile` |
| `rustfs` | `127.0.0.1:9000`（控制台 `9001`） | 固定版本 `rustfs/rustfs:1.1.0` |
| `dex` | `http://127.0.0.1:5556/dex` | 开发用 OIDC，测试账号 `admin@cloudfile.local` / `password` |
| `api` | `http://127.0.0.1:8080` | `api`、`worker` 与 `web-dev` 位于 `app` profile，由 `make api` 启动 |
| `worker` | — | 后台生命周期 Worker：过期会话、清理任务、配额对账；也可运行 `worker --once` |
| `preview-worker` | — | 独立预览 Worker：图片缩略图异步生成与预览清理 |
| `web-dev` | `http://127.0.0.1:5173` | Vite 开发服务器，`/api`、`/readyz` 代理到 `api` |

所有数据、Cargo 缓存和 pnpm 缓存均保存在 Docker 命名卷中。`.env.example` 仅记录容器内使用的环境变量名，Compose 已内置开发默认值。API 的 `/readyz` 会同时检查 PostgreSQL 与 RustFS 对象存储的连通性。

## 核心方向

- 控制面与数据面分离：PostgreSQL 和 API 管理状态，对象存储承载文件数据。
- 元数据与实体文件分离：逻辑文件信息在数据库中，对象存储中只保存以系统生成 key 命名的不可变对象。
- 标识：内部实体统一使用 UUIDv7；逻辑 `file_id` 与物理 `blob_id` 分离，对象 key 由 `blob_id` 派生。
- 两种上传路径：服务端流式中转，或服务端签发预签名地址后由客户端直传对象存储。服务端提供默认策略，客户端可在允许范围内显式覆盖。
- 多用户与空间模型：支持个人空间、团队空间及空间间共享授权。
- 大文件：直传与中转统一采用逻辑分片 + S3 Multipart Upload，支持分片级续传；默认 100 MiB 阈值、16 MiB 自适应分片。
- 校验：使用 S3 原生校验和，首选 CRC64NVME，RustFS 不支持时回退 CRC32C/SHA-256。
- 认证：标准 OIDC 为普通用户主认证方式，默认内置本地管理员账号与本地应急模式。
- 预览：缩略图作为派生资产异步生成，通过 `PreviewStore` 抽象存储，目标形态为对象存储打包（pack）+ 缓存。
- 模块化单体起步：模块边界清晰，后续按需要拆分服务。
- API 优先：SPA、桌面端、移动端和 CLI 共用同一套 API。

## 技术选型

- 后端：Rust（Axum + Tokio + SQLx + aws-sdk-s3），自建 PostgreSQL 任务表。
- 契约：utoipa 生成并提交 OpenAPI，前端生成 TypeScript 客户端。
- 前端：React + TypeScript + Vite + pnpm，TanStack Query / Router，Radix + Tailwind CSS + lucide，独立 workspace 包 `@cloudfile/upload-core`。
- Worker / CLI：Rust；桌面端后续用 Tauri 2 复用 SPA。
- 工程：`crates/cloudfile`（API、迁移、任务队列）与 `crates/cloudfile-storage`（S3 适配与 RustFS 兼容性套件）；`web/` 为 React SPA。

## 文档

- [架构设计（当前 v0.7）](docs/architecture.md)：总体架构、身份与空间模型、上传下载体系、预览缩略图、Web 界面与主题架构、变更流与增量同步、数据模型、任务生命周期、技术选型与演进路线。
- [当前状态与任务规划（v0.7）](docs/roadmap.md)：阶段 0-7 首期交付基线、架构收敛决策、阶段 8-13（含阶段 10 同步协议）与 Web 界面优化任务拆分、验收标准与下一步候选。
- [决策记录（v0.7）](docs/decisions.md)：D1-D10、O1-O8、T1-T8、P1-P7、W1-W8 与 S1-S6 决策、Web/同步架构取舍、缩略图存储分析、方案对比与参考资料。
- [Web 界面需求与开发指南（v0.7）](docs/web-ui-guide.md)：Web 信息架构、稳定 ID 路由、文件主界面、设置/管理后台、Windows Fluent 主题系统、前端工程规范与 Phase 1-4 实施计划。
- [生产部署指南](docs/deployment.md)：`compose.prod.yaml` 生产栈、生产 Web 静态镜像与 SPA fallback、反向代理 TLS 示例、上传/下载部署模式、备份恢复与验证清单。
- [运维、可观测性与生产加固指南](docs/operations.md)：Prometheus 指标、请求 ID、限流/并发保护配置、管理员配额 API、预览 pack/缓存配置、备份恢复与故障排查。
- [变更流与增量同步协议（v0.7）](docs/sync-protocol.md)：变更日志数据模型、游标/快照/增量 API、SSE 通知、checkpoint/compaction、高性能策略、客户端同步状态机与阶段 10 实施验收。
- [文档中心](docs/README.md)：按角色/用途索引全部设计、标准、规划、部署、运维与 Wiki 文档。
- [项目详细规划](docs/project-planning.md)：当前基线、v0.8 确认优先范围、系统结构、详细路线图与任务拆分、里程碑、质量门禁、风险与决策事项。
- [设计与工程标准（v0.8）](docs/design-standards.md)：架构/API/数据库/任务/安全/前端/测试/文档统一标准与评审检查清单。
- [共享与 WebDAV 架构](docs/sharing-webdav-architecture.md)：内部/公开共享、`/shares`/`/s/{token}`/下载契约、WebDAV 网关与 `/settings/webdav` 引导。
- [文件版本架构](docs/file-versions-architecture.md)：`file_version`、恢复语义、配额口径、策略与清理、Web 版本历史。
- [异步复制与清理架构](docs/async-copy-cleanup-architecture.md)：文件夹异步复制、回收站批量清空、高性能异步清理与任务治理。
- [价格、成本与资源预算](docs/pricing-and-cost.md)：部署成本公式、档位资源预算、假设参数下的成本示例、可选商业化定价模型与采购检查清单。
- [Wiki 操作手册](docs/wiki/Home.md)：快速开始、用户/管理员手册、共享与 WebDAV 指南、部署指南、运维 Runbook、开发指南、API 指南、故障排查 FAQ、发布说明。
- [RustFS 兼容性测试记录](docs/rustfs-compatibility.md)：RustFS 1.1.0、CRC64NVME、预签名与 CORS 的实测结果。

## 架构版本

- 每个架构策略版本在 `docs/architecture.md` 文首标明版本号并记录变更摘要。
- 历史版本通过 Git 标签保存：`arch-v0.1`、`arch-v0.2`、`arch-v0.3`、`arch-v0.4`、`arch-v0.5`、`arch-v0.6`、`arch-v0.7`。
- 当前工作区文件始终代表最新有效版本。
