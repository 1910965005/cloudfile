# 配置参考与生产/开发/测试差异矩阵

> 本文件由配置 schema 生成；请勿手工修改。重新生成：`cloudfile config docs --output docs/configuration.md`。

## 1. 解析与校验规则

- 所有已声明的 `CLOUDFILE_*`、兼容别名与 Compose/edge/脚本变量集中在 `crates/cloudfile/src/config/schema.rs`。
- API、Worker、DAV、Preview Worker、Migrate、DB check、Admin reset 启动时通过同一 `Config::from_env(role)` 解析并校验；业务代码不再直接读取服务端环境变量。
- 空字符串按未设置处理；缺失可选项使用 schema 默认值；已声明变量非法（类型/范围/URL/跨字段）聚合报错并在启动前非 0 退出。
- 未知 `CLOUDFILE_*` 默认输出 warning；`cloudfile config check --strict` 将其视为错误。
- `CLOUDFILE_DATABASE_URL` 优先于兼容别名 `DATABASE_URL`；同时设置且不同会输出 warning。
- 密钥/密码/Token 在 Debug、错误与 JSON 报告中脱敏，不打印原值。
- 配置角色：`api`、`worker`、`dav`、`preview-worker`、`migrate`、`db-check`、`admin-reset-totp`、`all`。

## 2. 生产 / 开发 / 测试差异矩阵

| 主题 | 开发（dev） | 生产（prod） | 测试（test） | 约束/说明 |
| --- | --- | --- | --- | --- |
| 运行入口 | 根 `compose.yaml` app profile / 容器内单进程 | `deploy/compose/` Compose 组（生产镜像，内部网络） | CI 临时服务 + 当前源码 Compose 冒烟 | 所有入口读取同一配置 schema；API/Worker/DAV/Preview 按角色校验 |
| 数据库 | `DATABASE_URL=postgres://cloudfile:cloudfile@postgres:5432/cloudfile?sslmode=disable` | 内置 postgres 服务（`POSTGRES_*`）或 `compose.external-db.yaml` 外部 PostgreSQL | GitHub Actions PostgreSQL 服务 / 测试数据库 URL | `CLOUDFILE_DATABASE_URL` 优先，兼容 `DATABASE_URL` 别名 |
| 对象存储 | RustFS 容器 `http://rustfs:9000`，浏览器端 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://127.0.0.1:9000` | 内置 RustFS（路径风格）或 `compose.external-s3.yaml` 外部 S3 | RustFS 1.1.0 服务 `http://127.0.0.1:9000` | S3 endpoint/access/secret 对 API/Worker/DAV/Preview 必需；S3 secret 不输出日志 |
| 站点 URL / Cookie | `CLOUDFILE_WEB_BASE_URL=http://127.0.0.1:5173`，`CLOUDFILE_COOKIE_SECURE=false` | HTTP `http://localhost` 默认；HTTPS/Caddy 改为 `https://<domain>` 且 `CLOUDFILE_COOKIE_SECURE=true` | `http://127.0.0.1:<port>`，`CLOUDFILE_COOKIE_SECURE=false` | Web 基础 URL 必须是绝对 http(s) URL；HTTPS + cookie_secure=false 会产生配置 warning |
| TOTP | `CLOUDFILE_TOTP_ENABLED=true` + 固定开发密钥（仅本地） | API 容器必须注入 `CLOUDFILE_TOTP_ENCRYPTION_KEY`（`init-prod-env.sh` 生成）；默认启用 | CI 使用开发测试密钥；配置/失败用例可显式 `CLOUDFILE_TOTP_ENABLED=false` | 仅 API 角色强制校验密钥；Worker/DAV/Preview 不要求 TOTP 密钥；缺少/错误密钥启动失败 |
| OIDC | 本地 Dex：issuer `http://127.0.0.1:5556/dex`，内部 base `http://dex:5556/dex`，客户端 `cloudfile-web` | 默认不启用；需要时配置完整 `CLOUDFILE_OIDC_*` 组 | 测试默认不启用；OIDC 集成测试使用 mock/隔离 provider | 启用 OIDC 必须同时提供 issuer、client_id、redirect_uri，scopes 必须含 `openid` |
| 限流 / Redis | 内存限流默认启用；可选 Redis overlay；`CLOUDFILE_MULTI_INSTANCE=false` | 默认内存限流；多实例或共享限流时启用 `compose.redis.yaml` 并设置 `CLOUDFILE_REDIS_URL` | 限流默认启用；Redis 集成测试使用 `CLOUDFILE_TEST_REDIS_URL` | `CLOUDFILE_MULTI_INSTANCE=true` 必须配置有效 Redis URL，启动时校验连接与 PING |
| WebDAV | 根 Compose API 设置 `CLOUDFILE_DAV_ENABLED=true` 与内部探测 URL；默认监听 `0.0.0.0:8081` | 默认启用（Compose 设置 `true`）；仅内部网络暴露，由 Web 反代 `/dav/` | 当前源码栈冒烟覆盖启用与 `/dav/` 流程；默认配置关闭（直接运行 API 二进制） | API capabilities 的 WebDAV 配置/上限来自同一配置，enabled 仍结合内部 `/readyz` 探测 |
| 上传 / 下载直连 | schema 默认允许；根 `.env.example` 说明可在需要时开启，生产示例显式关闭 | `CLOUDFILE_UPLOAD_DIRECT_ENABLED=false`（同源代理模式）；直连模式需公网 S3 endpoint/CORS | 集成测试按需显式设置 upload/download 策略 | 直连需要 `CLOUDFILE_S3_PUBLIC_ENDPOINT` 浏览器可达 |
| Webhook 私网 | 默认 `false`；本地测试可显式 `true` | 必须保持 `false`（SSRF 防护） | 仅 Webhook 测试显式允许回环/私网接收器 | 生产开启私网 webhook 属于高风险配置，文档与示例均保持关闭 |
| 边缘限速 | 根 Compose 不走 Nginx 边缘配置；默认全部关闭 | `web` 镜像启动时由 `edge-config.sh` 按环境变量生成 Nginx 配置；默认全部关闭 | 边缘配置/容器回归测试显式开启分类阈值与受信代理矩阵 | 变量名/默认值纳入 schema 文档并在 CI 做漂移/回归检查；Nginx 容器保留 shell 解析 |
| 未知变量 / 严格模式 | 未知 `CLOUDFILE_*` 输出 warning；`config check --strict` 失败 | 未知 `CLOUDFILE_*` 输出 warning，不阻断滚动升级 | 配置单测覆盖 warning/`--strict` 与 secret 脱敏 | 已声明变量的非法值在启动阶段聚合报错并退出非 0 |

