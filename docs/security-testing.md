# cloudfile 全方位安全测试与加固（2026-12-29 修订）

| 项目 | 内容 |
| --- | --- |
| 状态 | 当前有效；`v0.6.0` 生产安全回归基线（F2 统一 node schema/权限/回收站/API 与 sync v2 + F1 配置 schema/严格校验/secret 脱敏 + F0 迁移/不变量/备份恢复/供应链门禁 + M18 Redis 限流 + M19 边缘限速/真实 IP/SSE/WebDAV/分享回归 + M20 TOTP 安全测试）；状态见 [STATUS.md](STATUS.md) |
| 范围 | HTTP API、认证/会话、租户与对象授权、公开分享与归档、Webhook 出站、审计导出、限流、WebDAV 路径、PWA 静态壳 |
| 自动化入口 | `crates/cloudfile/tests/security_api.rs`、`migration_safety.rs`、`integrity_check.rs`、现有 `crates/cloudfile/tests/*`、`crates/cloudfile-dav`、`web/src/pwa.test.ts`、`scripts/test-backup-restore.sh` |
| CI | GitHub Actions `Rust workspace + integration`、`OpenAPI contract + Web`、`Edge limits config + container regression`、`Supply chain gates`、`Current-source Compose + overlays` 全量执行 |

## 1. 威胁模型与信任边界

**保护资产**

- 多租户文件元数据、对象内容、版本、回收站、分享令牌与访问会话。
- 本地管理员凭据、OIDC 登录流程、浏览器会话 Cookie、API Token、设备授权码。
- 审计日志与导出数据（含用户显示名等可攻击者影响字段）。
- 内部网络与服务（PostgreSQL、RustFS、API、Worker、云元数据地址）。
- 前端静态壳与 Service Worker 缓存边界。

**攻击者模型**

| 攻击者 | 能做什么 | 主要防线 |
| --- | --- | --- |
| 匿名互联网用户 | 访问登录、公开分享 `/s/{token}`、公开文件请求 `/r/{token}`、设备授权入口 | 能力令牌只存哈希、统一 404、密码解锁限流、Origin/CSRF 校验、公开响应 no-store |
| 同租户低权限用户 | 持有自己的会话/Token，尝试越权访问他人个人空间或未授权团队节点 | 服务端逐对象授权、跨用户统一 404、节点授权边界、搜索/活动按可见空间过滤 |
| 跨租户用户 | 持有另一租户的合法 Token，猜测/复用本租户 ID | 全表 tenant_id 约束 + 查询条件、统一 404 |
| 被篡改的客户端/脚本 | 伪造 `X-Forwarded-For`/`X-Real-IP`、超长凭据、恶意文件名/Content-Type、SQL/CSV 注入字符串 | 代理信任边界、输入校验、参数化查询、CSV 公式中和 |
| 平台管理员（误用或凭据泄露） | 配置 Webhook、导出审计、管理配额/应急模式 | 浏览器会话限制、Webhook 出站 SSRF 防护、审计留痕、最小权限部署 |
| 供应链/部署配置错误 | 暴露内部端口、关闭 Cookie Secure、放开 Webhook 内网 | 生产 Compose 默认不发布宿主端口、部署清单、显式 opt-in 环境变量 |

**信任边界**

- 浏览器 Cookie 仅用于同源 Web；API/CLI/WebDAV 使用 Bearer Token。
- 反向代理（生产 Nginx/Caddy）是转发头唯一可信来源；API 不直接暴露公网。
- Webhook 投递在 Worker 侧出站，默认禁止私网/回环/链路本地/保留地址与内网主机名。
- Service Worker 只缓存静态壳，绝不缓存 API、认证、分享、WebDAV、指标与健康检查响应。

## 2. 自动化安全测试矩阵

