# 部署指南（Wiki 版）

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


详细发布产物、GHCR 镜像、Compose 模板、HTTPS/Caddy 与备份说明见 [生产部署与发布指南](../deployment.md)。本页给出最简操作路径。

> 当前生产支持版本是 `v0.10.1`（P0-1 上传控制面/数据面分离与安全/一致性修复，迁移 `0028`；详见 [P0-1 验收](../p0-1-acceptance.md)；Release run `52857119699` 成功）；历史 `v0.10.0` 为方向 1 基础批次（见 [v0.10.0 验收](../v0.10-acceptance.md)），`v0.6.0` 为停机/协调升级的破坏性 schema/API 版本，其 `0018`–`0020` 迁移与回滚说明保留在历史边界中。生产 Compose 支持 TOTP、Nginx 边缘限速（默认关闭）、Redis/外部 DB/外部 S3 overlay、严格配置校验与 F0 备份恢复/完整性检查流程。M21-M23 继续冻结且不在发布声明中；M17 可观测性已取消。状态见 [当前状态](../STATUS.md)。

## 1. 部署形态

| 形态 | 组成 | 入口 |
| --- | --- | --- |
| 本地开发 | 根 `compose.yaml` 的 `app` profile：postgres/rustfs/dex/api/worker/preview-worker/worker-copy/worker-scan/dav/web-dev | `http://127.0.0.1:5173` |
| 生产基础（内部网络） | `deploy/compose/compose.yaml`：GHCR 镜像 + postgres/rustfs/api/worker*/dav/preview/web；**不发布任何宿主机端口** | 仅 Docker 容器网络内部 |
| 生产 HTTP（默认端口 80） | `deploy/compose/compose.yaml` + `compose.http.yaml` | `http://<host>/`（`CLOUDFILE_HTTP_PORT` 默认 80） |
| 生产 HTTPS | `deploy/compose/compose.yaml` + `compose.caddy.yaml`（Caddy 自动 TLS，默认 TLS 终结者） | `https://<CLOUDFILE_DOMAIN>/`（同时监听 80/443） |
| 源码构建 | 上述组合额外加 `compose.build.yaml` | 使用本地 Dockerfile 构建，image 名保持一致 |

## 2. 生产快速启动（GHCR 镜像）

统一发布 tag 为 `vX.Y.Z`，CLI 产物与 GHCR 镜像同 tag：

- `ghcr.io/1910965005/cloudfile:<tag>`（api/worker/dav/preview-worker；内含 `cloudfile-cli`）
- `ghcr.io/1910965005/cloudfile-web:<tag>`

当前 `v0.10.1` 的 `cloudfile`、`cloudfile-web` package 支持匿名拉取；`latest` 同样可用（`v0.10.0`、`v0.9.0`、`v0.8.1`、`v0.8.0`、`v0.7.0`、`v0.6.0`、`v0.5.13` / `v0.5.9` / `v0.5.2` / `v0.5.1` / `v0.4.0` 为历史版本）。若 fork 到其他命名空间首次推送，需自行在 GitHub Packages 设置为 Public，或先 `docker login ghcr.io`。

```bash
cd deploy/compose

# 推荐：生成 .env（随机密钥，0600）
../../scripts/init-prod-env.sh
# HTTPS 同时加 --domain drive.example.com

# HTTP 默认端口 80
docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d

# 或 HTTPS（Caddy 自动 TLS；需要 80/443 可达且域名已解析）
docker compose -f compose.yaml -f compose.caddy.yaml --env-file .env up -d

# 或使用 COMPOSE_FILE 结构（在 deploy/compose 目录下）
# COMPOSE_FILE=compose.yaml:compose.http.yaml docker compose --env-file .env up -d
```

只希望栈在 Docker 内部网络运行、不发布任何端口：

```bash
docker compose -f compose.yaml --env-file .env up -d
```

HTTPS overlay 必须在 `.env` 设置：

```dotenv
CLOUDFILE_DOMAIN=drive.example.com
CLOUDFILE_WEB_BASE_URL=https://drive.example.com
CLOUDFILE_COOKIE_SECURE=true
```

`.env.example` 保留在 `deploy/compose/.env.example`（prod profile）与根 `.env.example`（dev profile）；两者由配置 schema 生成并在 CI 检查漂移，完整说明见 [配置参考](../configuration.md)。

## 3. 环境变量要点

> 完整变量表/默认值/范围/角色与生产/开发/测试差异矩阵见 [配置参考](../configuration.md)。启动时严格校验，非法已声明变量会聚合报错并退出；可用 `cloudfile config check --role api --json` 预检。

