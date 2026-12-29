# 开发指南

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


## 1. 环境与原则

- **所有编译、测试、类型检查、镜像构建都在 GitHub Actions 执行**；本地宿主机只保留 Git、`gh`、Docker 和编辑器，不安装 Rust/Node/pnpm/PostgreSQL 客户端。
- 本地最多按需启动不编译的依赖容器（PostgreSQL、RustFS、Dex）；使用 [低内存开发环境与 Actions 构建流程](../development-environment.md) 与 `compose.lowmem.yaml`。禁止在本地执行 `make api`、`make tools`、`cargo build/test`、`pnpm build/test`、`docker compose build`。
- 设计与实现遵循 [设计与工程标准](../design-standards.md) 与专项架构设计（共享/WebDAV、文件版本、异步复制清理）；新功能先更新设计/决策/契约再实现。
- 代码保持模块化单体结构；API 优先，先改 Rust 领域/DTO/OpenAPI，再生成前端类型。

## 2. 仓库结构

```text
crates/
  cloudfile/             API、领域模块、migrations、后台 Worker、OpenAPI
    src/
      http/              axum 路由与 DTO（auth/spaces/metadata/upload/download/preview/sync/trash/share/copy_job/version/file_request/search/activity/webhook/ops/quota/metrics/middleware...）
      preview.rs         预览生成/读取/pack/缓存元数据
      trash.rs / trash_batch.rs 回收站软删除/恢复/永久删除/批量与过期清理
      share.rs           分享链接/公开访问/密码解锁/次数/固定版本/manifest/共享与授权查询
      copy.rs / copy_job.rs 文件复制/文件夹异步复制
      version.rs         文件版本/配额/清理/恢复
      file_request.rs / search.rs / activity.rs / webhook.rs  文件请求/搜索/活动/Webhook
      sync.rs            变更日志/游标/compaction
      task.rs            持久化任务队列
      worker.rs          生命周期 Worker/sweep
      quota.rs           配额台账/对账/管理员列表
      metrics.rs         Prometheus 指标注册/渲染
      rate_limit.rs      令牌桶限流/并发槽
      state.rs           AppState（DB/Storage/OIDC/Metrics/RateLimiter/PreviewCache/SyncHub）
    migrations/          0001..0017 SQLx 迁移（0016/0017 为 M20 TOTP 与加固）
    tests/               SQLx 集成测试（api/auth/metadata/upload/download/preview/sync/worker/ops_metrics/trash/share_links/shares_internal/copy/async_jobs/versions/file_requests/m10_features/m11_sharing...）
  cloudfile-storage/     S3 适配与 RustFS 兼容套件
  cloudfile-preview/     独立预览 Worker crate（图片解码缩放/清理/pack 封口）
  cloudfile-dav/         独立 WebDAV 网关 crate（Token 认证/锁/流式）
  cloudfile-cli/         独立 CLI crate（cloudfile-cli：配置/API 客户端/传输/同步/集成测试）
web/
  src/
    app/                路由、AppShell、Context、ToastProvider、router.tsx
    pages/              Login/Files/Trash/Settings/Admin*/PublicShare
    components/         对话框/抽屉/菜单/预览/上传/分享/复制...
    features/           files/permissions、uploads/preferences
    api/                openapi-fetch 封装 + schema.d.ts（生成，不手改）
    theme/              tokens.css + ThemeProvider
    upload-core 已移至 packages/upload-core（@cloudfile/upload-core）
  packages/upload-core/ 独立 workspace 包（无 React 依赖）
docker/dev、docker/prod  开发/生产镜像与 Nginx 配置
docker/dex/              开发 Dex 配置
docs/、docs/wiki/        设计与操作文档
```

## 3. 本地依赖与 Actions 命令

> 2 核 2 GiB 主机禁止本地编译。完整规则见 [低内存开发环境与 Actions 构建流程](../development-environment.md)；以下命令只用于不编译的依赖和 CI 验证。

```bash
# 只检查低内存依赖配置，不启动容器
docker compose -f compose.yaml -f compose.lowmem.yaml config -q

# 按需启动依赖（PostgreSQL、RustFS、Dex），带内存上限
docker compose -f compose.yaml -f compose.lowmem.yaml up -d postgres rustfs dex
docker stats --no-stream
docker compose -f compose.yaml -f compose.lowmem.yaml down

# 查看 PR 的 Actions 质量门禁
gh pr checks --watch
gh run view <run-id> --log-failed

# 按需构建开发镜像（手动触发，不自动随每次 push 构建）
gh workflow run build-dev-images.yml --ref <branch>
gh run watch

# 仅配置检查；不要在本机执行 compose build 或启动源码编译服务
docker compose -f compose.yaml -f compose.lowmem.yaml config -q
(cd deploy/compose && docker compose -f compose.yaml -f compose.http.yaml --env-file .env.example config -q)
```

