# 发布说明与里程碑（Release Notes）

当前稳定版本：`0.12.0`（大 A+B 全格式在线预览、安全 `inline`/公开 `Range`/只读审计 API、文件请求中心与二维码、`/admin/webhooks` 与 `/admin/audit`、`>100` 虚拟滚动与 IndexedDB 断点续传；零新增迁移；Release run `53255970541` 成功；历史 `0.11.4` Web 体验/回收站/公开资料，Release run `53144577097` 成功；历史 `0.10.3` CLI 修复，Release run `53016782533` 成功；历史 `0.10.2` Web 交互/共享/回收站增强，Release run `53011779415` 成功；历史 `0.10.1` P0-1 上传控制面/数据面分离与一致性修复，Release run `52857119699` 成功；历史 `0.10.0` 方向 1 基础批次：共享 Rust 内核、CLI 拆分与同步 v2、Web PlatformProvider；历史 `0.9.0`、`0.8.1`、`0.8.0`、`0.7.0`、`0.6.0`、`0.5.13`、`0.5.9`、`0.5.2`、`0.5.1`、`0.4.0` 为历史版本）。M21-M23 继续冻结且不在本次发布声明中。实际状态统一见 [STATUS.md](../STATUS.md)。

> **v0.10.1 已发布**：`v0.10.1` tag 指向 `227a6f0`，Release workflow run `52857119699` 成功，镜像/资产/Compose 冒烟与本地容器已验证；详见 [P0-1 验收](../p0-1-acceptance.md)。

## 0.27 v0.12.1 发布：访问审计去重、全站体感统一、安卓修复与节点 UUID 搜索（发布准备中）

- **版本策略**：`v0.12.1`；**零新增数据库迁移**（保持 `0001`–`0028` 不可变）；PR #96（`1564b1a`）与 PR #97（`ca3e4d6`）已全部通过全量 CI 并保留 merge commit 合并；待 `release/v0.12.1` 合并、打 `v0.12.1` tag、Release workflow 与本地容器验收后回填。
- **后端访问审计去重与节点 UUID 搜索（PR #96 / `1564b1a`）**：新增 `AccessAuditDeduper`（默认 10 分钟窗口、Redis + 有界内存回退）；拆分 `?disposition=inline` 为 `file.previewed` 与 `file.downloaded`，跳过 `range.start > 0` 与 WebDAV `HEAD`，并覆盖 API 下载、WebDAV 与历史版本下载；移除 `preview.generated` / `preview.pack.sealed` 噪音审计；`/api/v1/search` 支持文件/目录 UUID 精确匹配与 `scope=id`。
- **Web 体感统一、安卓修复与 UUID 搜索（PR #97 / `ca3e4d6`）**：新增 `audit-actions.ts` 修复 `share_link.*`/`emergency.*` 筛选错名并支持点击文件/目录 `targetId` 跳转搜索；搜索页支持 `scope=id`、表头行与单击选中态；`SettingsLayout`/`AdminLayout` 持久化布局保持移动端滚动位置并自动滚入激活项；回收站、收藏（含批量取消收藏）、公开分享与全站表格统一 hover/复选框交互，触屏保持可见；根治安卓 WebDAV 页与窄屏横向溢出及 `webdav?.endpoints` 空值保护。
- **验收与兼容**：详见 [v0.12.1 验收](../v0.12.1-acceptance.md)。零新增迁移，可从 `v0.12.0` 直接升级；M21–M23 继续冻结。

## 0.26 v0.12.0 发布：大 A+B 全格式在线预览、Web 能力闭环与大目录/续传增强（已发布）

- **版本策略**：`v0.12.0`；**零新增数据库迁移**（保持 `0001`–`0028` 不可变）；AB-0–AB-5（PR #88–#93）与 release PR #94（merge `bd0b17e`，CI run `53254655967`）全部通过全量 CI 并保留 merge commit 合并；`v0.12.0` tag 指向 `bd0b17e`，Release workflow run `53255970541` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.12.0` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.12.0` 并验证 `/healthz` version 0.12.0、`/readyz` database/storage ok、Web 200、CLI `cloudfile-cli 0.12.0`、`db check` 19 项不变量 clean。
- **后端增量 API（AB-1，PR #89 / `84aea91`）**：文件内容与公开分享内容端点新增 `?disposition=inline` 安全白名单（默认 `attachment`），强制 `X-Content-Type-Options: nosniff`，对 PDF 与纯文本附加 `Content-Security-Policy: sandbox`，HTML/SVG/JS/XML 等永远强制 `attachment`；公开分享支持单字节 `Range` `206` 且仅无 `Range` 或 `start == 0` 计次；新增只读 `GET /api/v1/admin/audit`（不写 `audit.exported`，排除 `webhook.created`/`webhook.deleted`）；OpenAPI/TS schema 已同步。
- **全格式在线预览（AB-2，PR #90 / `da16df0`）**：支持图片、视频、音频、PDF、纯 React 安全 Markdown（禁 raw HTML、链接括号平衡与协议白名单）、代码与纯文本（1 MiB `Range` 截断提示、空文件保护、换行/复制、HTML/SVG 源码模式）；打通文件页、详情抽屉、搜索页、收藏页及公开分享页（单文件与目录）；回收站保持只读图片预览边界。
- **文件请求中心与二维码（AB-3，PR #91 / `9e5da94`）**：新增 `/shares?tab=requests`（空间切换、状态筛选、进度条、MIME 摘要、目标目录跳转、确认撤销、页内选目录新建）；`FileRequestDialog` 增加 MIME 预设与自定义校验（留空省略字段，严禁提交 `[]`）；新增 `QrCodeDialog`（复用既有 `qrcode.react`，白底高对比度、复制链接、导出 PNG）并接入 `FileRequestDialog`、`PublicLinksManager` 与 `ShareDialog`。
- **管理后台补全（AB-4，PR #92 / `b98db98`）**：新增 `/admin/webhooks`（端点列表、通配事件预设、一次性 Secret 高亮复制与销毁、投递记录抽屉与可展开 Payload JSON、确认删除）与 `/admin/audit`（只读分页、时间范围校验、Action 预设与自由输入、可展开 Metadata JSON、导出 JSON/CSV）。
- **大目录虚拟滚动与 IndexedDB 续传（AB-5，PR #93 / `95ee093`）**：`@cloudfile/upload-core` 新增 `IndexedDbUploadSessionStore`（`cloudfile-upload-sessions` / `sessions`、24h TTL 自动清理、旧 `localStorage` 迁移、`IndexedDB → LocalStorage → Memory` 三级降级），`UploadManager` 新增未完成会话提示条与清理记录；`FilesPage` 引入 `@tanstack/react-virtual`（`^3.15.7`），`<=100` 条保持原 DOM 零漂移，`>100` 条自动切换虚拟列表/虚拟网格。
- **验收与兼容**：详见 [v0.12.0 验收](../v0.12.0-acceptance.md)。零新增迁移，可从 `v0.11.4` 直接升级；A2（后端 `ffmpeg`/`poppler` 缩略图）延后，M21–M23 继续冻结。

## 0.25 v0.11.4 发布：Web 体验、回收站与公开资料增强（已发布）

- **版本策略**：`v0.11.4`；无新增数据库迁移（保持 `0001`–`0028`）；保留独立分支/PR/merge commit；仅正式发布打 `v0.11.4` tag。PR #85（merge `662a39a`，CI run `53141974724`）与 release PR #86（merge `2f36a95`，CI run `53142885482`）全量 CI 通过；`v0.11.4` tag 指向 `2f36a95`，Release workflow run `53144577097` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.11.4` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.11.4` 并验证 healthz/readyz/Web/CLI/迁移 28/`db check` clean。
- **文件页交互**：复选框默认隐藏，悬停/键盘聚焦/已选中时显示；表头全选仅悬停或选择模式显示；批量移动/移入回收站/取消选择并入命令栏，同一行切换多选模式，选择条目不再把文件列表整体下移；网格预览改用 md（1024px）更高分辨率缩略图并继续 4:3 铺满；统一扁平实心文件夹图标，去掉浅黄圆角底并放大网格占比。
- **共享者公开资料**：`GET /api/v1/users/{user_id}/profile` 增加 username、email、displayName、status、statusEmoji、statusText、avatarUrl、createdAt；必须登录并具备 `spaces:read`（匿名 401、无 scope 403）；仅同租户活跃用户可查，跨租户/停用/不存在返回 404；资料页展示完整公开资料与范围说明，OIDC-only 用户名允许为空。
- **回收站独立子页面**：新增 `/trash/folder/$nodeId`，基于回收站详情 `ancestors` 显示面包屑，使用与文件/搜索一致的文件列表/网格、缩略图与双击交互；新增回收站只读预览状态/内容 API（`/api/v1/trash/{node_id}/preview/{variant}[/status]`），校验空间成员权限；文件点击图片预览或只读详情抽屉，根条目恢复/永久删除保留，子项只读。
- **上传队列与搜索**：左侧“打开上传队列”和右上角“上传”改为 toggle，打开状态再次点击关闭，点击外部空白/Escape 关闭且不取消上传任务；全局搜索标签筛选改为可搜索多选浮层（按标签名/空间筛选、最多 20、已选 chips 可移除），URL 使用 `tagIds` 并兼容旧 `tagId`，复用后端多标签 AND 过滤。
- **设置页**：概览页改为 3 列核心卡片（账户/个人空间用量/外观）+ 紧凑“安全与连接”快捷入口列表，移除等高拉伸与大面积留白；设置导航统一字重，切换 active 不再导致后续 tab 横向位移。
- **验证**：Rust 新增公开资料鉴权/跨租户、回收站祖先路径/只读预览权限测试；OpenAPI/TS schema 重新生成；Web 19 个测试文件通过并新增 V0114 测试；Playwright 新增设置导航无位移、选择不跳动、上传队列外部关闭测试与 `files-grid-light` 新基线；通过 CI `update-visual` 更新 search/settings 基线后最终视觉回归通过；无新增 Web 运行时依赖。验收见 [v0.11.4 验收](../v0.11.4-acceptance.md)。
- **升级与边界**：无数据库迁移，可从 `v0.10.3` 直接升级，回滚切回 `v0.10.3` 镜像即可；回收站子项只读；共享公开资料仅同租户登录用户可见；搜索多标签最多 20 个；M21–M23 继续冻结。

## 0.24 v0.10.3 发布：CLI 路径语义、默认空间与命令体验修复（已发布）