生成模板：根 `.env.example` = `dev` profile；`deploy/compose/.env.example` = `prod` profile；测试变量与差异以本节矩阵及 CI 环境为准。

## 3. 环境变量清单

### Server

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_BIND_ADDR` | `127.0.0.1:8080` | socket address | server (api) | no | HTTP API listen address |
| `CLOUDFILE_LOG_FORMAT` | `text` | text or json | server (api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp) | no | Log output format: text or json |

### Web / sessions

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_WEB_BASE_URL` | `http://127.0.0.1:5173` | url | server (api) | no | Public browser-facing site origin |
| `CLOUDFILE_COOKIE_SECURE` | `false` | boolean | server (api) | no | Mark browser session cookies Secure (HTTPS deployments) |
| `CLOUDFILE_SESSION_HOURS` | `12` | 1..=720 | server (api) | no | Browser session lifetime in hours |
| `CLOUDFILE_SHARE_ACCESS_MINUTES` | `30` | 5..=1440 | server (api) | no | Public share password-unlock session lifetime in minutes |
| `CLOUDFILE_FILE_REQUEST_MAX_FILE_BYTES` | `104857600` | 1..=104857600 | server (api) | no | Maximum single file size for public file requests |

### Database

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_DATABASE_URL` | `***` | PostgreSQL URL | server (api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp) | yes | PostgreSQL connection URL |
| `CLOUDFILE_DB_MAX_CONNECTIONS` | `20` | 1..=200 | server (api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp) | no | Maximum PostgreSQL pool connections per process |
| `CLOUDFILE_DB_ACQUIRE_TIMEOUT_SECONDS` | `5` | 1..=300 | server (api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp) | no | PostgreSQL pool connection acquire timeout in seconds |
| `CLOUDFILE_DB_IDLE_IN_TRANSACTION_TIMEOUT_SECONDS` | `30` | 1..=3600 | server (api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp) | no | PostgreSQL idle-in-transaction session timeout in seconds |
| `DATABASE_URL` | `***` | PostgreSQL URL | server (api, worker, dav, preview-worker, migrate, db-check, admin-reset-totp) | yes | Legacy PostgreSQL URL alias when CLOUDFILE_DATABASE_URL is unset |

### Object storage

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_S3_ENDPOINT` | `—` | url | server (api, worker, dav, preview-worker) | no | S3-compatible object storage endpoint |
| `CLOUDFILE_S3_PUBLIC_ENDPOINT` | `—` | url | server (api, worker, dav, preview-worker) | no | Browser-reachable endpoint used for presigned URLs |
| `CLOUDFILE_S3_REGION` | `us-east-1` | string | server (api, worker, dav, preview-worker) | no | S3 region |
| `CLOUDFILE_S3_BUCKET` | `cloudfile` | string | server (api, worker, dav, preview-worker) | no | S3 bucket name |
| `CLOUDFILE_S3_ACCESS_KEY_ID` | `—` | string | server (api, worker, dav, preview-worker) | no | S3 access key id |
| `CLOUDFILE_S3_SECRET_ACCESS_KEY` | `***` | secret | server (api, worker, dav, preview-worker) | yes | S3 secret access key |
| `CLOUDFILE_S3_FORCE_PATH_STYLE` | `true` | boolean | server (api, worker, dav, preview-worker) | no | Use path-style S3 addressing |
| `CLOUDFILE_S3_CHECKSUM` | `CRC64NVME` | checksum enum | server (api, worker, dav, preview-worker) | no | S3 checksum algorithm: CRC64NVME, CRC32C or SHA-256 |

