# cloudfile 项目详细规划文档

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 历史规划与后续路线；当前实际状态统一见 [STATUS.md](STATUS.md) |
| 日期 | 2026-12-30 |
| 当前生产基线 | `v0.10.0`（方向 1 基础批次：共享 Rust 内核、CLI 拆分与同步 v2、Web PlatformProvider；见 [v0.10 验收](v0.10-acceptance.md)）；历史能力包含 v0.9.0、v0.8.1、F4/F3/F2/F1/F0 与 M18/M19/M20；M21-M23 冻结，不在发布声明中 |
| 相关文档 | [架构设计](architecture.md)、[决策记录](decisions.md)、[v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)、[API 契约与接口规范](api-contract.md)、[cloudfile-cli 架构与接口规范](cli-architecture.md)、[设计与工程标准](design-standards.md)、[共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md)、[部署优化架构](deployment-optimization-architecture.md)、[Web 指南](web-ui-guide.md)、[同步协议](sync-protocol.md)、[运维手册](operations.md)、[生产部署指南](deployment.md)、[成本与价格文档](pricing-and-cost.md)、[Wiki 操作手册](wiki/Home.md) |
| 说明 | 本文档汇总当前已交付能力、系统结构、质量基线、后续路线、任务拆分、里程碑、风险与决策事项；价格/预算评估见独立文档 |

## 1. 项目定位与目标

### 1.1 产品定位

cloudfile 是一个 **API-first、自托管、基于对象存储的云盘体系**：

- 控制面：PostgreSQL 保存身份、空间、文件/文件夹元数据、权限、上传会话、配额、任务队列、同步变更日志、预览索引、回收站与分享链接。
- 数据面：S3 兼容对象存储保存不可变文件字节、预览单对象/pack 对象；PostgreSQL 是元数据与权限的唯一真相源。
- 客户端：Web SPA（Nextcloud 式应用壳 + Proton/OneDrive 式文件交互）、后续 Rust CLI、Tauri 2 桌面端与移动端/PWA。
- 异步任务：生命周期 Worker 与独立预览 Worker 通过 PostgreSQL 任务表租约执行清理、对账、同步维护、预览生成与 pack 封口；不阻塞上传/下载主链路。

### 1.2 核心目标

1. **可靠的数据面**：逻辑文件与物理 blob 分离、对象键不可变、校验与配额台账可对账，删除/回收站/复制/分享均保证引用完整性。
2. **统一 API 契约**：OpenAPI 由 Rust DTO 与路由生成并提交；Web 类型由契约生成，禁止手改 `web/src/api/schema.d.ts`。
3. **渐进式 Web 体验**：稳定 ID 路由、主题 Token 模块化、权限感知 UI、上传续传/下载/预览完整链路。
4. **增量同步基础**：持久化变更日志 + opaque 游标 + SSE 唤醒提示，为多端本地同步库打基础。
5. **可运维的生产部署**：生产 Web 静态镜像 + Nginx SPA fallback/反代、独立凭据、健康检查、Prometheus 指标、请求 ID、分类限流、配额管理、备份恢复手册。
6. **可协作与可恢复**：回收站、只读公开分享、文件复制已落地；文件版本与更完整协作能力继续补齐。
7. **可审计与安全**：敏感操作写审计、API Token 哈希存储、公开分享仅存 token 哈希、上传/下载/预览权限统一校验、对象存储不直接暴露公网（默认模式 A）。

### 1.3 工程约束

- 所有开发、构建、测试、运行在 Docker/Compose 容器内执行，不依赖宿主机 Rust/Node/PostgreSQL/RustFS 安装。
- 当前开发环境资源有限（约 2 核），Rust 全量编译/测试较慢；避免并行运行多个 Cargo 任务，采用定向测试先行 + 阶段末全量门禁。
- 不允许为了 UI 造假：后端尚未实现的能力在 Web 中隐藏或明确标注后续，不放置无作用按钮。
- 破坏性操作（删除/永久删除/清空回收站/撤销 Token/分享/调整配额/应急模式）必须确认并审计。

## 2. 当前系统结构与实现基线

### 2.1 进程与部署单元

```text
浏览器 / CLI / 后续桌面端
          │  同源 HTTPS（/api、/healthz、/readyz、/metrics 内网）
          ▼
  反向代理 TLS (Caddy/Nginx/云 LB)
          ├── /api、/healthz、/readyz → api (Rust/Axum：认证/空间/元数据/上传/下载/预览/配额/同步/分享/搜索/活动/Webhook/管理)
          ├── /dav/ → cloudfile-dav（WebDAV 网关，独立二进制/容器，Token 认证/锁/协议）
          └── 其他 → web 静态服务（SPA fallback；开发为 Vite web-dev）
                    │  PostgreSQL（元数据/配额/审计/同步/任务/版本/回收站/分享）
                    │  S3 兼容对象存储（不可变 blob、预览单对象/pack）
                    ├── cleanup 队列 ← worker（上传/文件清理、回收站单条与批量、版本清理、sweep）
                    ├── copy 队列    ← worker-copy（copy.tree 文件夹异步复制）
                    ├── scan 队列    ← worker-scan（webhook.deliver 外部投递重试/死信）
                    └── preview 队列 ← preview-worker（缩略图生成/pack/清理）
```

### 2.2 代码仓库结构

