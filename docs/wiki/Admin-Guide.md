# 管理员手册

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


本手册面向平台管理员（`isPlatformAdmin`）与空间所有者/管理员。管理员功能通过 Web 管理后台或受保护的 API 提供。

> 当前生产基线为 `v0.10.1`（P0-1 上传控制面/数据面分离与安全/一致性修复，迁移 `0028`；见 [P0-1 验收](../p0-1-acceptance.md)）。历史 `v0.10.0` 方向 1 基础批次（共享 Rust 内核、CLI 拆分与同步 v2、Web PlatformProvider；见 [v0.10.0 验收](../v0.10-acceptance.md)）、F2 统一 node 模型（`0018`–`0020`）、F3 标签/收藏/评论/统一搜索、F4 Web 设计系统、v0.9.0 公开链接/API Token/个人资料/配额均已发布；M21 组织/角色管理后台未实现/冻结，不在发布声明中。详见 [当前状态](../STATUS.md)、[配置参考](../configuration.md) 与 [F1 验收](../f1-acceptance.md)。

## 1. 访问条件与入口

- 平台管理员：`app_user.is_platform_admin = true`。本地管理员 bootstrap 默认是平台管理员；OIDC 用户需在数据库中配置或通过既有管理员流程提升（当前无专门 UI）。
- 普通用户访问 `/admin/*` 会看到“需要平台管理员权限”拒绝页，且侧边栏不显示“管理后台”入口。
- 管理后台入口：
  - 运维总览：`/admin/overview`
  - 配额管理：`/admin/quota`
  - 账号安全：`/admin/security`（v0.5.1）
  - 应急模式：`/admin/emergency`
- 管理后台 API 需要平台管理员身份；配额接口可用 Cookie 会话或平台管理员 API Token，应急模式接口要求浏览器会话 Cookie（不支持 API Token）。

## 2. 运维总览（`/admin/overview`）

使用 `GET /api/v1/admin/ops/summary`，每 15 秒自动刷新，也可手动点击“刷新”：

- 任务状态计数：`available`（待处理）、`leased`（处理中）、`completed`（已完成）、`dead`（死信）、`cancelled`（已取消）。
- 活跃上传会话数：状态为 `created/uploading/verifying` 的会话数。
- 过期未清理上传会话数：已到期或空闲超时但尚未清理的会话数。
- 死信任务列表（最近 10 条）：类型 `kind`、队列 `queue`、尝试次数/最大次数、最后错误、完成时间。
- 摘要生成时间。

**处置死信任务**：

1. 确认错误原因（源对象损坏、存储不可达、payload 非法、代码缺陷等）。
2. 修复根因（例如修复 RustFS 连通性/权限、清理异常数据）。
3. 通过数据库/管理工具重试或重新入队；当前尚无 Web 任务重放界面/API（规划中）。
4. 观察 `cloudfile_tasks{status="dead"}` 指标归零。

## 3. 空间配额管理（`/admin/quota`）

- 页面搜索/列出空间及配额用量（来源：`GET /api/v1/admin/spaces?q=&limit=&offset=`，返回名称、类型、配额、已用、预留、更新时间）。
- 调整配额：
  1. 点击目标空间的“调整”；
  2. 输入“新配额（字节）”（非负安全整数，页面显示约合大小与风险提示）；
  3. 点击“保存配额”，成功后 Toast 提示并刷新列表。
- 规则与语义：
  - 配额必须为非负整数；负数/非法返回 400。
  - 若空间尚无配额台账行，列表/查询会按当前文件与上传会话用量和部署默认配额（`CLOUDFILE_DEFAULT_SPACE_QUOTA_BYTES`，默认约 100 GiB）惰性初始化。
  - 调低配额不会中断已在途上传的配额结算（已预占额度），但会阻止后续新上传/复制预占；可能导致 `usedBytes > quotaBytes`，由上传校验阻止继续增长。
  - 每次修改写审计 `quota.updated`（操作者、空间、前后配额、当前用量/预留）并递增 `cloudfile_quota_updates_total`。
- 配额对账：生命周期 Worker 定期重算实际用量与预留（源：未删除文件 + 回收站保留中文件 + 活跃上传会话），修复漂移并写 `quota.reconciled` 审计/告警日志。
- API 示例：

```bash
# 查询空间列表（管理员 token）
curl -H "Authorization: Bearer $ADMIN_TOKEN" \
  "$API/api/v1/admin/spaces?q=team&limit=50"

# 查询单个空间配额
curl -H "Authorization: Bearer $ADMIN_TOKEN" \
  "$API/api/v1/admin/spaces/$SPACE_ID/quota"

# 调整配额（示例：20 GiB）
curl -X PUT -H "Authorization: Bearer $ADMIN_TOKEN" -H "Content-Type: application/json" \
  -d '{"quotaBytes":21474836480}' \
  "$API/api/v1/admin/spaces/$SPACE_ID/quota"
```

