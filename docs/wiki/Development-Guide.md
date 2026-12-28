# 开发指南

## 1. 环境与原则

- 所有开发/构建/测试在 Docker/Compose 容器内执行；不要求宿主机安装 Rust/Node/PostgreSQL/RustFS。
- 设计与实现遵循 [设计与工程标准](../design-standards.md) 与专项架构设计（共享/WebDAV、文件版本、异步复制清理）；新功能先更新设计/决策/契约再实现。
- 当前机器资源有限（约 2 核），避免并行运行多个 Cargo 编译/测试任务；大改动用定向测试预热，阶段末跑全量测试。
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
    migrations/          0001..0016 SQLx 迁移（0016 为未验收 TOTP）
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

## 3. 常用容器命令

```bash
# 依赖与开发栈
make up
make api          # app profile: api, worker, preview-worker, web-dev
make down
make clean        # 删除数据卷（慎用）

# Rust
sudo docker compose exec -T api cargo fmt --all -- --check
sudo docker compose exec -T -e CARGO_NET_OFFLINE=true api cargo test -p cloudfile-cli
sudo docker compose exec -T api cargo build -p cloudfile-cli --release
# 注：cloudfile-cli 的 tests/cli_api.rs 通过 #[sqlx::test] 使用 PostgreSQL 与 S3 环境；
# 低资源环境运行 CLI 集成测试时需覆盖公开 endpoint（与全量测试相同）：
sudo docker compose exec -T -e CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000 api cargo test -p cloudfile-cli
sudo docker compose exec -T api cargo clippy --workspace --all-targets -- -D warnings
# 在 api 容器内跑全量测试时覆盖公开 endpoint，避免预签名下载测试访问容器 loopback：
sudo docker compose exec -T -e CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000 api \
  cargo test --workspace --all-targets
# 或使用 tools 服务（默认 endpoint 为 http://rustfs:9000）：
make rust-test
# 定向测试示例
sudo docker compose exec -T api cargo test -p cloudfile --test trash
sudo docker compose exec -T api cargo test -p cloudfile-preview --test preview_worker
sudo docker compose exec -T api cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture

# Web（web-dev 容器；镜像拉取受限时用 exec）
sudo docker compose exec -T web-dev sh -c 'pnpm typecheck && pnpm test && pnpm build'
sudo docker compose exec -T web-dev sh -c 'pnpm generate:api'

# OpenAPI 契约
sudo docker compose exec -T api cargo run -q -p cloudfile -- openapi --output openapi/openapi.json
sudo docker compose exec -T web-dev sh -c 'pnpm generate:api'
git diff --exit-code -- openapi/openapi.json web/src/api/schema.d.ts

# 生产 Compose 配置检查
(cd deploy/compose && sudo docker compose -f compose.yaml -f compose.http.yaml --env-file .env.example config -q)
```

## 4. 数据库与迁移

- 迁移文件在 `crates/cloudfile/migrations/`，按序号命名，由 `sqlx::migrate!` 内嵌并在 API/Worker/Preview Worker 启动时执行。
- SQLx 集成测试使用 `#[sqlx::test(migrations = "./migrations")]`（在 `cloudfile-preview` 测试中使用 `../cloudfile/migrations`），每个测试创建临时数据库。
- 新增/修改表结构：
  1. 新建下一个序号迁移文件；
  2. 更新领域模块 SQL 与测试；
  3. 运行 `cargo test -p cloudfile --test <相关测试>`；
  4. 确认 dev 栈重启 API 时迁移成功；
  5. 生产遵循 expand/contract，不修改已提交的历史迁移。
- 当前迁移：0001 任务队列、0002 身份/空间/元数据/授权/审计、0003 OIDC、0004 上传/配额、0005 预览、0006 同步、0007 回收站、0008 分享链接、0009 文件版本、0010 WebDAV 锁、0011 异步复制/回收站批量、0012 文件请求/搜索/活动/Webhook、0013 分享安全与授权管理（M11）、0014 设备授权、0015 搜索 trigram、0016 TOTP（未验收 v0.5 M20）。
- SQLx 0.9 要求 `query_as` 使用静态 SQL 字符串（动态 SQL 会编译报错）；避免用 `format!` 拼接查询。

## 5. 新增后端能力的流程

1. 在领域模块实现事务化业务逻辑、权限校验、审计、同步事件、任务入队、配额/清理语义。
2. 在 `http/` 增加 DTO 与 `#[utoipa::path]` handler，并在 `http/mod.rs` 注册路由、`openapi.rs` 注册 path/schema；错误类型实现 `From<XError> for ApiError` 映射稳定错误码/状态。
3. 为 AppState/Worker 增加必要依赖或配置（环境变量写入 `.env.example`）。
4. 增加 SQLx/单元测试（成功、权限拒绝、冲突、清理/幂等、审计）。
5. 生成 OpenAPI + Web schema；运行 clippy/fmt/定向测试/契约检查。