| 路径 | 作用 |
| --- | --- |
| `crates/cloudfile` | API 服务、领域模块、数据库迁移、任务 Worker、OpenAPI 生成 |
| `crates/cloudfile-storage` | S3 适配、流式上传/下载、预签名、校验、RustFS 兼容测试 |
| `crates/cloudfile-preview` | 独立预览 Worker（图片解码缩放、WebP/JPEG、EXIF、pack 封口/清理） |
| `crates/cloudfile-dav` | 独立 WebDAV 网关服务（Token 认证/锁/流式/复用领域库） |
| `web/` | React + TypeScript strict + Vite + pnpm Web SPA |
| `web/packages/upload-core` | 独立 workspace 包 `@cloudfile/upload-core`（无 React 依赖，CRC64NVME、分片/续传/直传/中转） |
| `docker/dev`、`docker/prod` | 开发镜像与生产镜像/Nginx 配置 |
| `compose.yaml` | 开发 Compose（`app` profile：api/worker/preview-worker/web-dev） |
| `deploy/compose/` | 生产 Compose 组（基础/GHCR 内部网络 + HTTP + Caddy HTTPS + 源码构建 overlay、`.env.example`、`scripts/init-prod-env.sh`） |
| `openapi/openapi.json` | 提交的 OpenAPI 契约 |
| `docs/`、`docs/wiki/` | 架构、决策、规划、运维、部署、成本与 Wiki 操作手册 |

### 2.3 数据库迁移

| 迁移 | 内容 |
| --- | --- |
| `0001_task_queue.sql` | PostgreSQL 持久化任务表 |
| `0002_identity_and_spaces.sql` | 租户、用户、团队、空间、目录/文件、blob、节点授权、API Token、审计 |
| `0003_oidc_login_flow.sql` | OIDC 登录流程 |
| `0004_upload_sessions.sql` | 空间配额、上传会话、配额台账 |
| `0005_preview_assets.sql` | 预览资产与 pack 索引 |
| `0006_sync_changes.sql` | 空间同步状态与变更日志 |
| `0007_trash.sql` | 回收站 `trash_batch`/`deleted_by` 与索引 |
| `0008_share_links.sql` | 公开只读分享链接（哈希令牌、过期/撤销索引） |
| `0009_file_versions.sql` | `file_version` 全版本表、当前版本指针、上传版本目标与 v1 回填 |
| `0010_dav_locks.sql` | WebDAV 持久化锁 `dav_lock` |
| `0011_async_copy_trash.sql` | `copy_job`/`folder.staging_job_id`、`trash_batch`/`trash_batch_item` |
| `0012_file_requests_search_activity_webhooks.sql` | 文件请求/上传关联、Webhook 与投递、搜索索引 |
| `0013_share_security_authorization.sql`（M11） | 分享密码/次数/固定版本/访问会话表，成员/目录查询索引 |

### 2.4 已实现 API 能力分组

- 系统/认证：`/healthz`、`/readyz`、`/api/v1/system/info|capabilities`、`/metrics`、`/api/v1/openapi.json`；认证配置、本地管理员登录/退出、当前用户、OIDC 登录/回调、API Token、应急模式。
- 空间/团队/目录/授权：空间列表/获取、团队创建/成员角色、团队空间创建、空间成员角色、节点授权设置/移除/列表；共享列表与授权边界路径；M11 已实现目录查找、空间成员列表、节点授权/成员管理 UI。
- 元数据/回收站/版本/复制：文件夹/文件创建/获取/重命名/移动/复制/下载/删除（回收站）；目录路径解析 `folders/resolve`；文件夹异步复制 job（202/查询/取消）；回收站列表/批量 purge/restore/清空（batch 查询）；版本列表/恢复/下载/删除。
- 上传/下载/预览/同步：上传会话、单次/分片中转与直传预签名、分片列表/完成/取消；下载票证/代理 Range；预览状态/内容；同步快照/增量游标/SSE。
- 共享/公开能力：分享链接创建/列表/撤销/公开链接列表；公开 `GET /api/v1/public/shares/{token}`、unlock、entries/content/download（统一文件/zip/tar.gz，`entry`/`path`、`HEAD`）与 manifest/aria2；M11 已实现密码解锁/访问会话、次数限制、固定版本、访问统计。
- 发现/集成：`GET /api/v1/search`、`GET /api/v1/activity`、文件请求管理/公开提交（`/r/{token}`）、Webhook（`/api/v1/webhooks`，平台管理员）。
- 管理：运维摘要、空间配额列表/查询/更新、应急模式；详见 [API 契约与接口规范](api-contract.md)。

### 2.5 Web 路由与功能

| 路由 | 状态 | 说明 |
| --- | --- | --- |
| `/login` | 已实现 | 本地管理员/OIDC 登录、`?next=` 安全回跳、居中登录卡片与下方紧凑服务状态 |
| `/`、`/files` | 已实现 | 匿名→`/login`；已登录→默认空间 |
| `/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}` | 已实现 | 空间/目录文件页；单一位置栏（可点击面包屑 + 编辑路径跳转）、长文件名省略、版本/复制/分享/回收站 |
| `/trash` | 已实现 | 回收站列表/多选批量恢复/永久删除/清空 |
| `/shares` | 已实现（M11 增强） | `?tab=received|outgoing|public`：共享空间/节点、授权调整/撤销、公开链接统计与管理；M11 增加新建节点授权与团队空间成员管理 |
| `/search` | 已实现 | 全局元数据搜索；类型图标/类型列、点击文件进入所在目录并打开详情 |
| `/activity` | 已实现 | 审计活动时间线 |
| `/s/{token}` | 已实现（M11 增强） | 公开只读页（文件/文件夹、密码解锁、下载/归档/清单）；不读 Cookie 身份、不进入 SPA 壳 |
| `/r/{token}` | 已实现 | 文件请求公开提交页（只写不可浏览，限额/类型/配额） |
| `/settings`、`/settings/webdav` | 已实现 | 账户、主题、API Token、上传偏好；WebDAV 配置引导 |
| `/admin/overview`、`/admin/quota`、`/admin/emergency` | 已实现 | 平台管理员运维总览/配额/应急模式 |
| `/home` | 保留 | 未来工作台/概览 |
| `/dav/...` | 已实现（首期） | WebDAV 独立协议入口（`cloudfile-dav`，不落 SPA） |

