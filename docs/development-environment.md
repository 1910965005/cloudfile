# 低内存开发环境与 Actions 构建流程

| 项目 | 内容 |
| --- | --- |
| 适用范围 | 当前 2 vCPU / 2 GiB 开发主机（已配置 2 GiB Swap） |
| 生产基线 | `v0.9.0`（第二阶段增强 + v0.8.1 + F4/F3/F2/F1/F0 + M18/M19/M20）；v0.10 方向 1 处于 K0 规划/分步实施；M21-M23 冻结，见 [STATUS.md](STATUS.md) |
| 状态 | 当前有效 |

## 1. 核心原则

**编译、测试、镜像构建全部在 GitHub Actions 完成；本地只编辑源码和运行不编译的依赖容器。**

宿主机只保留基础设施：

- Git、GitHub CLI (`gh`) 与 GitHub 认证
- Docker Engine / Docker Compose
- 编辑器

宿主机不安装 Rust、Node、pnpm、PostgreSQL 客户端或其他语言工具链。源码可以在宿主机编辑，但任何编译、测试、镜像构建、类型检查都不在宿主机执行。

## 2. 本地禁止操作

以下命令在 2 GiB 主机上会触发大编译或大量内存占用，**禁止本地执行**：

```text
cargo build / check / test / clippy / run
pnpm install / build / test / typecheck
docker compose build
docker build
make api
make tools
make rust-fmt / rust-lint / rust-test / rust-compat
make web-install / web-api / web-typecheck / web-build / web-test
docker compose --profile app up
```

也不要同时启动完整 API、Worker、Preview Worker、WebDAV、Web 开发服务。本地不需要通过 `make up` 启动开发栈。

## 3. 本地允许操作

### 3.1 仅启动依赖容器

根目录的 `compose.yaml` 定义 PostgreSQL、RustFS、Dex 等依赖，`compose.lowmem.yaml` 为这些不编译服务增加内存和 CPU 上限。

```bash
# 只校验配置，不启动容器
docker compose -f compose.yaml -f compose.lowmem.yaml config -q

# 按需启动依赖；默认账号/密码仅用于本地开发
docker compose -f compose.yaml -f compose.lowmem.yaml up -d postgres rustfs dex

# 查看资源占用
docker stats --no-stream

# 不使用时停止
docker compose -f compose.yaml -f compose.lowmem.yaml down
```

依赖镜像使用官方发布版本，不在本地构建：

| 服务 | 镜像 |
| --- | --- |
| PostgreSQL | `postgres:18.6` |
| RustFS | `rustfs/rustfs:1.1.0` |
| Dex | `ghcr.io/dexidp/dex:v2.46.1` |

本地依赖的默认内存上限为 PostgreSQL 256 MiB、RustFS 256 MiB、Dex 128 MiB。即使有低内存覆盖，也不要在依赖运行时再启动本地编译任务。

### 3.2 使用 Actions 构建的镜像

需要使用 API、Worker、Preview Worker、WebDAV 或 Web 时，不在本地构建，而是通过 GitHub Actions 产物获取：

1. 通过工作流 `Build Dev Images`（`.github/workflows/build-dev-images.yml`）按需构建当前分支镜像。
2. workflow 使用 commit 短 SHA 作为不可变标签，例如 `sha-1a2b3c4`。
3. 本地只拉取并运行已构建镜像：

```bash
# 在当前分支上手动触发；不会随普通 push 自动构建
gh workflow run build-dev-images.yml --ref <branch>
gh run list --workflow build-dev-images.yml --limit 3
gh run watch <run-id>

# 拉取本次 commit 的镜像（具体标签见 workflow 的运行摘要/日志）
docker pull ghcr.io/1910965005/cloudfile:sha-<short>
docker pull ghcr.io/1910965005/cloudfile-web:sha-<short>
```

镜像中的二进制由 Actions 容器环境构建，应用测试应通过容器运行以保证动态库与运行时环境一致。若包尚未设为 Public，需要先用有 `read:packages` 权限的凭据登录 GHCR。

### 3.3 使用 Actions 构建的 CLI 归档

开发镜像工作流还会从已构建镜像中打包 Linux x86_64 CLI 归档并上传 artifact，不在宿主机编译：

```bash
gh run download <run-id> --name cloudfile-cli-dev-linux-x86_64
```

归档内文件名形如 `cloudfile-cli-sha-<short>-linux-x86_64.tar.gz`，并附 `.sha256`。该二进制由 Debian bookworm 容器环境构建，如需运行验证应放入匹配的容器或兼容 Linux 环境；不要在 2 GiB 宿主机上用于大规模测试。正式版本 CLI 归档由 Release workflow 在版本 tag 上构建；开发中不要自行推 tag。

## 4. GitHub Actions 工作方式

