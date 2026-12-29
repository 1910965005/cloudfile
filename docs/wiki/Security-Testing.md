# 安全测试与基线（Wiki）

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


本页面向管理员、运维与开发者，概述 cloudfile 的安全测试范围、已修复问题和生产安全要求。完整矩阵与命令见 [全方位安全测试与加固](../security-testing.md)。

> 当前生产安全基线是 `v0.6.0`，包含 F2 统一 node schema/权限/回收站/API 与 sync v2 回归、F1 统一配置 schema/严格启动校验/secret 脱敏/生成文档漂移检查，F0 迁移安全网/只读 `db check`/备份恢复演练/`cargo deny` 与当前源码镜像扫描，以及 M18/M19/M20 安全回归。详见 [当前状态](../STATUS.md)、[配置参考](../configuration.md) 与 [F1 验收](../f1-acceptance.md)。

## 1. 自动化安全回归

- **认证与会话**（`security_api::auth_csrf_sessions_token_scopes_and_login_hardening`）：Cookie 属性、跨源 Cookie 403、会话跨用户撤销 404、API Token scope/撤销/过期、登录统一错误与超长凭据、SQL 注入式用户名。
- **限流与代理信任**（`security_api::rate_limit_ignores_spoofed_forwarding_headers`）：公网对端伪造 `X-Forwarded-For` 无法绕过；受信代理场景按 `X-Real-IP`/最右 `X-Forwarded-For` 精确到真实客户端，不落入全局桶。
- **租户/对象授权**（`security_api::cross_tenant_and_cross_user_object_access_is_denied`）：跨租户与同租户无授权用户对文件、文件夹、版本、下载、预览、上传、分享、同步、授权、搜索、活动全部统一 404/不可见；所有者数据保持完整。
- **公开分享与归档**（`security_api::share_archive_traversal_names_and_password_rate_limits`）：未解锁/错误密码 401、解锁 Cookie 属性、暴力解锁 429 + `Retry-After`、路径穿越/编码穿越/绝对路径/越界 `entry` 拒绝、ZIP 归档条目反斜杠清洗、撤销后 404。
- **Webhook SSRF**（`security_api::webhook_ssrf_guard_blocks_private_targets`）：回环/私网/CGNAT/链路本地/云元数据/IPv6 回环/内网主机名/URL 凭据/非 http(s) 一律拒绝；历史记录投递时再次阻断并标记 `dead`。
- **审计导出**（`security_api::audit_csv_export_neutralizes_formula_injection`）：CSV 公式注入中和；过滤条件按字面值处理；非管理员不可用。
- **迁移与数据安全（F0）**：`scripts/check-migrations.sh` 校验已发布迁移不可变；`tests/migration_safety.rs` 覆盖 v0.5.2 旧库升级/数据保留/新旧 schema 一致/幂等/并发迁移锁；`tests/integrity_check.rs` 注入异常验证 `cloudfile db check`；`scripts/test-backup-restore.sh` 验证备份（SHA256+manifest）、清空卷、恢复与文件/分享/`db check`。
- **供应链与镜像（F0）**：CI `Supply chain gates` 执行 `cargo deny check`（[deny.toml](../../deny.toml)）；CI 构建当前源码 `cloudfile`/`cloudfile-web` 镜像并执行 Trivy HIGH/CRITICAL（仅忽略未修复项）扫描，失败阻断并上传 `trivy-image-reports` artifact；策略见 [供应链门禁](../supply-chain.md)。
- **配置与密钥（F1）**：`crates/cloudfile/src/config/` 单测 + `tests/config_cli.rs` 覆盖非法值启动失败、角色必填、OIDC/TOTP/Redis 跨字段校验、secret 脱敏、未知变量 warning/`--strict`；`tests/totp_config.rs`/`api.rs` 覆盖 capabilities 同源；CI 检查配置文档/`.env.example` 生成 diff，并扫描运行时源码无直接 `CLOUDFILE_*` 环境变量读取。
- **配套既有测试**：OIDC PKCE/state/nonce（`tests/oidc.rs`）、设备授权（`tests/device_auth_api.rs`）、共享密码/次数/固定版本（`tests/m11_sharing.rs`、`share_links.rs`）、WebDAV 认证/权限/锁/限流与编码路径穿越（`crates/cloudfile-dav`）、上传/预览边界（`tests/upload.rs`、`preview.rs`）、PWA 缓存边界（`web/src/pwa.test.ts`）。