- **版本策略**：补丁版本 `v0.10.3`；无 API 与数据库迁移变更（保持 `0001`–`0028` 不可变）；保留独立分支/PR/merge commit；仅正式发布打 `v0.10.3` tag。PR #80（merge `b7f5839`，CI run `53012471798`）与 release PR #83（merge `52021f9`，CI run `53014919637`）全量 CI 通过；`v0.10.3` tag 指向 `52021f9`，Release workflow run `53016782533` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.10.3` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.3` 并验证 healthz/readyz/Web/CLI/迁移 28/`db check` clean。
- **默认空间与 `default:` 别名**：未显式指定空间时按 `--space` / `space:` > profile `default_space` > 当前用户个人空间 > 唯一空间解析；`default:` / `personal:` / `@default` 作为保留别名解析到默认/个人空间；修复 `stat default:a.png` 的 `space not found: default`。
- **`download` 目录语义**：位置输出默认按目录处理并自动创建（`download a.png d:/tmp/1` -> `d:/tmp/1/a.png`）；末尾 `/`、`\`、`/.`、`\.` 或已存在目录按目录容器；目标末段与源文件/文件夹同名时按精确路径处理（`.../b.png`、`.../b` 不重复嵌套）；其他情况创建目录并放入源条目；`--output-file <PATH>` 用于单文件精确路径/改名；创建目录提示与 JSON `createdDirectories` / dry-run `createDirectories`。
- **`upload` 位置目标与跨平台路径**：保留 `upload <local...> --to <space>:<dir>`，支持末尾位置目标（本地不存在且前面本地路径存在时识别，如 `upload D:\Tmp\dmit1.png t2/qa/`、`upload d:/Tmp/dmit1.png t2/cq1/2/`）；Windows 盘符不被误判为 `space:`；shell 未加引号的反斜杠路径保留；shell 与非 shell 共用解析；`mkdir` 自动创建父目录、`-p/--parents` 兼容、`--parent-id` 替代 `--parent`；`ls` 无参数默认空间根。
- **帮助与文档**：顶层 `--help` 增加示例，`ls/mkdir/upload/download` 描述与参数更新，错误提示补充推荐写法；更新 CLI 指南/架构与 help golden；shell lexer 保留 Windows 路径反斜杠仅转义空白/引号等特殊字符。
- **验证**：新增/更新单元测试、mock/golden、真实 API 集成测试覆盖默认空间/`stat default:`/自动父目录/位置上传/目录下载/同名与 `/.`/`--output-file`/resume/文件夹精确同名；全量 CI 通过，无 Web 运行时依赖变化。验收见 [v0.10.3 验收](../v0.10.3-acceptance.md)。
- **升级与边界**：无 API/迁移变更，可从 `v0.10.2` 直接升级；位置目标仅当末尾参数不存在于本地时识别，歧义时用 `--to`；`download` 位置参数改为目录语义后精确改名使用 `--output-file`；`v0.10.2` Web 增强保持不变。

## 0.23 v0.10.2 发布：Web 交互、共享信息与回收站详情增强（已发布）

- **版本策略**：补丁版本 `v0.10.2`；无新增数据库迁移（保持 `0001`–`0028` 不可变）；保留独立分支/PR/merge commit；仅正式发布打 `v0.10.2` tag。PR #79（merge `3127fc8`，CI run `53008178989`）与 release PR #81（merge `f53cff7`，CI run `53010251153`）全量 CI 通过；`v0.10.2` tag 指向 `f53cff7`，Release workflow run `53011779415` 成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.10.2` 镜像、GitHub Release 4 assets、单实例 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.2` 并验证 healthz/readyz/CLI/迁移 28/`db check` clean。
- **文件与目录交互**：列表/网格条目单击选中、空白单击清空、双击目录进入、双击文件可预览图片/其他打开详情；操作按钮/复选框/菜单不触发行点击；支持 Enter/Space、Ctrl/Cmd 多选、焦点与 ARIA 状态。
- **缩略图与标签**：网格卡片预览区固定 4:3 并铺满裁切缩略图/占位/加载态；标签创建后自动应用到当前节点并 toast 提示，区分“已应用标签”与可用标签区；更新对应视觉基线。
- **共享页增强**：共享给我的节点支持单击选中、双击目录进入；received share API 增加 `grantId`、`sourcePath`、`spaceKind`、`teamName`、`sharedBy`（头像/显示名/状态），区分同名目录；新增 `/users/$userId` 独立资料页与 `GET /api/v1/users/{user_id}/profile`（同租户公开字段，不返回邮箱等敏感信息）。
- **回收站只读详情**：新增 `GET /api/v1/trash/{node_id}` 与 `GET /api/v1/trash/{node_id}/entries`；支持查看条目详情、逐级浏览已删除文件夹子目录/文件与子项详情；恢复/永久删除仍仅作用于回收站根条目。
- **设置**：概览页账号安全/WebDAV 引导按钮统一 secondary 风格；设置导航修复为仅精确匹配概览，子页始终只有一个 `aria-current="page"` 高亮。
- **契约与验证**：OpenAPI 与 `web/src/api/schema.d.ts` 重新生成；新增 Rust API 集成测试（共享元数据/公开资料/回收站只读与权限隔离）与 Web Vitest（18 文件 96 项）覆盖；视觉回归通过；无新增 Web 运行时依赖。验收见 [v0.10.2 验收](../v0.10.2-acceptance.md)。
- **升级与边界**：无数据库迁移，可从 `v0.10.1` 直接升级，回滚切回 `v0.10.1` 镜像即可；回收站子项只读；CLI 语义变更在 `v0.10.3` 单独交付。

## 0.22 v0.10.1 发布：上传控制面/数据面分离与安全/一致性修复

- **版本策略**：补丁版本 `v0.10.1`；新增 append-only 迁移 `0028_upload_control_plane.sql`（`0001`–`0027` 不可变；`0028` 摘要随本发布写入 `scripts/released-migrations.sha256`）；保留独立分支/PR/merge commit，仅正式发布打 `v0.10.1` tag。
- **P0-1 上传事务边界重构**：上传会话状态机扩展 `preparing`/`committing`，新增数据库 CAS/control token/lease；`create_upload` 的 multipart 创建、单文件流式 PUT、`complete_upload` 的 ListParts/Complete/HEAD 全部移出 PostgreSQL 事务/连接/行锁；心跳短事务续租、本地取消加速、并发 PUT/complete 明确返回 `409 upload_in_progress`/`upload_state_conflict`、`verifying` 重复 PUT 幂等、已提交 complete 幂等、策略 A 传输失败可重试保留 quota、确定性失败释放 quota 与幂等清理。
- **Worker 与崩溃恢复**：过期/遗留上传恢复；stale `preparing` 通过 S3 `ListMultipartUploads`/abort 清理孤儿 multipart；stale `uploading` 恢复 `created`；stale `committing` 恢复 `verifying`；CompleteMultipartUpload 已成功但 DB 未提交时通过 `NoSuchUpload` + `HEAD` 恢复；不重复释放 quota。
- **外部 I/O 边界与防护**：预览 pack 封口改为短事务 claim/finalize + claim lease 过期恢复，GC 不删除活跃 claim；请求体 idle/总时长超时（`CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS`/`CLOUDFILE_UPLOAD_STREAM_TIMEOUT_SECONDS`）与独立上传流并发上限（`CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS`，超限 `503 server_busy` + `Retry-After`）；数据库池大小/获取超时配置化并设置 `idle_in_transaction_session_timeout`；copy 回退分支改为有界流式 GET/PUT。
- **同批关联修复**：P0-2 `copy_job` 失败/取消清理重新锁定任务行并使用最新 `copied_bytes`/`quota_reserved_bytes` 精确释放配额与 staging/对象；P0-5 公开文件请求按请求行锁预留 `maxFiles`/`maxTotalBytes`，最终文件元数据/配额/请求计数/审计同事务提交，失败/abort/expire 释放预留且重复完成幂等；P0-6 `allowedContentTypes` 显式空数组/非法 pattern 返回 `400`，不静默放宽。
- **API/客户端兼容**：上传外部路径/方法与成功语义保持；API 错误码新增 `upload_in_progress`/`upload_state_conflict`/`request_timeout`；CLI `cloudfile-transfer` 与 Web `upload-core` 识别 `preparing`/`committing`，提交中跳过重复传输并重试 complete；不新增 Web 运行时依赖、不改页面/样式/文案/交互与 13 张视觉基线。
- **验证与发布**：PR #75（merge `e86b0b4`，CI run `52802239644`）、回填 PR #76（merge `544f1c2`，CI run `52804402240`）与 release PR #77（merge `227a6f0`，CI run `52855122086`）全量 CI 通过（Rust fmt/clippy/全量测试/RustFS、OpenAPI/Web/Vitest/build/13 张视觉基线、边缘、供应链、Compose/overlay/备份恢复）；新增慢上传/并发/abort/lease/崩溃窗口/copy/preview/文件请求/DB 防护测试。`v0.10.1` tag 指向 `227a6f0`，Release workflow run `52857119699`（attempt 1）成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web:v0.10.1` 正式镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.1` 并验证 `/healthz` version 0.10.1、`/readyz` ok、CLI 0.10.1、迁移版本 28 与 `db check` clean。详细验收见 [P0-1 验收](../p0-1-acceptance.md)。
- **升级与回滚**：从 `v0.10.0` 升级需应用增量迁移 `0028`（轻量 DDL/索引/约束、无数据回填）；升级前停止旧栈并备份 PostgreSQL/对象存储/TOTP 密钥，升级后运行 `cloudfile db check` / `cloudfile config check` 与冒烟；回滚使用升级前备份 + `v0.10.0` 镜像，不支持新旧 schema 混跑。
- **已知不包含**：P0-3/P0-4 权限/scope 修复、attempt 独立对象 key 方案 B、多 API 实例联合压测/共享取消、新功能/新 Web UI/内容或 OCR 全文检索、M21–M23 解冻；标签/收藏/评论不进入公共 `sync_change`。

## 0.21 v0.10.0 方向 1 基础批次：共享 Rust 内核、CLI 拆分与 Web 平台边界（发布收口）

- **版本策略**：方向 1 基础批次 K0–K7 共 13 个 PR 完成，统一版本 `v0.10.0`；中间批次不单独打 tag；保留独立分支/PR/merge commit；无新增数据库迁移（保持 `0001`–`0027`，已发布迁移不可变）。
- **共享 Rust 内核**：新增 `cloudfile-sdk`（HTTP/错误/重试/取消/TLS、配置/profile、设备流认证、SSE、核心 DTO 与 OpenAPI 契约测试）、`cloudfile-transfer`（上传/下载/分片/直传/回退/续传/CRC/进度/取消/原子文件写入）、`cloudfile-store`（`StateStore` + JSON v2 原子后端、v1 拒绝、平台 trait、ContentCache trait、SQLite DDL 文档；不引入 SQLite 驱动/实现）、`cloudfile-sync`（pull/push/status/watch/410/冲突/SSE 唤醒+轮询兜底）、`cloudfile-client`（聚合/高层域服务/路径服务）。
- **CLI**：迁移到内核 transport/认证/传输/同步/状态；空间/路径/节点服务迁入 `cloudfile-client::services::paths`；golden fixtures 覆盖 help/默认/`--detail`/`--json`/退出码/配置优先级/shell 非 TTY/sync v2 status/watch；**破坏性**：`.cloudfile-sync.json` 由 v1 切换为干净 v2，不自动迁移，旧状态提示 `sync pull --reset`；`--json` stdout 不再混入人类可读 info 行。新增可选 `sync pull --reset`。
- **Web**：新增 `web/src/platform/` `PlatformProvider`（transport/auth/capabilities/files/media/environment）、browser/fake provider、runtime provider 与 React hooks；`client.ts`/`http.ts`/auth/PWA/media 最小收口；无新增运行时依赖、无 Tauri/WASM 依赖；13 张视觉基线无差异；upload-core/拖拽/Canvas/剪贴板/localStorage/matchMedia 等登记后续 Tauri 批次。
- **验证与发布**：K0–K7 逐批全量 CI 绿灯（Rust kernel job/workspace/迁移/CLI 集成、OpenAPI/Web 含 13 张视觉回归、边缘/供应链/Compose/备份恢复）；`v0.10.0` tag 指向 `9351047`，Release workflow run `52671017757`（attempt 1）成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets 与 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.0` 并手工验证。详细验收见 [v0.10.0 验收](../v0.10-acceptance.md)。
- **已知不包含**：cfapi/Tauri/Android 工程与实现、SQLite/内容缓存实现、服务端新 API/迁移、M21–M23 解冻；不做文件内容/OCR 全文检索；标签/收藏/评论不进入公共 `sync_change`。

## 0.20 v0.9.0 发布：公开链接、API Token、个人资料/状态与配额增强（2026-12-29）

- **版本策略**：第二阶段统一发布 `v0.9.0`；新增迁移 `0026_share_link_token.sql`、`0027_user_profile.sql`，旧 `0001`–`0025` 保持不变；无破坏性 API 变更，不新增加密密钥配置。
- **公开链接管理（第 9 项）**：新链接 token 使用随机 UUIDv4 并直接保存在 `share_link.token`，所有者可再次查看/复制原链接；旧 hash-only 链接提示无法恢复并提供重新生成（`POST /api/v1/share-links/{link_id}/rotate-token`）；`PUT /api/v1/share-links/{link_id}` 原地编辑状态（撤销/恢复）、密码保护（设置/修改/移除）、访问/下载次数上限、固定版本和过期时间；`GET /api/v1/shares/public-links?includeRevoked=true` 展示已撤销链接；密码/状态/token 变更使访问会话立即失效。
- **API Token 管理（第 10 项）**：`PATCH /api/v1/auth/api-tokens/{token_id}` 行内编辑名称和过期时间；`DELETE /api/v1/auth/api-tokens/{token_id}/purge` 永久删除已撤销或过期 Token（活跃 Token 返回 409，需先撤销）；Web 列表将已撤销 Token 默认折叠，可展开后删除。
- **个人资料/头像/状态（第 12 项）**：`app_user` 增加头像对象元数据与状态字段；`PUT /api/v1/auth/me/profile` 编辑显示名称、状态 emoji/文字（邮箱只读）；`PUT/DELETE /api/v1/auth/me/avatar` 上传裁剪后的 PNG/JPEG/WebP 头像（≤1 MiB，S3 存储并清理旧对象）或移除头像；`GET /api/v1/users/{user_id}/avatar` 同租户读取；前端新增 Canvas 裁剪对话框（512×512 JPEG、圆形预览）、状态模板与自定义状态、内置颜色头像回退；头像/状态在侧边栏、账户页、评论作者、空间成员列表与用户选择器统一展示。
- **个人配额统计（第 13 项）**：`GET /api/v1/auth/me/storage` 返回个人空间配额/已用/预留/剩余/文件数/文件夹数（仅统计个人空间，排除回收站与 staging）；设置概览新增“个人空间用量”卡片与进度条/重试。
- **测试与验证**：新增迁移升级与公开链接/Token/资料/头像 HTTP 集成测试；Web 16 个测试文件/87 项 Vitest 通过；Playwright 视觉回归扩展至 13 张 Linux 基线（新增公开链接管理、API Token 管理、账户资料/状态）；PR #58（merge `4e60d38`）全量 CI run `52549273551` 通过。
- **发布验证**：`v0.9.0` tag 指向 `4e60d38`，Release workflow run `52550845328`（attempt 1）成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets 以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含**：公开链接加密存储/独立加密密钥（按确认直接保存 UUIDv4 原 token，数据库备份读取者可看到有效链接，依赖过期/撤销/次数控制风险）；旧 hash-only 链接无法恢复原 token；状态有效期/自动在线状态未实现；文件内容/OCR 全文检索；标签/收藏/评论进入公共 `sync_change`；M21-M23 组织/RBAC/Passkey 继续冻结。

## 0.19 v0.8.1 发布：Web 体验修复（2026-12-29）