## 4. 应急模式（`/admin/emergency`）

用途：当外部 OIDC/IdP 不可用等受控运维场景下，短期启用本地应急管理员访问窗口。

- 查看状态：`GET /api/v1/admin/emergency-mode`，返回 `{ active, mode }`；激活时显示原因、激活时间、过期时间、激活用户 ID。
- 激活：
  1. 填写“激活原因”（必填）与“有效期（分钟，5-1440）”；默认 60 分钟；
  2. 点击“激活应急模式”，在确认对话框核对原因与时长后点击“确认激活”；
  3. 成功后状态变为已激活，Toast 提示并刷新全局认证配置。
- 解除：
  1. 点击“解除应急模式”，确认后点击“确认解除”；
  2. 解除会撤销关联应急会话并恢复常规登录方式。
- 审计与规则：
  - 仅平台管理员且需浏览器会话 Cookie；API Token 调用会失败。
  - 操作写审计（激活/解除）；禁止同时存在多个开启的应急模式窗口（数据库唯一约束）。
  - 应急模式激活期间登录页显示应急模式提示；到期自动失效。
- 安全建议：仅在真正需要时使用最小足够时长；事后在审计中核查原因与操作者；排查 IdP 根因后及时解除。

## 5. 空间角色与授权管理

Web 已提供授权与成员管理入口（后端仍为唯一权限边界）：

- 共享总览 `/shares`：`outgoing` tab 可调整/撤销节点授权；文件详情/分享对话框的“内部共享”区可添加/调整/移除节点授权；“团队空间成员”区可选择可管理的团队空间，通过用户查找添加/调整/移除成员（至少保留一个所有者）。
- 最小目录查找 API：`GET /api/v1/directory/users?q=`、`GET /api/v1/directory/teams?q=`；空间成员列表 `GET /api/v1/spaces/{space_id}/members`。
- API 管理入口：
  - 团队：`POST /api/v1/teams`、`PUT/DELETE /api/v1/teams/{team_id}/members/{user_id}`、`POST /api/v1/teams/{team_id}/spaces`
  - 空间成员：`GET /api/v1/spaces/{space_id}/members`、`PUT/DELETE /api/v1/spaces/{space_id}/members/{user_id}`
  - 节点授权：`GET /api/v1/nodes/{node_id}/grants`、`PUT/DELETE /api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}`，权限为 `viewer/editor/admin`
- 角色边界：
  - 个人空间不支持成员角色（使用节点授权）；
  - 空间/团队必须保留至少一个所有者；
  - 仅 owner 可调整 owner 角色；
  - 授权/成员变化会通过同步通道发送 `access_changed` 提示，客户端刷新空间列表。

## 6. 审计与日志

- 审计表：`audit_log`（`tenant_id`、`actor_user_id`、`action`、`target_type/id`、`metadata`、`created_at`）。
- 已覆盖的重要动作包括：文件/文件夹重命名/移动/复制/移入回收站/恢复/永久删除、预览生成/pack 封口、配额调整/对账、应急模式、API Token 创建/撤销、分享链接创建/撤销/公开访问/下载/密码错误/次数耗尽、文件请求提交、版本恢复/删除/清理、异步复制/回收站批量任务、授权/成员变更、Webhook 投递等。
- 查询示例：

```bash
sudo docker compose exec -T postgres psql -U cloudfile -d cloudfile -c \
  "SELECT created_at, action, actor_user_id, target_type, target_id, metadata
   FROM audit_log ORDER BY created_at DESC LIMIT 30;"
```

- 普通用户可通过 `/api/v1/activity` 与 Web `/activity` 查看按可访问空间过滤的审计时间线；平台管理员可通过数据库/日志采集或 Webhook 订阅审计事件。
- 审计导出：平台管理员可调用 `GET /api/v1/admin/audit/export?format=json|csv&from=&to=&action=&limit=`，或在 Web 活动页使用“导出 CSV / 导出 JSON”；导出当前租户审计（不含 `webhook.created`/`webhook.deleted`），请求本身记录 `audit.exported`。CSV 按 RFC 4180 转义并对公式起始字符前置 `'`（防 CSV 公式注入），默认导出 1000 条、最多 20000 条。

## 7. 管理后台当前边界

以下模块在路线图中但当前**未提供**（不会在 UI 显示假按钮/假数据）：

- 任务全量列表/死信重放管理 API 与页面
- 上传会话明细管理页
- 用户/团队/空间管理 Web UI
- 审计日志高级检索页（当前活动页 + JSON/CSV 导出已提供）
- 配额/用量历史趋势图表（当前用 `/metrics` + 外部监控）
- API Token 管理 UI 中管理员查看他人 Token（当前仅本人管理自己的 Token）
- 计费/套餐/账单管理

## 7.1 已实现的管理能力