### Authentication / bootstrap

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME` | `—` | string | server (api) | no | Optional first local administrator username |
| `CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD` | `***` | secret | server (api) | yes | Optional first local administrator password |
| `CLOUDFILE_BOOTSTRAP_TENANT_SLUG` | `default` | slug | server (api) | no | Bootstrap tenant slug |
| `CLOUDFILE_BOOTSTRAP_TENANT_NAME` | `Default tenant` | string | server (api) | no | Bootstrap tenant display name |

### TOTP

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_TOTP_ENABLED` | `true` | boolean | server (api) | no | Enable TOTP two-factor authentication |
| `CLOUDFILE_TOTP_ENCRYPTION_KEY` | `***` | TOTP key | server (api) | yes | 32-byte TOTP secret encryption key (base64 or 64-char hex) |
| `CLOUDFILE_TOTP_ISSUER` | `cloudfile` | string | server (api) | no | TOTP issuer label shown by authenticator apps |
| `CLOUDFILE_TOTP_WINDOW` | `1` | 0..=2 | server (api) | no | Allowed TOTP clock skew steps |

### OIDC

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_OIDC_ISSUER` | `—` | url | server (api) | no | OIDC provider issuer URL (enables OIDC when set) |
| `CLOUDFILE_OIDC_INTERNAL_BASE` | `—` | url | server (api) | no | Internal OIDC base URL for container-to-container requests |
| `CLOUDFILE_OIDC_CLIENT_ID` | `—` | string | server (api) | no | OIDC client id |
| `CLOUDFILE_OIDC_CLIENT_SECRET` | `***` | secret | server (api) | yes | Optional OIDC client secret |
| `CLOUDFILE_OIDC_REDIRECT_URI` | `—` | url | server (api) | no | OIDC callback URL |
| `CLOUDFILE_OIDC_PROVIDER_SLUG` | `dex` | slug | server (api) | no | OIDC provider slug |
| `CLOUDFILE_OIDC_SCOPES` | `openid profile email` | string | server (api) | no | Space-separated OIDC scopes (must include openid) |
| `CLOUDFILE_OIDC_AUTO_PROVISION` | `true` | boolean | server (api) | no | Automatically create local users on first OIDC login |
| `CLOUDFILE_OIDC_SESSION_HOURS` | `12` | 1..=720 | server (api) | no | OIDC login session lifetime in hours |
| `CLOUDFILE_OIDC_TENANT_SLUG` | `default` | slug | server (api) | no | Tenant slug for OIDC-provisioned users |

### API rate limiting

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_RATE_LIMIT_ENABLED` | `true` | boolean | server (api) | no | Enable API rate limiting |
| `CLOUDFILE_RATE_LIMIT_PER_MINUTE` | `1200` | 0..=1000000 | server (api) | no | General API requests per minute per client |
| `CLOUDFILE_RATE_LIMIT_AUTH_PER_MINUTE` | `60` | 0..=1000000 | server (api) | no | Auth requests per minute per client |
| `CLOUDFILE_RATE_LIMIT_UPLOAD_PER_MINUTE` | `600` | 0..=1000000 | server (api) | no | Upload requests per minute per client |
| `CLOUDFILE_RATE_LIMIT_DOWNLOAD_PER_MINUTE` | `600` | 0..=1000000 | server (api) | no | Download/share requests per minute per client |
| `CLOUDFILE_RATE_LIMIT_PREVIEW_PER_MINUTE` | `1200` | 0..=1000000 | server (api) | no | Preview requests per minute per client |
| `CLOUDFILE_MAX_CONCURRENT_REQUESTS` | `256` | 0..=1000000 | server (api) | no | Maximum concurrent API requests per process |

