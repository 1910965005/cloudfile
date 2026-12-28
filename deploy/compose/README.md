# cloudfile 生产 Compose 模板

本目录是 cloudfile 的 OpenCloud 风格 Compose 组：基础模板默认只在 Docker 内部网络运行，HTTP/HTTPS 通过 overlay 暴露。

| 文件 | 说明 |
| --- | --- |
| `compose.yaml` | 生产基础栈（GHCR 镜像；无宿主机端口） |
| `compose.http.yaml` | 默认 HTTP 入口（发布 web 80:8080） |
| `compose.caddy.yaml` | 可选 HTTPS 入口（Caddy 80/443 自动 TLS） |
| `compose.build.yaml` | 可选源码构建 overlay |
| `compose.redis.yaml` | 可选共享限流 Redis（内部端口、密码、AOF、健康检查） |
| `compose.external-db.yaml` | 可选外部 PostgreSQL overlay（禁用本地 postgres 服务） |
| `compose.external-s3.yaml` | 可选外部 S3 兼容存储 overlay（禁用本地 rustfs 服务） |
| `Caddyfile` | Caddy 默认反代配置 |
| `.env.example` | 生产环境变量模板（`scripts/init-prod-env.sh` 会生成随机密钥 `.env`） |

## 快速开始

```bash
cd deploy/compose

# 1) 生成 .env（自动生成强随机密码，权限 600）
# 默认 HTTP：
../../scripts/init-prod-env.sh
# 或 HTTPS（自动设置 domain / https URL / secure cookie）：
../../scripts/init-prod-env.sh --domain drive.example.com

# 2) 启动（HTTP 默认端口 80）
docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d
# 或 HTTPS（Caddy 自动 TLS）
docker compose -f compose.yaml -f compose.caddy.yaml --env-file .env up -d

# 3) 检查
docker compose -f compose.yaml -f compose.http.yaml --env-file .env ps
curl -fsS http://127.0.0.1/readyz
```

只运行内部网络（不暴露任何端口）：

```bash
docker compose -f compose.yaml --env-file .env up -d
```

本地源码构建（不走 GHCR）：

```bash
docker compose -f compose.yaml -f compose.http.yaml -f compose.build.yaml --env-file .env up -d --build
```

可选 Redis（共享限流）：

```bash
# .env 中设置 REDIS_PASSWORD
docker compose -f compose.yaml -f compose.redis.yaml -f compose.http.yaml --env-file .env up -d
```

外部 PostgreSQL / S3 overlay 可单独或同时使用；overlay 会通过 profile 禁用对应的本地服务，API/Worker/DAV 自动跳过被禁用的本地依赖：

```bash
# .env 中设置 CLOUDFILE_DATABASE_URL
docker compose -f compose.yaml -f compose.external-db.yaml -f compose.http.yaml --env-file .env up -d

# .env 中设置 CLOUDFILE_S3_* 与 CLOUDFILE_S3_FORCE_PATH_STYLE
docker compose -f compose.yaml -f compose.external-s3.yaml -f compose.http.yaml --env-file .env up -d

# 同时使用外部 DB + 外部 S3 + Redis
docker compose -f compose.yaml -f compose.external-db.yaml -f compose.external-s3.yaml \
  -f compose.redis.yaml -f compose.http.yaml --env-file .env up -d
```

边缘限速环境变量见 `.env.example`，全部默认关闭；Caddy overlay 使用独立 Compose 子网（默认 `172.30.0.0/24`）并只信任该网段转发头，可通过 `CLOUDFILE_NETWORK_SUBNET` 与 `CLOUDFILE_EDGE_TRUSTED_PROXIES` 同时覆盖。当前源码与 overlay 的 CI 冒烟由 `scripts/smoke-current-compose.sh` 执行。

完整说明、环境变量、GHCR 发布、备份与升级请见 [docs/deployment.md](../../docs/deployment.md)。
