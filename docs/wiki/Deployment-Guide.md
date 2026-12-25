# 部署指南（Wiki 版）

详细生产部署另见 [生产部署指南](../deployment.md)。本页给出从开发到生产的完整操作路径。

## 1. 部署形态对比

| 形态 | 组成 | 适用场景 | 入口 |
| --- | --- | --- | --- |
| 本地开发 | `compose.yaml` 的 `app` profile：postgres、rustfs、dex、api、worker、preview-worker、web-dev | 开发/演示 | `http://127.0.0.1:5173`（Vite 代理 API） |
| 生产 Compose | `compose.prod.yaml`：postgres、rustfs、api、worker、preview-worker、web（Nginx 静态+反代） | 单机/小团队生产 | 默认 Web `127.0.0.1:8088`，由外部 TLS 反向代理暴露 443 |
| 扩展部署 | 将生产镜像部署到 K8s/云容器平台，接入托管 PostgreSQL/S3/外部 IdP/监控 | 中大型/高可用 | 由平台 LB/Ingress 提供 |

## 2. 生产快速启动（Compose）

```bash
cd /home/ubuntu-user/cloudfile
cp .env.production.example .env
chmod 600 .env
# 编辑 .env：强密码、公网 URL、Cookie Secure、OIDC、直传模式、备份目录、Web 监听地址
sudo docker compose -f compose.prod.yaml --env-file .env up -d --build
```

验证：

```bash
sudo docker compose -f compose.prod.yaml --env-file .env ps
curl -fsS http://127.0.0.1:8088/healthz
curl -fsS http://127.0.0.1:8088/readyz
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8088/files/space/demo
# 外网应 404、内网 API 应返回 Prometheus 文本：
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8088/metrics
sudo docker compose -f compose.prod.yaml --env-file .env exec api \
  curl -fsS http://127.0.0.1:8080/metrics | head
```

默认 Web 仅绑定 `127.0.0.1:8088`，由同机 Caddy/Nginx/云 LB 提供公网 HTTPS；可通过 `CLOUDFILE_WEB_BIND=0.0.0.0` 调整（不建议无 TLS 直接暴露）。

## 3. 环境变量清单

### 3.1 必选（生产）

| 变量 | 说明 |
| --- | --- |
| `POSTGRES_USER` / `POSTGRES_PASSWORD` / `POSTGRES_DB` | 数据库凭据（强密码） |
| `RUSTFS_ACCESS_KEY` / `RUSTFS_SECRET_KEY` | 对象存储凭据（强密钥） |
| `CLOUDFILE_S3_BUCKET` / `CLOUDFILE_S3_REGION` | bucket/区域 |
| `CLOUDFILE_WEB_BASE_URL` | 公网站点 URL（影响 OIDC 回调/CORS 等） |
| `CLOUDFILE_COOKIE_SECURE` | HTTPS 生产必须 `true` |
| `CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME/PASSWORD` | 首次启动本地管理员（生产使用强密码；完成后可按需清空密码变量） |

### 3.2 常用可选

| 变量 | 默认/说明 |
| --- | --- |
| `CLOUDFILE_S3_PUBLIC_ENDPOINT` | 模式 B 浏览器可达对象存储地址（模式 A 可保持内网/不暴露） |
| `CLOUDFILE_UPLOAD_DIRECT_ENABLED` | 是否允许客户端直传（生产示例默认 `false` 同源中转；直传需配置公网 endpoint/CORS） |
| `CLOUDFILE_OIDC_ISSUER` / `_CLIENT_ID` / `_CLIENT_SECRET` / `_REDIRECT_URI` / `_INTERNAL_BASE` | 外部 OIDC；留空则不启用 OIDC |
| `CLOUDFILE_LOG_FORMAT` | 生产建议 `json` |
| `CLOUDFILE_RATE_LIMIT_*`、`CLOUDFILE_MAX_CONCURRENT_REQUESTS` | 限流与并发保护（详见主 `.env.example`） |
| `CLOUDFILE_TRASH_RETENTION_DAYS` | 回收站保留天数，默认 30 |
| `CLOUDFILE_PREVIEW_PACK_*`、`CLOUDFILE_PREVIEW_CACHE_MAX_BYTES` | 预览 pack 阈值/大小与 API 缓存 |
| `CLOUDFILE_BACKUP_DIR` | 挂载到 postgres 容器的备份目录（宿主机路径） |
| `CLOUDFILE_WEB_BIND` / `CLOUDFILE_WEB_PORT` | Web 监听地址/端口（默认 `127.0.0.1:8088`） |