### Redis / multi-instance

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_REDIS_URL` | `***` | Redis URL | server (api) | yes | Redis URL for shared rate limiting |
| `CLOUDFILE_REDIS_PREFIX` | `cloudfile` | string | server (api) | no | Redis key prefix for shared rate limiting |
| `CLOUDFILE_REDIS_OPERATION_TIMEOUT_MS` | `1000` | 100..=30000 | server (api) | no | Redis operation timeout in milliseconds |
| `CLOUDFILE_MULTI_INSTANCE` | `false` | boolean | server (api) | no | Enable multi-instance startup guards requiring shared Redis |

### Upload

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_UPLOAD_SINGLE_THRESHOLD_BYTES` | `104857600` | 5242880..=5368709120 | server (api, worker) | no | File size threshold between single and multipart upload |
| `CLOUDFILE_DEFAULT_SPACE_QUOTA_BYTES` | `107374182400` | 1..=9223372036854775807 | server (api, worker) | no | Default space quota in bytes |
| `CLOUDFILE_UPLOAD_PRESIGN_TTL_MINUTES` | `15` | 1..=10080 | server (api, worker) | no | Upload presigned URL lifetime in minutes |
| `CLOUDFILE_UPLOAD_DIRECT_ENABLED` | `true` | boolean | server (api, worker) | no | Allow direct-to-storage uploads when requested |
| `CLOUDFILE_UPLOAD_CONTROL_LEASE_SECONDS` | `60` | 5..=600 | server (api, worker, dav, preview-worker) | no | Upload control-plane lease lifetime in seconds |
| `CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS` | `30` | 1..=3600 | server (api, worker, dav, preview-worker) | no | Idle timeout while waiting for the next upload request body frame |
| `CLOUDFILE_UPLOAD_STREAM_TIMEOUT_SECONDS` | `3600` | 1..=86400 | server (api, worker, dav, preview-worker) | no | Maximum total duration of a streamed proxy upload request |
| `CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS` | `32` | 1..=1024 | server (api, worker, dav, preview-worker) | no | Maximum concurrent streamed proxy upload requests per process |

### Download

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_DOWNLOAD_PRESIGN_TTL_MINUTES` | `15` | 1..=10080 | server (api, worker) | no | Download presigned URL lifetime in minutes |
| `CLOUDFILE_DOWNLOAD_DIRECT_ENABLED` | `true` | boolean | server (api, worker) | no | Allow direct-from-storage downloads when requested |

### File versions

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_VERSIONING_ENABLED` | `true` | boolean | server (api, worker) | no | Enable file version history |
| `CLOUDFILE_VERSION_MAX_PER_FILE` | `10` | 1..=10000 | server (api, worker) | no | Maximum retained historical versions per file |
| `CLOUDFILE_VERSION_RETENTION_DAYS` | `90` | 1..=3650 | server (api, worker) | no | Historical file version retention in days |