- **版本策略**：`v0.8.1` 是基于 `v0.8.0` 手动巡查反馈的纯前端体验修复版；无新增数据库迁移（保持 `0001`–`0025`）、无 API/数据库契约变更，可从 `v0.8.0` 正常升级并支持回滚镜像至 `v0.8.0`。
- **全局字号/密度**：通过 `tokens.css` 字号、控件高度、行高、侧边栏/详情宽度 token 整体提升默认阅读密度，使 100% 浏览器缩放下接近原来 125% 的观感；同步回归 360/390/768/桌面宽屏。
- **详情抽屉与版本历史**：`FileDetailsDrawer` 改为 `概览 / 标签 / 评论 / 版本历史` 二级 Tab；标签/评论/版本首次切换时懒加载，支持左右/Home/End 键盘、ARIA、焦点陷阱/Escape/焦点恢复；修复版本历史“当前”徽章与标题遮挡，操作按钮可换行。
- **搜索/收藏视图**：搜索与收藏支持列表/网格切换和统一的图片缩略图（复用 `FileThumbnail`），视图偏好持久化到 `cloudfile.files.view`；搜索 URL 仍只记录筛选条件，不写入视图或分页参数；移动端收藏行布局修复。
- **活动时间线**：移除固定 `max-height: 320px` 限制让时间线占满内容区域；默认每次加载 50 条，支持 `20/50/100/200` 档位与“加载更多”，避免默认请求 100 条造成卡顿。
- **上传体验**：重构上传任务卡片与错误文本布局，长错误自动换行不重叠；新增目录拖放（`webkitGetAsEntry` 递归解析）与“选择文件夹”上传，在当前目录创建同名目录层级并复用已有同名目录，支持空目录、同名文件冲突提示、部分失败反馈与相对路径显示。
- **共享来源导航**：从共享页打开共享空间/共享文件夹携带 `from=shares`，文件页保持左侧“共享”高亮并显示“返回共享”入口；主动点击左侧“文件”恢复普通文件上下文。
- **设置信息架构**：设置首页仅保留统一对齐的概览卡片；动态列表与表单拆分到 `/settings/account`、`/settings/security`、`/settings/sessions`、`/settings/tokens`、`/settings/webdav`、`/settings/uploads` 二级页，共享 `SettingsNav`。
- **测试与验证**：新增/更新 14 个 Web 测试文件、82 项 Vitest；Playwright 视觉回归扩展到 10 张 Linux 基线（files light/dark/tablet、search light/grid、favorites mobile、activity、settings、details comments/versions）；PR #56（merge `fff0299`）全量 CI run `52518852442` 通过。
- **发布验证**：`v0.8.1` tag 指向 `fff0299`，Release workflow run `52520769959`（attempt 1）成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets 以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含 / 后续**：公开链接加密保存与原地编辑、API Token 名称/过期时间编辑与永久删除、头像上传/裁剪与自定义状态、个人空间配额/用量/文件数统计需要新增后端 API/迁移，已记录为第二阶段待讨论事项，不在 `v0.8.1` 范围内；依然不做文件内容/OCR 全文检索，标签/收藏/评论不进入公共 `sync_change`，M21-M23 继续冻结。

## 0.18 v0.8.0 发布：F4 Web/CLI 体验与质量优化（2026-12-29）

- **版本策略**：F4 仅最终发布 `v0.8.0`，F4-A–F4-F 中间批次不单独打 tag，保留独立分支、PR 与 merge commit 供复核。`v0.8.0` 为增量版本，无数据库迁移（保持 `0001`–`0025`）、无 API/数据库契约变更；从 `v0.7.0` 正常升级即可，支持回滚镜像至 `v0.7.0`。
- **F4-A 设计系统/主题/品牌**：彻底移除旧 Fluent/Material/Apple 多主题包，统一为 WinUI 3 + OneDrive Web 单设计系统；仅一套语义 design token 的 light/dark 颜色与 system 跟随系统（`cloudfile.appearance` 持久化）；重做 `BrandMark`/favicon/PWA 图标、`manifest.webmanifest` 主题色与动态 `theme-color`；重写基础样式与设置页外观。PR #49（merge `1b9e8eb`）。
- **F4-B 文件页与详情体验**：统一 Web 请求层 `http.ts` 与 AsyncState/Pagination/FavoriteToggle；FilesPage 统一重做与收藏按行乐观更新；FileDetailsDrawer 拆分基础详情/NodeTagsSection/NodeCommentsSection，区块级加载/错误/重试；标签/评论乐观更新与失败回滚、评论硬删除确认、草稿保留；详情抽屉 `role="dialog"`、焦点陷阱/恢复、Escape、滚动锁与 360/390/768/宽屏响应式。PR #50（merge `9adbacf`）。
- **F4-C 搜索/收藏/共享/回收站/活动**：收藏、评论与搜索统一分页 `20/50/100/200` 默认 `50`；SearchPage 筛选写入 URL（`q/kind/scope/favorite/hasComments/tagId`，不含分页）、清空筛选、标签筛选错误重试、命中摘要/标签/评论片段；FavoritesPage 分页与乐观取消回滚；SharesPage/TrashPage/ActivityPage 统一错误提示/重试/响应式/aria-live。PR #51（merge `8ef6c9c`）。
- **F4-D 认证/公开/设置/管理页面**：登录/MFA/设备授权、公开分享/文件请求（统一 PublicTopbar）、设置/安全/WebDAV、管理后台统一单设计系统与加载/错误/重试状态、无障碍提示和移动端布局。PR #52（merge `629e737`）。
- **F4-E CLI 质量**：默认人类可读表格列保持稳定；新增信息放入 `--detail`（搜索命中字段/标签/收藏/评论数/评论片段，标签/收藏/评论时间与 scope 等）；`--json` 始终输出完整原始响应；多行/长文本单行化、统一空结果提示、`tags set-node`/`tags update` 等参数校验、help 示例与 CLI mock 测试。PR #53（merge `043d901`）。
- **F4-F 测试/视觉回归/文档/版本**：新增独立 Web 测试 9 个文件/72 项（分页、收藏按钮、主题、搜索 URL/错误重试、收藏分页/乐观回滚、详情抽屉标签/评论/确认/焦点）与共享 mock；Playwright 视觉回归 6 张 Linux 基线（files light/dark/tablet 768、search light、favorites mobile 390、details light）接入 CI 门禁；版本统一 `0.8.0`（crates/Cargo.lock/Web/OpenAPI/配置 schema/生成配置文档与生产 `.env.example`）；新增 [F4 验收](../f4-acceptance.md) 并同步文档。PR #54（merge `bb65119`）。
- **验证与发布**：F4-A–F4-F PR #49–#54 全量 CI（Rust、OpenAPI contract + Web 含 Playwright 视觉回归对比、边缘限速、供应链门禁、当前源码 Compose/overlay/备份恢复）全部通过；已创建并推送 `v0.8.0` tag（最终 `main` merge `bb65119`），Release workflow run `52493020672`（第 2 次尝试）成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets（3 平台归档 + `SHA256SUMS`）以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。首次 Compose smoke 的 HTTPS 因 runner 宿主 443 端口占用失败，仅重跑失败 job 后通过。
- **已知不包含**：新增业务功能/API/数据库契约变更；文件内容/OCR 全文检索；标签/收藏/评论进入公共 `sync_change`；M21-M23 组织/RBAC/Passkey；桌面客户端、App SDK、计费/支付。

## 0.17 v0.7.0 发布：F3 后续功能与统一权限增强（2026-12-29）

- **版本策略**：F3 仅最终发布 `v0.7.0`，F3-A–F3-F 中间批次不单独打 tag，保留独立分支、PR 与 merge commit 供复核。`v0.7.0` 为增量版本，保持 `v0.6.0` 的单一 `node` 模型、`/api/v1` 路径与 sync v2 契约；新增 append-only 迁移 `0021`–`0025`。
- **F3-A 权限内核与增强**：新增 `authz` 模块统一空间角色、祖先链 allow/deny、团队/用户 grant 与过期时间；显式 deny 覆盖普通 allow/空间 admin/editor/viewer（空间 owner 保留管理能力），过期 grant 保留行但忽略；单 grant 支持 `effect/expiresAt`；新增原子批量授权/撤销 `POST/DELETE /api/v1/grants/bulk`（≤200）；新增有效权限解释 `GET /api/v1/nodes/{node_id}/permissions/effective`；修复 `/api/v1/search` 纳入 `node_grant` 共享/继承节点并排除 deny/过期/staging/回收站。PR #42。
- **F3-B 标签**：新增 `0022_tags.sql`（空间字典 + 个人标签 + `node_tag`）；空间/个人标签 CRUD、节点标签读取/批量替换 `PUT /api/v1/nodes/{node_id}/tags`；viewer+ 读/个人标签、editor+ 建空间标签/分配、admin/owner 改删；复制复制标签、移动保留、回收站/恢复/purge 语义与审计/`db check`。PR #43。
- **F3-C 个人收藏**：新增 `0023_favorites.sql`；`GET /api/v1/favorites`、`PUT/DELETE /api/v1/nodes/{node_id}/favorite`；仅 viewer+ 活跃节点，回收站/无权隐藏，恢复可见，purge 级联。PR #44。
- **F3-D 扁平评论**：新增 `0024_node_comments.sql`；评论列表/创建/编辑/硬删除 API；viewer+ 可评论，作者可编辑/删除，空间 admin/owner/平台管理员可删除他人评论；审计保留 `comment.created/updated/deleted`。PR #45。
- **F3-E 统一搜索与读取聚合**：新增 `0025_search_indexes.sql`；`/api/v1/search` 保留原参数/字段并追加 `scope/tagIds/favorite/hasComments` 与 `tags/favorite/commentCount/matchedFields/commentSnippet`；单 SQL CTE 合并名称/可见标签/评论命中并按 name>tag>comment 排序；文件/目录列表与详情支持 `include=tags,favorite,commentCount` 批量聚合。不做文件内容/OCR 全文检索。PR #46。
- **F3-F 客户端/文档/验收**：Web 增加标签/收藏/评论/搜索筛选与摘要/`include` 列表详情；CLI 新增 `tags`/`favorites`/`comments` 与 `search` 扩展；OpenAPI/TS schema 重新生成；新增 [F3 验收](../f3-acceptance.md)，同步 API/架构/迁移/不变量/部署/运维/Wiki 文档；版本统一 `0.7.0`；`scripts/released-migrations.sha256` 追加 `0021`–`0025`。
- **发布验证**：F3-A PR #42（merge `711f3de`）、F3-B PR #43（`8d94284`）、F3-C PR #44（`53ce02b`）、F3-D PR #45（`8c78bd3`）、F3-E PR #46（`379c1d4`）、F3-F PR #47（`7f1b55d`）全量 CI（Rust、OpenAPI/Web、边缘、供应链、当前源码/overlay/备份恢复演练）通过；创建并推送 `v0.7.0` tag，Release workflow run `52467649714` 成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含**：文件内容/OCR 全文检索；标签/收藏/评论进入公共 `sync_change`；匿名/公开评论、提及/通知、评论回复树；共享收藏集合；评论软删除；M21-M23 组织/RBAC/Passkey。

## 0.16 v0.6.0 发布：F2 统一 node 模型（2026-12-29）

- **版本策略**：F2 仅最终发布 `v0.6.0`，F2-A–F2-E 中间批次不单独打 tag。`v0.6.0` 是破坏性 schema/API 版本：单一 `node` 主表替换 `file`/`folder` 双表，活跃引用统一为 `node.id`，旧二进制不可与新 schema 混跑；升级前停止旧栈并备份，回滚通过恢复备份 + `v0.5.13` 镜像。
- **F2-A schema/迁移安全网**：新增 `0018_unified_node_model.sql`（`node` 表、kind/字段与父节点 folder 约束、统一名称唯一索引、搜索/回收站/空间索引、旧数据回填、跨类型同名/ID 冲突预检、临时双向同步触发器）；升级/触发器/冲突中止测试与 `db check` 过渡同步检查；PR #36/#37。
- **F2-B/C 领域与引用统一**：`metadata`/`quota`/`version`/`upload`/`copy`/`copy_job`/`file_request`/`search`/`trash` 全部切换到 `node`；授权沿 node 祖先链统一继承；回收站统一 node 子树 trash/restore/purge 与配额/blob/版本/预览/授权/分享/DAV/上传会话清理；`0019_unify_node_references.sql` 移除活跃多态列并统一 `node_grant`/`share_link`/`file_version`/`upload_version_target`/`upload_session`/`file_request`/`dav_lock`/`copy_job` 引用；`file_request` 永久删除时保留记录/上传历史、置 `revoked_at`、解除引用、公开接口 404；PR #38。
- **F2-D API/协议破坏性清理**：`/api/v1/nodes/{node_id}/share-links`、`/api/v1/nodes/{node_id}/grants[/{grantee_type}/{grantee_id}]`、`/api/v1/trash/{node_id}[/restore]`，移除多态 `node_type` 路径段与 `nodeType` DTO 字段（统一 `kind` + `nodeId`）；sync 协议升级 v2 游标与 `kind`，旧 v1 返回 `410 sync_reset_required`；保留 `/files/{file_id}`、`/folders/{folder_id}` 等语义化端点；Web/CLI/OpenAPI/API/sync/迁移/部署/Wiki 文档同步；PR #39。
- **F2-E 契约清理与验收**：新增 `0020_drop_legacy_node_tables.sql` 移除旧 `file`/`folder` 表与临时触发器/函数；升级测试更新为最终 node schema 并验证旧表/触发器清除；`db check` 保留 16 项不变量；版本统一 `0.6.0`（crates/Cargo.lock/Web/OpenAPI/生成模板）；新增 [F2 验收](../f2-acceptance.md)；`scripts/released-migrations.sha256` 已追加 `0018`–`0020` 校验值。PR #40。
- **验证**：F2-A PR #36/#37、F2-B/C PR #38、F2-D PR #39、F2-E PR #40 的全量 CI（Rust、OpenAPI/Web、边缘、供应链、当前源码/overlay/备份恢复演练）通过；创建并推送 `v0.6.0` tag，Release workflow run `52453346243` 成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含**：M21 组织/多组织、M22 OIDC RBAC、M23 Passkey；`/api/v2` 双路由；旧 schema/旧二进制兼容；SBOM/cosign、外部 DAST、ClamAV、端到端加密。

## 0.15 v0.5.13 发布：F1 统一配置 Schema（2026-12-29）