- **质量门禁**：`.github/workflows/ci.yml` 在 `pull_request`、`push main` 和 `workflow_dispatch` 上执行 Rust fmt/clippy/全量测试、迁移文件校验与升级测试、配置 schema 严格校验/漂移测试、RustFS 兼容测试、OpenAPI/TS schema 漂移、配置文档/`.env.example` 生成 diff 检查、Web 测试与生产构建、Compose 模板校验、Nginx 边缘回归、`cargo deny`、当前源码镜像 Trivy 扫描、源码栈/外部 overlay 冒烟（含 API 容器内 `config check`）、`cloudfile db check` 与备份恢复演练。扫描报告以 `trivy-image-reports` artifact 上传，按 [供应链门禁](supply-chain.md) 处理。
- **按需开发镜像**：`Build Dev Images` 只在手动 `workflow_dispatch` 时运行；不因每次 push 自动构建。
- **正式版本镜像**：只在所有里程碑验收完成并创建 `vX.Y.Z` tag 时由 Release workflow 构建一次；`v0.5.0`、`v0.6.0` 等正式版本的镜像标签不可覆盖，需要修改时发新 patch 版本。
- **不要推送 `v*` tag 做日常验证**；日常验证使用 `sha-<short>` 开发镜像。

PR 流程：

```bash
gh pr checks --watch
gh run view <run-id> --log-failed
gh run rerun <run-id> --failed
```

CI 失败时先在当前 PR 修复，不顺带扩展范围；全绿后再合并。

## 5. 文档与配置检查

本地可以执行不涉及编译的检查：

```bash
git diff --check
docker compose -f compose.yaml -f compose.lowmem.yaml config -q
```

Markdown 相对链接可用轻量脚本检查；不要运行需要安装依赖的文档构建器。

## 6. 主机资源保护

- 已配置 2 GiB Swap：只用于防止轻量服务 OOM，不代表可以本地编译。
- 启动依赖后观察 `free -h` 和 `docker stats`；内存不足时先停掉非必要容器。
- Docker 镜像/构建缓存会占用磁盘，定期用 `docker system df` 查看；清理前确认不需要本地日志或数据卷。
- 不在本地并行运行多个容器或后台进程。
- 发现本地误触大编译命令时立即终止，改用 Actions；不要在 2 GiB 主机上等待编译完成。

## 7. 配置与密钥

- 本地环境文件使用 `.env`（已在 `.gitignore` 中忽略），不要提交密码、Token 或密钥。
- GitHub 认证保存在本机 `gh` 凭据中，不写入仓库文件。
- 开发默认账号/密码仅适用于本地，生产必须替换并启用 HTTPS。
- 当前生产支持版本为 `v0.9.0`（第二阶段增强 + v0.8.1 + F4/F3/F2/F1/F0 + M18/M19/M20）；历史版本与当前 v0.10 规划进度见 [STATUS.md](STATUS.md)；升级破坏性迁移需按 [数据库迁移规范](database-migrations.md) 停机备份；本地拉取开发镜像测试时按需配置 TOTP 密钥（`CLOUDFILE_TOTP_ENCRYPTION_KEY`），未配置时保持 `CLOUDFILE_TOTP_ENABLED=false`。统一配置 schema/严格校验/差异矩阵见 [配置参考](configuration.md) 与 [F1 验收](f1-acceptance.md)；数据安全网脚本与文档见 [F0 验收](f0-acceptance.md)、[备份恢复](backup-restore.md)、[迁移规范](database-migrations.md)、[数据不变量](data-invariants.md) 与 [供应链门禁](supply-chain.md)。
- 环境变量变更流程：编辑 `crates/cloudfile/src/config/schema.rs` → 由 CI 生成/检查 `docs/configuration.md`、`.env.example`、`deploy/compose/.env.example`；不要手改生成文件。

## 8. v0.10 客户端内核测试与 CI（规划）

> 详细规划见 [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)。本地禁止编译/测试/构建的约束不因新增内核 crate 改变。

- **本地**：只编辑源码/文档、运行 `git diff --check`、仅格式化用途的 `rustfmt`（不编译）；禁止本地 `cargo build/check/test/clippy`、`pnpm install/test/typecheck/build`、`docker build`/`docker compose build`。依赖方向检查以 CI 中调用 `cargo tree`/`cargo metadata` 的脚本结果为准，不在本地运行编译相关命令。
- **CI `kernel` job（Linux-only，K1 引入）**：与现有 `backend`/`contract-and-web` 并行，安装固定 Rust 工具链，运行内核 crate fmt/clippy/单元与契约测试和 `bash scripts/check-kernel-boundaries.sh`（基于 `cargo tree`/`cargo metadata` 检查内核 normal dependencies 不含服务端 crate、`clap`/`reedline`/`nu-ansi-term`、`axum`/`sqlx`/`rusqlite` 与反向依赖）；不新增 Windows/Android runner、不改变现有 OS 矩阵与命令。
- **既有门禁保持**：`backend` 继续执行全量 workspace fmt/clippy/测试（含 CLI 回归与真实 API 集成）、迁移校验/升级测试；`contract-and-web` 继续执行 OpenAPI/TS schema 与配置文档漂移检查、Web Vitest/类型检查/构建、13 张 Playwright 视觉回归、Compose 模板校验；供应链/边缘/当前源码 Compose/备份恢复门禁保持。新增测试尽量复用现有服务容器，控制 CI 时长。
- **本地验证新镜像**：按既有 `Build Dev Images` 流程在 Actions 构建并拉取 `sha-<short>` 镜像；正式版仍只在最终 `v0.10.0` tag 由 Release workflow 构建。K7 发布验收完成后按既有方式更新本地忽略的 `compose.images.yaml` 并重启容器供手工验证。