### Recycle bin

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_TRASH_RETENTION_DAYS` | `30` | 1..=3650 | server (api, worker) | no | Recycle bin retention in days |

### Sync

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_SYNC_RETENTION_DAYS` | `30` | 1..=3650 | server (api, worker) | no | Sync change log retention in days |
| `CLOUDFILE_SYNC_COMPACT_ROWS` | `100000` | 1..=9223372036854775807 | server (api, worker) | no | Sync change log compaction row threshold |
| `CLOUDFILE_SYNC_COMPACT_AFTER_HOURS` | `24` | 1..=9223372036854775807 | server (api, worker) | no | Sync change log compaction age threshold in hours |
| `CLOUDFILE_SYNC_SSE_HEARTBEAT_SECONDS` | `25` | 5..=300 | server (api) | no | SSE heartbeat interval in seconds |

### Lifecycle worker

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_COPY_MAX_FILES` | `100000` | 1..=1000000 | server (api, worker) | no | Maximum files in an asynchronous folder copy |
| `CLOUDFILE_TASK_RETENTION_DAYS` | `7` | 1..=3650 | server (worker) | no | Retention for completed and cancelled tasks in days |
| `CLOUDFILE_WORKER_ID` | `—` | string | server (worker) | no | Stable lifecycle worker identifier |
| `CLOUDFILE_WORKER_QUEUES` | `cleanup` | string | server (worker) | no | Comma-separated task queues consumed by the worker |
| `CLOUDFILE_WORKER_POLL_MS` | `1000` | 10..=9223372036854775807 | server (worker) | no | Worker idle poll interval in milliseconds |
| `CLOUDFILE_WORKER_SWEEP_MS` | `60000` | 10..=9223372036854775807 | server (worker) | no | Worker maintenance sweep interval in milliseconds |
| `CLOUDFILE_WORKER_LEASE_SECONDS` | `60` | 1..=9223372036854775807 | server (worker) | no | Task lease duration in seconds |
| `CLOUDFILE_WORKER_RETRY_BASE_MS` | `5000` | 0..=9223372036854775807 | server (worker) | no | Base retry backoff in milliseconds |
| `CLOUDFILE_WORKER_RETRY_MAX_MS` | `300000` | 0..=9223372036854775807 | server (worker) | no | Maximum retry backoff in milliseconds |

### Preview

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_PREVIEW_PACK_MIN_ASSETS` | `32` | 0..=100000 | server (api, worker) | no | Ready preview asset threshold for pack sealing (0 disables) |
| `CLOUDFILE_PREVIEW_PACK_MAX_ASSETS` | `256` | 1..=100000 | server (api, worker) | no | Maximum preview assets per pack |
| `CLOUDFILE_PREVIEW_PACK_MAX_BYTES` | `67108864` | 1..=9223372036854775807 | server (api, worker) | no | Target preview pack size in bytes |
| `CLOUDFILE_PREVIEW_CACHE_MAX_BYTES` | `16777216` | 0..=9223372036854775807 | server (api) | no | In-process preview cache size in bytes (0 disables) |

### WebDAV

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_DAV_ENABLED` | `false` | boolean | server (api, dav) | no | Advertise WebDAV gateway in capabilities |
| `CLOUDFILE_DAV_INTERNAL_URL` | `—` | url | server (api) | no | Internal WebDAV readiness probe URL |
| `CLOUDFILE_DAV_BIND` | `0.0.0.0:8081` | socket address | server (dav) | no | WebDAV gateway listen address |
| `CLOUDFILE_DAV_MAX_UPLOAD_BYTES` | `5368709120` | 1..=5368709120 | server (api, dav) | no | Maximum single WebDAV request body bytes |
| `CLOUDFILE_DAV_LOCK_DEFAULT_SECONDS` | `3600` | 1..=604800 | server (dav) | no | Default WebDAV lock duration in seconds |
| `CLOUDFILE_DAV_LOCK_MAX_SECONDS` | `86400` | 1..=604800 | server (dav) | no | Maximum WebDAV lock duration in seconds |
| `CLOUDFILE_DAV_PROPFIND_MAX_RESOURCES` | `5000` | 1..=100000 | server (dav) | no | Maximum resources returned by WebDAV PROPFIND |
| `CLOUDFILE_DAV_COPY_MAX_RESOURCES` | `500` | 1..=10000 | server (dav) | no | Maximum resources copied by WebDAV COPY |
| `CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE` | `1200` | 0..=1000000 | server (dav) | no | WebDAV gateway requests per minute per client |

### Webhook

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS` | `false` | boolean | server (api, worker) | no | Allow webhook delivery to loopback/private networks (development only) |

