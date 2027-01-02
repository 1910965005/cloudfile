# cloudfile 生产部署与发布指南

| 项目 | 内容 |
| --- | --- |
| 适用范围 | GitHub Release 产物、GHCR 镜像、`deploy/compose/` 生产 Compose 模板与 Caddy HTTPS overlay |
| 相关文档 | [部署优化架构](deployment-optimization-architecture.md)、[运维手册](operations.md)、[Wiki 部署指南](wiki/Deployment-Guide.md)、[运维 Runbook](wiki/Operations-Runbook.md) |
| 说明 | 当前生产支持发布：[`v0.10.1`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.1)（P0-1 上传控制面/数据面分离与安全/一致性修复，含迁移 `0028`；Release run `52857119699` 成功）；`v0.10.2` Web 交互/共享/回收站增强已发布（无新增迁移；tag `f53cff7`，Release run `53011779415` 成功）；`v0.10.3` CLI 路径/命令体验修复已发布（无 API/迁移变更；tag `52021f9`，Release run `53016782533` 成功）；`v0.11.4` Web 体验/回收站/公开资料增强已发布（无新增迁移；tag `2f36a95`，Release run `53144577097` 成功）；历史 [`v0.10.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.0)、`v0.9.0`、`v0.8.1`、`v0.8.0`、`v0.7.0`、`v0.6.0`、`v0.5.13`、`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 为历史版本。M21-M23 仍冻结；状态见 [STATUS.md](STATUS.md)。开发环境仍使用根目录 `compose.yaml` 的 `app` profile；生产环境使用 `deploy/compose/` 的 Compose 组，互不覆盖 |

## 1. 发布产物（统一 `vX.Y.Z` tag）

每个 `vX.Y.Z` tag 同时发布 CLI 二进制、Docker 镜像与 GitHub Release：

### 1.1 CLI Release 产物

| 平台 | 产物 | 说明 |
| --- | --- | --- |
| Linux x86_64 | `cloudfile-cli-linux-x86_64.tar.gz` | Ubuntu 22.04 构建（glibc 2.35+；Ubuntu 22.04+/Debian 12+） |
| Windows x86_64 | `cloudfile-cli-windows-x86_64.zip` | MSVC 构建，内含 `cloudfile-cli.exe` |
| Android arm64-v8a | `cloudfile-cli-android-arm64-v8a.tar.gz` | `aarch64-linux-android`（API 24+），Termux/NDK 场景使用 |
| 校验和 | `SHA256SUMS` | 覆盖上述三个归档 |

### 1.2 Docker 镜像（GHCR，`linux/amd64`）

| 镜像 | 包含 | 使用服务 |
| --- | --- | --- |
| `ghcr.io/1910965005/cloudfile:<tag>` | `cloudfile`、`cloudfile-dav`、`cloudfile-preview`、`cloudfile-cli` | api / worker / worker-copy / worker-scan / dav / preview-worker；容器内也可直接运行 `cloudfile cli` |
| `ghcr.io/1910965005/cloudfile-web:<tag>` | Nginx + SPA 静态资源 + `/api`、`/dav`、`/s/*/download`、`/healthz` 反代 | web |

- tag 与 release tag 一致（例如 `v0.4.0`），稳定发布同时更新 `latest`；预发布 tag（含 `-`）不会更新 `latest`。
- 首发仅构建 `linux/amd64`；Windows/Linux/Android CLI 二进制独立发布，不通过容器镜像分发。
- 镜像与 CLI 均由 `.github/workflows/release.yml` 在 `v*` tag 上构建；`workflow_dispatch` 可手动构建但不推送/不创建 Release。
- **GHCR 可见性**：首次发布的 `cloudfile` 与 `cloudfile-web` package 已设为 public（`v0.4.0`/`latest`，`linux/amd64`），可匿名 `docker pull`；若 fork 到其他账号/组织首次推送，仍需在 Package settings → Danger Zone → Change visibility 中设为 Public（公开后不可改回 private），否则目标环境需先 `docker login ghcr.io`。

发布前检查清单：

1. 更新 `Cargo.toml`/各 crate 版本与 tag 一致，更新 [发布说明](wiki/Release-Notes.md)；
2. main 分支全量 CI 通过；
3. 打 tag 并推送：`git tag v0.11.4 && git push origin v0.11.4`；
4. 等待 `Release` workflow 成功，确认 GitHub Release 附件 + `SHA256SUMS`、GHCR 上 `v0.11.4`/`latest` 镜像可拉取；
5. 更新 `deploy/compose/.env.example` 的 `CLOUDFILE_VERSION=v0.11.4`（由配置 schema 生成/检查）。

## 2. 生产 Compose 组（`deploy/compose/`）

参考 OpenCloud compose 组思路，生产模板拆成**基础模板 + 可选 edge/build overlay**，使用 `COMPOSE_FILE` 或 `-f` 组合。基础模板**不发布任何宿主机端口**，只在 Docker 容器网络内部运行；HTTP/HTTPS 由 edge overlay 暴露。

| 文件 | 作用 |
| --- | --- |
| `deploy/compose/compose.yaml` | 生产基础栈：GHCR 镜像 + postgres/rustfs/api/worker/worker-copy/worker-scan/dav/preview-worker/web；无宿主机端口 |
| `deploy/compose/compose.http.yaml` | 默认 HTTP 入口 overlay：仅发布 `web` 到 `${CLOUDFILE_HTTP_PORT:-80}:8080` |
| `deploy/compose/compose.caddy.yaml` | 可选 HTTPS 入口 overlay：Caddy 终结 TLS（HTTP 80 → HTTPS 443，支持 HTTP/3 UDP），`web` 保持内部网络 |
| `deploy/compose/compose.build.yaml` | 可选源码构建 overlay：将服务 image 映射为本地 `build`（贡献者/离线/未发布镜像时） |
| `deploy/compose/Caddyfile` | Caddy 默认反代配置：`CLOUDFILE_DOMAIN` 站点、`reverse_proxy web:8080`、`flush_interval -1` |
| `deploy/compose/.env.example` | 由配置 schema 生成的生产配置模板（prod profile；根 `.env.example` 为 dev profile；CI 检查生成漂移） |
| `scripts/init-prod-env.sh` | 从模板生成 `deploy/compose/.env`，随机生成 DB/RustFS/管理员密码并 `chmod 600` |

源码构建 overlay 使用：

```bash
# 仅 HTTP + 本地源码构建
cd deploy/compose
docker compose -f compose.yaml -f compose.http.yaml -f compose.build.yaml --env-file .env up -d --build

# HTTPS + 本地源码构建
docker compose -f compose.yaml -f compose.caddy.yaml -f compose.build.yaml --env-file .env up -d --build
```

## 3. 快速启动（GHCR 镜像）

### 3.1 默认 HTTP（端口 80）

```bash
cd deploy/compose
# 方法 A：使用初始化脚本（推荐，自动生成强随机密钥）
../../scripts/init-prod-env.sh
# 方法 B：手动复制模板并修改密钥
# cp .env.example .env && chmod 600 .env && $EDITOR .env

# 基础栈默认不暴露端口；加上 HTTP edge overlay 后才发布 80
docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d
# 或使用 COMPOSE_FILE：
# COMPOSE_FILE=compose.yaml:compose.http.yaml docker compose --env-file .env up -d
```

访问 `http://<host>/`；若 80 被占用或使用 rootless Docker：

```bash
CLOUDFILE_HTTP_PORT=8080 docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d
# 同时把 .env 中 CLOUDFILE_WEB_BASE_URL 改为 http://<host>:8080
```

验证：

```bash
docker compose -f compose.yaml -f compose.http.yaml --env-file .env ps
curl -fsS http://127.0.0.1/healthz
curl -fsS http://127.0.0.1/readyz
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1/files/space/demo
# /metrics 经 Web 应为 404；内网 API 可抓取：
docker compose -f compose.yaml -f compose.http.yaml --env-file .env exec api \
  curl -fsS http://127.0.0.1:8080/metrics | head
```

> 仅内部网络运行（不发布任何端口）：直接 `docker compose -f compose.yaml --env-file .env up -d`，由同 Docker 网络中的反向代理/其他容器访问 `web:8080`。

### 3.2 HTTPS（默认 TLS 终结者为 Caddy）

要求域名已解析到服务器，且公网/目标网络可访问 80/443：

```bash
cd deploy/compose
../../scripts/init-prod-env.sh --domain drive.example.com
# 或手动编辑 .env：
#   CLOUDFILE_DOMAIN=drive.example.com
#   CLOUDFILE_WEB_BASE_URL=https://drive.example.com
#   CLOUDFILE_COOKIE_SECURE=true

docker compose -f compose.yaml -f compose.caddy.yaml --env-file .env up -d
# 或：COMPOSE_FILE=compose.yaml:compose.caddy.yaml docker compose --env-file .env up -d
```

- Caddy 自动向 Let's Encrypt/ZeroSSL 申请与续期证书（卷 `caddy-data`/`caddy-config` 持久化）；
- Caddy 反代 `web:8080`，`flush_interval -1` 关闭响应缓冲，保证 SSE、WebDAV 与上传/下载流式；
- `.env` 必须同步设置 `CLOUDFILE_WEB_BASE_URL=https://drive.example.com`、`CLOUDFILE_COOKIE_SECURE=true`，OIDC 回调使用 `https://drive.example.com/...`；
- 局域网/自签测试可把 `CLOUDFILE_DOMAIN` 设为 `localhost`（Caddy 使用内部 CA），或按需在 Caddyfile 调整 `tls internal`；
- 默认 HTTPS overlay 发布 80/443（含 443/udp）；若使用云 LB/外部 Nginx/Traefik 终结 TLS，可只使用基础模板（内部网络）或 HTTP overlay。

## 4. 环境变量（`deploy/compose/.env`）

`deploy/compose/.env.example` 由配置 schema 生成（prod profile），完整变量表、默认值、范围、角色与生产/开发/测试差异矩阵见 [配置参考](configuration.md)。基础模板内置外部 overlay/Compose 变量可由 `scripts/init-prod-env.sh` 生成 `.env` 或手工替换 `CHANGE_ME*` 占位符。API/Worker/DAV/Preview 启动时统一执行严格配置校验，已声明变量非法会聚合报错并失败退出；可用 `cloudfile config check --role api --json` 预检。

### 4.1 必填/核心

| 变量 | 说明 |
| --- | --- |
| `CLOUDFILE_VERSION` | 发布版本 tag，例如 `v0.11.4`；与 GHCR 镜像一致 |
| `CLOUDFILE_IMAGE_REPO` | 可选镜像仓库前缀，默认 `ghcr.io/1910965005` |
| `POSTGRES_USER` / `POSTGRES_PASSWORD` / `POSTGRES_DB` | PostgreSQL 凭据；`POSTGRES_PASSWORD` 必填，脚本随机生成 |
| `RUSTFS_ACCESS_KEY` / `RUSTFS_SECRET_KEY` | RustFS/S3 凭据；`RUSTFS_SECRET_KEY` 必填，脚本随机生成 |
| `CLOUDFILE_WEB_BASE_URL` | 访问站点 URL；HTTP 默认 `http://localhost`（按实际 host/端口修改），HTTPS 为 `https://<域名>` |
| `CLOUDFILE_COOKIE_SECURE` | HTTP 默认 `false`；HTTPS 必须 `true` |
| `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS` | 默认 `false`（推荐）；仅本地开发/受信内网接收器显式设为 `true`，生产禁止开启以防 SSRF |
| `CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME/PASSWORD` | 首次启动本地管理员（脚本随机生成密码）；登录后可按需清空密码变量 |

### 4.2 常用可选

| 变量 | 默认/说明 |
| --- | --- |
| `CLOUDFILE_DOMAIN` | HTTPS overlay 必填：域名（Caddy 站点地址） |
| `CLOUDFILE_HTTP_BIND` / `CLOUDFILE_HTTP_PORT` | HTTP overlay 监听地址/端口，默认 `0.0.0.0:80` |
| `CLOUDFILE_BACKUP_DIR` | 挂载到 postgres `/backups`，默认 `./backups` |
| `CLOUDFILE_UPLOAD_DIRECT_ENABLED` | 默认 `false`（模式 A 同源中转）；模式 B 需设为 `true` 并提供浏览器可达 `CLOUDFILE_S3_PUBLIC_ENDPOINT` |
| `CLOUDFILE_S3_BUCKET` / `CLOUDFILE_S3_REGION` / `CLOUDFILE_S3_PUBLIC_ENDPOINT` | bucket/区域；对象存储公网地址（仅模式 B 需要） |
| `CLOUDFILE_OIDC_ISSUER` / `_CLIENT_ID` / `_CLIENT_SECRET` / `_REDIRECT_URI` / `_INTERNAL_BASE` | 可选 OIDC；留空不启用 |
| `CLOUDFILE_DAV_ENABLED` / `CLOUDFILE_DAV_MAX_UPLOAD_BYTES` | WebDAV 开关/上传上限（默认启用，5 GiB） |
| `CLOUDFILE_RATE_LIMIT_*`、`CLOUDFILE_MAX_CONCURRENT_REQUESTS`、`CLOUDFILE_PREVIEW_*`、`CLOUDFILE_COPY_MAX_FILES`、`CLOUDFILE_TASK_RETENTION_DAYS` | 性能/限流/任务保留调优，默认通常无需修改 |

## 5. 上传/下载部署模式

### 模式 A：同源中转（默认）

- `CLOUDFILE_UPLOAD_DIRECT_ENABLED=false`；对象存储完全内网，不上传宿主机端口。
- 所有上传/下载走 Web `/api/*` 流式中转；Nginx 与 Caddy 均关闭响应缓冲。
- 不需要公网暴露 RustFS 或设置 `CLOUDFILE_S3_PUBLIC_ENDPOINT`。

### 模式 B：受控直传

- 需要为对象存储准备浏览器可达的 HTTPS 域名（仅暴露签名 URL 所需路径/CORS，不暴露管理控制台）。
- `.env` 设置 `CLOUDFILE_UPLOAD_DIRECT_ENABLED=true`、`CLOUDFILE_S3_PUBLIC_ENDPOINT=https://storage.example.com`，并确保对象存储 CORS 允许站点域名；
- 当前基础模板不发布 RustFS 端口；模式 B 需要额外受控入口/覆盖配置，按部署环境接入外部 S3 或独立反代。

## 6. 运维、升级与备份

- **日志**：基础模板为所有服务配置 `json-file` 10m × 3 轮转；API/Worker JSON 日志带 `x-request-id`，请接入日志采集。
- **指标**：`/metrics` 不通过 Web 暴露；在 Docker 网络内抓取 `http://api:8080/metrics`。
- **升级**：
  ```bash
  # 修改 deploy/compose/.env 中 CLOUDFILE_VERSION=vX.Y.Z
  cd deploy/compose
  docker compose -f compose.yaml -f compose.http.yaml --env-file .env pull
  docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d
  ```
  HTTPS 模式把 `compose.http.yaml` 换成 `compose.caddy.yaml`。数据库迁移由 API 启动时幂等执行。
- **回滚**：把 `CLOUDFILE_VERSION` 改回上一 tag 并 `pull && up -d`；回滚前确认数据库迁移向后兼容（expand/contract）。
- **备份 PostgreSQL**：
  ```bash
  cd deploy/compose
  ../../scripts/backup-prod.sh
  # 生成云备份副本前请按组织策略加密/异地保存；backups/ 默认权限 0600
  ```
  脚本生成 custom dump、SHA256 与迁移版本 manifest；恢复与 `--force` 行为见 [备份、恢复与恢复演练](backup-restore.md)。外部 PostgreSQL 使用服务商原生备份工具。
- **对象存储**：复制 `rustfs-data` 卷或使用兼容 S3 快照/复制工具；数据库与对象存储备份尽量同一时间窗口；恢复后启动栈并检查 `/readyz`、任务队列与配额对账。
- **WebDAV/SSE/大文件**：Caddy overlay 已关闭响应缓冲；外部 Nginx/代理需关闭 `proxy_buffering`/`proxy_request_buffering`、放大 body/timeout，并将 `/dav/` 反代到 `dav:8081`（使用内置 Web 镜像时已内建）。
- **健康检查**：`docker compose ... ps` 应全部 healthy；`/healthz`、`/readyz` 正常；`/metrics` 公网 404。

## 7. 验证清单

- [ ] `CLOUDFILE_VERSION` 指向已发布且公开可拉取的 GHCR tag
- [ ] Postgres/RustFS/api/worker/dav/preview 无宿主机端口；仅 HTTP edge 的 80 或 Caddy 的 80/443 对外
- [ ] HTTP 默认模式或 HTTPS+Caddy 模式可登录、浏览、上传/下载、预览、WebDAV、SSE
- [ ] `/metrics` 公网不可访问；管理员配额/死信摘要可查
- [ ] 备份文件可恢复演练；日志轮转/磁盘空间正常
- [ ] 所有模板密码/密钥已替换；HTTPS 时 `CLOUDFILE_COOKIE_SECURE=true`
- [ ] `scripts/init-prod-env.sh` 生成的 `.env` 权限为 0600

更细的日常运维与故障处理见 [Wiki 部署指南](wiki/Deployment-Guide.md)、[运维 Runbook](wiki/Operations-Runbook.md)、[运维手册](operations.md) 与 [故障排查 FAQ](wiki/Troubleshooting-FAQ.md)。

## 8. 当前部署基线（v0.11.4）与历史边界

状态以 [STATUS.md](STATUS.md) 为准，本次发布验收见 [P0-1 验收](p0-1-acceptance.md)，历史验收见 [v0.10.0 验收](v0.10-acceptance.md) 与 [v0.5.0 规划与设计](v0.5.0-planning.md)。

- **当前生产支持版本**：`v0.11.4`（Web 悬停复选框/网格 md 预览/实心文件夹图标/完整公开资料/回收站独立子页面与只读预览/上传队列 toggle/搜索标签多选/设置布局与导航稳定；无新增迁移，可从 `v0.10.3` 直接升级；Release run `53144577097` 成功）。历史 `v0.10.3`（CLI 路径/命令体验）、`v0.10.2`（Web 交互/共享/回收站增强）、`v0.10.1`（P0-1 上传控制面/数据面分离与 CAS/lease、短事务最终提交、上传流超时/并发与 DB pool 防护、预览 pack claim/finalize、P0-2/P0-5/P0-6 修复；新增增量迁移 `0028_upload_control_plane.sql`；Release run `52857119699` 成功）、`v0.10.0`、`v0.9.0`、`v0.8.1`、`v0.8.0`、`v0.7.0`、`v0.6.0`、`v0.5.13`、`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 保留为历史版本；未创建 `v0.5.0` tag。
- **下一阶段规划（v0.12.0 大 A+B，未实现）**：规划详见 [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md)；预期 **零新增数据库迁移**，且不向主 `cloudfile` 镜像引入 `ffmpeg`/`poppler`（A2 延后），部署形态与依赖与 `v0.11.4` 一致。
- **v0.10.1 升级边界**：从 `v0.10.0` 应用 `0028` 增量迁移（上传 status/control token/lease 与预览 pack claim 字段；无数据回填）；升级前停止旧栈并备份 PostgreSQL/对象存储/TOTP 密钥，升级后运行 `cloudfile db check` / `cloudfile config check` 与冒烟；回滚通过备份 + `v0.10.0` 镜像，不支持新旧 schema 混跑。
- **v0.6.0 历史边界（F2 起）**：`v0.6.0` 为停机/协调升级的破坏性 schema/API 版本，包含 F2 统一 node 模型 + F1 配置 schema + F0 数据安全网 + M18/M19/M20；下列 F2 迁移/API 边界说明保留为历史背景。
- **F2 统一 node 模型（v0.6.0 起，破坏性升级）**：`0018`–`0020` 将 `file`/`folder` 双表及多态引用统一为单一 `node` 表；生产升级必须停止旧栈、使用 `scripts/backup-prod.sh` 备份数据库并独立备份对象存储/TOTP 密钥，再启动 `v0.6.0` 执行迁移并通过 `cloudfile db check`/`config check` 与冒烟；不支持旧二进制与新 schema 混跑；回滚恢复备份 + `v0.5.13` 镜像。详细预检/步骤见 [API 契约第 13 节](api-contract.md) 与 [数据库迁移规范](database-migrations.md)。
- **API/同步破坏性变更**：多态路径改为 `/api/v1/nodes/{node_id}/share-links`、`/api/v1/nodes/{node_id}/grants`、`/api/v1/trash/{node_id}`；DTO 使用 `kind` + `nodeId`（移除 `nodeType`）；同步游标升级 `v2`，旧 `v1` 返回 `410 sync_reset_required`；客户端需按 v0.6.0 文档升级。
- **Compose-only 扩展**：`compose.redis.yaml`（可选 Redis，内部端口、密码、AOF 卷、健康检查）以及 `compose.external-db.yaml` / `compose.external-s3.yaml`（外部 PostgreSQL/S3 覆盖并通过 profile 禁用本地对应服务）；不做 Helm/K8s。M19 批次 D 增加独立外部 PostgreSQL/RustFS 与组合 overlay 真实启动冒烟；`scripts/smoke-current-compose.sh` 在 CI 中使用当前源码镜像验证源码栈、开启边缘限速的源码栈以及外部 DB/S3/Redis overlay，不再只做模板解析。
- **Redis/多实例（M18，v0.5.1 起发布）**：`CLOUDFILE_REDIS_URL` 未配置时单实例使用内存限流；`CLOUDFILE_MULTI_INSTANCE=true` 且未配置或无法连接 Redis 时 API 拒绝启动；运行时 Redis 不可用回退进程内限流，不阻断主服务并支持重连。M18 只做共享限流；Redis SSE Pub/Sub 移出范围，跨实例 SSE 继续使用既有 PostgreSQL `LISTEN/NOTIFY`；Redis 不用于会话/权限/元数据缓存。支持外部 Redis（含 `rediss://`），URL 中的密码不得写入日志或错误。
- **TOTP（M20，v0.5.1 起发布）**：`deploy/compose/compose.yaml` 仅向 API 服务注入 `CLOUDFILE_TOTP_ENABLED`、`CLOUDFILE_TOTP_ENCRYPTION_KEY`、`CLOUDFILE_TOTP_ISSUER` 与 `CLOUDFILE_TOTP_WINDOW`；`scripts/init-prod-env.sh` 生成 32 字节密钥。密钥缺失/格式错误/无法解密已有密文时 API 启动失败并提示临时禁用或修正密钥/重置用户；CLI smoke 与发布 Compose 冒烟包含有效 TOTP 密钥和 capabilities 校验。密钥需与数据库备份分开保管。
- **Nginx 边缘限速（M19，v0.5.2 起发布，默认关闭）**：按分类使用 `CLOUDFILE_EDGE_{API,AUTH,DOWNLOAD,DAV}_RATE_LIMIT_ENABLED|PER_SECOND|BURST`、`CLOUDFILE_EDGE_{DOWNLOAD,DAV}_CONN_LIMIT_ENABLED|PER_IP`、`CLOUDFILE_EDGE_{DOWNLOAD,DAV}_BANDWIDTH_LIMIT_ENABLED`、`CLOUDFILE_EDGE_{DOWNLOAD,DAV}_BANDWIDTH_KBPS`、`CLOUDFILE_EDGE_{DOWNLOAD,DAV}_BANDWIDTH_AFTER_KB`，真实 IP 仅信任显式 `CLOUDFILE_EDGE_TRUSTED_PROXIES`（逗号分隔 IPv4 地址/CIDR，默认空；Caddy overlay 默认只信任独立 Compose 子网 `172.30.0.0/24`，可用 `CLOUDFILE_NETWORK_SUBNET` 一并调整）。全部默认关闭；边缘生成 429 JSON + `Retry-After`，上游 API 429 原样透传；下载/分享与 DAV 响应使用有界内存缓冲且不落临时文件，SSE 关闭响应缓冲，上传请求缓冲保持关闭。
- **组织与 OIDC RBAC（冻结）**：未实现，不纳入 v0.6.0 发布声明；不得在部署文档中要求配置 `CLOUDFILE_OIDC_ROLES_CLAIM`、`CLOUDFILE_OIDC_ROLE_MAPPINGS` 或 `/admin/oidc-mappings`。
- **发布后自动 Compose 冒烟**：`scripts/smoke-prod-compose.sh` 对发布镜像验证单实例 HTTP 与 HTTPS（Caddy 内部 CA）临时栈，覆盖 `/readyz`、系统信息、capabilities/TOTP、登录、Web 静态资源、安全头与 `/metrics` 404；`scripts/smoke-current-compose.sh` 额外验证当前源码栈、开启边缘限速的源码栈与外部 DB/S3/Redis overlay（含上传/下载、公开分享、WebDAV、SSE）。多实例发布冒烟暂不纳入。
- **可观测性（M17 已取消）**：不实施 OTel/OTLP、Grafana、Prometheus 告警模板或其他复杂观测性；不再需要任何 OTel 环境变量配置。继续使用 `/readyz`、`/metrics`（内网）、请求 ID 与 JSON 日志。
- **F1 统一配置 schema（v0.5.13 起）**：配置声明/解析/校验集中在 `crates/cloudfile/src/config/schema.rs`；启动严格校验失败退出，capabilities 同源派生；配置文档/`.env.example` 由 schema 生成并在 CI 检查漂移；生产/开发/测试差异与变量表见 [配置参考](configuration.md)，验收见 [F1 验收](f1-acceptance.md)。
- **F0 数据安全网（v0.5.9 起）**：升级前运行 `scripts/check-migrations.sh` 并备份；升级后运行 `cloudfile db check`；迁移规范/升级测试见 [数据库迁移与升级规范](database-migrations.md)，备份/恢复与演练见 [备份、恢复与恢复演练](backup-restore.md)，F0 验收清单见 [F0 验收](f0-acceptance.md)。
- **供应链**：CI 已执行 `cargo deny check` 与当前源码 `cloudfile`/`cloudfile-web` 镜像 Trivy HIGH/CRITICAL 扫描（仅忽略未修复项），策略与豁免见 [供应链与镜像安全门禁](supply-chain.md)；SBOM/cosign 后置。


## 9. v0.7.0 F3 升级与部署边界

- `v0.7.0` 从 `v0.6.0` 增量升级：新增 append-only 迁移 `0021`–`0025`（`node_grant` 过期/deny、标签、收藏、评论、搜索索引），不修改既有已发布迁移；既有 grant 默认等价 allow 且无过期，无需数据回填。
- 仍建议升级前停止旧栈并按 [备份恢复](backup-restore.md) 备份数据库/对象存储/TOTP 密钥；启动后运行 `cloudfile db check` 与 `cloudfile config check --role api --json` 并执行 HTTP/HTTPS Compose 冒烟。回滚通过恢复备份 + `v0.6.0` 镜像；不支持旧二进制与已升级 schema 混跑。
- 权限/接口保持 `/api/v1` 与 sync v2 兼容；新增标签/收藏/评论/搜索/`include` 接口与批量授权端点见 [API 契约](api-contract.md)。标签/收藏/评论不进入公共同步流；`include` 聚合在后端批量查询，避免前端逐行请求。