| 类别 | 覆盖的攻击/回归点 | 测试位置 |
| --- | --- | --- |
| 认证与会话 | 本地登录成功/失败、统一 `invalid_credentials`、超长密码拒绝、未知用户名等成本 Argon2、SQL 注入式用户名、Cookie `HttpOnly`/`SameSite=Lax`、会话列表与跨用户撤销 404、API Token 不能调用会话管理 | `tests/security_api.rs::auth_csrf_sessions_token_scopes_and_login_hardening`、`tests/auth_api.rs`、`tests/session_audit_api.rs`、`tests/identity.rs` |
| CSRF / Origin | 跨源 Cookie 请求 403、同源 `Origin`+`Host` 允许、设备授权批准跨源拒绝 | `tests/security_api.rs`、`tests/device_auth_api.rs` |
| Token 生命周期与 scope | 只读/只写 scope 最小权限、撤销/过期 Token 401、仅存哈希、设备码一次性兑换与 slow_down | `tests/security_api.rs`、`tests/auth_api.rs`、`tests/device_auth_api.rs` |
| OIDC | PKCE 校验、state/nonce 重放拒绝、错误 nonce/PKCE 拒绝、禁用自动建号 | `tests/oidc.rs` |
| 跨租户/跨用户授权 | 文件/文件夹元数据、重命名、删除、移动、下载、内容、版本、预览、上传、分享创建、同步快照、授权、搜索、活动全部统一 404/不泄露 | `tests/security_api.rs::cross_tenant_and_cross_user_object_access_is_denied`，既有 `spaces_api.rs`、`shares_internal.rs`、`versions.rs`、`webdav.rs` |
| 公开分享 | 密码错误/未解锁 401、解锁 Cookie 属性、次数/固定版本、撤销后 404、越权 `entry` 隐藏 | `tests/security_api.rs`、`tests/m11_sharing.rs`、`tests/share_links.rs` |
| 归档路径穿越 | `../`、编码 `%2e%2e%2f`、`..%5C`、绝对路径、混合 `entry`+`path`、越界节点；ZIP 条目名清洗 | `tests/security_api.rs::share_archive_traversal_names_and_password_rate_limits`、`tests/share_links.rs` |
| 文件名/响应头注入 | `/`、`\`、`.`/`..`、NUL、控制字符、首尾空白；Content-Type 中 CR/LF/非可打印 ASCII | `tests/security_api.rs`、`metadata.rs`/`upload.rs` 校验 |
| 限流与代理信任 | 直接公网对端伪造 `X-Forwarded-For` 无效；受信代理使用覆盖的 `X-Real-IP`/最右 `X-Forwarded-For`；不同真实客户端独立桶；分享解锁暴力尝试 429 + `Retry-After` | `tests/security_api.rs::rate_limit_ignores_spoofed_forwarding_headers`、`tests/security_api.rs::share_archive...`、`tests/ops_metrics.rs` |
| 审计导出与注入 | 仅平台管理员、排除 Webhook 内部事件、非法 format 400、过滤条件参数化、CSV 公式注入中和、`audit.exported` 留痕 | `tests/security_api.rs::audit_csv_export_neutralizes_formula_injection`、`tests/session_audit_api.rs` |
| Webhook SSRF | 回环、私网、CGNAT、链路本地/云元数据、IPv6 回环、内网主机名、URL 凭据、非 http(s) scheme；历史记录投递时再次阻断并标 dead；非管理员 403；HMAC 签名 | `tests/security_api.rs::webhook_ssrf_guard_blocks_private_targets`、`tests/m10_features.rs` |
| WebDAV | Cookie 拒绝、Basic/Bearer 认证、viewer 写拒绝、跨用户/跨空间隔离、锁令牌、过期锁、scope 与限流、编码路径穿越拒绝 | `crates/cloudfile-dav/tests/webdav.rs`、`crates/cloudfile-dav/src/path.rs` 单元测试 |
| 上传/预览边界 | 会话归属、分片校验、预签名、配额、未知/伪造类型、图片解码限制与预览字段 | `tests/upload.rs`、`tests/preview.rs`、`crates/cloudfile-preview/tests/preview_worker.rs` |
| PWA 静态壳 | manifest 图标/启动项、Service Worker 不缓存 API/认证/WebDAV/指标/健康检查、仅生产注册、缓存名固定 | `web/src/pwa.test.ts` |
| 迁移与升级安全 | 已发布迁移摘要不可变、连续编号、v0.5.2 种子升级到最新数据保留、新旧 schema 一致、迁移幂等、并发迁移锁 | `scripts/check-migrations.sh`、`tests/migration_safety.rs`、`tests/fixtures/v052_seed.sql` |
| 配置与密钥安全 | 已声明变量非法启动失败、未知变量 warning/`--strict`、OIDC/TOTP/Redis 跨字段校验、secret Debug/错误/JSON 脱敏、运行时无直接环境变量读取、配置文档/示例生成漂移检查 | `crates/cloudfile/src/config/` 单测、`tests/config_cli.rs`、`tests/totp_config.rs`、CI 生成 diff、`scripts/smoke-current-compose.sh` |
| 数据不变量 | 只读 `cloudfile db check` 检出孤儿分享/授权/DAV 锁、当前版本/blob 异常、配额漂移、过期上传、任务 lease、同步 seq、Webhook 状态、MFA challenge；error 阻断、warning 不阻断 | `tests/integrity_check.rs`、`scripts/smoke-current-compose.sh`、`scripts/test-backup-restore.sh` |
| 备份与恢复演练 | 生产 Compose 备份生成 custom dump + SHA256 + manifest；清空 PostgreSQL 卷后校验恢复，验证登录、API Token、文件内容、公开分享与 `db check` | `scripts/backup-prod.sh`、`scripts/restore-prod.sh`、`scripts/test-backup-restore.sh`、CI |
| 供应链与镜像 | `cargo deny` advisory/许可证/来源/重复版本策略；当前源码 `cloudfile`/`cloudfile-web` 镜像 HIGH/CRITICAL 可修复漏洞阻断，报告 artifact 留存 | `deny.toml`、CI `Supply chain gates`/`Current-source Compose + overlays`、[供应链门禁](supply-chain.md) |
| 生产边界 | Compose 基础模板不发布宿主端口；Nginx 安全响应头、`/metrics` 404、SSE 无响应缓冲、下载/分享与 DAV 有界内存缓冲、`/dav` 独立反代；边缘默认关闭、显式受信代理、429 透传；当前源码栈与外部 DB/S3/Redis overlay 真实启动 | `docker/prod/nginx.conf.template`、`docker/prod/test-edge-*.sh`、`scripts/smoke-current-compose.sh`、`deploy/compose/`、CI |

## 3. 本轮发现并修复的问题

| # | 级别 | 问题 | 修复 | 回归测试 |
| --- | --- | --- | --- | --- |
| 1 | 高 | Webhook URL 仅校验 http(s)，平台管理员可指向回环/私网/云元数据或内网服务（SSRF），且 `file://`/`gopher://` 等未显式拒绝 | `webhook::validate_url` 仅允许 http/https、拒绝 URL 内嵌凭据、拒绝内网主机名并解析域名后检查 IP 分类；创建与投递时双重校验；投递被阻断时标记 `dead`；新增 `WorkerConfig.webhook_allow_private_networks` 与 `AppState` 开关，默认读取 `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS=false`，测试/本地显式开启 | `security_api::webhook_ssrf_guard_blocks_private_targets`、`m10_features` 显式 allow |
| 2 | 高 | 限流客户端键：生产 API 位于反向代理后，直接使用对端 IP 会把所有用户计入同一桶；无对端信息/某些入口时取 `X-Forwarded-For` 首项可被客户端伪造绕过；`X-Real-IP` 亦未校验 IP 格式 | `middleware::client_key`：仅当对端为回环/私网代理时信任转发头；优先代理覆盖的 `X-Real-IP`，否则只取 `X-Forwarded-For` 最右一跳；公网直连对端忽略转发头；无 ConnectInfo 的进程内测试兼容最右值 | `security_api::rate_limit_ignores_spoofed_forwarding_headers`、`ops_metrics` |
| 3 | 中 | 审计 CSV 导出未中和电子表格公式：OIDC/管理员显示名以 `=`、`+`、`-`、`@` 等开头时可能触发公式注入 | `csv_escape` 对公式起始字符前置 `'`，再按 RFC 4180 引号/换行转义 | `security_api::audit_csv_export_neutralizes_formula_injection` |
| 4 | 中 | 文件/文件夹名允许反斜杠；Windows 解压器可能把归档条目中的 `\` 当路径分隔符，存在落后数据触发 zip-slip 的风险 | `validate_name` 拒绝 `\`；公开分享归档 `archive_path` 对历史行同样把 `\` 清洗为 `_` | `security_api::share_archive_traversal_names_and_password_rate_limits` |
| 5 | 中 | 上传 `contentType` 仅长度校验，允许 CR/LF/控制字符，下载时会构造非法响应头或造成 500/响应头注入风险 | 限制为 1–255 个可打印 ASCII 字符 | `security_api`（CRLF Content-Type 400） |
| 6 | 低-中 | 本地管理员登录对不存在用户立即返回，存在用户需 Argon2 校验，存在用户名枚举时间差；超长密码/用户名可放大哈希成本；禁用/非管理员账号因短路跳过密码校验产生时间差 | 未知用户执行一次等价 Argon2 计算；始终校验密码哈希后再判断账号状态；用户名上限 128、密码上限 1024 字节，统一返回 `invalid_credentials` | `security_api::auth_csrf_sessions_token_scopes_and_login_hardening` |

## 4. 残余风险与生产要求

- **Webhook 出站**：默认禁止私网；`CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS=true` 仅限本地开发/受信内网接收器，生产不得开启。投递校验与实际连接之间仍有 DNS 重绑定 TOCTOU 理论窗口，生产应配合 Worker 出站防火墙/域名允许列表；本轮未引入 IP 固定连接器。
- **限流**：`v0.4.0` 为单 API 进程内存桶；`v0.5.1` 起 M18 Redis 共享限流已发布（两实例共享、断连回退/重连、启动守卫与转发头安全回归）。`v0.5.2` 起 M19 Nginx 边缘分类限速已发布但默认关闭：仅信任显式 `CLOUDFILE_EDGE_TRUSTED_PROXIES`（默认空，Caddy overlay 默认只信任独立子网），直接连接伪造 XFF 无效，受信代理下按最右非受信跳获取真实 IP；边缘 429 统一 JSON + `Retry-After` 且 API 自身 429 原样透传；容器回归覆盖分类隔离、429、上传/下载/SSE/WebDAV 大文件/公开分享与连接/带宽限制。API 不直接暴露公网，且反向代理必须覆盖 `X-Real-IP`/规范追加 `X-Forwarded-For`。
- **登录防暴力与 MFA**：`v0.4.0` 只有按 IP 分类限流，没有 MFA。`v0.5.1` 起 M20 TOTP 已发布：challenge/验证码/恢复码事务化一次性消费，防并发重放；每 challenge 5 次失败后 429 + `Retry-After`；pending secret 5 分钟过期；128-bit 恢复码仅存哈希；缺失/错误密钥启动失败。管理员均应使用强密码、HTTPS、`CLOUDFILE_COOKIE_SECURE=true` 与最小化管理员数量。状态见 [STATUS.md](STATUS.md)。
- **CSRF**：依赖 `Origin` 与 `Host`/`CLOUDFILE_WEB_BASE_URL` 比对、Cookie `SameSite=Lax` 与 HttpOnly；生产 `CLOUDFILE_WEB_BASE_URL` 必须与真实站点完全一致。跨站顶级导航未设独立 CSRF token；写接口均为 JSON/非简单请求并受 Origin 校验。
- **公开响应与下载**：分享/文件解锁响应设置 `private, no-store`；下载使用 `attachment` 与安全 `Content-Disposition` 编码；预览仅服务端生成图片并带 `nosniff`。不要在反向代理层移除这些头或放宽缓存。
- **PWA**：Service Worker 仅缓存静态壳；新增缓存逻辑必须同步更新 `web/src/pwa.test.ts`，不得缓存 `/api/`、`/dav/`、`/s/`（导航网络优先）、`/r/`、`/login`、`/device`、指标与健康检查。
- **未纳入自动化的项目**：Playwright 浏览器 E2E（已决定暂缓）、外部 DAST/模糊测试、SBOM/cosign 签名、GitHub Dependency Review、ClamAV 内容扫描与端到端加密；`cargo deny` 与当前源码镜像漏洞扫描已在 F0/v0.5.9 进入 CI，策略见 [供应链门禁](supply-chain.md)。`v0.5.2` 的 M18 Redis 限流、M19 边缘限速/429 透传/SSE/WebDAV/分享、当前源码栈与外部 overlay、M20 TOTP 重放/限流/越权/部署启动，以及 F0 迁移升级/不变量/备份恢复均有自动化回归。配置严格校验、secret 脱敏与生成文档漂移已在 F1/v0.5.13 进入 CI；F2/v0.6.0 新增 SQL 注入式升级/同名/孤儿预检、kind/folder FK 约束、回收站清理/文件请求撤销、`/api/v1` 破坏性路由/DTO、sync v2 与旧游标 410、Web/CLI/OpenAPI 回归；建议后续补外部渗透测试、SBOM/cosign 与运行时镜像扫描。
- **兼容性提示**：Content-Type 限制为可打印 ASCII 后，含控制字符或非 ASCII 的自定义 MIME 值会返回 400；如未来确需 RFC 2231 扩展参数，应引入结构化解析后再放开。

## 5. 运行方式

```bash
# 安全回归套件（容器内）
sudo docker compose run --rm rust cargo test -p cloudfile --test security_api

# 全量质量门禁（CI 等价）
make rust-fmt rust-lint rust-test contract-check web-typecheck web-test web-build

# 定向配套套件
sudo docker compose run --rm rust cargo test -p cloudfile-dav
sudo docker compose run --rm web pnpm test
```

本地验证结果：`security_api` 6 个集成测试、`auth_api` 4 个、`m10_features` 2 个全部通过；`cargo test -p cloudfile-dav` 5 个测试通过（含新增路径穿越单元测试与 WebDAV 集成套件）；`cargo clippy --workspace --all-targets -- -D warnings` 与 OpenAPI 契约 diff 通过；Web `pnpm typecheck`/`pnpm test`（56 passed，含 3 个 PWA 安全断言）/`pnpm build` 通过。提交 `658e7a2` 已通过 GitHub Actions 全量 CI（[run 52044337992](https://github.com/1910965005/cloudfile/actions/runs/52044337992)），两个 job 全部成功。

## 6. 相关文档

- [API 契约与接口规范](api-contract.md)
- [管理员手册（Wiki）](wiki/Admin-Guide.md)
- [安全测试指南（Wiki）](wiki/Security-Testing.md)
- [部署指南](deployment.md)
- [运维手册](operations.md)
- [设计与工程标准](design-standards.md)