Rust fmt/clippy/全量测试、RustFS 兼容测试、OpenAPI/TS schema 漂移、Web 测试与生产构建全部由 [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) 在 GitHub Actions 执行。开发镜像和 CLI artifacts 也在 Actions 构建后获取；不要在本机运行 `cargo`、`pnpm` 或 `make rust-*`/`web-*`。

## 4. 数据库与迁移

- 迁移文件在 `crates/cloudfile/migrations/`，按序号命名，由 `sqlx::migrate!` 内嵌并在 API/Worker/Preview Worker 启动时执行。
- SQLx 集成测试使用 `#[sqlx::test(migrations = "./migrations")]`（在 `cloudfile-preview` 测试中使用 `../cloudfile/migrations`），每个测试创建临时数据库。
- 新增/修改表结构：
  1. 新建下一个序号迁移文件；
  2. 更新领域模块 SQL 与测试；
  3. 推送分支并通过 PR 让 GitHub Actions 运行 SQLx 集成测试；不在本地编译测试；
  4. 在 Actions 构建的镜像/测试容器中确认迁移成功；
  5. 生产遵循 expand/contract，不修改已提交的历史迁移。
- 当前迁移：0001 任务队列、0002 身份/空间/元数据/授权/审计、0003 OIDC、0004 上传/配额、0005 预览、0006 同步、0007 回收站、0008 分享链接、0009 文件版本、0010 WebDAV 锁、0011 异步复制/回收站批量、0012 文件请求/搜索/活动/Webhook、0013 分享安全与授权管理（M11）、0014 设备授权、0015 搜索 trigram、0016 TOTP 与 MFA（M20）、0017 MFA 加固（M20）。
- SQLx 0.9 要求 `query_as` 使用静态 SQL 字符串（动态 SQL 会编译报错）；避免用 `format!` 拼接查询。

## 5. 新增后端能力的流程

1. 在领域模块实现事务化业务逻辑、权限校验、审计、同步事件、任务入队、配额/清理语义。
2. 在 `http/` 增加 DTO 与 `#[utoipa::path]` handler，并在 `http/mod.rs` 注册路由、`openapi.rs` 注册 path/schema；错误类型实现 `From<XError> for ApiError` 映射稳定错误码/状态。
3. 为 AppState/Worker 增加必要依赖或配置：环境变量必须在 `crates/cloudfile/src/config/schema.rs` 声明（类型/默认值/范围/角色/secret），再通过生成器更新 `docs/configuration.md`/`.env.example`/`deploy/compose/.env.example`；不要在业务模块直接读取 `CLOUDFILE_*`。
4. 增加 SQLx/单元测试（成功、权限拒绝、冲突、清理/幂等、审计）。
5. 生成 OpenAPI + Web schema；通过 PR 让 Actions 运行 clippy/fmt/定向测试/契约检查，不在本地编译。

## 6. 新增/修改 Web 功能的流程

1. 通过 `web/src/api/` 封装 API（使用 `api.GET/POST/...` 生成类型，不在组件里拼 URL）。
2. 页面/组件：
   - 服务端状态用 TanStack Query，query key 以资源为中心（`["entries", spaceId, folderId]`、`["trash"]`、`["spaces"]`、`["admin-spaces"]`、`["api-tokens"]`、`["share-links", ...]`、`["public-share", token]` 等）；
   - 变更成功后 invalidate 相关 key；权限判断集中 `features/files/permissions.ts`；
   - 使用 Radix Dialog/Dropdown、语义 CSS Token；不硬编码颜色/圆角（新增 Token 放 `theme/tokens.css`）；
   - 新页面/路由在 `app/router.tsx` 注册并考虑登录/管理员守卫。
3. 添加/更新 `web/src/App.test.tsx` 的 fetch mock 与 Vitest 用例（成功/失败/权限/弹窗确认/Toast）。
4. 通过 PR 让 Actions 运行 `pnpm typecheck && pnpm test && pnpm build`；如改了 OpenAPI，由 Actions 执行 `pnpm generate:api` 并检查 schema 漂移。

## 7. 同步/任务/预览约定

