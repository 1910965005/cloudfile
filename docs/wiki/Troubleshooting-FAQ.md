# 故障排查与 FAQ

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


## 1. 本地开发环境

### Q1：`docker compose` 拉取镜像失败 / `web` 服务无法构建（401 等）
- 当前开发环境基础镜像已存在时优先使用已运行容器：Web 命令用 `sudo docker compose exec -T web-dev sh -c 'pnpm ...'`；Rust 命令用 `sudo docker compose exec -T api cargo ...`。
- 不要并行运行多个 Cargo 编译/测试，会争抢文件锁并显著变慢。
- 如必须重建服务，先确认 `sudo docker compose ps` 与 `sudo docker compose images`；网络恢复后再执行 `sudo docker compose build`。

### Q2：Web 打不开或 API 请求失败
```bash
sudo docker compose ps
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/readyz
sudo docker compose logs --tail=100 api web-dev
```
- 若 `/readyz` 报 database/storage 不可用，检查 `postgres`/`rustfs` 容器健康与凭据。
- Web 开发服务代理 `/api`、`/healthz`、`/readyz`、`/metrics` 到 `api`；直接访问 `/metrics` 若返回 HTML 说明请求未命中代理（确认使用当前 Vite 配置）。

### Q3：Rust 测试/编译很慢或卡住
- 低资源环境正常现象；全量 `cargo test --workspace --all-targets` 可能需要较长时间。
- 先运行定向测试：`cargo test -p cloudfile --test trash` 等；不要同时启动多个 `cargo`。
- 测试依赖 PostgreSQL/RustFS；需在 `api` 容器（具备 `DATABASE_URL`/S3 环境变量）内运行 SQLx 测试。全量测试请覆盖 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000`，否则 `download` 测试用 curl 访问容器内 `127.0.0.1:9000` 会失败（`api` 服务默认把它指向宿主机端口给浏览器用）：`sudo docker compose exec -T -e CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000 api cargo test --workspace --all-targets`。

### Q4：数据库迁移/测试失败
- 确认迁移序号递增且未修改历史迁移；SQLx 测试创建临时数据库，旧开发数据库会由 `cargo run`/API 启动时迁移。
- SQLx 0.9 禁止动态 SQL 字符串（必须静态字面量）；改用静态 SQL + bind。
- 分享密码/访问会话问题检查 `share_link.password_hash` 是否为空、`share_access_session` 是否过期/被撤销；重置链接密码或撤销链接会清除已有会话。
- 需要重置开发数据（会清空全部数据卷，谨慎）：`make clean` 后 `make up`/`make api`。

## 2. 登录与认证

### Q5：本地管理员登录失败
- 开发默认密码：`cloudfile-dev-admin-password`（Compose 环境变量 `CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD`）；bootstrap 只在创建本地管理员时生效，已有账号不会覆盖密码。
- 查看 API 日志中的登录失败告警；确认没有触发认证限流（默认 60 次/分钟/客户端，超限 `429`）。
- 忘记本地管理员密码的应急处理属于运维敏感操作，请在生产通过受控流程重置/审计；开发可 `make clean` 重建。

### Q6：OIDC 登录失败/回调错误
- 检查 `CLOUDFILE_OIDC_ISSUER`、`CLOUDFILE_OIDC_CLIENT_ID/SECRET`、`CLOUDFILE_OIDC_REDIRECT_URI` 与 IdP 中登记的回调完全一致（生产 HTTPS 域名）。
- 容器内访问 IdP 用 `CLOUDFILE_OIDC_INTERNAL_BASE`（如 Dex 容器名 `http://dex:5556/dex`），公网 Issuer 需浏览器可达。
- 检查容器到 IdP 网络与时间同步；API 日志有 OIDC provider request failed / invalid token 等错误。
- IdP 完全不可用时，可由平台管理员在 `/admin/emergency` 激活有界应急模式（见管理员手册）。