Web 文件页已实现：列表/网格视图与偏好持久化、位置栏融合、本地搜索过滤/排序、新建文件夹、上传抽屉（`@cloudfile/upload-core`）、拖拽上传、下载、缩略图/预览灯箱、重命名/移动/文件与文件夹复制（异步进度）、详情抽屉（版本历史/共享/文件请求）、分享对话框（M11 增加密码/次数/固定版本）、回收站、操作菜单、Toast、权限感知、移动端抽屉导航与安全区适配。

### 2.6 主题与设计系统

- 默认 **Windows Fluent** 浅色/深色/自动 Token；预留 Material 3 / Apple HIG Token 主题包。
- `index.html` 首屏前应用已保存主题，避免闪烁。
- 语义 Token 集中在 `web/src/theme/tokens.css`；业务样式消费 Token，支持 `prefers-reduced-motion` / `prefers-reduced-transparency` 降级。

### 2.7 安全、可观测性与生产加固现状

- 认证：OIDC Authorization Code + PKCE（后端换 token，浏览器不保存 OIDC token）；本地管理员/应急模式；API Token（仅存哈希）；HttpOnly Cookie 会话。
- 对象存储：业务对象键不可变；默认生产模式 A 同源中转；可选模式 B 受控预签名直传/直下。
- 请求上下文：`x-request-id` 生成/合法性透传、tracing span、JSON 日志可开关。
- 限流与并发：按客户端/类别令牌桶限流（一般/Auth/上传/下载/预览，返回 429 + `Retry-After`），并发槽耗尽返回 503；`/healthz`、`/readyz`、`/metrics` 不参与限流。
- 指标：`cloudfile_http_requests_total`、请求耗时摘要、限流拒绝、配额调整计数、HTTP 指标进程内计数，数据库抓取 gauge 覆盖任务队列、上传会话、预览资产/pack、同步日志、空间配额。
- 管理：运维摘要、空间配额调整（审计）、应急模式（审计/会话撤销）。
- 生产部署：`deploy/compose/` Compose 组（GHCR 镜像 `cloudfile`/`cloudfile-web`、基础模板内部网络、HTTP/Caddy HTTPS overlay、源码构建 overlay）+ 生产 Web Nginx 镜像（SPA fallback、反代、流式无缓冲、安全头、gzip、`/metrics`/`/dav` 不落 SPA）+ 生产 Rust 非 root 运行镜像（含 `cloudfile-cli`）+ `scripts/init-prod-env.sh` + 部署指南与运维手册；统一 `vX.Y.Z` tag 发布流 `.github/workflows/release.yml`。
- 备份恢复：PostgreSQL 逻辑备份命令与对象存储同步窗口建议已文档化；恢复后需执行迁移/对账/健康检查。

### 2.8 尚未实现 / 已知边界

| 领域 | 未完成/边界 |
| --- | --- |
| 公开分享 | 水印/二维码、访问统计图表未实现；当前提供密码/访问与下载次数/固定版本/计数/最近访问/审计/manifest |
| 文件请求/通知 | 文件请求管理 UI、可选审核/隔离目录与更强匿名限流待续；Webhook 仅 API，无管理 UI；站内/邮件/IM 通知渠道后续 |
| 内容与传输 | 视频/PDF/Office 预览、未知大小流式上传、内容安全扫描、BLAKE3 去重未实现 |
| Web | 批量选择/批量移入回收站/同空间批量移动已在 v0.4 首批实现；TanStack Virtual、RHF/Zod 表单、管理员任务重放/审计高级检索 UI、IndexedDB 续传持久化仍未实现 |
| WebDAV/CLI | `PROPPATCH`/死属性、跨空间 MOVE/COPY、>5 GiB 分片 PUT、桌面客户端手工验收；CLI 直传快捷流程与容器自动化集成测试待补 |
| 搜索/同步 | 搜索已启用 `pg_trgm` GIN 名称索引（v0.4 首批迁移 0015），全文/标签/收藏未实现；同步同节点折叠/分区按指标推进 |
| 生态 / 运维 | 基础 PWA（manifest/静态壳 Service Worker）已在 v0.4.0 实现；OpenAPI SDK 发布、Tauri 桌面端、`cargo nextest`、SBOM/cosign 未完成；`cargo deny` 与当前源码镜像扫描已在 F0/v0.5.9 进入 CI；F1/v0.5.13 新增统一配置 schema/严格校验/生成文档与 `.env.example`；M17 可观测性 A（OTel/Grafana/告警模板）已取消；M18、M19、M20 已完成并随 v0.5.2 发布，F0 随 v0.5.9、F1 随 v0.5.13、F2 随 v0.6.0 发布，见 [STATUS.md](STATUS.md)；Playwright E2E 暂缓 |
| 生产 | 无内置 TLS 自动签发容器、Kubernetes/Helm、云厂商 IaC；由部署方外部代理提供 TLS |

### 2.9 v0.4 首批增量（已随 v0.4.0 发布）

- A：文件页批量移动/移入回收站；D1：活跃会话 API/设置页；D2：管理员审计 JSON/CSV 导出；B：`0015_search_trgm.sql` 搜索名称索引；E1：PWA manifest/图标/静态壳 Service Worker。
- 约束：PWA Service Worker 不缓存 API/认证/指标/健康检查；会话撤销只作用 `user_session`，不影响 API Token；审计导出仅平台管理员并写 `audit.exported`。

### 2.10 v0.5.x 当前范围（M18/M19/M20 完成，M21-M23 冻结）