### Preview worker

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_PREVIEW_WORKER_ID` | `—` | string | server (preview-worker) | no | Stable preview worker identifier |
| `CLOUDFILE_PREVIEW_POLL_MS` | `1000` | 10..=9223372036854775807 | server (preview-worker) | no | Preview worker idle poll interval in milliseconds |
| `CLOUDFILE_PREVIEW_LEASE_SECONDS` | `120` | 1..=9223372036854775807 | server (preview-worker) | no | Preview task lease duration in seconds |
| `CLOUDFILE_PREVIEW_RETRY_BASE_MS` | `5000` | 0..=9223372036854775807 | server (preview-worker) | no | Base preview retry backoff in milliseconds |
| `CLOUDFILE_PREVIEW_RETRY_MAX_MS` | `300000` | 0..=9223372036854775807 | server (preview-worker) | no | Maximum preview retry backoff in milliseconds |

### Compose / deployment

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `POSTGRES_USER` | `cloudfile` | string | compose | no | PostgreSQL user for the production Compose stack |
| `POSTGRES_PASSWORD` | `***` | secret | compose | yes | PostgreSQL password for the production Compose stack |
| `POSTGRES_DB` | `cloudfile` | string | compose | no | PostgreSQL database for the production Compose stack |
| `RUSTFS_ACCESS_KEY` | `—` | string | compose | no | RustFS access key for the production Compose stack |
| `RUSTFS_SECRET_KEY` | `***` | secret | compose | yes | RustFS secret key for the production Compose stack |
| `REDIS_PASSWORD` | `***` | secret | compose | yes | Redis password for the optional production Redis overlay |
| `CLOUDFILE_VERSION` | `v0.10.3` | string | compose | no | Released image tag |
| `CLOUDFILE_IMAGE_REPO` | `ghcr.io/1910965005` | string | compose | no | Container image repository prefix |
| `CLOUDFILE_HTTP_BIND` | `0.0.0.0` | string | compose | no | HTTP edge host bind address |
| `CLOUDFILE_HTTP_PORT` | `80` | 1..=65535 | compose | no | HTTP edge published port |
| `CLOUDFILE_DOMAIN` | `—` | string | compose | no | HTTPS Caddy site hostname |
| `CLOUDFILE_NETWORK_SUBNET` | `172.30.0.0/24` | string | compose | no | Caddy Compose network subnet |

### Backup / restore scripts

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_BACKUP_DIR` | `./backups` | string | script | no | PostgreSQL backup directory |
| `CLOUDFILE_COMPOSE_PROJECT` | `cloudfile-prod` | string | script | no | Compose project name for scripts |
| `CLOUDFILE_COMPOSE_DIR` | `—` | string | script | no | Compose directory for backup/restore scripts |
| `CLOUDFILE_ENV_FILE` | `—` | string | script | no | Env file for backup/restore scripts |

### Tests

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_TEST_REDIS_URL` | `—` | Redis URL | test | no | Redis URL used by integration tests |
| `CLOUDFILE_BACKUP_DRILL_PORT` | `18086` | 1..=65535 | test | no | HTTP port used by the backup restore drill |

### cloudfile-cli client

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_CLI_BIN` | `—` | string | client | no | Explicit path to cloudfile-cli for passthrough |
| `CLOUDFILE_API_URL` | `—` | url | client | no | cloudfile-cli API URL |
| `CLOUDFILE_API_TOKEN` | `***` | secret | client | yes | cloudfile-cli API token |
| `CLOUDFILE_CONFIG` | `—` | string | client | no | cloudfile-cli config file path |
| `CLOUDFILE_PROFILE` | `default` | string | client | no | cloudfile-cli profile name |
| `CLOUDFILE_COLOR` | `auto` | string | client | no | cloudfile-cli color mode |