- **版本策略**：全局默认保留最近 10 个/90 天，超量/超期由 Worker 清理；被活跃公开分享固定的版本会跳过删除/清理；空间级策略覆盖/版本标签仍为后续项。
- **WebDAV 管理**：独立 `cloudfile-dav` 服务，反代 `/dav/` 并关闭缓冲，API 通过 `CLOUDFILE_DAV_ENABLED` + `CLOUDFILE_DAV_INTERNAL_URL` 探测真实就绪状态；复用 API Token 与空间角色、配额、版本、回收站，`dav_lock` 持久化锁并在 Worker sweep 清理过期锁；`CLOUDFILE_DAV_RATE_LIMIT_PER_MINUTE`、`CLOUDFILE_DAV_MAX_UPLOAD_BYTES` 等可调。
- **共享安全**：公开分享支持密码解锁（Argon2id + 30 分钟访问会话）、最大访问/下载次数、固定版本、访问/下载计数与最近访问、manifest/aria2；管理页 `/shares?tab=public` 可查看计数并撤销；水印/二维码与访问分析图表后续。
- **异步任务/队列**：`cleanup`（`worker`）、`copy`（`worker-copy`）、`scan`（`worker-scan`，Webhook 投递）、`preview`（`preview-worker`）；平台管理员在 `/admin/overview` 查看摘要与死信，`/metrics` 观察队列/复制/回收站指标；任务重放 UI 仍为后续项。
- **v0.4 首批（D1/D2/B）**：活跃会话管理 API/设置页 UI；审计 JSON/CSV 导出与 `audit.exported` 审计；搜索启用 `pg_trgm` 索引（迁移 `0015_search_trgm.sql`）。
- **TOTP 管理员重置（M20，v0.5.1）**：平台管理员在 `/admin/security` 搜索本租户活跃用户，填写 1–500 字符原因并确认后调用 `POST /api/v1/admin/users/{user_id}/totp/reset`；清除用户 TOTP、恢复码和未完成登录挑战，写 `user.totp_reset` 审计。跨租户/无权用户统一 404；服务器 break-glass 仅用于唯一管理员事故恢复，`source=break_glass` 且不伪造用户 actor。
- **待后续**：文件请求管理 UI、Webhook 管理 UI 与审计日志检索/导出 UI 已进入 [v0.12 大 A+B 规划](../v0.12-preview-web-closure-plan.md)（AB-0 文档先行，**尚未上线**）；文件请求可选审核、邮件/IM/站内通知渠道、搜索全文与任务重放仍为后续项。

## 8. 管理操作检查清单

- [ ] 生产默认管理员密码/存储密钥已更换，bootstrap 密码变量按需移除
- [ ] 平台管理员账号最小化，仅必要人员拥有
- [ ] 定期查看死信任务、过期上传会话与配额漂移
- [ ] 回收站保留期（`CLOUDFILE_TRASH_RETENTION_DAYS`）符合数据保留政策
- [ ] 应急模式使用有记录、时长最小化、事后解除并复核审计
- [ ] 定期检查 `/metrics` 告警与备份恢复演练结果
- [ ] 升级前运行 `scripts/check-migrations.sh`、`cloudfile config check --role api --json` 并备份，升级后运行 `cloudfile db check`；确认备份包含可恢复校验（SHA256/manifest），对象存储与 TOTP 密钥独立备份


### WebDAV、Webhook、共享安全与异步任务管理（首期）
- 公开分享安全：密码只存 Argon2id 哈希；访问会话只存哈希并 30 分钟过期，随链接撤销/密码更新失效；访问/下载次数原子校验，耗尽与失效统一 404；固定版本在版本删除/自动清理中受保护；相关操作写 `share_link.*` 审计并受分类限流。
- 平台管理员可通过 API 管理租户 Webhook：`POST /api/v1/webhooks`（返回一次性签名 secret）、`GET /api/v1/webhooks`、`DELETE /api/v1/webhooks/{id}`、`GET /api/v1/webhooks/{id}/deliveries`；事件匹配支持 `*`、精确 action 或 `file.*` 类别前缀，投递使用 HMAC-SHA256 签名（`X-Cloudfile-Signature`）并由 `worker-scan` 消费 `scan` 队列重试至多 5 次。安全：默认禁止 Webhook 指向回环/私网/链路本地/云元数据等地址（创建与投递双重校验）；仅开发或受信内网可通过 `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS=true` 显式放开，生产必须保持 `false`。
- `worker-copy` 消费 `copy` 队列（文件夹异步复制）；主 `worker` 消费 `cleanup` 队列（上传/文件清理、回收站单条与批量 purge/restore、版本清理、sweep 调度）；`preview-worker` 消费 `preview` 队列。
- 文件请求 Token 仅存哈希，可随时通过 `DELETE /api/v1/file-requests/{id}` 撤销；公开上传复用标准上传会话与空间配额，默认单文件上限 100 MiB（`CLOUDFILE_FILE_REQUEST_MAX_FILE_BYTES`）。