- **版本策略**：F1 批次版本规划 `v0.5.10`–`v0.5.14`，最终统一发布 `v0.5.13`；`v0.5.9`、`v0.5.2`、`v0.5.1`、`v0.4.0` 为历史版本；未创建 `v0.5.0` tag。无新增业务 API、数据库迁移或 Web 界面变更；新增本地运维命令 `cloudfile config check|schema|docs|example`。
- **F1-A 配置 schema 与严格解析**：新增 `crates/cloudfile/src/config/schema.rs` 单一声明（覆盖运行时 API/Worker/DAV/Preview、edge/compose/script/test/client 变量元数据、默认值/范围/角色/secret）；纯 `ConfigSource` 解析器、角色必填矩阵与 OIDC/TOTP/Redis/URL/跨字段严格校验、聚合错误、未知 `CLOUDFILE_*` warning 与 `--strict`；secret 在 Debug/错误/JSON 中脱敏；清理未实现变量 `CLOUDFILE_SYNC_PULL_LIMIT`/`CLOUDFILE_SYNC_FALLBACK_POLL_SECONDS`/`CLOUDFILE_VERSION_MAX_TOTAL_BYTES_PER_FILE`。PR #31。
- **F1-B 运行时接入与 capabilities 同源**：API/Worker/DAV/Preview/Migrate/DB check/Admin reset 入口统一解析配置并失败退出；AppState/Worker/DAV/Preview 注入配置，移除请求与 Worker 路径直接读环境变量；`/api/v1/system/capabilities` 的 WebDAV/TOTP/限流/Redis 字段从同一配置派生并保留 WebDAV readiness probe；`Config::test_default` 替代测试环境变量变更。PR #32。
- **F1-C 文档/模板生成与漂移**：新增 `docs/configuration.md`（解析规则、生产/开发/测试差异矩阵、完整变量清单）；根 `.env.example`（dev profile）与 `deploy/compose/.env.example`（prod profile）由 schema 生成并在 CI 做 `git diff --exit-code`；Rust 测试扫描源码/Compose/edge 脚本变量登记与运行时直接环境变量读取；CI 在 backend 执行 `config check --role all --json`，源码栈 API 容器内执行 `config check --role api --json`。PR #33。
- **F1-D 文档/状态/版本验收**：版本统一 `0.5.13`，新增 [F1 验收](../f1-acceptance.md) 与 [配置参考](../configuration.md)，同步 STATUS/部署/运维/开发/安全/规划/Wiki 文档。
- **兼容性**：此前非法值静默回退/clamp 的部分变量现在启动失败（限流/上传下载/版本/回收站/预览/sync/DAV/session/share/TOTP window 等）；合法配置与默认值保持兼容，空字符串按未设置处理，`CLOUDFILE_DATABASE_URL` 优先于 `DATABASE_URL`；升级前可用 `cloudfile config check --role api --json` 自检。生产 `.env.example` 中 `CHANGE_ME*` 占位符必须替换。
- **验证**：PR #31–#34；`Rust workspace + integration`、`OpenAPI contract + Web`、`Edge limits config + container regression`、`Supply chain gates` 与 `Current-source Compose + overlays`（含配置生成 diff、配置漂移测试、API 容器 `config check`、镜像扫描、overlay 冒烟、`db check` 与备份恢复演练）通过；创建并推送 `v0.5.13` tag，Release workflow run `52414375948` 成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含**：配置热加载/配置中心/Secret Manager、运行时 `CLOUDFILE_ENV` profile 强制模式、edge 容器 Rust 解析（保留 shell 严格解析）；`v0.6.0` 统一节点模型、M21–M23、SBOM/cosign、外部 DAST、ClamAV 内容扫描与端到端加密。

## 0.14 v0.5.9 发布：F0 迁移与数据安全网（2026-12-29）

- **版本策略**：F0 批次版本规划为 `v0.5.4`–`v0.5.10`，最终统一发布 `v0.5.9`；`v0.5.2`、`v0.5.1`、`v0.4.0` 为历史版本；未创建 `v0.5.0` tag。F0 不新增业务功能、数据库迁移（仍为 `0001`–`0017`）或 Web/API 行为变更。
- **F0-A 迁移安全网**：新增 [数据库迁移与升级规范](../database-migrations.md)、`scripts/check-migrations.sh`、`scripts/released-migrations.sha256`；`crates/cloudfile/tests/migration_safety.rs` 覆盖 v0.5.2 种子升级、数据保留、新旧 schema 一致、迁移幂等与并发迁移锁；CI Rust job 执行迁移文件校验。
- **F0-B 数据不变量**：新增只读 `cloudfile db check [--json]`（`crates/cloudfile/src/integrity.rs`），覆盖 16 项孤儿引用、版本/blob、配额漂移、过期上传、任务 lease、同步 seq、分享固定版本、Webhook 状态与过期 MFA challenge 检查；error 退出非 0、warning 不阻断；[数据不变量文档](../data-invariants.md) 与异常注入测试；源码栈/备份恢复演练末尾执行 `db check --json`。
- **F0-C 备份恢复**：新增 `scripts/backup-prod.sh`（生产 Compose PostgreSQL custom dump + SHA256 + 迁移/cloudfile 版本 manifest，0600）、`scripts/restore-prod.sh`（校验 checksum、默认拒绝覆盖非空库、`--force` 覆盖）与 `scripts/test-backup-restore.sh`；CI 真实执行建数据→备份→删除 PostgreSQL 卷→恢复→重启 API→验证登录/Token/文件内容/公开分享→`db check`；对象存储、TOTP 密钥与外部 DB/S3 边界见 [备份恢复文档](../backup-restore.md)。
- **F0-D 供应链与镜像门禁**：新增 `deny.toml` 与 CI `Supply chain gates`（`cargo deny check`，当前仅按注释临时豁免 `RUSTSEC-2026-0543` chrono）；CI `Current-source Compose + overlays` 构建当前源码 `cloudfile`/`cloudfile-web` 镜像并执行 Trivy HIGH/CRITICAL（仅忽略未修复项）扫描，失败阻断并上传 `trivy-image-reports` artifact；Web runtime 升级到 `nginx:1.30.9-alpine` 并在构建时应用 Alpine 安全更新，边缘回归镜像同步；策略见 [供应链门禁](../supply-chain.md)。
- **F0-D3 文档与验收**：统一版本 `0.5.9`（crates/Cargo.lock/Web/OpenAPI/`.env.example`），新增 [F0 验收](../f0-acceptance.md)，同步 STATUS/部署/运维/安全/Wiki/项目规划文档并移除“供应链门禁未进入 CI”的过期描述。
- **验证**：PR #24–#29；`Rust workspace + integration`、`OpenAPI contract + Web`、`Edge limits config + container regression`、`Supply chain gates` 与 `Current-source Compose + overlays`（含镜像扫描、源码/overlay 冒烟、`db check` 与备份恢复演练）全量通过；创建并推送 `v0.5.9` tag，Release workflow run `52337521370` 成功完成 CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含**：`v0.6.0` 统一节点模型；M21 组织/多组织、M22 OIDC RBAC、M23 Passkey；SBOM/cosign、Dependency Review、外部 DAST、ClamAV 内容扫描与端到端加密；镜像扫描仅覆盖 CI 构建的当前源码镜像。
- **升级注意**：从 `v0.5.2` 升级无新增迁移；升级前可执行 `bash scripts/check-migrations.sh` 并按 [备份恢复](../backup-restore.md) 备份，升级后执行 `cloudfile db check`；对象存储与 `CLOUDFILE_TOTP_ENCRYPTION_KEY` 需独立备份。

## 0.13 v0.5.2 发布：M19 边缘限速与 Compose 启动基线（2026-12-28）

- **版本策略**：发布 `v0.5.2`；`v0.5.1` 为历史版本，未创建 `v0.5.0` tag；M21-M23 继续冻结。
- **Nginx 分类边缘限速**：`CLOUDFILE_EDGE_*` 按 API、认证、下载/分享、WebDAV 分类配置 `limit_req`、下载/分享与 DAV `limit_conn`、`limit_rate`/`limit_rate_after`，全部默认关闭；严格校验布尔值/正整数/CIDR。
- **真实 IP 与 429**：仅信任显式 `CLOUDFILE_EDGE_TRUSTED_PROXIES`（IPv4 地址/CIDR，默认空；Caddy overlay 默认只信任独立 Compose 子网 `172.30.0.0/24`）；边缘 429 返回统一 `rate_limited` JSON + `Retry-After`，上游 API 429 的 body/`Retry-After` 原样透传；SSE 关闭响应缓冲，下载/分享与 DAV 使用有界内存缓冲使 `limit_rate` 生效，上传不做响应带宽限制。
- **容器回归**：新增 `docker/prod/test-edge-config.sh`、`docker/prod/test-edge-runtime.sh` 与真实双端口 API/DAV stub，覆盖默认关闭、分类隔离、429、上传/下载/SSE/WebDAV/公开分享、连接/带宽限制、受信代理与伪造 XFF；CI 新增 `Edge limits config + container regression`。
- **Compose 与源码栈启动**：修复外部 DB/S3 overlay 依赖保留（`required: false`）和 Redis overlay 过期 SSE 注释；新增 `scripts/smoke-current-compose.sh`，CI 构建当前源码镜像并真实启动源码栈、开启边缘限速的源码栈、外部 PostgreSQL、外部 S3 与外部 DB/S3+Redis 组合 overlay，覆盖迁移、健康、登录、上传/下载、公开分享、WebDAV、SSE。
- **验证**：PR #18–#22；CI `Edge limits config + container regression` 与 `Current-source Compose + overlays`（含当前源码栈、边缘开启栈、外部 PostgreSQL、外部 S3、外部 DB/S3+Redis 组合）通过；源码栈边缘下载实测受限，外部数据库迁移与 Redis PING 校验通过；Release workflow run `52298063064` 成功完成 CLI 三平台归档与 SHA256、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）以及单实例 HTTP 与 HTTPS/Caddy Compose 冒烟。
- **已知不包含**：M21 组织/多组织、M22 OIDC RBAC、M23 Passkey；上传限速/直传 S3 限速、Helm/K8s、Playwright E2E；`cargo deny`/镜像扫描仍为后续项。

## 0.12 v0.5.1 发布：M18 Redis 共享限流与 M20 TOTP 安全中心（2026-12-28）

- **版本策略**：不创建 `v0.5.0` tag，直接发布 `v0.5.1`；M19 保持冻结，不纳入本次发布声明。生产镜像标签 `v0.5.1` 由 Release workflow 构建一次。
- **M18 Redis 共享限流**：Redis 令牌桶使用 Redis 服务端时间；支持多实例共享限流、故障回退/重连、启动守卫、`rateLimitBackend`/`multiInstance`/`redisConfigured` 能力字段；移除 SSE 占位指标；Redis SSE Pub/Sub 移出范围，跨实例 SSE 继续使用 PostgreSQL `LISTEN/NOTIFY`。PR #5–#8。
- **M20 TOTP 安全中心**：
  - 后端：迁移 `0017_mfa_hardening.sql`；challenge/验证码/恢复码事务化一次性消费，防止并发重放；每个 challenge 5 次失败后 429 + `Retry-After`；pending secret 5 分钟过期；128-bit 恢复码只存哈希；启动全量密钥校验；登录联合响应 `AuthMeResponse | MfaRequiredResponse`；break-glass 审计修复；capabilities 追加 `totpEnabled`/`totpConfigured`。PR #9。
  - Web：`/mfa` 二次验证页；`/settings/security` 安全中心（本地 `qrcode.react` 二维码/手动密钥、启用、一次性恢复码、关闭）；`/admin/security` 平台管理员搜索本租户用户、填写原因并重置 TOTP。前端依赖与 `pnpm-lock.yaml` 由 Actions `Update Web Lockfile` 工作流生成并回填。PR #10–#12。
  - 部署与发布：`deploy/compose/compose.yaml` 仅向 API 服务注入 TOTP 配置；`scripts/smoke-prod-compose.sh` 校验 `totpEnabled/totpConfigured`；缺失密钥 API 二进制启动失败测试；完整测试通过后创建 `v0.5.1` tag 并由 Release workflow 构建镜像和运行单实例 HTTP/HTTPS Compose 冒烟。PR #13。
- **发布验证**：Release workflow run `52270783162` 成功：CLI 三平台归档与 SHA256、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）、单实例 HTTP 与 HTTPS Caddy Compose 冒烟全部通过；未创建 `v0.5.0` tag。
- **验证范围**：M18/M20 后端集成测试、Web Vitest（含 MFA/安全中心/管理员重置）、OpenAPI 与 TS schema 漂移、Compose 配置与冒烟；`cargo deny`/镜像扫描供应链项仍未进入 CI，记录为后续项，不阻塞本次发布。
- **已知不包含**：M19 边缘分类限速、外部 DB/S3 overlay 完整启动验收、M21 组织/多组织、M22 OIDC RBAC、M23 Passkey；M17 可观测性仍取消。

> **验证状态**：不再在本页维护“最新 CI 提交”。`v0.4.0` 的发布验证保留在 0.9 节；当前 `main` 的 v0.5 部分实现尚无完整验收记录，见 [STATUS.md](../STATUS.md)。

## 0.11 v0.5.0 开发冻结与 M17 取消（2026-12-28）

- **冻结**：暂停所有新功能开发，先对齐文档、接口、架构、部署与 Wiki 基线。生产只支持 `v0.4.0`；当前 `main` @ `8d107df` 不是可部署版本。
- **M17 可观测性 A 取消**：不实施 OTel/OTLP、Grafana Dashboard、Prometheus 告警规则模板或其他复杂观测性；删除 `deploy/observability/` 与 OTel 环境变量示例，保留 `/healthz`、`/readyz`、`/metrics`、请求 ID 与结构化日志。
- **范围（2026-12-28 M18 收敛）**：M18 Redis 共享限流已完成并通过验收，只做限流；Redis SSE Pub/Sub 移出 v0.5.0，跨实例 SSE 继续由 PostgreSQL `LISTEN/NOTIFY` 承担，不用于会话/权限/元数据缓存。组织/多组织、OIDC 角色 RBAC、Passkey 冻结，不在当前阶段实现。
- **后续完成记录（v0.5.1）**：M20 TOTP 后续已完成安全修复、Web `/mfa`/安全中心、部署接线与测试，并随 `v0.5.1` 发布；M19 Nginx 边缘限速/Compose 仍冻结且未验收。
- **M18 验证记录（2026-12-28）**：M18-1 至 M18-4 全部通过；PR #5–#8；`rate_limit_redis` 集成测试覆盖双实例共享 429、Redis 断连回退、代理中断后重连、转发头不能绕过、停用限流不访问 Redis；能力字段与 OpenAPI/TS schema 已同步；CI run `52248954916`（重跑）与 `52253014462` 等通过；未发布版本、未创建 tag。
- **文档基线**：新增 [STATUS.md](../STATUS.md) 作为唯一状态源；重整 v0.5 规划、API 契约、部署、运维、架构、决策与 Wiki。M18 已完成；后续需确认后再按 M19 → M20 → M24 单项解冻，每项必须满足验收清单后才能进入实现/发布。