### Nginx edge limits

| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |
| --- | --- | --- | --- | --- | --- |
| `CLOUDFILE_EDGE_TRUSTED_PROXIES` | `` | string | edge | no | Comma-separated trusted proxy IPv4 addresses/CIDRs |
| `CLOUDFILE_EDGE_API_RATE_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable API category edge rate limit |
| `CLOUDFILE_EDGE_API_RATE_LIMIT_PER_SECOND` | `20` | 1..=1000000 | edge | no | API category edge requests per second |
| `CLOUDFILE_EDGE_API_RATE_LIMIT_BURST` | `40` | 1..=1000000 | edge | no | API category edge burst |
| `CLOUDFILE_EDGE_AUTH_RATE_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable auth category edge rate limit |
| `CLOUDFILE_EDGE_AUTH_RATE_LIMIT_PER_SECOND` | `5` | 1..=1000000 | edge | no | Auth category edge requests per second |
| `CLOUDFILE_EDGE_AUTH_RATE_LIMIT_BURST` | `10` | 1..=1000000 | edge | no | Auth category edge burst |
| `CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable download/share category edge rate limit |
| `CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_PER_SECOND` | `20` | 1..=1000000 | edge | no | Download/share category edge requests per second |
| `CLOUDFILE_EDGE_DOWNLOAD_RATE_LIMIT_BURST` | `40` | 1..=1000000 | edge | no | Download/share category edge burst |
| `CLOUDFILE_EDGE_DAV_RATE_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable WebDAV category edge rate limit |
| `CLOUDFILE_EDGE_DAV_RATE_LIMIT_PER_SECOND` | `20` | 1..=1000000 | edge | no | WebDAV category edge requests per second |
| `CLOUDFILE_EDGE_DAV_RATE_LIMIT_BURST` | `40` | 1..=1000000 | edge | no | WebDAV category edge burst |
| `CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable download/share per-IP connection limit |
| `CLOUDFILE_EDGE_DOWNLOAD_CONN_LIMIT_PER_IP` | `8` | 1..=1000000 | edge | no | Download/share connections per IP |
| `CLOUDFILE_EDGE_DAV_CONN_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable WebDAV per-IP connection limit |
| `CLOUDFILE_EDGE_DAV_CONN_LIMIT_PER_IP` | `16` | 1..=1000000 | edge | no | WebDAV connections per IP |
| `CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable download/share response bandwidth limit |
| `CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_KBPS` | `4096` | 1..=1000000 | edge | no | Download/share response bandwidth in KB/s |
| `CLOUDFILE_EDGE_DOWNLOAD_BANDWIDTH_AFTER_KB` | `1024` | 1..=1000000 | edge | no | Download/share bytes before bandwidth limit |
| `CLOUDFILE_EDGE_DAV_BANDWIDTH_LIMIT_ENABLED` | `false` | boolean | edge | no | Enable WebDAV response bandwidth limit |
| `CLOUDFILE_EDGE_DAV_BANDWIDTH_KBPS` | `4096` | 1..=1000000 | edge | no | WebDAV response bandwidth in KB/s |
| `CLOUDFILE_EDGE_DAV_BANDWIDTH_AFTER_KB` | `1024` | 1..=1000000 | edge | no | WebDAV bytes before bandwidth limit |

## 4. 命令与校验入口

```bash
cloudfile config check --role api --json
cloudfile config check --role all --strict
cloudfile config schema --format json
cloudfile config docs --output docs/configuration.md
cloudfile config example --profile dev --output .env.example
cloudfile config example --profile prod --output deploy/compose/.env.example
```

CI `OpenAPI contract + Web` 任务会重新生成上述文档/示例并执行 `git diff --exit-code` 检查漂移；Rust 测试同时检查源码/Compose/edge 脚本中的 `CLOUDFILE_*` 名称均已登记。
