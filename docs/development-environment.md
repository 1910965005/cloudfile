# 低内存开发环境与 Actions 构建流程

| 项目 | 内容 |
| --- | --- |
| 适用范围 | 当前 2 vCPU / 2 GiB 开发主机（已配置 2 GiB Swap） |
| 生产基线 | `v0.4.0`；当前 `main` 的 v0.5 部分实现未验收、开发冻结，见 [STATUS.md](STATUS.md) |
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

- **质量门禁**：`.github/workflows/ci.yml` 在 `pull_request`、`push main` 和 `workflow_dispatch` 上执行 Rust fmt/clippy/全量测试、RustFS 兼容测试、OpenAPI/TS schema 漂移、Web 测试与生产构建、Compose 模板校验。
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

## 6.1 当前开发主机绑定（2026-12-28，远程测试）

当前开发主机在 `wt0` 的地址为 `100.99.10.20`，根 `compose.yaml` 的以下端口绑定到该地址，端口不变：

- Web：`http://100.99.10.20:5173`
- API：`http://100.99.10.20:8080`
- Dex/OIDC：`http://100.99.10.20:5556/dex`
- RustFS：`http://100.99.10.20:9000`（Console `:9001`）

PostgreSQL `5432` 和 WebDAV `8081` 继续只绑定 `127.0.0.1`。OIDC 回调、Web Base、S3 Public Endpoint 与 RustFS CORS 以 `100.99.10.20` 为主，同时保留旧 `127.0.0.1`/`localhost` 的 OIDC redirect URI 与 CORS 兼容项。远程访问仅应通过受信的 WireGuard/Tailscale 网络进行，不要把开发端口暴露到公网。

## 7. 配置与密钥

- 本地环境文件使用 `.env`（已在 `.gitignore` 中忽略），不要提交密码、Token 或密钥。
- GitHub 认证保存在本机 `gh` 凭据中，不写入仓库文件。
- 开发默认账号/密码仅适用于本地，生产必须替换并启用 HTTPS。
- 当前 `main` 包含未验收 v0.5 部分实现；本地拉取开发镜像测试时，如未完成 M20，不要启用 TOTP（应保持 `CLOUDFILE_TOTP_ENABLED=false`），生产部署仍只使用 `v0.4.0`。