### Q7：API Token 调用返回 401/403
- 401：Token 错误/已撤销/过期，或请求未带 `Authorization: Bearer`。
- 403 `insufficient_scope`：Token 缺少所需 scope（如写入需 `spaces:write`，读取需 `spaces:read`）。
- 管理后台应急模式/API Token 管理要求浏览器会话 Cookie，API Token 不能调用。
- 令牌明文只在创建时显示一次；遗失请撤销重建。

## 3. 文件、上传、下载、预览

### Q8：上传按钮灰色/无法上传
- 当前空间角色是 viewer（只读），或不在文件页；只有 editor/admin/owner 可写。
- 确认没有因 `CLOUDFILE_RATE_LIMIT_UPLOAD_PER_MINUTE` 被限流（返回 429 带 `Retry-After`）。

### Q9：上传大文件失败/413/502/超时
- 生产检查反向代理与 Web Nginx：`client_max_body_size 0`、关闭 `proxy_request_buffering`/`proxy_buffering`、足够长的 `proxy_read_timeout`/`proxy_send_timeout`。
- 检查空间配额是否足够（409 `quota_exceeded`）、对象存储连通、直传模式 B 的 `CLOUDFILE_S3_PUBLIC_ENDPOINT` 与 CORS 是否正确。
- 上传会话过期/空闲超时会被清理并释放配额；分片上传可通过 `ListParts` 续传。

### Q10：下载失败/断线
- 代理下载经 `/api/v1/files/{id}/content` 流式传输；检查代理缓冲/超时/客户端网络。
- 直连模式预签名 URL 有有效期且需浏览器可达对象存储 endpoint。
- 对象缺失/未提交状态返回 404；检查 Worker 是否误清理（引用计数/删除逻辑）与对象存储生命周期策略。

### Q11：图片缩略图一直转圈或预览失败
- 检查 `preview-worker` 容器/日志；输入需为 JPEG/PNG/WebP/GIF 且 <= 32 MiB、<= 64MP（当前预览仅静态图片）。
- 查看 API：`GET /api/v1/files/{file_id}/preview/sm/status` 返回状态/error；`failed/stale` 可带 `?retry=true` 重试。
- 预览 Worker 未运行或租约/任务积压时显示 `pending/generating`；修复后重试/重启 Worker。
- pack 读取失败检查 `preview_pack`/pack 对象与对象存储 Range 支持。

### Q12：文件夹/文件移动、恢复、复制失败
- 移动仅支持同空间；禁止移动文件夹到自身/子目录；目标同名返回冲突。
- 回收站恢复：若原父文件夹仍在回收站或已永久删除，先恢复父文件夹；目标位置有同名活跃项目会冲突。
- 复制：目标配额不足返回 409 `quota_exceeded`；同名冲突 409；源权限/目标编辑权限不足返回 403/404。
- 文件夹复制为异步 job：目标冲突默认 409（可选用 `rename` 自动重命名），配额不足 409 `quota_exceeded`，取消/失败会清理 staging 根与配额；`worker-copy` 未运行会一直 `pending`。
- 回收站永久删除含上传文件的文件夹曾因 `upload_session_parent_same_space` 外键返回 500，已在清理前终止/解绑相关上传会话并释放预留配额；确认 API/Worker 已更新到包含该修复的版本。

## 4. 回收站、分享链接

### Q13：删除后文件还在/配额没释放
- 删除现在是“移入回收站”：保留期内文件仍计入配额，可在 `/trash` 恢复或永久删除；永久删除后才释放配额并排队清理 blob/预览。
- 超过 `CLOUDFILE_TRASH_RETENTION_DAYS` 后 Worker sweep 会自动永久清理；若 Worker 未运行会延迟。
- 历史旧逻辑删除的行（无 `trash_batch`）不计入配额对账统计；数据库升级前请备份。