- 状态唯一来源：[STATUS.md](STATUS.md)。该节记录历史 `v0.6.0` 基线（F2 + F1 + F0 + M18 + M19 + M20；未创建 `v0.5.0` tag）；M21-M23 冻结且不在发布声明中。
- **已取消**：M17 可观测性 A 全部内容（OTel/OTLP、Grafana、Prometheus 告警模板及其他复杂观测性）；保留既有轻量 `/metrics`、请求 ID 与结构化日志。
- **M18 完成**：Redis 共享限流只做限流，不含 SSE；M18-1 至 M18-4 已验收，记录见 [PROGRESS.md](../PROGRESS.md)。Redis SSE Pub/Sub 移出 v0.5.0，跨实例 SSE 沿用 PostgreSQL `LISTEN/NOTIFY`。
- **M19/M20 已完成**：M19 Nginx 分类限速/真实 IP/429 透传/Compose 与源码栈启动验证；M20 TOTP 安全中心（后端安全内核、Web `/mfa`/安全中心/管理员重置、部署接线与冒烟）均随 `v0.5.2` 发布。
- **F0 已完成**：迁移安全网/`db check`/备份恢复演练/`cargo deny`/镜像扫描随 `v0.5.9` 发布，见 [F0 验收](f0-acceptance.md)。
- **F1 已完成**：统一配置 schema/严格校验/capabilities 同源/配置文档与示例生成随 `v0.5.13` 发布，见 [F1 验收](f1-acceptance.md) 与 [配置参考](configuration.md)。
- **F2 已完成**：统一 node 模型、`0018`–`0020` 迁移、权限/回收站/引用统一、`/api/v1` 破坏性清理与 sync v2 随 `v0.6.0` 发布，见 [F2 验收](f2-acceptance.md)。
- **冻结未开始**：M21 组织/多组织/组织管理员、M22 OIDC 角色 RBAC、M23 Passkey；需确认后再按顺序解冻，不得并行。
- 详细设计与验收见 [v0.5.0 规划与设计](v0.5.0-planning.md)。

## 3. 质量基线与验证方式

### 3.1 自动化与手工门禁

| 门禁 | 命令（容器内） |
| --- | --- |
| Rust 格式 | `cargo fmt --all -- --check` |
| Rust Clippy | `cargo clippy --workspace --all-targets -- -D warnings` |
| Rust 全量测试 | `cargo test --workspace --all-targets` |
| RustFS 兼容套件 | `cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture` |
| OpenAPI 契约漂移检查 | 生成 `/tmp/openapi.json` 与 `openapi/openapi.json` 比对（`make contract-check`） |
| Web 类型检查 | `pnpm typecheck` |
| Web 生成类型漂移检查 | `pnpm generate:api && git diff --exit-code -- src/api/schema.d.ts` |
| Web 构建 | `pnpm build` |
| Web 测试 | `pnpm test` |
| 生产 Compose 模板 | `cd deploy/compose && docker compose -f compose.yaml -f compose.http.yaml --env-file .env.example config -q`（另校验 Caddy/Build overlay） |
| 生产 Web 镜像 | `docker build -f docker/prod/web.Dockerfile -t cloudfile-web-prod:test .` + 深链/headers 冒烟 |

> 全量测试执行记录与当前通过数量见 [Wiki 发布说明](wiki/Release-Notes.md) 与文末“验证记录”。

### 3.2 现有自动化测试覆盖

- **Rust 领域/API 集成测试（SQLx `#[sqlx::test]`）**：身份/认证/OIDC、空间与授权、元数据树、上传/分片/直传/回传、下载 Range、预览与预览 Worker、同步快照/游标/SSE/compaction、Worker 清理/配额对账、指标/限流/配额管理、回收站、分享链接、文件复制。
- **Rust 单元测试**：校验/分片策略、下载 Range/头部、同步游标、预览缓存/类型、配额、指标渲染、限流桶/并发槽、分享哈希等。
- **Web Vitest**：路由/登录/就绪状态/主题、文件列表/过滤/网格、重命名/移动/删除/回收站、预览灯箱、拖拽覆盖层、权限态、设置/API Token/上传偏好、管理员配额/应急模式、分享创建、公开只读页等。
- **E2E**：真实容器栈手工/脚本冒烟已完成上传→预览→清理、Web 登录/空间/目录/同步快照、配额 API、指标、回收站等；Playwright 自动化 E2E 尚未接入。

### 3.3 发布与版本约定

- 分支：当前以 `main` 为主线；功能小步提交、可回滚。
- 标签：`arch-v0.7`、`stage6-complete`、`stage7-preview`、`stage10-sync`、`stage9-web`、`stage7e-pack`、`stage8-hardening`、`stage11-collab` 等记录里程碑。
- 架构版本：策略性架构变化更新 `docs/architecture.md`、`docs/decisions.md` 并创建 `arch-vX.Y` 标签；普通实现优化不随意提升架构版本。
- 契约变更流程：Rust DTO/utoipa 变更 → 生成 `openapi/openapi.json` → `pnpm generate:api` → 运行契约/类型漂移检查。

## 4. 后续路线规划与任务拆分

### 4.1 规划原则

> **v0.10 方向 1 基础批次（K0 规划已确认，K1–K7 待实施）**：共享 Rust 客户端内核（`cloudfile-sdk`/`transfer`/`store`/`sync` + `cloudfile-client`）、CLI「内核库 + 外壳」拆分（同步状态升级为 `version: 2` 干净格式，旧 v1 不兼容）、Web `PlatformProvider` 平台适配边界；13 个 PR 分步实施，仅最终发布 `v0.10.0`。SQLite/内容缓存本批次只定义 trait/DDL/文档；默认零服务端 API/迁移变更。完整规范/验收见 [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)，执行进度见 [PROGRESS.md](../PROGRESS.md)。该规划不改变下方历史阶段路线记录的已完成状态。

1. 先补齐核心数据生命周期（文件版本、移动/复制一致性、回收站批量），再扩展高级内容能力（视频/PDF/Office、扫描/去重）。
2. 每个能力必须具备权限、审计、配额、清理任务、失败重试、指标/日志与 OpenAPI 契约，不交付孤立 UI。
3. 优先交付可验证闭环（后端测试 + 前端测试 + 契约 + 文档），避免大爆炸式重写。
4. 生产可运维性与端到端回归并行建设，不留到全部功能完成后补。