## 2. 本轮安全加固

| 问题 | 处理 |
| --- | --- |
| Webhook 可指向内网/云元数据（SSRF） | 默认拒绝私网/回环/链路本地/保留地址与非 http(s)/带凭据 URL；域名解析后检查目标 IP；投递前再次校验。仅在开发/受信内网通过 `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS=true` 显式放开 |
| 限流转发头可伪造或生产全局共用桶 | 仅当对端是回环/私网代理时信任 `X-Real-IP`/最右 `X-Forwarded-For`；公网对端忽略转发头 |
| 审计 CSV 公式注入 | 公式起始字符（`= + - @` 等）前置 `'` 并按 RFC 4180 转义 |
| 文件名反斜杠归档风险 | 新名称拒绝 `\`；归档路径对历史数据把 `\` 清洗为 `_` |
| `contentType` CR/LF 头注入 | 仅允许 1–255 个可打印 ASCII 字符 |
| 本地登录用户名枚举时间差/超长凭据 | 未知用户执行等价 Argon2；始终校验密码哈希；用户名/密码长度上限并统一 `invalid_credentials` |

## 3. 生产安全要求

- `CLOUDFILE_COOKIE_SECURE=true` + HTTPS；`CLOUDFILE_WEB_BASE_URL` 与真实站点一致。
- API 不直接暴露公网；反向代理覆盖 `X-Real-IP` 并按规范追加 `X-Forwarded-For`。
- 生产保持 `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS=false`（默认）；Worker 出站建议配合防火墙/允许列表。
- `v0.5.2` 已发布 M18 Redis 共享限流与 M19 边缘限速（默认关闭）；开启时只信任显式 `CLOUDFILE_EDGE_TRUSTED_PROXIES`（默认空，Caddy overlay 默认仅独立子网），边缘 429 统一 JSON + `Retry-After`，API 自身 429 原样透传；SSE 保持无响应缓冲，下载/分享与 DAV 使用有界内存缓冲。
- `v0.6.0` 起使用 `0018`–`0020` 统一 node 迁移，升级前必须停止旧栈并备份数据库/对象存储/TOTP 密钥，升级后运行 `cloudfile db check` 与 `config check`；旧 `v1` 同步游标返回 `410 sync_reset_required`；
- `v0.5.9` 起升级前运行迁移校验并备份，升级后运行 `cloudfile db check`；`v0.5.13` 起启动统一配置严格校验，可用 `cloudfile config check --role api --json` 预检，非法已声明变量启动失败、未知 `CLOUDFILE_*` 默认 warning。备份仅覆盖数据库，对象存储与 TOTP 密钥需独立备份（见 [备份恢复](../backup-restore.md)）。供应链门禁已进入 CI；SBOM/cosign 后置。
- 不修改 Nginx 安全响应头/`/metrics` 隐藏/反代缓冲关闭；PWA 缓存路径变更必须更新 `web/src/pwa.test.ts`。
- 管理员使用强密码并最小化账号数量；`v0.5.1` 起 TOTP 已完整发布，仍建议管理员启用 TOTP 并使用 HTTPS/`CLOUDFILE_COOKIE_SECURE=true`；Passkey 未实现。

## 4. 运行

```bash
sudo docker compose run --rm rust cargo test -p cloudfile --test security_api
sudo docker compose run --rm rust cargo test -p cloudfile-dav
sudo docker compose run --rm web pnpm test
```

全量 CI 通过 push 到 `main` 自动执行；安全发现与残余风险详见 [安全测试与加固](../security-testing.md)。