### Q14：公开分享页面打不开/链接立即 404
- 检查链接是否被撤销或过期（`expires_at`）；分享所属文件/文件夹是否已移入回收站/永久删除；父文件夹是否被删除。
- 确认分享 token 完整（`/s/cfsh_...` 或 API `/api/v1/public/shares/{token}`）；公开 API 路径不能被反向代理误路由到 SPA。
- 设置了密码时先解锁（访问会话 30 分钟）；`401 invalid_share_password` 为密码错误；达到最大访问/下载次数、过期、撤销后统一返回 404。
- 固定文件版本分享无法删除该版本（409）属预期；先撤销/解除固定。文件/文件夹永久删除后固定引用自动清空且分享失效。
- 公开下载/解锁走分类限流，超限返回 429；查看 API/代理日志与 `x-request-id`。
- 公开页面带 HTML 展示时 `?download=1` 应 302 到 `/s/{token}/download`；若直返 JSON/404 检查反代是否将 `/s/*/download` 落到 SPA。
- 分享链接明文/密码只显示/设置一次，丢失请撤销重建。

## 5. 管理后台与运维

### Q15：访问 `/admin/*` 显示需要平台管理员权限
- 当前用户不是平台管理员；平台管理员检查 `app_user.is_platform_admin = true`。侧边栏不显示管理后台入口属于正常权限控制。

### Q16：配额调整失败/页面没有空间列表
- 确认使用的是管理员范围 Token/Cookie；`GET /api/v1/admin/spaces` 支持 `q/limit/offset`，列表只显示当前分页结果（默认最多 100/页面）。
- 配额必须是 >=0 的安全整数（字节）；改小不会立即中断在途上传，但阻止后续新上传/复制。
- `v0.6.0` 使用 0001–0020 迁移（`0018`–`0020` 为 F2 统一 node 模型；破坏性升级需停机备份，旧 `v1` 同步游标返回 410 reset）；`v0.5.13` 使用 0001–0017；API 启动日志应显示“database migrations are up to date”；升级前可运行 `bash scripts/check-migrations.sh`、`cloudfile config check --role api --json` 与备份，升级后运行 `cloudfile db check`；配额使用率可超过 100%，页面按真实值显示。如果启动报配置错误，按错误中的变量名/范围修正，不要依赖旧版本静默回退。

### Q17：`/metrics` 经域名返回 404
- 设计如此：Web Nginx 对 `/metrics` 默认返回 404，仅内网抓取 API `http://api:8080/metrics`（或容器内 `curl http://127.0.0.1:8080/metrics`）。不要把指标端点裸露公网。

### Q18：死信任务/预览 failed 增长
- `/admin/overview` 或 `/api/v1/admin/ops/summary` 查看死信种类/错误；Worker 日志带 `task_id`。
- 常见原因：输入损坏/不支持格式/超限、存储暂时不可用、对象缺失、payload 非法；修复根因后重试/重放任务，观察指标。

## 6. 生产部署与升级

### Q19：生产深链刷新 404
- 确认使用生产 Web 镜像（Nginx SPA fallback），而不是仅托管静态文件的简单服务器；`/files/*`、`/settings`、`/admin/*` 需回退 `index.html`，但 `/api`、`/dav`、`/metrics` 不应回退。

### Q20：升级后页面仍是旧版本
- 生产 Web 镜像需重新构建并重启 `web` 服务；确认反向代理未缓存 `index.html`（Nginx 已设置 `Cache-Control: no-cache` 于 `/`，`/assets/` 长缓存带哈希）。
- 检查 API/Worker 镜像是否已更新（更新 `deploy/compose/.env` 的 `CLOUDFILE_VERSION` 后执行 `cd deploy/compose && docker compose -f compose.yaml -f compose.http.yaml --env-file .env pull && docker compose -f compose.yaml -f compose.http.yaml --env-file .env up -d`；HTTPS 使用 `compose.caddy.yaml`）。

### Q21：SSE 同步不推送、上传/下载流慢
- 检查外层反向代理是否关闭 `proxy_buffering`/`proxy_request_buffering`、超时 >300s、body 限制 0；Web 内置代理已配置，外部代理需同样配置。