- 写路径（创建/重命名/移动/移入回收站/恢复/复制/上传提交等）在业务事务中调用 `sync::append_*`，不要在事务外补发。
- 后台任务通过 `task::enqueue` 在业务事务中入队并设置唯一幂等键；Worker 执行需幂等、可重试、失败按租约重试直至死信。
- 预览由独立 `cloudfile-preview` Worker 解码；API 进程不运行图片解码；预览缓存仅缓存，不是真相源。
- 公开分享只存 token 哈希与分享密码 Argon2id 哈希；访问会话 token 仅存哈希；敏感日志避免输出 token/密码/密钥；公开响应设置 no-store/nosniff/禁止索引。

## 8. 测试与质量门禁

- **cloudfile-cli 测试/构建**：`cargo test -p cloudfile-cli` 覆盖配置/错误/CRC64 单元测试、Mock 服务重试与退出码测试、真实 API 集成测试；`scripts/build-cli.sh`（host/linux-musl/windows-gnu/android-aarch64/android-termux）与 `.github/workflows/release.yml` 在统一 `vX.Y.Z` tag 上构建 CLI 三平台产物与 GHCR 镜像（linux/amd64）并创建 GitHub Release。均在 Actions 执行，不在本机执行。
- **GitHub Actions CI**（`.github/workflows/ci.yml`，公开仓库 GitHub-hosted `ubuntu-latest`）在 pull request、push 到 `main` 和手动触发时执行：`Rust workspace + integration`（迁移校验/升级安全测试、配置 schema/漂移/`config check --role all`、fmt/clippy/全量 SQLx 集成测试/RustFS 兼容套件）、`OpenAPI contract + Web`（OpenAPI/TS schema 漂移、配置文档/`.env.example` 生成 diff、Web tests/build/Compose 配置检查）、`Edge limits config + container regression`（Nginx 配置矩阵与真实容器边缘行为）、`Supply chain gates`（`cargo deny`）与 `Current-source Compose + overlays`（当前源码镜像 Trivy 扫描、当前源码栈/边缘开启栈/外部 DB/S3/Redis overlay 真实启动、API 容器内 `config check`、`cloudfile db check` 与备份恢复演练）。当前状态与验证结论统一见 [STATUS.md](../STATUS.md)，本页不记录“最近一次提交”。
- **提交前验证以 PR 为准**：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、受影响 Rust 测试、OpenAPI/schema 漂移检查、Web typecheck/test/build 全部由 PR 的 GitHub Actions 执行；本地只做 Markdown 链接、`git diff --check`、Compose `config -q` 等轻量检查。
- **阶段合并前**：完整测试、RustFS 兼容套件（涉及存储变更时）、生产 Compose 配置检查（涉及部署变更时）也必须在 Actions 通过；失败时在同一个 PR 修复，不夹带范围外改动。
- 主机只有 2 核 2 GiB + 2 GiB Swap：不要在本机等待或后台运行 Cargo/pnpm 任务；资源保护规则见 [低内存开发环境与 Actions 构建流程](../development-environment.md)。

## 9. 扩展方向指引

> 当前路线：`v0.6.0` 是生产支持基线，包含 F2 统一 node 模型（记录见 [PROGRESS.md](../../PROGRESS.md) 与 [F2 验收](../f2-acceptance.md)）、F1 统一配置 schema、F0 迁移与数据安全网以及 M18/M19/M20；M17 已取消，M21-M23 继续冻结。未创建 `v0.5.0` tag。详见 [当前状态](../STATUS.md)、[v0.5.0 规划](../v0.5.0-planning.md)、[API 契约与接口规范](../api-contract.md) 与专项设计文档。


- 分享安全：参考 [共享与 WebDAV 架构](../sharing-webdav-architecture.md) 第 8 节；密码用 Argon2id，访问会话仅存哈希，计数使用原子条件更新，固定版本在 `version.rs` 删除/清理中保护，新增公开端点须注册 OpenAPI 并加权限/次数/密码/越界测试。
- 媒体/Office 预览：放独立 Worker 或转换进程，严格输入/资源/超时限制，按部署开关启用，不阻塞上传下载。
- CLI/桌面端：Rust CLI 首期已实现（`cloudfile cli`，见 [Rust CLI 使用指南](CLI-Guide.md)），复用 OpenAPI 契约与 API Token；`@cloudfile/upload-core` 已抽为独立包，后续升级 IndexedDB 可同时服务 Web 与 Tauri。
- 新增部署组件：更新 `deploy/compose/` 的 Compose 组、`.env.example`、`scripts/init-prod-env.sh`、`docs/deployment.md` 与 Wiki 部署/运维页；发布相关改 `.github/workflows/release.yml`。