### 4.1.1 v0.8 已确认的近期优先范围（先完善 7.1-7.6，并合并 1-6 已确认事项）

用户已确认以下方向与优先顺序（详细设计见专项文档）：

| 优先项 | 内容 | 设计文档 |
| --- | --- | --- |
| 1-2 / 7.2 / 7.1 | 共享分层与路由：内部共享 `/shares`（received/outgoing/public，授权边界面包屑）；公开只读 `/s/{token}` 默认 Web + `/s/{token}/download`（文件字节/文件夹 zip/tar.gz；`entry`/`path`；`?download=1` 兼容 302）；安全限流/审计；**首期下载契约/内部共享列表已实现；M11 进行中：密码保护、访问/下载次数、固定版本、统计、manifest/aria2、目录查找与授权/成员管理 UI；水印/二维码后续** | [共享与 WebDAV 架构](sharing-webdav-architecture.md) |
| 3 | 文件多版本：`file_version` 表、上传新版本复用上传会话（`targetFileId`）、恢复生成新版本、所有保留版本计入配额（首期）、默认保留最近 10 个/90 天、`version.cleanup` 分批清理、Web 详情抽屉版本历史、API/测试（**首期已实现：迁移/上传/列表/恢复/下载/删除/配额/清理/Web 版本 UI；M11 分享固定版本保护；空间级策略覆盖/标签待后续**） | [文件版本架构](file-versions-architecture.md) |
| 4 / 7.5 | WebDAV 网关（**只做 WebDAV**）：独立 Rust `cloudfile-dav` 服务复用领域库，挂 `/dav/spaces/{spaceId}/...`、`/dav/me/...`，API Token/应用密码认证（禁止 Cookie），锁/流式/回收站/版本/配额/审计；Web `/settings/webdav` 配置引导（真实 capabilities 状态、端点、Token 创建、客户端示例、连接检查、安全提示）；暂不做 S3/SFTP/FTP/SMB/NFS 网关；Rust CLI 复用 API/Token/OpenAPI（**WebDAV 网关、capabilities、Web 引导、Compose/反代与 Rust CLI 首期已实现；PROPPATCH、跨空间 MOVE/COPY、>5 GiB 分片 PUT 与桌面客户端手工验收待后续**） | [共享与 WebDAV 架构](sharing-webdav-architecture.md) |
| 6 | 文件夹异步复制（`copy_job` 202+进度、临时根原子改名、配额预占、S3 CopyObject/回退流式、失败清理）；回收站批量/清空（batch/job、逐项结果、过期 sweep 只入队）；高性能清理（拆批短事务、S3 批量 delete_objects、引用查询、队列隔离/Worker 并发/归档任务表/指标）（**首期已实现**） | [异步复制与清理架构](async-copy-cleanup-architecture.md) |
| 7.3 | 文件请求/投递链接（`/r/{token}` 匿名受限上传到指定目录，token 哈希/过期/限额/配额/审计/防滥用）（**首期已实现：管理 API、公开提交页、单文件代理上传、最大数量/总字节/单文件/类型限制、撤销、配额与审计；管理 UI、可选审核与更强匿名限流待续**） | [共享与 WebDAV 架构](sharing-webdav-architecture.md) |
| 7.4 | 后端搜索（名称/类型/大小/时间/所有者/空间过滤，PostgreSQL 索引；后续 trigram/全文/OCR 按需）（**首期已实现**） | [API 契约与接口规范](api-contract.md) |
| 7.6 | 活动时间线、Webhook（签名/重试/死信/事件类型）、站内/邮件/IM 通知（可插拔、按权限过滤）（**活动/Webhook 首期已实现；通知渠道/管理 UI 待后续**） | [API 契约与接口规范](api-contract.md) |
| 5 | E2E（Playwright 等）**暂不纳入**当前路线，按用户决定后续恢复排期 | — |

> 实施顺序：M6-M10 与 M11 首期已完成；M18/M19/M20 已按 [STATUS.md](STATUS.md) 完成并随 `v0.5.2` 发布；F0 随 `v0.5.9` 发布；F1 随 `v0.5.13` 发布；F2 随 `v0.6.0` 发布；M21-M23 仍冻结，需重新确认。M17 可观测性（OTel/Grafana/告警模板）已取消；后续再按优先级推进 CI 扩展（不含 E2E）、媒体预览、内容服务与客户端生态。每项按 [设计与工程标准](design-standards.md) 与 [API 契约与接口规范](api-contract.md) 拆分迁移/API/任务/Web/测试。

### 4.2 阶段路线图

#### 阶段 11 后续（P0：核心文件生命周期补全）

| 编号 | 任务 | 内容与交付 | 依赖 | 验收 |
| --- | --- | --- | --- | --- |
| 11-F1 | 文件版本数据模型 | 迁移 `file_version`（版本号、blob、大小、校验、创建者/时间、当前标记/保留策略），blob 引用完整性；配额口径（版本占用/当前占用）评审确认 | 现有 blob/file/配额/预览 | 迁移与 SQLx 测试；配额对账覆盖版本引用 |
| 11-F2 | 版本上传/切换 | 上传会话新增目标 fileId + 新版本语义；中转/直传/分片/续传复用；完成后原子切换 `file.blob_id`、写版本、结算配额、同步 upsert、预览重新生成 | 11-F1、upload pipeline | 上传→新版本→旧版本可下载；失败回滚/清理；API Token/权限测试 |
| 11-F3 | 版本 API 与清理 | 列表/下载/恢复/删除旧版本；`version.cleanup` 任务按保留策略清理并释放配额；Web 文件详情版本列表/上传新版本/下载/恢复/删除 | 11-F2 | 版本保留/过期清理/配额/审计；Web 测试 |
| 11-F4 | 回收站批量与体验 | `DELETE /api/v1/trash` 清空回收站（按可用回收站范围分批任务）、批量恢复/永久删除 API 设计与 UI、回收站管理员/审计视角 | 现有 trash | 大数量分批不阻塞；权限/审计；Web 测试 |
| 11-F5 | 复制/移动完善 | 文件夹复制（异步任务/进度查询/失败清理）、跨空间移动（若产品确认）、冲突策略（自动重命名或明确 409）、复制/移动 Web 进度与错误反馈 | copy/move、任务表 | 子树复制/配额/冲突/清理测试；Web 测试 |
| 11-C1 | 协作 UI 与分享增强 | 空间成员/节点授权管理 UI；分享链接密码保护（可选）、有效期模板、分享访问审计查询；分享管理列表页（“共享”导航） | 现有授权/分享 API、管理 API 扩展 | 权限隔离测试；公开访问审计；Web 测试 |

