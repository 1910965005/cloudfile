# cloudfile 当前状态（唯一状态源）

| 项目 | 内容 |
| --- | --- |
| 更新日期 | 2027-01-02 |
| 代码基线 | `main`（`v0.12.1` 发布准备中，PR #96 / `1564b1a` 与 PR #97 / `ca3e4d6` 已合并，验收见 [v0.12.1 验收](v0.12.1-acceptance.md)；上一正式版本 `v0.12.0` tag 指向 `bd0b17e`，AB-0–AB-5 PR #88–#93 与 release PR #94 已合并，验收见 [v0.12.0 验收](v0.12.0-acceptance.md)；历史 `v0.11.4`、`v0.10.3`、`v0.10.1`、`v0.10.0` 见对应验收；验证证据见 [PROGRESS.md](../PROGRESS.md)） |
| 最新正式版本 | `v0.12.0`（上一已发布基线，Release run `53255970541` 成功，tag `bd0b17e`；`v0.12.1` 正在 `release/v0.12.1` 发布准备中；历史 `v0.11.4`、`v0.10.3`、`v0.10.2`、`v0.10.1`、`v0.10.0`、`v0.9.0`、`v0.8.1`、`v0.8.0`、`v0.7.0`、`v0.6.0`、`v0.5.13`、`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0`；未创建 `v0.5.0` tag） |
| 当前阶段 | `v0.12.1`（访问审计去重、预览/下载语义拆分、节点 UUID 搜索、全站体感统一与安卓溢出/导航修复，零新增迁移）**发布准备中**；A2 延后；M21-M23 保持冻结 |
| 发布验证 | `v0.12.0` tag 指向 `bd0b17e`（release PR #94，CI run `53254655967` 全绿）；Release workflow run `53255970541` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.12.0` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.12.0` 并验证 `/healthz` version 0.12.0、`/readyz` database/storage ok、Web 200、CLI `cloudfile-cli 0.12.0` 与 `db check` 19 项不变量 clean。`v0.11.4` tag 指向 `2f36a95`；Release workflow run `53144577097` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.11.4` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.11.4` 并验证 `/healthz` version 0.11.4、`/readyz` ok、Web 200、CLI 0.11.4、迁移版本 28 与 `db check` 19 项不变量 clean。`v0.10.3` tag 指向 `52021f9`；Release workflow run `53016782533` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.10.3` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.3` 并验证 `/healthz` version 0.10.3、`/readyz` ok、Web 200、CLI 0.10.3、迁移版本 28 与 `db check` 19 项不变量 clean。`v0.10.2` tag 指向 `f53cff7`；Release workflow run `53011779415` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.10.2` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.2` 并验证 `/healthz` version 0.10.2、`/readyz` ok、Web 200、CLI 0.10.2、迁移版本 28 与 `db check` 19 项不变量 clean。`v0.10.1` tag 指向 `227a6f0`；Release workflow run `52857119699`（attempt 1）成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.10.1` 正式镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.1` 并验证 `/healthz` version 0.10.1、`/readyz` database/storage ok、CLI 0.10.1、迁移版本 28 与 `db check` 19 项不变量 clean。历史 `v0.10.0` tag 指向 `9351047`；Release workflow run `52671017757`（attempt 1）成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.0` 并验证 `/healthz` version 0.10.0、`/readyz` database/storage ok、CLI 0.10.0 与 `sync pull --reset`。历史 `v0.9.0` Release workflow run `52550845328`（attempt 1）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）与单实例 HTTP/HTTPS Compose 冒烟全部通过；历史 `v0.8.1` Release workflow run `52520769959`（attempt 1）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）与单实例 HTTP/HTTPS Compose 冒烟全部通过；历史 `v0.8.0` Release workflow run `52493020672`（第 2 次尝试）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets：3 平台归档 + `SHA256SUMS`）与单实例 HTTP/HTTPS Compose 冒烟全部通过（首次 HTTPS 冒烟因 runner 宿主 443 端口占用失败，仅重跑失败 job 后通过）；历史 `v0.7.0` Release run `52467649714`、`v0.6.0` `52453346243`、`v0.5.13` `52414375948`、`v0.5.9` `52337521370`、`v0.5.2` `52298063064`、`v0.5.1` `52270783162` 均成功 |
| 说明 | 本页是项目唯一“当前状态”来源；其他文档只描述各自主题，不再重复维护最新提交、CI 结果或完成度 |