| 变量 | 说明 |
| --- | --- |
| `CLOUDFILE_VERSION` | 发布 tag，例如 `v0.10.1`；对应 GHCR 镜像 tag |
| `CLOUDFILE_IMAGE_REPO` | 可选镜像仓库前缀，默认 `ghcr.io/1910965005` |
| `POSTGRES_USER/PASSWORD/DB`、`RUSTFS_ACCESS_KEY/SECRET_KEY` | 数据库/对象存储凭据，`init-prod-env.sh` 自动生成强随机值 |
| `CLOUDFILE_WEB_BASE_URL` | 站点 URL；HTTP 默认 `http://localhost`，HTTPS 为 `https://<domain>` |
| `CLOUDFILE_COOKIE_SECURE` | HTTPS 必须 `true`，HTTP 默认 `false` |
| `CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME/PASSWORD` | 首次启动本地管理员；初始化脚本生成随机密码 |
| `CLOUDFILE_HTTP_BIND` / `CLOUDFILE_HTTP_PORT` | HTTP edge overlay 监听地址/端口（默认 `0.0.0.0:80`） |
| `CLOUDFILE_DOMAIN` | Caddy HTTPS overlay 必填域名 |
| `CLOUDFILE_BACKUP_DIR` | postgres `/backups` 宿主机目录，默认 `./backups` |
| `CLOUDFILE_UPLOAD_DIRECT_ENABLED` | 默认 `false` 同源中转；模式 B 需设为 `true` 并提供公网对象存储 endpoint |
| `CLOUDFILE_OIDC_*` | 可选 OIDC；HTTPS 时回调使用 `https://<domain>/api/v1/auth/oidc/{slug}/callback` |
| `CLOUDFILE_TOTP_*` | `CLOUDFILE_TOTP_ENABLED`、`CLOUDFILE_TOTP_ENCRYPTION_KEY`（32 字节 base64/hex）、`CLOUDFILE_TOTP_ISSUER`、`CLOUDFILE_TOTP_WINDOW`；密钥需与数据库备份分开保管 |
| `CLOUDFILE_EDGE_*` | 边缘限速/连接/带宽分类阈值与 `CLOUDFILE_EDGE_TRUSTED_PROXIES`（显式 IPv4 地址/CIDR，默认空）；全部默认关闭；Caddy overlay 默认只信任独立子网 `172.30.0.0/24`（`CLOUDFILE_NETWORK_SUBNET` 可覆盖） |
| `CLOUDFILE_DATABASE_URL` / `CLOUDFILE_S3_*` | 外部 DB/S3 overlay 使用；同时会通过 profile 禁用本地对应服务 |

## 4. 反向代理与 TLS

### 4.1 Caddy（默认 TLS 终结者）

`deploy/compose/compose.caddy.yaml` + `Caddyfile`：

```caddyfile
{$CLOUDFILE_DOMAIN} {
    encode zstd gzip
    reverse_proxy web:8080 {
        flush_interval -1
    }
}
```

- Caddy 自动申请/续期证书；数据持久化在 `caddy-data`/`caddy-config` 卷；
- `flush_interval -1` 禁止响应缓冲，兼容 SSE/WebDAV/流式传输；
- `compose.caddy.yaml` 为默认网络配置独立子网 `172.30.0.0/24`，web 只信任该网段转发头；如与既有网络冲突需同时覆盖 `CLOUDFILE_NETWORK_SUBNET` 与 `CLOUDFILE_EDGE_TRUSTED_PROXIES`；
- 局域网/自签可把域名设为 `localhost`（Caddy 内部 CA）或自行调整 Caddyfile。

### 4.2 外部反代（Nginx/Traefik/云 LB）

生产基础模板不发布端口；如使用外部反代，可：

- 使用 `compose.http.yaml` 暴露 `web` HTTP 端口，再让外层反代指向该端口；
- 或只启动基础模板，让外部反代容器加入同一 Docker 网络并直接访问 `web:8080`；
- 注意关闭请求/响应缓冲、放大 body/timeout，并把 `/dav/` 反代到 `dav:8081`（使用内置 Web 镜像时已内建）。

## 5. 验证、升级与备份

```bash
cd deploy/compose
docker compose -f compose.yaml -f compose.http.yaml --env-file .env ps
curl -fsS http://127.0.0.1/readyz
# /metrics 经 Web 应为 404；内网抓取 API：
docker compose -f compose.yaml -f compose.http.yaml --env-file .env exec api \
  curl -fsS http://127.0.0.1:8080/metrics | head
```

升级：升级前可运行 `bash ../../scripts/check-migrations.sh`、`cloudfile config check --role api --json` 并完成备份；修改 `.env` 中 `CLOUDFILE_VERSION=vX.Y.Z`，然后 `docker compose ... pull && docker compose ... up -d`；数据库迁移由 API 启动自动幂等执行。升级后执行 `cloudfile db check`（详见 [数据不变量](../data-invariants.md)）。

备份 PostgreSQL（`v0.5.9` 起推荐脚本，生成 SHA256 与迁移版本 manifest）：

```bash
cd deploy/compose
../../scripts/backup-prod.sh
```

恢复使用 `../../scripts/restore-prod.sh backups/<dump> [--force]`（默认拒绝覆盖非空库；恢复后重启 API、运行 `cloudfile db check` 并抽样验证登录/下载/分享）。完整步骤、对象存储与 TOTP 密钥边界见 [备份、恢复与恢复演练](../backup-restore.md)。对象存储备份复制 `rustfs-data` 卷或使用兼容 S3 快照/复制；数据库与对象存储尽量同一时间窗口。

完整说明与发布 workflow 见 [生产部署与发布指南](../deployment.md)。