完整变量见仓库 `.env.example` 与 `.env.production.example`。

## 4. 反向代理与 HTTPS

### 4.1 Caddy（自动 TLS）

```caddyfile
drive.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:8088
}
```

### 4.2 Nginx（示例）

```nginx
server {
    listen 443 ssl http2;
    server_name drive.example.com;
    ssl_certificate /etc/letsencrypt/live/drive.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/drive.example.com/privkey.pem;
    add_header Strict-Transport-Security "max-age=31536000; includeSubDomains" always;

    client_max_body_size 0;
    location / {
        proxy_pass http://127.0.0.1:8088;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_request_buffering off;
        proxy_buffering off;
        proxy_read_timeout 300s;
    }
}
```

要点：
- 必须关闭请求/响应缓冲并放大 body 限制/读超时，以支持流式上传/下载与 SSE `/api/v1/sync/events`。
- 设置 `CLOUDFILE_WEB_BASE_URL=https://drive.example.com`，OIDC 回调 URI 对应 `https://drive.example.com/api/v1/auth/oidc/{slug}/callback`。
- Web 容器内置 Nginx 已处理 SPA fallback、`/api` 反代、安全头、gzip、`/metrics` 与 `/dav` 不落 SPA；外部代理只负责 TLS/转发即可。

## 5. 对象存储暴露模式

### 模式 A：同源中转（默认推荐）
- `.env`：`CLOUDFILE_UPLOAD_DIRECT_ENABLED=false`。
- 浏览器只访问站点；上传/下载经 API 流式转发；RustFS/S3 仅内网可达。
- 优点：攻击面小、无公网对象存储/CORS 配置；代价：API/代理承担带宽。

### 模式 B：受控直传/直下
- 为对象存储配置浏览器可达的 HTTPS 域名/受控反代，并配置所需 CORS（`RUSTFS_CORS_ALLOWED_ORIGINS`/S3 CORS）。
- `.env`：`CLOUDFILE_UPLOAD_DIRECT_ENABLED=true`、`CLOUDFILE_S3_PUBLIC_ENDPOINT=https://storage.example.com`。
- 仅暴露签名 URL 所需路径，不暴露 bucket 管理面/任意读取；预签名 TTL 保持短时。

## 6. 生产 Web 镜像与 Nginx 配置说明

- `docker/prod/web.Dockerfile`：Node 构建 `pnpm build` → `nginx:1.29-alpine` 运行时，复制 `docker/prod/nginx.conf` 与 `dist/`，非 8080 以外端口暴露，带健康检查。
- `docker/prod/nginx.conf`：
  - `/api/` 反代 `api:8080`，关闭请求/响应缓冲，长超时；
  - `/healthz`、`/readyz` 反代 API；
  - `/metrics` 返回 404（内部抓取 API）；`/dav/` 返回 404（保留独立协议入口）；
  - `/assets/` 长缓存 + 安全头；`/` 不缓存 + `try_files ... /index.html` SPA fallback；
  - gzip 文本资源；安全头 `nosniff`/`Referrer-Policy`/`X-Frame-Options DENY`/`Permissions-Policy`。
- `docker/prod/rust.Dockerfile`：Rust 1.100.1 构建 `cloudfile`+`cloudfile-preview` release 二进制，运行于 Debian slim 非 root 用户，带 curl 供健康检查。

修改 Web 代码后需重新构建生产 Web 镜像并重启 `web` 服务才能看到新版本。

## 7. 数据库迁移、升级与回滚

- API/Worker/Preview Worker 启动时调用幂等迁移（`sqlx::migrate!` 内嵌迁移）。
- 升级步骤：

```bash
git pull
sudo docker compose -f compose.prod.yaml --env-file .env build
sudo docker compose -f compose.prod.yaml --env-file .env up -d
sudo docker compose -f compose.prod.yaml --env-file .env ps
curl -fsS http://127.0.0.1:8088/readyz
```

- 发布前备份 PostgreSQL + 对象存储同一时间窗口；迁移遵循 expand/contract，避免不可回滚单步。
- 回滚：使用上一版本镜像回退；确认数据库迁移向后兼容（先加列/表、后清理旧结构）。

## 8. 备份与恢复

```bash
# PostgreSQL 自定义格式备份（宿主机备份目录挂载为容器内 /backups）
sudo docker compose -f compose.prod.yaml --env-file .env exec -T postgres \
  pg_dump -U "${POSTGRES_USER:-cloudfile}" -d "${POSTGRES_DB:-cloudfile}" -Fc \
  > backups/cloudfile-$(date +%F).dump
```