## 1. 版本与发布边界

- **可部署版本**：`v0.12.0`（当前生产基线；大 A+B 全格式在线预览 A1、安全 `inline`/公开 `Range`/只读审计 API、文件请求中心与二维码、`/admin/webhooks` 与 `/admin/audit`、`>100` 虚拟滚动与 IndexedDB 断点续传；零新增迁移，可从 `v0.11.4` 直接升级）；`v0.11.4`（Web 体验/回收站/公开资料增强，无新增迁移）；`v0.10.3`（CLI 路径语义/命令体验修复）；`v0.10.2`（Web 交互/共享/回收站增强，无新增迁移）；`v0.10.1`（P0-1 上传控制面/数据面分离与 CAS/lease、短事务最终提交、上传流超时/并发与 DB pool 防护、预览 pack claim/finalize、P0-2/P0-5/P0-6 修复；在 `v0.10.0` 上增量交付并新增迁移 `0028`）。`v0.10.0`、`v0.9.0`、`v0.8.1`、`v0.8.0`、`v0.7.0`、`v0.6.0`、`v0.5.13`、`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 保留为历史版本；未创建 `v0.5.0` tag。
- **升级要求（v0.10.1）**：新增增量迁移 `0028_upload_control_plane.sql`（上传状态/控制 token/lease 与预览 pack claim 字段，轻量 DDL/索引/约束、无数据回填；`0001`–`0027` 不可变，摘要已随 `v0.10.1` 发布写入 `scripts/released-migrations.sha256`）。可从 `v0.10.0` 升级；升级前停止旧栈并备份 PostgreSQL/对象存储/TOTP 密钥，升级后运行 `cloudfile db check` / `cloudfile config check` 与冒烟；回滚使用升级前备份 + `v0.10.0` 镜像，不支持新旧 schema 混跑。上传会话状态新增 `preparing`/`committing`，并发/状态错误码新增 `upload_in_progress`/`upload_state_conflict`/`request_timeout`；CLI/Web `upload-core` 已兼容。
- **历史升级要求（v0.10.0）**：无新增数据库迁移，迁移为 `0001`–`0027`、已发布迁移不可变；可从 `v0.9.0` 升级，回滚切回 `v0.9.0` 镜像即可。**CLI 破坏性变更**：`.cloudfile-sync.json` 由 v1 切换为干净 v2，不自动迁移，旧状态提示 `sync pull --reset`；`--json` stdout 不再混入人类可读 info 行；Web 路由/页面/视觉零变化，无新服务端破坏性 API。
- **v0.10.1 P0-1 上传/外部 I/O 事务边界修复（已完成并随 `v0.10.1` 发布）**：控制面/数据面分离 + CAS/lease + 短事务；新增迁移 `0028_upload_control_plane.sql`（`0001`–`0027` 不变，`v0.10.1` release PR 已写入已发布 manifest）；同批修复 P0-2 copy stale 配额清理/流式回退、P0-5 文件请求并发预留/原子提交、P0-6 `allowedContentTypes` 校验、预览 pack claim/finalize、上传流超时/并发限制与 DB pool/事务防护。PR #75 / merge `e86b0b4` / CI run `52802239644` 全绿；验收见 [P0-1 验收](p0-1-acceptance.md)。
- **历史升级要求（v0.9.0）**：`v0.9.0` 新增迁移 `0026_share_link_token.sql`（公开链接 UUIDv4 token 字段）与 `0027_user_profile.sql`（头像/状态字段），为增量迁移、无数据回填；无破坏性 API 变更，可从 `v0.8.1` 升级，回滚需恢复数据库备份至升级前并切回 `v0.8.1` 镜像；升级前停止旧栈并备份数据库、对象存储与 TOTP 密钥，升级后运行 `cloudfile db check` / `cloudfile config check` 与冒烟。旧公开链接无原 token 仅支持重新生成；`v0.7.0` 的增量迁移 `0021`–`0025` 已包含在基线中；`v0.6.0` 是历史破坏性版本（F2 升级说明保留在 [API 契约第 13 节](api-contract.md#13-v060-f2-破坏性变更与升级步骤)）；不支持旧二进制与新 schema 混跑。
- **冻结范围**：M21 组织/多组织、M22 OIDC RBAC、M23 Passkey 继续冻结，不在 `v0.6.0` 发布声明中。
- **v0.10.1 状态（已完成并随 `v0.10.1` 发布）**：P0-1 上传/外部 I/O 事务边界修复与 P0-2/P0-5/P0-6 同批修复；迁移 `0028`；配置文档/示例同步；无新增 Web 运行时依赖，13 张视觉基线无差异。详见 [P0-1 验收](p0-1-acceptance.md)。
- **v0.10.0 状态（已完成并随 `v0.10.0` 发布）**：共享 Rust 内核 `cloudfile-sdk`/`cloudfile-transfer`/`cloudfile-store`/`cloudfile-sync` + `cloudfile-client`；CLI 迁移至内核传输/认证/同步/状态并完成路径/域服务入口收口、golden fixtures；同步状态升级为 v2 干净格式（旧 v1 不兼容，`sync pull --reset`）；`sync watch` SSE 唤醒 + 轮询兜底；Web `PlatformProvider` 边界与 browser/fake provider，13 张视觉基线无差异；SQLite/内容缓存仅定义 trait/DDL/文档，无 SQLite 驱动/实现；无服务端 API/迁移变更。详见 [v0.10.0 验收](v0.10-acceptance.md)、[v0.10 规划](v0.10-kernel-cli-web-plan.md) 与 [决策记录](decisions.md) KD1–KD14。
- **v0.9.0 状态（已完成并随 `v0.9.0` 发布）**：公开链接 UUIDv4 原链接查看/原地编辑/重新生成、API Token 名称/有效期编辑与永久删除、个人资料/头像裁剪/自定义状态、个人空间配额/用量/文件数统计；详见 [v0.9.0 规范与验收](v0.9.0-profile-links-storage.md)。
- **v0.8.1 状态（已完成并随 `v0.8.1` 发布）**：针对 `v0.8.0` 巡查反馈完成纯前端体验修复（全局字号/密度、详情抽屉二级 Tab、版本徽章、搜索/收藏视图与缩略图、活动分段加载、上传队列/目录上传、共享来源导航、设置二级页）；详见 [v0.8.1 规范与验收](v0.8.1-web-experience.md)。第二阶段（公开链接加密/编辑、API Token 编辑/删除、头像/状态、个人配额）已记录为下一步待讨论事项，不在 `v0.8.1` 范围内。
- **F4 状态（已完成并随 `v0.8.0` 发布）**：Web 全站统一重做为 WinUI 3 + OneDrive 单设计系统（仅保留一套 token 的 light/dark + 跟随系统）、品牌/PWA、异步状态/乐观更新/评论确认/共享分页（20/50/100/200 默认 50）/搜索 URL 筛选/无障碍/响应式与 CLI 输出质量优化；新增独立 Web/CLI 测试与 Playwright 视觉回归门禁；验收见 [F4 验收](f4-acceptance.md)，规范见 [F4 体验优化规范](f4-web-cli-optimization.md)。
- **F3 状态（2026-12-29）**：统一权限内核/deny/过期/批量授权、有效权限解释、空间+个人标签、个人收藏、扁平评论（硬删除）、统一搜索（名称/可见标签/评论/收藏，不做内容全文检索）与 `include=tags,favorite,commentCount` 批量聚合已完成；迁移 `0021`–`0025`；验收见 [F3 验收](f3-acceptance.md)。
- **F2 状态（2026-12-29 完成）**：单一 `node` 主表与引用统一、权限/回收站统一、`/api/v1` 多态路径与 `nodeType` 清理、同步协议 v2、`file_request` 撤销保留历史、`0018`–`0020` 迁移与最终旧表移除已完成；验收见 [F2 验收](f2-acceptance.md)。
- **F1 状态（随 `v0.5.13` 发布）**：统一环境变量 schema、严格启动校验/失败退出、capabilities 同源配置、生成配置文档与 `.env.example`、生产/开发/测试差异矩阵；详见 [F1 验收](f1-acceptance.md) 与 [配置参考](configuration.md)。
- **F0 状态（随 `v0.5.9` 发布）**：迁移规范/旧库升级测试、只读 `cloudfile db check`、备份恢复脚本与 CI 恢复演练、`cargo deny` 与当前源码镜像扫描门禁；详见 [F0 验收](f0-acceptance.md)。
- **M17 状态**：已取消并从仓库移除。不实施 OTel/OTLP、Grafana Dashboard 或 Prometheus 告警规则模板；保留 `/healthz`、`/readyz`、`/metrics`、请求 ID 和结构化日志。
- **M18/M19/M20 状态**：均已完成验收并随 `v0.5.1`/`v0.5.2` 发布；`v0.6.0` 完整包含这些能力。

## 2. 里程碑状态

| 里程碑 | 状态 | 已落地内容 | 未完成 / 不能验收的原因 |
| --- | --- | --- | --- |
| v0.12.1 体验止血、全站体感统一与节点 UUID 搜索 | **发布准备中（PR #96–#97 已合并，待 tag 与 Release 验收）** | `AccessAuditDeduper` 10m 去重、`file.previewed`/`file.downloaded` 拆分、跳过中段 Range 与 WebDAV `HEAD`、移除预览噪音审计、`/api/v1/search` UUID/`scope=id`（PR #96）；`audit-actions.ts`/可点击节点 ID、`SettingsLayout`/`AdminLayout` 持久化导航与自动滚入视野、回收站/收藏/公开分享/表格 hover 与复选框统一、安卓 WebDAV 及窄屏防溢出（PR #97）；验收见 [v0.12.1 验收](v0.12.1-acceptance.md) | 待 `release/v0.12.1` 合并、打 tag `v0.12.1`、Release workflow 及本地容器验收（零新增迁移） |
| v0.12.0 大 A+B（全格式在线预览 + Web 能力闭环与大目录/续传） | **已完成并通过发布验收，随 v0.12.0 发布（Release run `53255970541`）** | 安全 `inline`/公开 `Range`/只读 `GET /api/v1/admin/audit`（PR #89）、多格式在线预览与公开分享预览（PR #90）、`/shares?tab=requests`/MIME 预设/`QrCodeDialog`（PR #91）、`/admin/webhooks` 与 `/admin/audit`（PR #92）、IndexedDB 断点续传与 `>100` 虚拟滚动（PR #93）、release PR #94（merge `bd0b17e`）；验收见 [v0.12.0 验收](v0.12.0-acceptance.md) | 零新增迁移；A2（后端 `ffmpeg`/`poppler` 缩略图）延后；回收站子页面保持只读图片预览边界 |
| v0.11.4 Web 体验、回收站与公开资料 | **已完成并通过发布验收，随 v0.11.4 发布（Release run `53144577097`）** | 悬停复选框与内联批量栏、网格 md 预览、实心文件夹图标、完整公开资料与鉴权、回收站独立子页面/统一文件视图/只读预览、上传队列 toggle、标签搜索多选、设置布局与导航防位移 | 无新增迁移；回收站子项只读；共享资料仅同租户登录用户可见 |
| v0.10.3 CLI 路径语义、默认空间与命令体验 | **已完成并通过发布验收，随 v0.10.3 发布（Release run `53016782533`）** | 默认个人空间与 `default:` 别名、`ls` 无参数/默认路径、`upload` 末尾位置目标与 Windows 路径、`download` 目录语义/自动建目录/同名精确路径/`--output-file`、`mkdir` 自动父目录与 `--parent-id`、帮助示例与 golden | 无 API/迁移变更；Web 无变更 |
| v0.10.2 Web 交互、共享信息与回收站详情 | **已完成并通过发布验收，随 v0.10.2 发布（Release run `53011779415`）** | 文件/目录单击选中与双击打开、网格缩略图铺满、标签新建即应用、共享页双击打开/来源路径/共享者资料页、回收站详情/只读浏览、设置按钮与导航选中态；OpenAPI/TS schema 与视觉基线更新 | 无新增迁移；回收站子项只读；CLI 不在本批范围 |
| v0.10.1 上传事务边界与一致性修复（P0-1） | **已完成并通过发布验收，随 v0.10.1 发布（Release run `52857119699`）** | 迁移 `0028`；上传控制/数据面分离 + CAS/lease；Worker/崩溃恢复；预览 pack claim/finalize；上传流超时/并发与 DB 防护；P0-2/P0-5/P0-6；配置/API/验收文档 | 无当前阶段遗留；P0-3/P0-4、方案 B attempt key、多实例压测与 M21-M23 不在范围 |
| v0.10.0 方向 1 基础批次（内核/CLI/Web） | **已完成并通过验收，随 v0.10.0 发布（Release run `52671017757`）** | 共享 Rust 内核 5 crate + 边界/契约/golden 测试；CLI 拆分、同步 v2、SSE watch；Web `PlatformProvider` 与 13 张视觉基线回归；版本/文档验收 | 无当前阶段遗留；不新增 SQLite/内容缓存实现（仅预留）；旧同步状态 v1 不自动迁移；M21-M23 继续冻结 |
| F3 后续功能与统一权限增强 | **已完成并通过验收，随 v0.7.0 发布（Release run `52467649714`）** | `authz` 统一权限/deny/过期/批量授权/有效权限解释；`0021`–`0025` 迁移；空间+个人标签、个人收藏、扁平评论硬删除、统一搜索与 `include` 聚合；Web/CLI/OpenAPI/文档同步 | 不做文件内容/OCR 全文检索；标签/收藏/评论不进入公共 `sync_change`；M21-M23 继续冻结 |
| F2 统一 node 模型 | **已完成并通过验收，随 v0.6.0 发布（Release run `52453346243`）** | `0018` 单一 node 表/回填/预检/过渡触发器；`0019` 引用统一与多态列移除；`0020` 移除旧 `file`/`folder` 与过渡触发器；权限祖先递归、统一回收站、file_request 撤销、share/grant/sync/DAV/版本/上传/复制统一；`/api/v1` 路径与 DTO `kind` 清理、sync v2；Web/CLI/OpenAPI/文档同步 | 无当前阶段遗留；旧 v1 同步游标需 410 后重新 snapshot；不支持旧二进制与新 schema 混跑 |
| F1 统一配置 schema | **已完成并通过验收，随 v0.5.13 发布** | 单一配置 schema、严格校验/失败退出、capabilities 同源、配置文档/`.env.example` 生成与差异矩阵 | 无当前阶段遗留；不引入热加载/配置中心或运行时 profile 开关 |
| F0 迁移与数据安全网 | **已完成并通过验收，随 v0.5.9 发布** | 已发布迁移不可变校验与旧库升级/一致性/幂等/并发测试；只读 `db check` 与异常注入；备份/恢复脚本与 CI 恢复演练；`cargo deny` 与镜像扫描 | 无当前阶段遗留；`db check` 只读不自动修复，备份仅覆盖内置 PostgreSQL |
| M17 可观测性 A | **已取消** | 无；相关模板与变量已移除 | 不纳入验收，不占用后续排期 |
| M18 Redis 共享限流 | **已实现并通过验收** | Redis 令牌桶、回退/重连、多实例启动守卫、指标、Compose overlay、capabilities 限流字段 | 无当前阶段遗留 |
| M19 边缘限速与 Compose 启动基线 | **已完成并通过验收，随 v0.5.2 发布** | Nginx 分类限速、受信代理、429 透传、SSE 特例、边缘回归、当前源码/overlay 冒烟 | 无当前阶段遗留；边缘限速默认关闭 |
| M20 TOTP 与安全中心 | **已实现并通过验收，随 v0.5.1/v0.5.2 发布** | TOTP/MFA 安全内核、恢复码、Web 安全中心、管理员重置、生产 Compose 接线与冒烟 | 无当前阶段遗留 |
| M21 组织/多组织/组织管理员 | **未开始（冻结）** | 无 | 需单独重新立项 |
| M22 OIDC 角色 RBAC | **未开始（冻结）** | 无 | 依赖 M21 |
| M23 Passkey | **未开始（冻结）** | 无 | 需单独排期 |
| v0.9.0 公开链接/API Token/个人资料与配额增强 | **已完成并通过验收，随 v0.9.0 发布（Release run `52550845328`）** | 迁移 0026/0027；UUIDv4 原链接查看/复制、旧链接重新生成、原地编辑全部字段；API Token 编辑/折叠/永久删除；头像裁剪/默认头像回退/自定义状态；个人空间配额与文件数统计 | 无当前阶段遗留；无加密密钥配置；不做文件内容/OCR 全文检索，标签/收藏/评论不进入公共 `sync_change`；M21-M23 继续冻结 |
| v0.8.1 Web 体验修复 | **已完成并通过验收，随 v0.8.1 发布（Release run `52520769959`）** | 字号/密度、详情二级 Tab、版本徽章、搜索/收藏视图与缩略图、活动分段加载、上传队列/目录上传、共享来源导航、设置二级页；10 张视觉基线 | 无当前阶段遗留；不做第二阶段接口/迁移能力（公开链接/API Token/头像状态/个人配额）；M21-M23 继续冻结 |
| F4 Web/CLI 体验与质量优化 | **已完成并通过验收，随 v0.8.0 发布（Release run `52493020672`）** | WinUI/OneDrive 单设计系统、light/dark/system 主题、品牌/PWA、全站页面重做、异步/乐观/确认/分页/URL 筛选、无障碍/响应式、CLI 质量与独立测试、Playwright 视觉回归 | 无当前阶段遗留；不新增业务功能/API/DB 迁移；不做文件内容/OCR 全文检索，标签/收藏/评论不进入公共 `sync_change`；M21-M23 继续冻结 |
| M24 文档与发布 | **v0.9.0 已发布（Release run `52550845328`）** | v0.9.0 文档、验收、版本、视觉回归基线、镜像与 Compose 冒烟；历史 v0.8.1/v0.8.0/v0.7.0/v0.6.0/v0.5.x 发布记录见 Release Notes | 无当前阶段遗留 |

**完成度结论**：`v0.12.0` 大 A+B 已完成全量 CI、Release 验证与本地容器验收；`v0.11.4` Web 修复已完成全量 CI、Release 验证与本地容器验收；`v0.10.3` CLI 修复已完成全量 CI、Release 验证与本地容器验收；`v0.10.2` Web 修复已完成全量 CI、Release 验证与本地容器验收；`v0.10.1` P0-1 修复已完成全量 CI、Release 验证与本地容器验收；`v0.10.0` 方向 1 基础批次已发布；`v0.9.0` 为更早版本；v0.8.1、F4 随 `v0.8.0`、F3 随 `v0.7.0`、F2 随 `v0.6.0`、F1 随 `v0.5.13`、F0 随 `v0.5.9` 发布；M18/M19/M20 已发布；M21-M23 继续冻结；`v0.5.0` 未创建 tag。

## 3. 当前部署与安全注意事项

1. 生产使用已发布的 `v0.12.0` 镜像与 Compose 模板；`v0.11.4`、`v0.10.3` 及更早版本为历史版本。
2. 配置入口统一为 `crates/cloudfile/src/config/schema.rs`；修改环境变量须同步 schema 并重新生成 [配置参考](configuration.md)、根 `.env.example` 与 `deploy/compose/.env.example`。启动严格校验，非法已声明变量失败退出，未知 `CLOUDFILE_*` 默认 warning。
3. 部署前/排障时可运行 `cloudfile config check --role api --json`（或 `worker`/`dav`/`preview-worker`/`migrate`/`db-check`/`admin-reset-totp`/`all`）。
4. TOTP 密钥仅注入 API 容器；缺失/格式错误/无法解密已有密文时 API 启动失败。密钥与数据库备份分开保管；生产 `.env.example` 的 `CHANGE_ME*` 占位符必须替换。
5. M19 边缘限速默认全部关闭；开启前只配置显式受信代理，并按分类设置阈值。
6. `/metrics` 保持轻量 Prometheus 基线；不新增 OTel/可视化平台/告警模板维护责任。
7. 数据库升级前执行迁移校验与备份，升级后运行 `cloudfile db check`；`v0.10.1` 已发布增量迁移 `0028_upload_control_plane.sql`（旧 `0001`–`0027` 保持不变），详见 [数据库迁移规范](database-migrations.md)、[P0-1 验收](p0-1-acceptance.md) 与 [备份恢复](backup-restore.md)。
8. 供应链门禁：`cargo deny check` 与当前源码镜像 Trivy HIGH/CRITICAL 扫描；策略见 [供应链与镜像安全门禁](supply-chain.md)。
9. 同步客户端必须使用 v2 游标与 `kind` 字段；旧 `v1` 游标返回 `410 sync_reset_required`，按客户端状态机重新 snapshot。

## 4. 文档与实现对齐规则

- 只有已合并、通过测试且满足验收项的代码才能标记“已实现”。
- 进行中的能力必须标记“部分实现 / 未验收”；禁止描述为生产可用。
- M17 已取消：不得再要求配置 OTel/Grafana/Prometheus 告警模板。
- 规格变更先更新本页、[API 契约](api-contract.md)、[数据库迁移规范](database-migrations.md) 与 [部署指南](deployment.md)，再修改代码。
- 每个里程碑结束更新本页与 [发布说明](wiki/Release-Notes.md)，记录验证命令、结果和未通过项。