## 0.10 v0.5.0 原规划基线（2026-12-27 提出，2026-12-28 修订冻结）

- 原规划包含多实例 Redis 共享限流/SSE、可观测性方案 A、Nginx 边缘限速、Compose 冒烟、TOTP 2FA、组织/多组织、OIDC 角色 RBAC 与 Passkey。该范围已于 2026-12-28 冻结并收缩，完整当前基线见 0.11 与 [STATUS.md](../STATUS.md)。
- 已落地但未验收：`scripts/smoke-prod-compose.sh` + Release workflow `compose-smoke` job（只验证已发布镜像）；M18 Redis 共享限流；M19 边缘限速/overlay；M20 TOTP 后端。
- **已取消**：M17 可观测性 A（OTel/Grafana/告警模板），不再要求相关配置。
- 详细目标与验收见 [v0.5.0 规划与设计](../v0.5.0-planning.md)，状态见 [STATUS.md](../STATUS.md)。

## 0.9 v0.4.0 发布：协作体验、安全基线与 PWA（2026-12-27）

- **版本**：统一版本 `v0.4.0`；包含 Web 批量操作、PWA、活跃会话管理、审计 JSON/CSV 导出、`pg_trgm` 名称搜索索引（迁移 `0015_search_trgm.sql`）以及全方位安全回归套件与 6 项安全加固。
- **兼容性**：无新增破坏性 CLI/API 行为；`v0.3.0` 的 CLI 精简输出、`--detail`、`upload --to` 语法保持不变；安全加固收紧 Webhook 私网访问（`CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS` 默认 `false`）、文件名反斜杠与 `contentType` 可打印 ASCII 限制。
- **发布验证**：Release workflow 成功（[run 52062359293](https://github.com/1910965005/cloudfile/actions/runs/52062359293)）；[GitHub Release v0.4.0](https://github.com/1910965005/cloudfile/releases/tag/v0.4.0) 包含 Linux/Windows/Android CLI 归档与 `SHA256SUMS`；GHCR `cloudfile`/`cloudfile-web` 的 `v0.4.0` 与 `latest` 匿名 manifest 均返回 200（`linux/amd64`）。
- **发布后 Compose 冒烟**：新增 `scripts/smoke-prod-compose.sh` 与 Release workflow `compose-smoke` job（后续 tag 在 Release 创建后自动执行单实例 HTTP 与 HTTPS/Caddy 栈冒烟）；已用 `v0.4.0` GHCR 镜像在本地验证 HTTP/HTTPS 两种模式均通过（`/readyz`、系统信息、本地登录、会话、Web 首页/manifest、安全头、`/metrics` 404）。

## 0.8 全方位安全测试与首批加固（2026-12-27）

- **新增安全回归套件**：`crates/cloudfile/tests/security_api.rs` 6 个 SQLx 集成测试，覆盖认证/CSRF/会话隔离/Token scope 与生命周期、代理限流键防伪造、跨租户与跨用户对象级 404、公开分享密码与归档穿越/文件名/Content-Type 注入、Webhook SSRF、审计 CSV 公式注入；新增 WebDAV 编码路径穿越单元测试与 Web PWA 缓存边界静态断言（3 项）。完整矩阵见 [全方位安全测试与加固](../security-testing.md) 与 Wiki [安全测试与基线](Security-Testing.md)。
- **修复发现**：
  - Webhook SSRF：仅允许 http/https、拒绝 URL 凭据与回环/私网/CGNAT/链路本地/保留地址/内网主机名；创建与投递双重校验，历史记录投递被阻断标记 `dead`；新增默认 `false` 的 `CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS`，测试/本地可通过 `AppState`/`WorkerConfig` 显式开启。
  - 限流客户端键：仅受信代理对端（回环/私网）信任转发头，优先 `X-Real-IP`、否则最右 `X-Forwarded-For`；公网直连忽略伪造头。
  - 审计 CSV：公式起始字符前置 `'`。
  - 文件名/归档：名称拒绝反斜杠 `\`，公开分享归档对历史数据清洗反斜杠为 `_`。
  - 上传 `contentType`：仅 1–255 个可打印 ASCII，拒绝 CR/LF/控制字符。
  - 本地管理员登录：未知用户执行等价 Argon2、始终校验哈希、限制用户名/密码长度并统一 `invalid_credentials`。
- **本地验证（2026-12-27）**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 通过；`security_api` 6 passed、`auth_api` 4 passed、`m10_features` 2 passed（Webhook 测试显式允许本地回环接收器）；`cloudfile-dav` 5 passed（含 1 个新增路径穿越单元测试 + 2 个 WebDAV 集成测试）；Web `pnpm typecheck`、`pnpm test`（56 passed，含 3 个 PWA 安全断言）、`pnpm build` 通过；OpenAPI 契约 diff 无漂移。
- **CI 验证**：提交 `658e7a2` 通过 GitHub Actions 全量 CI（[run 52044337992](https://github.com/1910965005/cloudfile/actions/runs/52044337992)）：`Rust workspace + integration` 与 `OpenAPI contract + Web` 两个 job 全部成功。残余风险（Webhook DNS 重绑定 TOCTOU、单实例限流、无 MFA/账号锁定、无外部 DAST/渗透测试）见安全测试文档第 4 节。

## 0.7 v0.4 首批：Web 批量操作、PWA、活跃会话、审计导出与搜索索引（方向 A/B/D1/D2/E1）

- **A Web 协作体验（首轮）**：文件列表/网格支持多选，批量移动（同空间，复用单条移动 API）与批量移入回收站；新增批量操作栏与确认对话框，切换目录清空选择。虚拟滚动、IndexedDB 续传、管理后台增强等留待后续迭代。
- **B 搜索升级（首轮）**：迁移 `0015_search_trgm.sql` 启用 `pg_trgm`，为未删除文件/文件夹名称建立 `lower(name)` GIN trigram 索引，加速现有 `GET /api/v1/search` 模糊查询；API 契约不变。全文/标签/收藏/跨空间移动后续。
- **D1 账号安全（首轮）**：新增活跃会话管理 API `GET /api/v1/auth/sessions`、`DELETE /api/v1/auth/sessions/{session_id}`、`POST /api/v1/auth/sessions/revoke-others`；设置页“活跃会话”卡片可查看并撤销其他浏览器会话，写 `auth.session_revoked`/`auth.sessions_revoked` 审计。TOTP/Passkey 后续。
- **D2 Token 与权限（首轮）**：新增平台管理员审计导出 `GET /api/v1/admin/audit/export`（JSON/CSV、时间范围/action 过滤、上限 20000），Web 活动页提供导出按钮；导出请求写 `audit.exported`。
- **E1 PWA**：新增 `web/public/manifest.webmanifest`、`icon-192.png`/`icon-512.png`、静态壳 Service Worker `/sw.js`；生产构建注册，仅缓存静态壳与离线回退，不缓存 API/登录/设备授权/WebDAV/指标/健康检查响应。
- **契约与测试**：OpenAPI 与 `web/src/api/schema.d.ts` 重新生成（新增 4 个路径与 `SessionDto`/`RevokeOthersResponse`/`AuditExportQuery`/`AuditExportResponse`）；新增 `crates/cloudfile/tests/session_audit_api.rs` 覆盖会话列表/撤销/撤销其他/越权 404 与审计导出权限、JSON/CSV 格式、非法 format 400。
- **本地验证（2026-12-27）**：`cargo check --workspace`、`cargo fmt --all -- --check`、`cargo clippy -p cloudfile --all-targets -- -D warnings` 通过；`cargo test -p cloudfile --test session_audit_api` 2 passed（含迁移 `0015_search_trgm.sql`）；Web `pnpm typecheck`、`pnpm test`（53 passed）、`pnpm build` 通过，构建产物包含 `manifest.webmanifest`/`sw.js`/图标；OpenAPI 生成成功；开发栈重启 API 后迁移已应用，实测 `/api/v1/auth/sessions`、`/api/v1/admin/audit/export?format=csv` 与 `pg_trgm` 两个 GIN 索引正常，`/manifest.webmanifest` 与 `/sw.js` 在开发 Web 返回 200。
- **CI 验证**：提交 `e6d837e` 通过 GitHub Actions 全量 CI（[run 52023635252](https://github.com/1910965005/cloudfile/actions/runs/52023635252)）：`Rust workspace + integration` 与 `OpenAPI contract + Web` 两个 job 全部成功。

## 0.6 CLI 输出精简、参数统一与下载/stat 优化（2026-12-27）

- **输出模型（breaking change）**：
  - 新增全局 `--detail`/`-l`；v0.3.0 起默认输出简洁人类可读，`--json` 输出完整 JSON；旧默认 TSV 明细移除；
  - `ls` 默认只输出名称，目录优先并带 `/` 后缀；`--detail` 输出 TYPE/SIZE/UPDATED/ID/NAME 对齐表格；`ll` 等价于 `ls --detail`；
  - `spaces` 默认 `name (kind)`；`versions` 默认版本号/current/pinned/大小/时间；`trash` 默认保留 type/id/name；`share list/stats`、`search`、`activity`、`file-requests`、`directory`、`members`、`config`、`doctor`、同步状态均支持简洁默认 + `--detail` 表格/字段 + `--json`；
  - 上传默认 `uploaded <name>`，下载默认 `downloaded <name> -> <path>`，`--detail` 展开详细字段。
- **`stat` 详情**：后端 `GET /api/v1/files/{id}` 返回可选 `versionCount`（保留版本计数）；CLI `stat` 默认对齐 key/value 展示 kind/name/id/spaceId/parentId/size/contentType/createdBy/createdAt/updatedAt/versionCount（文件夹含 childCount），`--detail` 追加 tenantId/blobId。
- **`upload` 新语法（不保留旧位置参数）**：
  - `upload <local...> --to <space>:<dir>`，或 `upload <local...> --space <space> --dest <dir>`；
  - shell 内支持 `upload <local...> [--to <dir|space:dir>]`，未指定目标时上传到当前远程目录；相对 `--to` 基于当前目录解析；
  - 先校验本地路径存在再解析远端；本地不存在时返回明确的本地 I/O 错误与语法提示；旧 `upload <space> <files...>` 已移除。
- **`download` 优化**：
  - `download <target> [output-dir]`，输出目录默认 `./`；
  - 文件按文件名落盘；文件夹下载创建 `<output-dir>/<folder-name>/` 并保留内部层级；空文件夹创建目标目录并输出明确提示（不再只显示 `0 file(s)`）；
  - `--detail` 输出文件下载明细表，`--json` 增加 `folderName`、`output`（文件夹根）、`empty` 字段。
- **验证**：提交 `8757d06` 通过 GitHub Actions 全量 CI（[run 52009111990](https://github.com/1910965005/cloudfile/actions/runs/52009111990)）：`Rust workspace + integration`（fmt/clippy/全量单元与 SQLx 集成测试，含 CLI 新增上传/下载/stat/输出测试）与 `OpenAPI contract + Web`（OpenAPI/TS schema 漂移、Vitest、Web 构建、Compose 模板校验）全部通过。
- **发布验证**：`v0.3.0` Release workflow 成功（[run 52009666380](https://github.com/1910965005/cloudfile/actions/runs/52009666380)）；[GitHub Release v0.3.0](https://github.com/1910965005/cloudfile/releases/tag/v0.3.0) 含三平台 CLI 归档与 `SHA256SUMS`；GHCR `cloudfile`/`cloudfile-web` 的 `v0.3.0`/`latest` 均匿名 manifest 200（`linux/amd64`）。

## 0.5 CLI 交互式 Shell、设备授权与视觉体验（2026-12-26）

- **CLI-6 交互式 Shell**：
  - 新增 `cloudfile-cli shell [--no-color] [--no-highlight] [--no-history]`，仅 TTY 启动；`reedline` 行编辑、Tab 补全菜单、历史、hint/validator；
  - 提示符 `<displayName>@<space>:<path> $`（非默认 profile 增加 `<profile>/`）；内置 `cd`（含 `cd -`）、`pwd`、`use`、`profile`、`ll`、`history`、`clear`、`help`、`exit/quit`；普通 cloudfile 命令对远程路径按当前目录解析；
  - 默认结果输出与非 shell 完全一致（TSV/JSON/文本）；`ll` 为显式表格命令；历史 `0600`、去重、敏感参数（`--token`/`--password` 等）不落盘；补全覆盖命令/子命令/flag/枚举/profile/space，不做远程/本地路径补全与 Tab 网络请求；执行中 Ctrl-C 可取消当前命令；
  - 明确不做：管道/重定向/`!cmd`、shell rc/alias、主题系统。
- **CLI-7 高亮与错误体验**：
  - 全局 `--color auto|always|never`、`--no-color`，尊重 `NO_COLOR`/`TERM=dumb`；shell 输入行语法高亮（命令、参数、字符串、路径、数字/UUID、未闭合引号）；非 TTY/`--json`/TSV 保持纯文本无 ANSI；
  - `CliError` 增加 `code`/`hint`，TTY 下输出 `error[CODE]: ...` + `help:` 提示；非 TTY 保持原纯文本格式与退出码；`doctor --json`/shell 对 7 天内/过期 token 输出 warning。
- **CLI-8 设备授权登录（全栈）**：
  - 服务端迁移 `0014_cli_device_auth.sql`；API `POST /api/v1/auth/device/authorize`、`POST /api/v1/auth/device/token`、`GET /api/v1/auth/device`、`POST /api/v1/auth/device/approve|deny`；device/user code 仅存哈希、10 分钟过期、一次性兑换、slow_down、限流与审计；API Token 默认 scopes `spaces:read`+`spaces:write`、30 天过期、只存哈希；
  - CLI `login --api-url ...`（打开/打印授权链接、轮询、验证 `/auth/me` 后保存 profile）、`login --token`/`--token-stdin`、`logout`；`--profile`/`--make-default`/`--no-browser`/`--client-name`；失败不覆盖已有 profile；token 不输出/不写历史；
  - Web 新增 `/device` 授权页：未登录跳转登录并回跳、显示当前账号/设备名/scope/有效期、Approve/Deny、Origin/CSRF 保护；`/api/v1/auth/me` 对 API Token 追加 `apiScopes`/`apiTokenExpiresAt`；
  - 明确不做：loopback PKCE、keyring、独立 `cloudfile-cli` 登录 token 存储替代。
- **验证结果**：
  - 提交 `ffce852` 通过 GitHub Actions 全量 CI（[run 51933299890](https://github.com/1910965005/cloudfile/actions/runs/51933299890)）：`Rust workspace + integration`（fmt/clippy/全量单元与 SQLx 集成测试，含新增 `device_auth_api` 2 个集成测试、`login_mock` 3 个登录/Mock 测试、shell 6 个单元测试、`doctor` token 过期提醒测试）与 `OpenAPI contract + Web`（OpenAPI/TS schema 漂移、Vitest 53 tests、Web 生产构建、生产 Compose 模板校验）全部通过；
  - 本地 `cargo fmt --all`、`cargo clippy -p cloudfile -p cloudfile-cli --all-targets -- -D warnings`、`cargo check -p cloudfile-cli --all-targets`、Web `pnpm typecheck` / `pnpm test` / `pnpm build` 通过；
  - 期间补充 CI 失败注解以输出失败测试名与 panic 上下文；另记录到既有 `async_jobs` 集成测试在 CI 偶发失败（与本次变更无关，重跑通过）。
- **发布验证**：统一版本 `v0.2.0` 已发布（Release workflow [run 51935677165](https://github.com/1910965005/cloudfile/actions/runs/51935677165) success）：[GitHub Release v0.2.0](https://github.com/1910965005/cloudfile/releases/tag/v0.2.0) 含三平台 CLI 归档与 `SHA256SUMS`；GHCR `ghcr.io/1910965005/cloudfile`、`cloudfile-web` 的 `v0.2.0`/`latest` 均匿名 manifest 200（`linux/amd64`）。

## 0.4 发布流水线、GHCR 镜像与生产 Compose 组模板（2026-12-26）

- **统一发布流水线**：新增 `.github/workflows/release.yml`（`push.tags: v*`；`workflow_dispatch` 仅构建不推送/不创建 Release）：
  - CLI：Linux x86_64（`cloudfile-cli-linux-x86_64.tar.gz`，Ubuntu 22.04/glibc 2.35+）、Windows x86_64（`cloudfile-cli-windows-x86_64.zip`）、Android arm64-v8a（`cloudfile-cli-android-arm64-v8a.tar.gz`，API 24+ NDK 构建）；
  - GHCR 镜像（linux/amd64）：`ghcr.io/1910965005/cloudfile:<tag>`（含 `cloudfile`、`cloudfile-dav`、`cloudfile-preview`、`cloudfile-cli`）与 `ghcr.io/1910965005/cloudfile-web:<tag>`；tag 支持 `vX.Y.Z` 与稳定版 `latest`，含 `-` 的 tag 为 prerelease；
  - GitHub Release：自动汇总三平台 CLI 归档，生成并校验 `SHA256SUMS`，创建/更新 Release；
  - 服务器镜像 smoke：构建后运行 `cloudfile --version`、`cloudfile cli --version`；Web 镜像 smoke `nginx -v`。
- **生产 Compose 组**（迁移到 `deploy/compose/`，参考 OpenCloud compose 组）：
  - `compose.yaml`：默认**不发布任何宿主机端口**，仅在 Docker 容器网络内部运行；使用 GHCR 镜像（`CLOUDFILE_IMAGE_REPO`/`CLOUDFILE_VERSION` 可覆盖）；保留 Postgres/RustFS 内部健康检查、全 Worker 服务、WebDAV、日志轮转（json-file 10m×3）与卷；
  - `compose.http.yaml`：默认 HTTP edge overlay，仅发布 web `${CLOUDFILE_HTTP_BIND:-0.0.0.0}:${CLOUDFILE_HTTP_PORT:-80}:8080`；
  - `compose.caddy.yaml`：可选 HTTPS edge overlay，默认 TLS 终结者 Caddy（80/443/443udp），`CLOUDFILE_DOMAIN` 必填，`Caddyfile` 反代 `web:8080` 且 `flush_interval -1` 兼容 SSE/WebDAV/流式；web 保持内部网络无冲突；
  - `compose.build.yaml`：可选源码构建 overlay（GHCR 不可用/贡献者离线）；
  - `deploy/compose/.env.example`：简化分组模板；根 `.env.example`（开发）保留；新增 `scripts/init-prod-env.sh` 生成 `deploy/compose/.env`（随机 DB/RustFS/管理员密码、0600、可选 --domain 自动切 https 配置）；
  - 删除旧根 `compose.prod.yaml` 与 `.env.production.example`，迁移文档与 Makefile 目标；CI 新增 HTTP/Caddy/Build Compose 模板 `config -q` 校验。
- **文档更新**：重写 `docs/deployment.md` 与 Wiki `Deployment-Guide`（发布/GHCR/Compose 组/HTTPS/备份/升级），同步 CLI-Guide、Development-Guide、Home、Architecture-Overview、INDEX、PROJECT、Release-Notes。
- **验证与修复**：提交 `0e9669b` 与发布收尾提交 `404e83c` 均通过全量 CI（[run 51911782054](https://github.com/1910965005/cloudfile/actions/runs/51911782054)）；期间修复 `cloudfile-cli` 的 rustls 加密提供者与工作区 `aws-lc-rs` 冲突（恢复 `hyper-rustls` 默认特性），补充 release workflow `--locked`/prerelease `latest` 控制/workflow_dispatch 本地镜像 smoke，Caddy 日志轮转，以及 `init-prod-env.sh` 无 openssl 环境的随机数回退。
- **首发发布 `v0.1.0`**：[GitHub Release](https://github.com/1910965005/cloudfile/releases/tag/v0.1.0) 已发布，包含 `cloudfile-cli-linux-x86_64.tar.gz`、`cloudfile-cli-windows-x86_64.zip`、`cloudfile-cli-android-arm64-v8a.tar.gz` 与 `SHA256SUMS`；GHCR `ghcr.io/1910965005/cloudfile`、`ghcr.io/1910965005/cloudfile-web` 的 `v0.1.0`/`latest`（`linux/amd64`）已推送并设为 public，已验证匿名 manifest 拉取可用，OCI labels 含 source/revision/version。发布 workflow 成功（[run 51908804037](https://github.com/1910965005/cloudfile/actions/runs/51908804037)）；过程修复了 GitHub Release job 下载 buildx artifact 导致解压失败及缺少 git checkout 两个问题（`1760640`、`28155c9`）。
- **未做/后续**：Nginx TLS overlay、外部 DB/S3 overlay 与多架构镜像后续评估；当前发布首发 `linux/amd64`、CLI Linux/Windows x86_64 与 Android arm64-v8a。

## 0.3 cloudfile-cli 独立化与 CLI-1 ~ CLI-5 首期（2026-12-26）

- **CLI 独立拆分**：新增独立 crate/二进制 `crates/cloudfile-cli`（`cloudfile-cli`）；删除服务端 `cli.rs` 模块与 `cloudfile::cli` 库导出，服务端不再内置 CLI 实现。
- **自动发现**：`cloudfile cli ...` 按 `CLOUDFILE_CLI_BIN` → 同目录 `cloudfile-cli(.exe)` → `PATH` 查找独立二进制，透传全部参数/标准流并原样返回退出码；未找到时输出明确错误。新增 `crates/cloudfile/tests/cli_delegate.rs` 覆盖环境变量、同目录、PATH 与缺失场景。
- **CLI-1 工程稳定与脚本友好**：
  - 全局选项：`--api-url/--token/--token-stdin/--profile/--config/--json/--quiet/--verbose/--no-progress/--dry-run/--timeout/--retries`（可前后置）；
  - JSON 配置 + 多 profile（Linux/Android `~/.config/cloudfile/config.json`、Windows `%APPDATA%\cloudfile\config.json`；Unix `0600` 原子写）；`config path|list|get|set|use|remove`；Token 优先级 `--token`/`--token-stdin` > `CLOUDFILE_API_TOKEN` > profile；Token 掩码不回显；
  - stdout 仅结果、默认 TSV / `--json` JSON；统一退出码 0/1/2/3/4/5/6/7/8/9；幂等请求重试与 429 `Retry-After` 退避，POST 不自动重试；
  - `doctor` 检查 system-info/auth-me/capabilities/spaces/healthz；`completion bash|zsh|fish|powershell|elvish` 输出补全模板。
- **CLI-2 API 对齐命令**：空间 UUID/名称解析、`space:path` 路径解析（后端 `folders/resolve` + 父目录条目精确匹配）；`ls/stat/mkdir（含 --parents）/rename/move/copy/copy-job/copy-cancel`；回收站 `trash list|purge|restore|clear|batch` 与单条 `remove/restore`；`versions/download-version/restore-version/delete-version`；`share create|list|revoke|stats|unlock`（M11 密码/次数/固定版本/解锁）；`search/activity/file-requests/directory/members`。
- **CLI-3 传输引擎**：`upload` 支持 `--mode auto|proxy|direct`（预签名直传，服务端未启用时允许回退）、CRC64NVME Base64 校验和绑定预签名、单次/分片、`--transfers` 并发分片/文件/下载、`ListParts` 断点续传、`--resume <uploadId>`、失败提示续传 ID、递归目录上传保留结构；`download` 支持 Range 续传、文件夹递归与并发、大小校验；`--dry-run` 预演。
- **CLI-4 本地同步引擎**：`sync pull|push|status|watch` + `sync snapshot|changes`；状态文件（默认 `<localDir>/.cloudfile-sync.json`）保存 opaque 游标/代次/节点表/远端根/本地文件 size+mtime；snapshot 分页 + changes 增量；`410 sync_reset_required` 自动全量重建；pull 使用 `.cloudfile-part` 临时文件后原子替换、`--delete` 仅删除已跟踪路径；push 创建缺失目录、新文件上传、已有文件上传新版本、`--conflict skip|overwrite|rename`、远端新版本不覆盖、`--delete` 仅将已跟踪且本地缺失的远端节点移入回收站；watch 轮询+Ctrl-C 优雅退出；状态原子写。
- **CLI-5 契约/生态/三平台**：OpenAPI 路径覆盖由 Mock/真实 API 集成测试约束；`scripts/build-cli.sh`（host/linux-musl/windows-gnu/android-aarch64/android-termux）与 `.github/workflows/release.yml`（统一 `vX.Y.Z` tag 构建 Linux/Windows/Android arm64-v8a 产物与 GHCR 镜像并创建 GitHub Release）；[CLI 使用指南](CLI-Guide.md) 与 [cloudfile-cli 架构与接口规范](../cli-architecture.md) 重写。
- **测试**：CLI 单元测试（配置掩码/HTTP 错误映射/CRC64 向量/Content-Type/目标解析）；Mock 服务集成测试（503 重试、401/404/409/网络退出码、tokio 多线程 server、Token 优先级、`--token-stdin`、配置读取）；真实 API 集成测试（配置/profile、路径/目录/stat/rename/move/copy、单次/分片/代理/直传/续传/版本、递归上传下载、分享 M11、异步文件夹复制 job、搜索/活动/文件请求/目录/成员、回收站批量+清空、sync pull/push/status/增量/410 恢复/dry-run）；`cloudfile cli` 自动发现 4 项测试。
- **行为变更**：`cloudfile cli` 不再由服务端二进制内置执行，需要可用的 `cloudfile-cli`（同目录或 PATH 或 `CLOUDFILE_CLI_BIN`）；旧 `cloudfile cli sync <space>`、`share file <id>` 等首期语法调整为子命令（`sync snapshot/changes/pull/...`、`share create file ...`）。
- **验证结果**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p cloudfile-cli`（6 单元 + 1 真实 API 集成 + 2 Mock = 9 passed）、`cargo test -p cloudfile --test cli_delegate`（4 passed）本地通过；提交 `9e60cd5` 的 GitHub Actions 全量 CI（run 51893396610）两个 job 全部成功。
- **未实现/后续**：`sync watch` 仍为轮询（无 SSE/文件事件/FUSE 挂载）、无后台守护进程、无 keyring/OIDC 设备登录、无三方文本合并；Android 以 Termux/NDK 构建为主；发布流水线需手动触发或 tag。

## 0.2 v0.9 文档与接口契约加固（2026-12-26）

- 架构文档升级到 v0.9：新增“实现收敛、接口加固与下一阶段边界”章节（已实现能力矩阵、进程/队列拓扑、接口契约约定、数据与事务完整性、Web 交互加固、下一大进程边界），并修正共享/WebDAV/文件版本/异步清理章节中过期的“规划”状态。
- 新增 [API 契约与接口规范](../api-contract.md)：统一认证/scope、错误码、分页/排序、202 异步 job/batch 状态机、能力 Token 404 语义、密码解锁、Webhook 签名、SSE、端点目录与契约变更流程；OpenAPI 与 `web/src/api/schema.d.ts` 仍为字段级唯一真相。
- 决策记录新增 C1-C7（队列隔离、删除引用完整性、契约单一来源、文档/Wiki 入口、Web 体验、M11 范围、安全审计边界）；设计与工程标准升级 v0.9（WebDAV 已实现、队列拓扑、API 契约/安全/文档标准、布局健壮性）。
- 文档体系重构：`docs/INDEX.md`、`docs/wiki/Home.md`、项目规划、路线图、API 指南、共享/用户/管理员/开发/快速开始/运维/FAQ/发布说明统一到 v0.9 基线与 M11 状态；根目录与 `docs/` 不保留 `README.md`。
- 接口定义与质量门禁：所有 API 端点统一登记在 `openapi/openapi.json`、`crates/cloudfile/src/openapi.rs` 与契约测试；后续 M11 新端点必须同步生成 OpenAPI/Web schema 并更新 API 契约文档。

## 0.2.1 M11 共享安全与内部授权管理首期（2026-12-26）

- 数据库迁移 `0013_share_security_authorization.sql`：`share_link` 增加 `password_hash`、`max_downloads/download_count`、`max_views/view_count`、`pinned_version_id`（外键 `ON DELETE SET NULL`）；新增 `share_access_session`（仅存访问会话 token 哈希、过期时间）；增加用户/团队/授权/成员查询索引。
- 公开分享安全（7.1 首期）：
  - 创建分享支持 `password`（4–128 字符，Argon2id 哈希）、`maxDownloads`、`maxViews`、`pinnedVersionId`（仅文件分享且版本必须属于该文件）。
  - 新增 `POST /api/v1/public/shares/{token}/unlock`：校验密码后创建默认 30 分钟访问会话（`CLOUDFILE_SHARE_ACCESS_MINUTES`，5–1440），返回一次性访问 token 并设置按分享区分的 HttpOnly Cookie `cf_share_<prefix>`；非浏览器客户端可用 `X-Share-Access`。密码错误返回 401 `invalid_share_password` 并写审计；未带有效会话返回 401 `share_password_required`；撤销链接清除会话。
  - 访问次数在元数据读取时原子校验/递增；下载次数在文件内容/子项目/归档请求开始时原子校验/递增；次数耗尽、过期、撤销、节点不可用统一 404（不泄露原因）。
  - 固定版本分享按固定版本的大小/类型/blob 返回；手工删除被活跃分享固定的历史版本返回 409 `conflict`，`version.cleanup` 自动清理跳过固定版本；撤销后即可删除。
  - `GET /api/v1/shares/public-links` 与单节点链接列表返回 `passwordProtected`、`maxDownloads/downloadCount`、`maxViews/viewCount`、`pinnedVersionId/pinnedVersionNo`、`lastAccessedAt`，不返回密码哈希/明文。
  - 新增 `GET /api/v1/public/shares/{token}/manifest?format=json|aria2`：递归文件清单（路径/大小/类型/下载 URL）或 aria2 输入文本（`out=相对路径`），仅文件夹分享、受条目/字节上限、密码访问会话与限流约束；不读取对象内容。
- 内部共享与成员管理（7.2 首期）：
  - 新增最小目录查找 `GET /api/v1/directory/users?q=&limit=`（同租户活跃用户）与 `GET /api/v1/directory/teams?q=&limit=`（当前用户所属团队）；新增 `GET /api/v1/spaces/{space_id}/members`（空间成员可见）。
  - `/shares?tab=outgoing`：节点授权支持内联调整权限（viewer/editor/admin）；新增“添加节点授权”表单（目录查找选择用户/团队）；“团队空间成员”区支持选择可管理的团队空间、列出成员、通过用户查找添加、调整角色、移除，至少保留一名所有者的冲突按错误提示。
  - 文件详情分享对话框新增公开分享密码/次数/固定版本选项与内部节点授权区（列出/添加/调整/移除，非管理员显示无权限说明）。
  - `/shares?tab=public` 显示密码保护、访问/下载计数与上限、固定版本、最近访问；`/s/{token}` 支持密码解锁表单（错误密码提示、解锁后自动加载内容）和文件夹清单链接。
- 安全/审计：新增 `share_link.unlocked`、`share_link.unlock_failed` 审计；`share_link.downloaded` 记录固定版本信息；公开响应 `Cache-Control: private, no-store`/`nosniff`；权限/成员写入沿用领域函数并发送 `access_changed`。
- 真实验证：迁移 `0013` 应用成功，API/Worker 重启后 `/readyz=ready`；真实 HTTP 冒烟覆盖未解锁 401/错误密码 401/解锁成功/元数据与下载计数/固定版本大小/下载次数耗尽 404/固定版本删除 409/撤销后版本可删 204/文件夹 manifest JSON+aria2/目录用户（含无邮箱本地管理员）/空间成员/回收站清理/Vite 公开页代理 200。
- 暂未实现：水印/二维码、访问分析图表、分享设置修改 API、文件请求管理 UI/审核、Webhook 管理 UI 与通知渠道。

## 0.1 v0.8 首批实现进展（已完成首期）

## 0.1 v0.8 首批实现进展（进行中）

- 已实现公开分享统一下载端点 `GET /api/v1/public/shares/{token}/download`：文件字节/文件夹流式 ZIP（默认）/tar.gz；支持 `entry`、`path`（严格防越界，与 entry 互斥）、`format`；限制最大条目/大小；生产 Web Nginx 与 Vite 开发代理支持 `/s/{token}/download` 转发及 `/s/{token}?download=1` 302 兼容重定向（生产配置）。
- 已实现内部共享基础 API：`GET /api/v1/shares/received`、`/api/v1/shares/outgoing`、`/api/v1/shares/public-links`、`GET /api/v1/grants/{node_type}/{node_id}`；新增 `GET /api/v1/folders/{folder_id}/path` 返回授权边界内可达面包屑（共享根截断，不暴露无权祖先）。
- Web 新增 `/shares` 共享总览页面（与我共享/我共享的/公开链接 tabs、团队共享空间、共享节点打开/下载、撤销授权与公开链接确认）；分享对话框增加 CLI 下载链接；`/s/{token}` 页面使用统一 `/s/{token}/download`（含目录内文件/子目录/当前目录 ZIP/tar.gz 下载）；文件页支持以共享授权根浏览（只读显示共享目录边界）。
- 测试：`share_links`（下载 zip/tar.gz/entry/path/越界/格式/文件分享）、`shares_internal`（received/outgoing/public-links/grants/path 边界/权限）新增通过；Web 33 个 Vitest 通过。
- 已实现文件多版本首期：迁移 `0009_file_versions.sql`（`file_version` 全版本表、`file.current_version_id/current_version_no`、`upload_version_target`、现有文件回填 v1）；新版本上传复用上传会话（`CreateUploadRequest.targetFileId`，支持中转/直传/分片/续传）；提交事务生成新版本并切换当前指针/同步/审计/配额；`GET/POST/DELETE /api/v1/files/{id}/versions...`（列表/获取/恢复生成新版本/下载/删除历史）；所有保留版本逻辑计入配额，回收站永久删除与配额对账覆盖版本；Worker sweep 按默认 10 个/90 天策略清理历史版本（`file.version_pruned`）；Web 文件详情抽屉版本历史时间线（当前/历史、下载旧版本、恢复确认、删除历史确认、上传新版本对话框），`@cloudfile/upload-core` 支持 `targetFileId`；后端 `versions` 集成测试与 Web 35 个 Vitest 通过。
- 已实现 WebDAV 网关首期：新增独立 crate/二进制 `cloudfile-dav`（独立容器 `dav`，复用 PostgreSQL/S3/领域库），支持 `/dav/`、`/dav/me`、`/dav/spaces/{spaceId}`；仅 API Token Basic（用户名=显示名称/邮箱/本地用户名）或 Bearer，拒绝 Cookie；scope `spaces:read`/`spaces:write` + viewer/editor + 独立限流（429）；协议 `OPTIONS/PROPFIND(Depth 0/1/infinity 上限)/GET/HEAD(Range/ETag/If-None-Match)/PUT(流式写入/覆盖生成新版本/配额 507)/MKCOL/DELETE(进回收站)/MOVE/COPY(文件、同步小目录)/LOCK/UNLOCK`；迁移 `0010_dav_locks.sql` 持久化 `dav_lock`（哈希令牌、exclusive/shared、超时/刷新/过期懒惰清理 + Worker sweep）；`GET /api/v1/system/capabilities` 通过 `CLOUDFILE_DAV_ENABLED` 与内部 `/readyz` 探测返回真实启用状态；Web `/settings/webdav`（设置页入口、未启用提示、真实端点复制、内嵌 Token 创建/一次性显示、真实 PROPFIND 连接检查、Windows/macOS/rclone/Cyberduck/Office/curl 指引与安全提示）；开发/生产 Compose 增加 `dav` 服务，Nginx `/dav/` 反代（关闭缓冲）与 Vite 代理，生产 Rust 镜像构建 `cloudfile-dav`；新增 WebDAV 集成测试（协议/锁/版本/回收站/配额/权限/跨租户/限流/Token scope）与 Web 设置页测试。
- 已实现 Rust CLI 首期：`cloudfile cli` 使用 API Token + 公开 REST API（不直连数据库/对象存储、不用 Cookie），支持 `whoami/spaces/ls/mkdir/upload/download/trash/remove/restore/versions/restore-version/share/sync`；上传走服务端代理会话（单次/分片、`--resume` 续传、`--target-file` 上传新版本），下载支持 `--resume` Range 续传，复杂结果输出 JSON，列表命令输出 TSV；新增 `cli` 单元测试与 [Rust CLI 使用指南](CLI-Guide.md)。CLI 直传快捷流程、对容器 API 的自动化集成测试、桌面端 SDK 仍待后续。
- WebDAV 首期暂未支持：`PROPPATCH`/死属性、跨空间 MOVE/COPY、>5 GiB 分片 PUT、桌面客户端（Windows/macOS/rclone/Cyberduck/Office）手工验收（协议级集成测试已通过）。
- CI 更新：GitHub-hosted `ubuntu-latest` 工作流新增 `workflow_dispatch`、`CLOUDFILE_S3_PUBLIC_ENDPOINT=http://127.0.0.1:9000`，并将 RustFS 健康等待前置到测试之前；后端 job 超时放宽至 45 分钟，便于新 crate/集成测试运行。仓库转为公开后可直接使用 GitHub-hosted standard runners 免费运行重型 CI，临时 self-hosted smoke/verification 工作流已移除。
- 已实现 M9 首期：迁移 `0011_async_copy_trash.sql`（`copy_job`、`folder.staging_job_id`、`trash_batch`/`trash_batch_item`）；文件夹异步复制 `POST /api/v1/folders/{id}/copy`、`GET /api/v1/copy-jobs/{id}`、`POST .../cancel`（202/进度/取消/目标冲突 fail|rename/staging 隐藏根原子改名/配额预占结算释放/同步审计/失败批量清理）；回收站批量 `DELETE /api/v1/trash`、`POST /api/v1/trash/purge`、`POST /api/v1/trash/restore`、`GET /api/v1/trash/batches/{id}`（逐项结果/失败不吞错）；S3 增加 `copy_object`/`delete_objects`，单文件复制与文件夹复制使用服务端复制并回退 GET/PUT；Worker 新增 `copy.tree`、`trash.purge`、`trash.purge_batch`、`trash.restore_batch`，过期回收站 sweep 仅入队；任务归档清理、`worker-copy` 隔离 copy 队列、copy/trash 指标；Web 文件夹“复制到…”异步进度/取消与回收站多选批量恢复/永久删除/清空；新增 `async_jobs` 集成测试覆盖复制成功/冲突/rename/配额/取消/权限与批量 purge/restore/clear/过期调度/批量删对象，Web Vitest 41 通过。
- 已实现 M10 首期：迁移 `0012_file_requests_search_activity_webhooks.sql`；文件请求管理 API（`POST/GET /api/v1/spaces/{id}/file-requests`、`GET/DELETE /api/v1/file-requests/{id}`）、公开 API（`GET /api/v1/public/file-requests/{token}`、创建/提交上传会话）与 Web `/r/{token}` 提交页（token 哈希、过期/撤销、maxFiles/maxTotalBytes/maxFileBytes/允许类型、配额与审计、单文件代理上传）；搜索 `GET /api/v1/search`（名称/空间/类型/所有者/时间/大小过滤，成员空间可见性）与 Web `/search` 页面；活动时间线 `GET /api/v1/activity`（基于审计日志按租户/空间过滤）与 Web `/activity`；Webhook `GET/POST /api/v1/webhooks`、删除、投递查询（平台管理员）、HMAC-SHA256 签名、任务队列 `webhook.deliver`（`scan` 队列、重试/死信）与审计事件自动分发；Compose 新增 `worker-scan`；新增 `m10_features` 集成测试（公开文件请求限制/上传/撤销/审计、搜索过滤/隔离、活动权限、Webhook 签名投递）与 Web 测试（全局搜索/活动/公开文件请求页），Web Vitest 44 通过。
- Web 界面细节修复：文件页新增“当前位于”位置显示与可编辑路径输入（`GET /api/v1/spaces/{id}/folders/resolve?path=` 支持 `/a/c/dd` 快速跳转与 `/` 返回根目录）；目录读取不再因路径查询失败而整体报错；详情抽屉按内容类型/扩展名显示友好类型（视频/音乐/PPT/Word/Excel/PDF/图片/压缩包/文本/目录等）、父目录显示为 `/` 或 `/a/c/b`、节点 ID 按类型显示“文件 ID/目录 ID”；管理后台配额输入支持字节/KB/MB/GB 单位并自动选择合适单位，配额使用率超过 100% 时如实显示（如 200%）且进度条封顶；Web Vitest 48 通过。
- Web 体验与回收站修复（二轮）：长文件名在列表/网格/详情/搜索页省略与换行约束不再溢出；文件页将原空间面包屑与“当前位于/路径跳转”合并为单一位置栏（面包屑可点击、编辑路径切换输入，支持 `/` 返回根目录）；登录页简化为居中卡片，仅保留品牌、登录方式与“控制面/对象存储”紧凑状态提醒；搜索结果显示区分文件类型图标与类型列，支持点击名称/“详情”进入所在目录并打开文件详情抽屉；修复回收站永久删除含上传文件的文件夹因 `upload_session_parent_same_space` 外键 500 的问题（清理前终止/解绑对应上传会话、释放预留配额并入队清理）；移动端侧边栏使用 `100dvh` 与安全区 padding，Android Chrome 地址栏变化时退出登录与底部账户区完整可见。
- 首期已完成；仍待后续：公开分享水印/二维码与访问分析图表、内部共享更完整用户/团队后台、文件请求管理 UI/审核与更强匿名限流、搜索全文/trigram 索引、Webhook 管理 UI/通知渠道、Rust CLI 直传/集成测试与 SDK/桌面端。

## 0. 历史基线：v0.8 设计与文档基线（2026-12-25，已由 M6-M11 落地）

当时确认并文档化（后续已按 M6-M11 首期实现，保留历史记录）：
- 共享分层与路由：内部共享 `/shares`（received/outgoing/public、授权边界）、公开只读 `/s/{token}` 与 `/s/{token}/download`（文件/zip/tar.gz、`entry`/`path`/`?download=1`、manifest 规划）。
- 文件多版本：`file_version`、恢复生成新版本、保留版本计配额、默认保留 10 个/90 天、版本清理与 Web 版本历史。
- WebDAV 网关：独立 `cloudfile-dav`（只做 WebDAV；不做 S3/SFTP/FTP/SMB/NFS 网关），`/dav/spaces/{spaceId}`、`/dav/me`，Token/应用密码，协议/锁/流式，Web `/settings/webdav` 配置引导。
- 异步复制与清理：文件夹复制 job、回收站批量/清空、高性能异步清理（拆批/短事务、S3 批量/复制、队列隔离、任务归档/指标）。
- 优先完善 7.1-7.6（公开分享增强、内部共享完善、文件请求 `/r/{token}`、后端搜索、WebDAV+CLI、活动/Webhook 通知）；E2E 暂不纳入。
- 新增/更新文档：[设计与工程标准](../design-standards.md)、[共享与 WebDAV 架构](../sharing-webdav-architecture.md)、[文件版本架构](../file-versions-architecture.md)、[异步复制与清理架构](../async-copy-cleanup-architecture.md)、[共享操作指南](Sharing-Guide.md)、[WebDAV 连接指南](WebDAV-Guide.md)，以及架构/决策/路线/Web 指南 v0.8 更新。

## 1. 当前主干与标签

| 顺序 | 标签 | 提交/说明 |
| --- | --- | --- |
| 架构基线 | `arch-v0.1` ~ `arch-v0.7` | 架构文档与决策基线里程碑 |
| 阶段 6 | `stage6-complete` | 生命周期 Worker、清理/配额对账、运维摘要 |
| 阶段 7 | `stage7-preview` | 预览首期（图片 sm/md、独立预览 Worker、API、cleanup） |
| 阶段 10 | `stage10-sync` | 变更流/游标同步/SSE/compaction/prune |
| 阶段 9 | `stage9-web` | Web UI Phase 1（应用壳、路由、Fluent 主题、文件页） |
| 阶段 7E | `stage7e-pack` | 预览 pack 阈值封口、Range 读取、空 pack GC、LRU 缓存 |
| 阶段 8 | `stage8-hardening` | 指标、请求 ID、限流/并发保护、配额 API、运维手册 |
| 阶段 11 首期 | `stage11-collab` | 回收站、分享链接、文件复制、Web 协作/设置/管理 UI、upload-core 包化 |

> 当前最新提交以 `git log --oneline -10` 为准；详细提交历史见仓库。

## 2. 已交付能力摘要（截至 2026-12-25）

### 核心后端
- 身份/权限：OIDC PKCE、本地管理员、应急模式、会话 Cookie、API Token（哈希存储）、租户/用户/团队、个人/团队空间、空间成员角色、节点授权、审计。
- 文件与传输：空间/目录/文件元数据 CRUD、移动（同空间）、文件复制（同租户）、单次/分片上传、中转/直传、分片续传、代理/预签/Range 下载、配额预占/结算/释放/对账。
- 预览：独立预览 Worker、图片 `sm`/`md`（WebP lossless 优先/JPEG 回退）、EXIF 处理、输入限制、状态/内容 API、stale/cleanup、7E pack 封口/Range 读取/GC、API 进程 LRU 缓存。
- 同步：`sync_change`/`space_sync_state`、快照/游标增量（`v1:<generation>:<seq>`）、410 reset、SSE 唤醒、compact/prune 维护。
- 回收站：文件/文件夹子树软删除（`trash_batch`）、恢复、永久删除、保留期 Worker 自动清理；保留期占用配额直到 purge；释放配额/清理 blob/预览/审计/同步。
- 分享：只读公开分享链接（token 仅存 SHA-256 哈希、过期/撤销/审计/公开限流），文件与文件夹公开只读 API。
- 生产加固：`/metrics`、`x-request-id`、分类令牌桶限流（429+Retry-After）与并发槽（503）、管理员空间配额列表/查询/更新、应急模式 API、运维摘要。

### Web
- TanStack Router 应用壳：`/login`、`/`、`/files`、稳定 ID 空间/目录路由、`/trash`、`/s/{token}`、`/settings`、`/admin/overview`、`/admin/quota`、`/admin/emergency`。
- Windows Fluent 语义 Token 主题（light/dark/system、首屏无闪烁），Material 3 / Apple HIG Token 包占位。
- 文件页：列表/网格及偏好记忆、面包屑、本地搜索过滤、排序、新建文件夹、上传抽屉、页面拖拽覆盖层、下载、缩略图、预览灯箱（上一张/下一张/键盘/重试）、详情抽屉、重命名、移动、复制、分享、移入回收站确认、操作菜单、Toast、权限感知、响应式导航。
- 设置：账户、主题、API Token（一次性明文/撤销）、上传偏好。
- 管理：运维总览、配额管理、应急模式。
- 协作：回收站恢复/永久删除、分享对话框/公开只读页、文件复制。
- `@cloudfile/upload-core` workspace 包独立化。

### 部署与运维
- 开发 Compose（`app` profile）与生产 Compose（`deploy/compose/compose.yaml`）。
- 生产 Web 镜像（Nginx 静态 + SPA fallback + `/api` 反代 + 安全头 + gzip + 流式无缓冲）与生产 Rust 非 root 镜像。
- `deploy/compose/.env.example`、`docs/deployment.md`、`docs/operations.md`、Wiki 操作手册、项目规划与成本文档。
- 备份/恢复指南、故障排查、告警建议、发布/回滚流程。

## 3. 数据库迁移

| 版本 | 文件 | 变更 |
| --- | --- | --- |
| 0001 | `0001_task_queue.sql` | 任务队列 |
| 0002 | `0002_identity_and_spaces.sql` | 身份/团队/空间/元数据/blob/授权/Token/审计 |
| 0003 | `0003_oidc_login_flow.sql` | OIDC 流程 |
| 0004 | `0004_upload_sessions.sql` | 配额/上传会话/台账 |
| 0005 | `0005_preview_assets.sql` | 预览资产/pack |
| 0006 | `0006_sync_changes.sql` | 同步状态/变更日志 |
| 0007 | `0007_trash.sql` | 回收站批次/删除者/索引 |
| 0008 | `0008_share_links.sql` | 公开分享链接 |
| 0009 | `0009_file_versions.sql` | 文件多版本与当前版本指针 |
| 0010 | `0010_dav_locks.sql` | WebDAV 持久化锁 |
| 0011 | `0011_async_copy_trash.sql` | 异步复制 job 与回收站批量 |
| 0012 | `0012_file_requests_search_activity_webhooks.sql` | 文件请求、搜索索引、Webhook 与投递 |
| 0013 | `0013_share_security_authorization.sql` | M11 分享密码/次数/固定版本/访问会话与授权查询索引 |

迁移启动时自动幂等执行；升级前请备份数据库与对象存储。

## 4. 行为变更与升级注意

- **删除 → 回收站**：HTTP `DELETE /api/v1/files/{id}` 与 `/api/v1/folders/{id}` 不再立即释放配额/清理 blob/预览，而是移入回收站；配额保留到永久删除/保留期过期清理。旧内部 `metadata::delete_file/delete_folder` 保留为 legacy 测试路径。升级客户端/集成方需按新语义处理 `GET /api/v1/trash`、恢复/永久删除接口。
- **文件夹删除**：现在会连同子树一起移入回收站，不再要求文件夹为空；恢复/永久删除作用于整棵子树。
- **回收站列表/恢复/永久删除** 需要相应 scope；公开分享访问走独立下载类限流。
- **生产 Web 部署**：建议使用 `deploy/compose/` Compose 组与 GHCR 生产镜像；旧 `web-dev` 仅用于开发。
- **`upload-core` 路径**：源码从 `web/src/upload-core` 移至 `web/packages/upload-core`，包名 `@cloudfile/upload-core`；外部引用需更新导入路径。
- **限额/限流**：API 默认启用进程内限流（一般 1200/min、auth 60/min、upload/download 600/min、preview 1200/min，并发槽 256）；可通过环境变量调整或关闭。

## 5. 当前未实现/后续路线（摘要）

1. 公开分享水印/二维码、访问分析图表；文件请求管理 UI/可选审核与更强匿名限流；Webhook 管理 UI 与站内/邮件/IM 通知渠道
2. 视频/PDF/Office 预览、未知大小流式上传、内容扫描/去重
3. 搜索全文/标签/收藏（`pg_trgm` 名称索引已在 v0.4.0 交付）；WebDAV `PROPPATCH`/跨空间 MOVE/COPY/>5 GiB PUT 与桌面客户端手工验收
4. Web TanStack Virtual、IndexedDB 续传持久化、管理员任务重放/审计检索 UI（批量选择/操作已在 v0.4.0 交付）
5. OpenAPI SDK、Tauri 2 桌面端（PWA 已在 v0.4.0 交付；Rust CLI 首期已实现，直传/自动化集成测试待补）
6. `cargo nextest`、SBOM/cosign、运行时扫描与自动化告警；`cargo deny` 与当前源码镜像扫描已在 F0/v0.5.9 进入 CI。v0.5 冻结项与未验收实现见 [STATUS.md](../STATUS.md)。M17 可观测性 A（OTel/Grafana/告警模板）已取消；Playwright E2E 暂缓

详细任务拆分见 [项目详细规划](../project-planning.md)。

## 6. 验证记录

### 2026-12-26 当前验证基线
- [x] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`（通过）
- [x] M11 后端定向测试：`m11_sharing`（密码解锁/Count/固定版本/清单/目录与成员）、`share_links`、`shares_internal`、`versions`、`api` 全部通过
- [x] M9/M10 定向回归：`async_jobs`（含文件夹 purge 解绑上传会话回归）、`worker`、`m10_features` 通过
- [x] Web `pnpm typecheck`、`pnpm build`、`pnpm test`（通过：51 passed，2 个测试文件；新增密码分享/解锁/内部授权/成员管理测试）
- [x] 开发栈真实 HTTP 冒烟：搜索/活动/共享/回收站/能力探测/目录路径解析/上传/版本 200；文件夹异步复制成功；回收站含上传文件文件夹批量永久删除 `succeeded`（4/4，释放 11 字节）；M11 密码解锁/次数/固定版本/manifest/目录与成员 API 冒烟通过
- [x] **GitHub Actions 全量 CI 通过**（提交 `e4e9a17`，[run 51862860456](https://github.com/1910965005/cloudfile/actions/runs/51862860456)）：
  - `Rust workspace + integration`：format、clippy、Wait for RustFS、`cargo test --workspace --all-targets`（含全量 SQLx 集成测试）、`cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture` 全部成功
  - `OpenAPI contract + Web`：OpenAPI 契约漂移检查、TypeScript schema 漂移检查、Web tests（51 passed）、Web build 全部成功

### 2026-12-25 全量验证结果
- [x] `cargo fmt --all -- --check`（通过）
- [x] `cargo clippy --workspace --all-targets -- -D warnings`（通过）
- [x] `cargo test --workspace --all-targets`（通过：**74 passed, 0 failed, 1 ignored**）
  - 执行环境说明：在 `api` 容器内跑全量测试时需覆盖 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000`（`api` 服务默认值指向宿主机端口供浏览器直连，容器内 `download` 测试的 curl 会访问不到 `127.0.0.1:9000`）。
  - 首次运行暴露的两处旧测试/环境问题已修复：`download` 测试的 S3 public endpoint 环境变量；`spaces_api` 对“非空文件夹删除返回 409”的过时断言改为回收站子树移入/恢复验证。
  - 覆盖：cloudfile 单元 19 + 集成/api/auth/copy/download/identity/metadata/oidc/ops/preview/readiness/share/spaces/sync/task/trash/upload/worker 等 55，preview_worker 3，cloudfile-storage 单元 1；另 storage 集成 `rustfs` 测试默认 ignored。
- [x] `cargo test -p cloudfile-storage --test rustfs -- --ignored --nocapture`（通过：1 passed；覆盖 >16 MiB 单次 PUT CRC64NVME、分片全对象校验、预签名 PUT/GET、CORS preflight、预签名 UploadPart/abort、delete/404）
- [x] OpenAPI 契约漂移检查（`openapi/openapi.json` 生成一致）
- [x] Web schema 漂移检查（`web/src/api/schema.d.ts` 生成一致）
- [x] Web `pnpm typecheck`、`pnpm build`、`pnpm test`（通过：30 个 Vitest 测试，2 个测试文件）
- [x] `deploy/compose/` Compose 组模板 `config -q`（HTTP/Caddy/Build overlay 通过）
- [x] 生产 Web 镜像构建与 SPA/headers 冒烟（镜像构建成功；`/files/space/...`、`/settings`、`/admin/overview` 返回 200 HTML；`/metrics`、`/dav/*` 返回 404；安全响应头与缓存头生效）

> 全量测试命令（推荐）：
> ```bash
> sudo docker compose exec -T -e CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000 api \
>   cargo test --workspace --all-targets
> ```
> 或使用 tools 服务：`make rust-test`。