#### 阶段 12（P1：高级传输与内容服务）

| 编号 | 任务 | 内容与交付 | 依赖/约束 | 验收 |
| --- | --- | --- | --- | --- |
| 12-V1 | 视频首帧预览 | 预览 Worker 隔离扩展 variant/规格版本；引入视频解码工具前评估镜像体积、内存/CPU/超时限制；错误回退类型图标 | 预览任务/存储抽象 | 小/损坏/超大视频失败可控；不阻塞上传；Worker 资源限制测试 |
| 12-V2 | PDF 首页预览 | 受限 PDF 渲染（页数/大小/超时/内存限制）；复用 `preview_asset`/cleanup；按部署开关启用 | 12-V1 同 Worker 约束 | 首页生成/权限/失败/清理测试 |
| 12-V3 | Office 预览 | 独立转换 Worker/进程（LibreOffice headless 或等价），产物入预览存储；无外网、非 root、限额、幂等任务 | 12-V2、镜像资源评估 | 转换成功/失败隔离；不阻塞 API/上传；清理测试 |
| 12-U1 | 未知大小流式上传 | 带 `max_bytes` 上限的流式追加/中转上传会话；配额预占/超限中断/清理；Web `upload-core` 适配 | 上传状态机/配额 | 边界/超限/并发/续传/清理测试；OpenAPI/Web 契约 |
| 12-U2 | 断点续传评估 | 评估当前逻辑分片/report 续传是否满足；如需字节级/tus 则做协议设计与风险评估，不重复造两套会话 | 12-U1、客户端需求 | 设计评审与基准报告（按需实现） |
| 12-S1 | 内容安全扫描钩子 | 上传后异步 `content.scan` 任务、可插拔扫描器接口/配置、blob/文件扫描状态、Web 状态展示与下载拦截策略 | 任务表/上传/下载/预览 | 扫描状态机/重试/隔离/审计；无扫描器时明确开关行为 |
| 12-S2 | 内容指纹与去重 | 可选内容指纹字段（如 BLAKE3）、同租户 blob 复用引用计数、配额/清理/审计语义（避免跨租户侧信道） | 12-S1、blob 引用 | 去重命中/删除清理/配额一致；开关可关闭 |
| 12-W1 | WebDAV（可选/后续） | 独立 `/dav/...` 服务与认证（API Token/应用密码），按路径解析稳定 ID 复用领域逻辑；不复用浏览器 Cookie | 稳定 ID/权限/上传下载 API | 基础客户端读写移动删除/权限测试；与 SPA 路由隔离 |

#### 阶段 13（P2：客户端与生态）

| 编号 | 任务 | 内容与交付 | 依赖 | 验收 |
| --- | --- | --- | --- | --- |
| 13-U1 | `upload-core` 持久化升级 | 将 localStorage 续传元数据升级为 IndexedDB（配额/事务/清理），保持无 React 依赖与现有 API；Web 集成测试 | `@cloudfile/upload-core` | 续传恢复/多文件/取消/清理测试；浏览器兼容 |
| 13-C1 | 独立 cloudfile-cli | 独立 crate/二进制 `cloudfile-cli`；`cloudfile cli` 自动发现转交；配置/profile/临时 Token/退出码；元数据/版控/分享/搜索/活动/文件请求/成员命令；proxy/direct/CRC64NVME/分片并发/续传传输；快照+游标本地同步 pull/push/status/watch；**CLI-1~CLI-5 首期已实现**（文档：[cli-architecture.md](cli-architecture.md)；测试：单元 + Mock + 真实 API 集成 + 自动发现） | 稳定 API/Token | CLI 集成测试（真实 API）、脚本友好输出/退出码、Windows/Linux/Android 构建支持 |
| 13-C2 | OpenAPI SDK 策略 | 明确生成器/支持语言与兼容策略；CI 检查契约兼容；按需发布 SDK | OpenAPI 契约 | 生成器流程与 CI 文档；示例客户端 |
| 13-D1 | Tauri 2 桌面端 | 复用 Web SPA + upload-core + 统一同步协议（snapshot→SSE/轮询→拉取→本地事务应用+cursor），本地同步库、离线队列、安全 Token 存储 | 同步协议/upload-core/CLI 经验 | 上传/下载/续传/预览/增量同步核心流程；断网恢复与游标重置 |
| 13-M1 | 移动端/PWA 评估 | 评估响应式 Web、PWA 安装/推送/后台同步限制与原生需求；输出评估报告与后续计划 | Web 响应式 | 评估文档与 go/no-go 决策 |

#### 阶段 8/9 后续（横向加固）