- 对象存储：备份/复制 `rustfs-data` 卷或使用 S3 兼容复制/快照工具；数据库与对象存储尽量同一时间窗口。
- 恢复：停止写入服务（api/worker/preview-worker/web）→ 恢复 PostgreSQL 与对象存储 → 启动服务 → 检查 `/readyz`、死信任务、配额对账与缺失预览清理。
- 恢复后建议执行一次配额对账/检查关键文件下载与预览；记录恢复演练结果。

## 8.1 WebDAV 网关部署（首期已实现）

- 以独立 `cloudfile-dav` 容器/服务部署（同一 `cloudfile` 生产镜像内的独立二进制，命令 `cloudfile-dav`），复用相同 PostgreSQL/对象存储配置，仅内网 `expose: 8081`，不暴露公网端口；反向代理/Nginx 将 `/dav/` 代理到 `dav:8081`，不能落 SPA fallback。
- `compose.prod.yaml` 已包含 `dav` 服务与健康检查（`/readyz`），`CLOUDFILE_DAV_ENABLED` 默认 `true`、`CLOUDFILE_DAV_INTERNAL_URL=http://dav:8081`；`docker/prod/nginx.conf` 已代理 `/dav/` 并关闭请求/响应缓冲；开发 Compose 同样包含 `dav` 服务和 Vite `/dav` 代理。
- 配置项：`CLOUDFILE_DAV_BIND`（默认 `0.0.0.0:8081`）、`CLOUDFILE_DAV_MAX_UPLOAD_BYTES`（默认 5 GiB）、`CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS`、`CLOUDFILE_DAV_LOCK_MAX_SECONDS`、`CLOUDFILE_DAV_PROPFIND_MAX_RESOURCES`、`CLOUDFILE_DAV_COPY_MAX_RESOURCES`、`CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE`；API 侧用 `CLOUDFILE_DAV_ENABLED` 与 `CLOUDFILE_DAV_INTERNAL_URL` 探测真实就绪状态供 `/api/v1/system/capabilities` 使用。
- 认证只接受 API Token（Basic 密码或 Bearer，HTTPS），Basic 用户名匹配显示名称/邮箱/本地用户名，禁止浏览器 Cookie；独立限流（默认 1200 次/分/Token，0 关闭）。
- 健康检查 `/healthz`、`/readyz`；同库/同对象存储（共享 `file_version`/回收站/配额/审计/同步）。迁移 `0010_dav_locks.sql` 创建 `dav_lock`；过期锁懒惰清理并纳入 Worker sweep。首期 `PUT` 要求 `Content-Length`、单次上限 5 GiB；`PROPPATCH` 未支持；跨空间 MOVE/COPY 不支持；文件夹 COPY 为同步小目录（默认 500 节点上限）。
- 未部署/未就绪时 capabilities 返回 `webdav.enabled=false`，Web `/settings/webdav` 显示未启用且不伪造连接；管理员可移除 `dav` 服务与 `/dav/` 反代，或设置 `CLOUDFILE_DAV_ENABLED=false`。若完全移除 `dav` 服务，记得同步移除 Nginx `dav` upstream 或替换 `/dav/` location。完整设计见 [共享与 WebDAV 网关架构](../sharing-webdav-architecture.md)。

## 9. 生产上线检查清单

- [ ] 仅发布 443（TLS 代理）；数据库/对象存储/API/Worker 不暴露公网端口
- [ ] `.env` 使用强密码/密钥；`CLOUDFILE_COOKIE_SECURE=true`；默认账号密码已更换
- [ ] `CLOUDFILE_WEB_BASE_URL` 与 OIDC 回调一致；OIDC 登录/本地管理员/应急模式按需验证
- [ ] 深链 `/files/...`、`/settings`、`/admin/overview` 刷新返回 SPA；`/metrics` 外网 404
- [ ] `/readyz` 就绪；登录、上传（模式 A/B 至少一种完整验证）、下载、预览、回收站、分享正常
- [ ] SSE `/api/v1/sync/events` 经代理保持连接；限流/并发保护配置合理
- [ ] 备份目录/任务生效并完成一次恢复演练；日志轮转/磁盘告警已配置
- [ ] `/metrics` 被 Prometheus 抓取，死信/队列/上传/预览/限流/DB 可用性告警已配置
- [ ] 生产镜像/标签与部署文档、发布说明同步
