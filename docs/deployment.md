# cloudfile 生产部署指南

| 项目 | 内容 |
| --- | --- |
| 适用范围 | `compose.prod.yaml` + 生产 Web 静态镜像 + 反向代理 TLS 部署 |
| 相关文档 | [部署优化架构](deployment-optimization-architecture.md)、[运维手册](operations.md)、[架构设计 v0.7](architecture.md) |
| 说明 | 开发环境仍使用 `compose.yaml` 的 `app` profile；生产部署使用独立 `compose.prod.yaml`，互不覆盖 |

## 1. 部署拓扑

```text
Internet ──TLS(443)──▶ 反向代理 (Caddy/Nginx/云 LB)
                              │
                              ▼
                  web (nginx 静态 + /api 反代)  :8088 (仅内网/本机发布)
                    ├── /api/*  ──▶ api:8080
                    ├── /healthz, /readyz ──▶ api:8080
                    ├── /metrics ──▶ 404 (仅内网 API 抓取)
                    └── SPA fallback /files/* /settings /admin/*
                              │
                  api / worker / preview-worker
                     ├── postgres (内部)
                     └── rustfs (内部；可选受控直传入口)
```

## 2. 快速启动

1. 准备生产环境变量（不要提交真实密钥）：

```bash
cp .env.production.example .env
# 编辑 .env：强密码、公网 URL、OIDC（可选）、直传开关等
chmod 600 .env
```

2. 构建并启动生产栈：

```bash
sudo docker compose -f compose.prod.yaml --env-file .env up -d --build
```

3. 检查状态：

```bash
sudo docker compose -f compose.prod.yaml --env-file .env ps
curl -fsS http://127.0.0.1:8088/healthz
curl -fsS http://127.0.0.1:8088/readyz
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8088/files/space/demo
```

默认 Web 仅绑定 `127.0.0.1:8088`，由同机反向代理提供公网 HTTPS；如需直接暴露可设置 `CLOUDFILE_WEB_BIND=0.0.0.0`（不推荐无 TLS 直接暴露）。

4. 首次登录：使用 `.env` 中 `CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME/PASSWORD` 创建/使用的本地管理员，登录后可在设置中管理 API Token。生产部署完成后可按需清空 bootstrap 密码变量（下次启动不会覆盖已有账号）。

## 3. 反向代理 TLS 示例

### Caddy

```caddyfile
drive.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:8088
}
```

### Nginx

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

使用 HTTPS 时务必设置 `CLOUDFILE_COOKIE_SECURE=true`、`CLOUDFILE_WEB_BASE_URL=https://drive.example.com`，并将 OIDC 回调地址设置为 `https://drive.example.com/api/v1/auth/oidc/{slug}/callback`。

## 4. 上传/下载部署模式

### 模式 A：同源中转（推荐默认）

- `.env`：`CLOUDFILE_UPLOAD_DIRECT_ENABLED=false`；对象存储完全内网。
- 所有上传/下载走站点 `/api/*` 流式中转；`web` 的 Nginx 与外部代理均关闭缓冲并放大 body 限制。
- 无需公网暴露 `rustfs` 或 `CLOUDFILE_S3_PUBLIC_ENDPOINT`。

### 模式 B：受控直传

- 为对象存储准备浏览器可达的 HTTPS 域名（反向代理只暴露签名 URL 所需路径/CORS，不暴露管理控制台与任意读）。
- `.env` 设置 `CLOUDFILE_UPLOAD_DIRECT_ENABLED=true`、`CLOUDFILE_S3_PUBLIC_ENDPOINT=https://storage.example.com`、`RUSTFS_CORS_ALLOWED_ORIGINS`/Compose 中 CORS 对应站点域名。
- 浏览器通过预签名 URL 直传/直下；API 仍负责权限、配额与会话校验。

## 5. 可观测性与运维

- `/metrics` 不通过 Web 暴露；在 Docker 内部网络抓取 `http://api:8080/metrics`，或临时执行：
  `sudo docker compose -f compose.prod.yaml --env-file .env exec api curl -fsS http://127.0.0.1:8080/metrics`
- API/Worker 日志为 JSON（`CLOUDFILE_LOG_FORMAT=json`），请求带 `x-request-id`；请将容器日志接入日志采集。
- 管理员运维摘要：`GET /api/v1/admin/ops/summary`；空间配额：`GET/PUT /api/v1/admin/spaces/{space_id}/quota`。
- 反向代理层建议额外启用共享限流（多实例/多副本时进程内限流不共享）。

## 6. 备份与恢复

- PostgreSQL 备份（示例）：
  ```bash
  sudo docker compose -f compose.prod.yaml --env-file .env exec -T postgres \
    pg_dump -U "${POSTGRES_USER:-cloudfile}" -d "${POSTGRES_DB:-cloudfile}" -Fc > backups/cloudfile-$(date +%F).dump
  ```
  `compose.prod.yaml` 已把 `CLOUDFILE_BACKUP_DIR` 挂载到 postgres 容器 `/backups`。
- 对象存储：复制 `rustfs-data` 卷或使用兼容 S3 快照/复制工具；数据库与对象存储备份尽量同一时间窗口。
- 恢复：停止 `api`/`worker`/`preview-worker`/`web`，恢复 PostgreSQL 与对象存储，再启动；检查 `/readyz`、任务队列与配额对账。
- 发布/回滚：迁移遵循 expand/contract；回滚镜像前确认数据库变更向后兼容。详细排障见 [operations.md](operations.md)。

## 7. 更新升级

```bash
git pull
sudo docker compose -f compose.prod.yaml --env-file .env build
sudo docker compose -f compose.prod.yaml --env-file .env up -d
sudo docker compose -f compose.prod.yaml --env-file .env ps
```

数据库迁移由 API 启动时幂等执行；先等待 `api` 健康检查通过，再验证 Web 深链、登录、上传/下载/预览与 `/readyz`。

## 7.1 规划中的 WebDAV 网关部署（v0.8）

- 后续将新增独立 `cloudfile-dav` 服务容器，复用相同 PostgreSQL/对象存储配置，仅内网暴露；反向代理将 `/dav/` 转发到 DAV 服务（绝不回退 SPA）。Web 静态配置对 `/dav/` 当前返回 404，启用后由边缘代理优先转发。
- 认证仅 API Token/应用专用密码（Basic/Bearer，HTTPS），不使用 Cookie；Web `/settings/webdav` 根据 `CLOUDFILE_DAV` 启用能力展示引导。**当前只规划 WebDAV 网关，不做 S3/SFTP/FTP/SMB/NFS 网关**；详见 [共享与 WebDAV 网关架构](sharing-webdav-architecture.md)。

## 8. 验证清单

- [ ] 仅 TLS 入口暴露公网；postgres/rustfs/api/worker/preview-worker 未发布公网端口
- [ ] `GET /files/space/...`、`/settings`、`/admin/overview` 深链刷新返回 SPA
- [ ] `/metrics` 经公网 Web 返回 404，内网 API 返回 Prometheus 文本
- [ ] 登录（本地管理员/OIDC）、浏览、上传（模式 A/B 至少一种）、下载、预览正常
- [ ] SSE `/api/v1/sync/events` 经代理保持连接（无缓冲）
- [ ] 失败登录/频繁请求触发限流 429，审计/请求 ID 可检索
- [ ] 备份文件可恢复演练；磁盘/卷与日志轮转已配置
- [ ] 已替换所有示例默认密码与开发密钥