| 编号 | 任务 | 内容与交付 | 验收 |
| --- | --- | --- | --- |
| 8-O1 | 复杂观测性（已取消） | M17 可观测性 A 全部取消：不做 OTel/OTLP、Grafana、Prometheus 告警模板；仅保留轻量 `/metrics`、请求 ID 与结构化日志 | 不纳入后续排期 |
| 8-R1 | 多实例共享限流与网关 | 支持入口代理限流模板/配置；评估 Redis/共享计数器（按部署需要）；限流配置文档 | 多实例超限一致返回 429/503；压测报告 |
| 8-E1 | Playwright E2E（暂缓） | 按用户决定暂不纳入当前路线；保持 Rust/Web 组件/容器冒烟门禁，后续另行恢复排期 | — |
| 8-T1 | Rust 工程工具 | `cargo nextest`、`cargo deny`、依赖审计与安全策略配置；CI 门禁文档化 | 本地/CI 均通过 |
| 8-A1 | 告警与仪表盘（已取消） | M17 已取消：不提供 Prometheus 告警规则/Grafana Dashboard 模板；保留现有 `/metrics` 供外部按需自行抓取 | 不纳入后续排期 |
| 9-W1 | Web 工程完善 | 批量选择/批量操作、TanStack Virtual 大目录、RHF/Zod 表单校验、API Token/管理页错误态完善、移动端交互、可访问性审计 | 组件测试/性能基准/可访问性检查 |

### 4.3 建议实施顺序与里程碑

| 里程碑 | 范围 | 预计投入（估算，2 核环境开发） | 关键交付 |
| --- | --- | --- | --- |
| M6 | 共享与公开下载契约 + 内部共享 `/shares` + 7.1/7.2 首期 | 4-7 人日 | 内部共享列表/边界、公开下载/归档/兼容参数、分享增强基础、Web `/shares` |
| M7 | 文件版本（11-F1~F3 / RV1-RV5） | 5-8 人日 | 版本迁移/上传/API/清理/Web 版本 UI + 测试 |
| M8 | WebDAV 网关 + `/settings/webdav` 引导 + Rust CLI（7.5） | 6-10 人日 | `cloudfile-dav` 服务/协议/锁/认证/反代/Web 引导（首期已实现）；CLI 待实施 |
| M9 | 文件夹异步复制 + 回收站批量/清空 + 高性能清理（AJ1-AJ5） | 5-8 人日 | copy_job、批次清理、S3 批量/复制、队列/指标 |
| M10 | 文件请求（7.3）+ 搜索（7.4）+ 活动/Webhook（7.6） | 5-9 人日 | `/r/{token}`、搜索 API/索引、活动/通知/Webhook |
| M11（首期已实现） | 共享安全与授权管理首期（7.1/7.2 增强） | 4-7 人日 | 分享密码/访问与下载次数/固定版本/统计/manifest+aria2；目录查找、节点授权与空间成员管理 UI + 测试 |
| M12 | CI 加固（不含 E2E，E2E 暂缓） | 2-3 人日 | `nextest`/`deny` 与镜像扫描；M17 OTel/Grafana/告警模板已取消，不在此里程碑 |
| M13 | 预览扩展（12-V1~V3） | 6-10 人日（取决于媒体工具链与镜像体积决策） | 视频/PDF/Office 预览 Worker + 测试 |
| M14 | 高级传输与内容（12-U1/S1/S2） | 8-12 人日 | 未知大小上传、扫描钩子、可选去重 |
| M15（CLI 首期已实现） | 独立 cloudfile-cli + 同步引擎前身（13-C1） | 6-10 人日 | 独立 crate/自动发现、CLI-1~5 首期、真实 API 集成测试、三平台构建脚本/流程 |
| M16 | upload-core IndexedDB + 客户端同步库评估/原型（13-U1/D1） | 8-15 人日 | IndexedDB 续传、桌面端核心上传/下载/同步原型与评估 |

> 投入为工程估算而非承诺，需结合实际需求优先级、媒体依赖/镜像大小和部署环境调整。

### 4.4 优先级与资源分配建议

- **P0（先做）**：文件版本、回收站批量、复制/移动完善、Playwright E2E 核心流程、完整全量测试门禁稳定。
- **P1（随后）**：分享/协作 UI 增强、轻量运维基线完善（不引入 OTel/Grafana/告警模板）、视频/PDF 预览、未知大小流式上传。
- **P2（按需）**：Office 预览、内容扫描/去重、WebDAV、Rust CLI、Tauri 桌面端、PWA。
- 每迭代只并行一个大型后端编译任务；Web 与文档工作可在后端编译期间并行；每阶段保持小提交和标签。

## 5. 质量保证与发布流程

### 5.1 开发流程

1. 设计/决策：涉及数据结构、API、部署拓扑变更先更新设计文档并确认待决策项。
2. 实现：后端领域模块 + 迁移 + API/DTO + OpenAPI；前端类型生成后实现页面/组件；同步更新测试。
3. 本地验证：定向测试 → 受影响全量测试 → `fmt`/`clippy` → 契约漂移 → Web `typecheck/build/test` → 容器冒烟。
4. 提交：提交信息清晰（feat/fix/docs/chore），阶段完成打标签并推送远端。
5. 发布/部署：按 `docs/deployment.md` 构建生产镜像、迁移、健康检查、备份、回滚预案。

### 5.2 迁移与兼容策略

- 使用 expand/contract：先加表/列/索引与双写/回填，再切读，最后清理旧结构；避免单步不可回滚迁移。
- 删除语义已从“立即释放配额”变为“移入回收站保留配额直到永久删除”，后续版本/回收站/分享等 schema 迁移继续保持向后兼容并写迁移说明。
- API 变更遵循 OpenAPI 契约：新增字段优先可选、删除/重命名需版本化评估；错误响应保持 `{ error: { code, message } }` 结构。

### 5.3 验收与 DoD（Definition of Done）

- 功能：满足需求与权限/错误态/空态/加载态/移动端基本可用；不造假。
- 后端：迁移可执行；SQLx/单元测试覆盖成功/失败/权限/清理；幂等任务与审计；OpenAPI 同步。
- 前端：组件测试覆盖关键交互；类型检查/构建通过；契约类型无手改。
- 运维：指标/日志/审计/清理任务/备份影响评估；文档同步（架构/运维/Wiki/发布说明）。
- 质量门禁：fmt、clippy、全量 Rust 测试、契约漂移、Web 测试/构建通过。