## 6. 新增/修改 Web 功能的流程

1. 通过 `web/src/api/` 封装 API（使用 `api.GET/POST/...` 生成类型，不在组件里拼 URL）。
2. 页面/组件：
   - 服务端状态用 TanStack Query，query key 以资源为中心（`["entries", spaceId, folderId]`、`["trash"]`、`["spaces"]`、`["admin-spaces"]`、`["api-tokens"]`、`["share-links", ...]`、`["public-share", token]` 等）；
   - 变更成功后 invalidate 相关 key；权限判断集中 `features/files/permissions.ts`；
   - 使用 Radix Dialog/Dropdown、语义 CSS Token；不硬编码颜色/圆角（新增 Token 放 `theme/tokens.css`）；
   - 新页面/路由在 `app/router.tsx` 注册并考虑登录/管理员守卫。
3. 添加/更新 `web/src/App.test.tsx` 的 fetch mock 与 Vitest 用例（成功/失败/权限/弹窗确认/Toast）。
4. 运行 `pnpm typecheck && pnpm test && pnpm build`；如改了 OpenAPI 先 `pnpm generate:api`。

## 7. 同步/任务/预览约定

- 写路径（创建/重命名/移动/移入回收站/恢复/复制/上传提交等）在业务事务中调用 `sync::append_*`，不要在事务外补发。
- 后台任务通过 `task::enqueue` 在业务事务中入队并设置唯一幂等键；Worker 执行需幂等、可重试、失败按租约重试直至死信。
- 预览由独立 `cloudfile-preview` Worker 解码；API 进程不运行图片解码；预览缓存仅缓存，不是真相源。
- 公开分享只存 token 哈希与分享密码 Argon2id 哈希；访问会话 token 仅存哈希；敏感日志避免输出 token/密码/密钥；公开响应设置 no-store/nosniff/禁止索引。

## 8. 测试与质量门禁

- **cloudfile-cli 测试/构建**：`cargo test -p cloudfile-cli` 覆盖配置/错误/CRC64 单元测试、Mock 服务重试与退出码测试、真实 API 集成测试；`scripts/build-cli.sh`（host/linux-musl/windows-gnu/android-aarch64/android-termux）与 `.github/workflows/release.yml` 在统一 `vX.Y.Z` tag 上构建 CLI 三平台产物与 GHCR 镜像（linux/amd64）并创建 GitHub Release。
- **GitHub Actions CI**（`.github/workflows/ci.yml`，公开仓库 GitHub-hosted `ubuntu-latest`）在 push 到 `main` 时自动执行：`Rust workspace + integration`（fmt/clippy/全量 SQLx 集成测试/RustFS 兼容套件）与 `OpenAPI contract + Web`（OpenAPI/TS schema 漂移/Web tests/build）。当前状态与验证结论统一见 [STATUS.md](../STATUS.md)，本页不记录“最近一次提交”。
- 提交前至少：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、受影响 Rust 测试、OpenAPI/schema 漂移检查、Web typecheck/test/build。
- 阶段合并前：完整 `cargo test --workspace --all-targets`、RustFS 兼容套件（涉及存储变更时）、生产 Compose 配置检查（涉及部署变更时）。
- 资源不足时可把全量测试放后台执行，期间只做文档/非 Cargo 工作，避免同时启动多个 Cargo 任务。

## 9. 扩展方向指引

> 当前路线：`v0.4.0` 是生产支持基线，v0.8 首批 M6-M10 与 M11 首期均已实现。`v0.5.0` 已冻结：M17 可观测性 A 取消，M18/M19/M20 仅部分实现且未验收，M21-M23 未开始；先完成文档基线评审，再按单项解冻。详见 [当前状态](../STATUS.md)、[v0.5.0 规划](../v0.5.0-planning.md)、[API 契约与接口规范](../api-contract.md) 与专项设计文档。


- 分享安全：参考 [共享与 WebDAV 架构](../sharing-webdav-architecture.md) 第 8 节；密码用 Argon2id，访问会话仅存哈希，计数使用原子条件更新，固定版本在 `version.rs` 删除/清理中保护，新增公开端点须注册 OpenAPI 并加权限/次数/密码/越界测试。
- 媒体/Office 预览：放独立 Worker 或转换进程，严格输入/资源/超时限制，按部署开关启用，不阻塞上传下载。
- CLI/桌面端：Rust CLI 首期已实现（`cloudfile cli`，见 [Rust CLI 使用指南](CLI-Guide.md)），复用 OpenAPI 契约与 API Token；`@cloudfile/upload-core` 已抽为独立包，后续升级 IndexedDB 可同时服务 Web 与 Tauri。
- 新增部署组件：更新 `deploy/compose/` 的 Compose 组、`.env.example`、`scripts/init-prod-env.sh`、`docs/deployment.md` 与 Wiki 部署/运维页；发布相关改 `.github/workflows/release.yml`。