### Q22：备份恢复后数据不一致
- 数据库与对象存储可能非同一时间点：元数据可能指向缺失对象或存在孤儿对象。先确认 dump 的 `.sha256` 校验通过并使用 `scripts/restore-prod.sh`（默认拒绝覆盖非空库，必要时 `--force`）；恢复后启动 API、运行 `cloudfile db check`，检查 `/readyz`、配额对账、缺失文件/预览清理；按 [备份恢复](../backup-restore.md) 与 [运维 Runbook](Operations-Runbook.md) 演练流程处理。

## 7. 已知限制（不是故障）

- 视频/PDF/Office 预览未实现；仅支持静态图片。
- Web 已支持批量选择/移入回收站/同空间移动与 PWA；尚无 TanStack Virtual、RHF/Zod、管理员任务重放/审计检索 UI、IndexedDB 续传持久化。文件版本/文件夹复制/回收站清空已实现首期。
- 公开分享仅只读，已支持密码/访问与下载次数/固定版本/统计/manifest；水印/二维码/访问分析图表未实现；跨租户内部共享未开放。
- 文件请求管理 UI/审核、Webhook 管理 UI、站内/邮件/IM 通知渠道未实现；搜索为 metadata `LIKE` 并已启用 `pg_trgm` 索引，全文/标签/收藏未实现。
- WebDAV 不支持 `PROPPATCH`/死属性、跨空间 MOVE/COPY、>5 GiB 分片 PUT；桌面客户端手工验收待补。
- `v0.5.1` 起 M18 Redis 共享限流与 M20 TOTP 安全中心已发布；`v0.5.2` 起 M19 Nginx 边缘分类限速已发布但默认关闭；`v0.5.9` 起 F0 迁移校验/`cloudfile db check`/备份恢复脚本/供应链门禁已发布；`v0.5.13` 起 F1 统一配置 schema/严格启动校验/生成配置文档已发布；`v0.6.0` 起 F2 统一 node 模型、API `kind`+`nodeId` 与 sync v2 已发布。开启边缘限速后若出现非预期 429，检查 `CLOUDFILE_EDGE_*` 阈值、受信代理配置与生成配置；边缘 429 为统一 JSON + `Retry-After`，API 自身 429 应保留原 body/`Retry-After`。状态见 [STATUS.md](../STATUS.md) 与 [配置参考](../configuration.md)。
- 无内置支付/计费/套餐；无 S3/SFTP/FTP/SMB/NFS 网关；桌面端/OpenAPI SDK 发布待后续。
- 复杂观测性（OTel/Grafana/告警模板）已取消；Playwright E2E 按决定暂缓。

## 8. 获取更多帮助

- 查看 API 日志/请求 ID、`/readyz`、`/metrics`、`/api/v1/admin/ops/summary`。
- 文档：[快速开始](Getting-Started.md)、[用户手册](User-Guide.md)、[管理员手册](Admin-Guide.md)、[部署指南](Deployment-Guide.md)、[运维 Runbook](Operations-Runbook.md)、[API 指南](API-Guide.md)。


## F3 常见问题

- **搜索为何搜不到文件内容？** 设计边界：只检索节点名称、可见空间/个人标签与评论正文，不做文件内容/OCR 全文检索，未来也无规划。
- **共享节点没有出现在搜索？** 确认权限为未过期的 `allow` 节点授权且未被祖先/节点级 `deny` 覆盖；可用 `GET /api/v1/nodes/{node_id}/permissions/effective` 查看有效角色与 grant 来源。
- **标签/收藏/评论为什么不触发同步？** 它们不进入公共 `sync_change`，客户端应通过独立 API、搜索或 `include=tags,favorite,commentCount` 刷新。
- **回收站/权限丢失后收藏或评论去哪了？** 收藏/标签/评论在回收站期间和失去访问权限后隐藏但保留；恢复节点或恢复权限后重新可见，purge 会级联删除。
- **评论编辑/删除权限？** 仅作者可编辑；作者可删除自己的评论；空间 admin/owner 或平台管理员可删除任意评论；删除硬删除并保留审计元数据。