## 6. 风险登记与应对

| 风险 | 概率/影响 | 应对 |
| --- | --- | --- |
| 文件版本/回收站/复制使配额与 blob 引用复杂化 | 高/高 | 统一引用/清理 helper、配额台账与对账任务；SQLx 测试覆盖恢复/永久删除/版本清理/冲突 |
| 大数据量回收站/目录复制长事务 | 中/中 | 批量/异步任务、分批锁、幂等键、进度状态接口；限制单次批量大小 |
| 媒体/Office 工具链镜像体积大、CPU/内存高 | 高/中 | 独立 Worker 资源限制、按需要素启用、非 root/无外网、超时与输入上限；必要时独立转换服务 |
| 公开分享链接泄露/枚举 | 中/高 | 高熵 token 仅存哈希、日志脱敏、公开下载限流、撤销即时生效、审计；后续可选密码/水印 |
| 生产直传需要公网对象存储导致暴露面 | 中/高 | 默认模式 A 同源中转；模式 B 只暴露受控签名路径/CORS，不暴露 bucket 管理面 |
| 多实例限流扩展 | 中/中 | M18 只做 Redis 共享限流；Redis SSE 后续单独评估（当前跨实例 SSE 用 PostgreSQL 通知）；先保证限流正确性 |
| Rust 全量编译/测试在低资源环境耗时 | 高/中 | 定向测试先行、后台全量门禁、避免并行 Cargo；CI 使用缓存与更长超时 |
| OIDC/外部 IdP 不可用 | 中/高 | 应急模式有界窗口（审计+自动过期）；本地管理员 bootstrap 受控；监控登录失败 |
| 既有测试/客户端依赖旧删除语义 | 中/中 | 发布说明与 OpenAPI 文档明确回收站语义；保留旧 `metadata::delete_file` 仅内部测试路径，HTTP 已切换回收站；后续版本清理同步说明 |
| 备份与对象存储不一致 | 中/高 | 同一时间窗口备份、恢复演练、恢复后对账与预览清理；文档化恢复顺序 |

## 7. 指标与持续改进

- 技术指标：API 5xx 率、429/503 限流比例、请求延迟、任务 available/leased/dead、最老可用任务年龄、上传过期/卡住、配额漂移次数、预览失败率/生成耗时、pack 数量/大小、同步日志行数/compaction 次数、备份成功率/恢复演练时长。
- 质量指标：全量测试通过率、Web 测试数量与构建时间、契约漂移次数、CI 成功率、E2E 核心旅程通过率、生产事故平均恢复时间（MTTR）。
- 产品指标（按需）：日/月活跃用户、上传/下载/预览成功率、平均上传速度/续传成功率、回收站恢复率、分享链接访问量、API Token 使用量。
- 每阶段回顾：检查告警/死信/慢查询/存储成本，决定下一阶段优化与是否开启去重/pack 增强/媒体 Worker 扩容。

## 8. 待决策事项

1. 文件版本配额口径：所有保留版本计入空间配额，还是仅当前版本计入（默认建议全部计入以防绕过配额）。
2. 文件版本保留策略默认值（保留最近 N 个版本/天数）与管理员可配置性。
3. 回收站保留期默认 30 天是否按空间/租户可配置；管理员是否可查看/恢复其他成员回收站（当前按空间成员角色）。
4. 复制/移动冲突策略默认值（自动重命名 vs 明确 409）；跨空间移动是否纳入下一迭代。
5. 公开分享已确认并实现首期密码保护/访问与下载次数/固定版本/统计/管理页；水印/二维码、访问分析图表与自定义别名仍待后续决定。
6. 阶段 12 媒体工具链选型（视频/PDF/Office 转换依赖与镜像体积预算）及内容扫描对接的扫描器类型。
7. 生产反向代理/TLS 交付边界：由部署方提供 Caddy/Nginx/云 LB，还是仓库额外提供可选代理 composeprofile。
8. 多实例限流/SSE 是否引入共享组件（如 Redis），或保持单实例 + 网关限流。

## 9. 文档与知识库维护

- 本文档：每阶段结束更新“当前基线”、已完成/未完成清单、路线图状态与验证记录。
- 架构/决策：策略变化时更新 `docs/architecture.md`、`docs/decisions.md` 并打架构标签。
- 操作手册：`docs/wiki/` 每个版本发布前检查快速开始、部署、运维、用户/管理员指南和 FAQ；命令与端口/环境变量保持一致。
- 成本与价格文档：`docs/pricing-and-cost.md` 按部署规格、云厂商报价或硬件采购价更新示例参数。
- 发布说明：`docs/wiki/Release-Notes.md` 记录每个里程碑标签、迁移、破坏性变更与验证结果。

## 10. 验证记录

- 2026-12-25 全量测试执行记录（详见 [Wiki 发布说明](wiki/Release-Notes.md)）：
  - `cargo fmt --all -- --check`：通过
  - `cargo clippy --workspace --all-targets -- -D warnings`：通过
  - `cargo test --workspace --all-targets`（覆盖 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000`）：通过，**74 passed / 0 failed / 1 ignored**
  - `cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture`：通过（1 passed）
  - OpenAPI 与 Web schema 漂移检查：通过
  - Web `pnpm typecheck`、`pnpm build`、`pnpm test`：通过（30 个 Vitest 测试）
  - 生产 Compose 配置检查与生产 Web 镜像构建/SPA/headers 冒烟：通过
  - 修复项：`download` 测试容器内公开 endpoint 环境覆盖；`spaces_api` 旧的非空文件夹删除 409 断言改为回收站子树移入/恢复验证。
