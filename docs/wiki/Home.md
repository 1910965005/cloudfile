# cloudfile Wiki · 操作手册首页
> **v0.12.1 发布准备中**：访问审计去重、预览/下载拆分、节点 UUID 搜索、全站 hover/复选框统一与安卓 WebDAV/导航修复（零新增迁移），PR #96–#97 已合并全绿，待打 tag 与 Release 验收；详见 [v0.12.1 验收](../v0.12.1-acceptance.md) 与 [PROGRESS.md](../../PROGRESS.md)。上一正式版本 `v0.12.0`（Release run `53255970541`）。
>
> **v0.12.0 已发布**：大 A+B（全格式在线预览、文件请求中心与二维码、Admin Webhooks/Audit、`>100` 虚拟滚动与 IndexedDB 续传，零新增迁移）已完成发布验收（tag `bd0b17e`，Release run `53255970541`）；详见 [v0.12.0 验收](../v0.12.0-acceptance.md) 与 [PROGRESS.md](../../PROGRESS.md)。上一正式版本 `v0.11.4`（Release run `53144577097`）。
>
> **v0.10.0 已发布（历史版本）**：方向 1 基础批次（共享 Rust 客户端内核、CLI「内核库 + 外壳」拆分与同步状态 v2、Web `PlatformProvider` 边界）；详见 [v0.10 验收](../v0.10-acceptance.md)、[v0.10 规划](../v0.10-kernel-cli-web-plan.md)、[决策记录](../decisions.md)（KD1–KD14）。

> **v0.9.0 已发布（历史版本）**：公开链接 UUIDv4 原链接查看/原地编辑/重新生成、API Token 编辑与永久删除、个人资料/头像裁剪/自定义状态、个人空间配额与文件数统计；详见 [v0.9.0 规范与验收](../v0.9.0-profile-links-storage.md) 与 [发布说明](Release-Notes.md)。

> **v0.8.1 已发布（历史）**：Web 体验修复（字号/密度、详情抽屉二级 Tab、搜索/收藏视图与缩略图、活动分段加载、上传队列/目录上传、共享来源导航、设置二级页）；详见 [v0.8.1 规范与验收](../v0.8.1-web-experience.md)。

> **v0.8.0 F4 状态**：WinUI 3 + OneDrive 单设计系统与 light/dark/system、品牌/PWA、全站 Web 重做、异步/分页/URL 筛选/无障碍/响应式、CLI 质量优化与 Playwright 视觉回归门禁已随 `v0.8.0` 发布；详见 [F4 验收](../f4-acceptance.md) 与 [F4 规范](../f4-web-cli-optimization.md)。


> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


欢迎使用 cloudfile 自托管云盘 Wiki。本 Wiki 面向最终用户、管理员、运维人员和开发者，按“快速开始 → 使用 → 管理 → 部署 → 运维 → 开发 → API → 排障”组织。

## 1. 项目速览

| 项目 | 内容 |
| --- | --- |
| 产品 | API-first、自托管、基于 PostgreSQL + S3 兼容对象存储的云盘 |
| 当前基线 | **`v0.12.0` 已发布（大 A+B 全格式在线预览与 Web 能力闭环，零新增迁移；tag `bd0b17e`，Release run `53255970541`）**；历史 `v0.11.4` 已发布（Web 体验/回收站/公开资料增强，tag `2f36a95`，Release run `53144577097`）、`v0.10.3` 已发布（CLI 路径/命令体验，tag `52021f9`）、 `v0.10.2` 已发布（Web 交互/共享/回收站增强，tag `f53cff7`）、 `v0.10.1` 已发布（P0-1，迁移 `0028`，tag `227a6f0`）、 `v0.10.0` 已发布（方向 1 基础批次）、`v0.9.0`（公开链接/API Token/个人资料与配额增强 + v0.8.1 + F4 + F3 + F2 + F1 + F0，包含 M18/M19/M20；未创建 `v0.5.0` tag）。M21/M22/M23 继续冻结；M17 已取消；详见[当前状态](../STATUS.md) |
| 当前验证状态 | 不再在本页复制“最近提交/CI”。当前状态、未验收缺口与解冻条件统一见[当前状态](../STATUS.md) |
| 发布与部署 | 统一 `vX.Y.Z` tag 发布 CLI（Linux/Windows x86_64、Android arm64-v8a）与 GHCR 镜像（`cloudfile`、`cloudfile-web`，linux/amd64，已公开）；当前发布 [`v0.12.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.12.0)（大 A+B 全格式在线预览与 Web 能力闭环；Release run `53255970541` 成功）；历史 [`v0.11.4`](https://github.com/1910965005/cloudfile/releases/tag/v0.11.4)（Web 体验/回收站/公开资料增强；Release run `53144577097` 成功）、[`v0.10.3`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.3)（CLI 路径/命令体验修复）、[`v0.10.2`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.2)；历史 [`v0.10.1`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.1)（P0-1，迁移 `0028`）；历史 [`v0.10.0`](https://github.com/1910965005/cloudfile/releases/tag/v0.10.0)（方向 1 基础批次 + v0.9.0 + v0.8.1 + F4 + F3 + F2 + F1 + F0 + M18 + M19 + M20；未创建 `v0.5.0` tag）；生产 Compose 组位于 `deploy/compose/`（默认内部网络；HTTP overlay 默认 80；HTTPS overlay 默认 Caddy） |
| 架构 | v0.10.1（模块化单体 API + 隔离 Worker：cleanup/copy/scan/preview + 独立 WebDAV 网关 `cloudfile-dav` + Web SPA + 共享 Rust 客户端内核/CLI 拆分 + Web PlatformProvider + P0-1 上传控制/数据面分离） |
| 本地开发入口 | `http://127.0.0.1:5173` |
| API | `http://127.0.0.1:8080`（生产通过同源 `/api` 访问） |
| 开发账号 | 本地管理员 `admin` / `cloudfile-dev-admin-password`；Dex OIDC `admin@cloudfile.local` / `password`（仅开发环境） |
| 契约 | [OpenAPI](../../openapi/openapi.json)、[API 契约与接口规范](../api-contract.md) |

## 2. 文档导航

| 文档 | 适用读者 | 内容 |
| --- | --- | --- |
| [架构总览](Architecture-Overview.md) | 所有人/开发者 | 系统边界、进程拓扑、模块地图、核心数据流、数据模型与文档阅读路线 |
| [快速开始](Getting-Started.md) | 所有人 | 启动开发栈、登录、首次验证 |
| [用户操作手册](User-Guide.md) | 普通用户 | 登录、文件浏览/上传/下载/预览/版本/回收站/分享/搜索/活动/设置 |
| [共享操作指南](Sharing-Guide.md) | 用户/集成 | 内部共享/公开分享、密码与次数限制、固定版本、`/s/{token}` 下载与 manifest/aria2 |
| [cloudfile-cli 使用指南](CLI-Guide.md) | 用户/集成 | 独立 CLI 安装/配置/Token、路径、目录/文件、proxy/direct/续传传输、回收站/版本/分享、搜索/活动/文件请求、本地同步、退出码 |
| [WebDAV 连接指南](WebDAV-Guide.md) | 用户/客户端/运维 | WebDAV 端点、API Token 密码、Windows/macOS/rclone/Office 配置、`/settings/webdav` 引导 |
| [管理员手册](Admin-Guide.md) | 平台管理员 | 运维总览、配额管理、应急模式、API Token、Webhook、共享与审计 |
| [部署指南](Deployment-Guide.md) | 运维/部署人员 | 生产 Compose 组、GHCR 镜像、HTTP/Caddy HTTPS overlay、初始化脚本、TLS 反代、直传模式、升级回滚 |
| [运维 Runbook](Operations-Runbook.md) | 运维/值班 | 健康检查、指标告警、日志与请求 ID、队列/Worker/回收站/预览/分享故障处理与备份恢复 |
| [安全测试与基线](Security-Testing.md) | 管理员/运维/开发者 | 安全回归套件、已修复的安全问题、生产安全要求与残余风险 |
| [开发指南](Development-Guide.md) | 开发者 | 代码结构、容器内开发、迁移、测试门禁、契约生成、扩展方式 |
| [API 指南](API-Guide.md) | 集成开发者 | 认证、错误格式、接口分组、curl 示例、异步任务、公开分享与同步 |
| [故障排查与 FAQ](Troubleshooting-FAQ.md) | 所有人 | 常见问题、日志定位、环境重置、已知限制 |
| [发布说明与里程碑](Release-Notes.md) | 所有人 | 阶段/标签、迁移、破坏性变更、测试与验证记录 |
| [文档中心](../INDEX.md) | 所有人 | 全部文档导航与状态说明 |
| [API 契约与接口规范](../api-contract.md) | 集成开发者/评审 | 统一认证/错误/分页/异步/能力 Token 约定与端点目录 |
| [cloudfile-cli 架构与接口规范](../cli-architecture.md) | 开发者/评审 | CLI 拆分/自动发现、配置/Token、命令/API 映射、传输/同步引擎、退出码、三平台构建与测试 |
| [项目详细规划](../project-planning.md) | 项目负责人/开发 | 当前基线、v0.9 收敛状态、7.1-7.6 路线图、任务拆分、里程碑、风险 |
| [当前状态](../STATUS.md) | 所有人/管理员/开发 | **唯一状态源**：v0.9.0（第二阶段+F4+F3+F2+F1+F0）生产基线、M18/M19/M20 已完成、M21-M23 冻结、已知缺口 |
| [配置参考](../configuration.md)、[F1 验收](../f1-acceptance.md) | 运维/开发/评审 | 统一配置 schema、严格校验/差异矩阵、配置文档/`.env.example` 生成与漂移检查 |
| [F0 迁移与数据安全网验收](../f0-acceptance.md)、[数据库迁移](../database-migrations.md)、[数据不变量](../data-invariants.md)、[备份恢复](../backup-restore.md)、[供应链门禁](../supply-chain.md) | 运维/开发/评审 | F0 迁移不可变/升级测试、`cloudfile db check`、备份恢复演练、`cargo deny`/镜像扫描 |
| [v0.12 大 A+B 规划](../v0.12-preview-web-closure-plan.md) | 架构/开发/评审 | 全格式在线预览（A1）、安全 `inline`/只读审计 API、文件请求中心、二维码、Admin Webhooks/Audit、虚拟滚动与 IndexedDB 续传（已随 `v0.12.0` 发布；详见 [v0.12.0 验收](../v0.12.0-acceptance.md)） |
| [v0.10 内核/CLI/Web 规划](../v0.10-kernel-cli-web-plan.md) | 架构/开发/评审 | 共享 Rust 内核 crate/依赖、CLI 拆分与 v2 同步状态、Web `PlatformProvider`、13 PR 拆分、测试与验收（已完成并随 `v0.10.0` 发布） |
| [PROGRESS.md](../../PROGRESS.md) | 所有人/开发 | 当前阶段 v0.10 方向 1 的 13 个 PR 分步进度与历史阶段 v0.9.0/v0.8.1/F4 等目标、PR 与验证记录 |
| [低内存开发环境](../development-environment.md) | 开发者/运维 | 2 核 2 GiB 主机规则：本地只跑轻量依赖，编译/测试/镜像由 Actions 构建 |
| [v0.5.0 规划（Wiki）](v0.5.0-Plan.md) | 管理员/用户/开发 | v0.5.x 范围：M18 共享限流、M19 边缘/部署、M20 TOTP；M17 已取消 |
| [v0.5.0 规划与设计](../v0.5.0-planning.md) | 架构/开发/评审 | v0.5.0 修订决策、架构、接口目标、缺口与验收清单 |
| [全方位安全测试与加固](../security-testing.md) | 安全/运维/评审 | 威胁模型、OWASP 类安全测试矩阵、本轮发现修复与残余风险 |
| [设计与工程标准](../design-standards.md) | 所有人 | 架构/API/数据库/任务/安全/前端/测试/文档标准与评审清单 |
| [共享与 WebDAV 架构](../sharing-webdav-architecture.md)、[文件版本架构](../file-versions-architecture.md)、[异步复制与清理架构](../async-copy-cleanup-architecture.md) | 架构/开发 | 领域详细设计 |
| [成本与价格文档](../pricing-and-cost.md) | 负责人/财务/运维 | 部署成本模型、档位预算示例、可选商业化定价 |
| [架构设计](../architecture.md)、[决策记录](../decisions.md)、[部署优化架构](../deployment-optimization-architecture.md) | 架构/开发 | 架构背景、决策与部署演进（含 v0.10 第 34 节与 KD1–KD14） |

## 3. 角色与权限速查

| 角色/身份 | 能力范围 |
| --- | --- |
| 匿名访客 | 仅登录页、健康检查、公开分享页 `/s/{token}`（含密码解锁）、公开文件请求页 `/r/{token}` 与对应公开 API |
| 登录用户（普通） | 查看/操作自己拥有的个人空间及被授权团队空间；管理自己的 API Token/上传偏好/主题；访问 `/settings`、`/shares`、`/search`、`/activity` |
| 空间 viewer（查看者） | 只读浏览、下载、预览、查看成员列表；不能上传、新建文件夹、重命名、移动、复制、删除、分享 |
| 空间 editor（编辑者） | 在 viewer 基础上可上传、新建文件夹、重命名、移动、复制、删除（移入回收站）、恢复/永久删除自己有权限的回收站条目、创建/撤销分享链接、创建文件请求 |
| 空间 admin / owner（管理员/所有者） | 在 editor 基础上管理空间成员角色与节点授权；owner 额外处理所有者角色边界 |
| 平台管理员（`isPlatformAdmin`） | 可访问 `/admin/overview`、`/admin/quota`、`/admin/emergency`；管理租户 Webhook；查看运维摘要、调整空间配额、管理应急模式 |
| API Token | 通过 `Authorization: Bearer <token>` 调用 API；受 scopes（如 `spaces:read`/`spaces:write`）约束；应急模式与 API Token 界面需要浏览器会话 Cookie |

## 4. 功能状态速查

**已实现**
- 身份：本地管理员、OIDC（Dex/外部 IdP）、API Token、应急模式、会话 Cookie；设置页可查看/撤销活跃会话
- 文件：浏览、本地搜索过滤、排序、新建文件夹、上传（中转/直传/分片/续传）、下载（代理/直连/Range）、图片缩略图与预览灯箱、文件/文件夹复制（文件夹异步 job）、回收站批量/清空、文件多版本（上传新版本/历史下载/恢复/删除/清理）；文件页支持多选批量移入回收站/同空间移动
- 分享：公开只读分享 `/s/{token}` 与统一 `/s/{token}/download`（文件/zip/tar.gz、`entry`/`path`、`?download=1`）、内部共享 `received/outgoing/public-links`、授权边界路径；M11 起支持公开分享密码/访问与下载次数限制/固定版本/统计/manifest/aria2、目录查找与授权/成员管理 UI
- 文件请求、搜索、活动、Webhook：`/r/{token}` 公开提交页、`/api/v1/search` 元数据搜索（`pg_trgm` GIN 索引加速名称模糊查询）、`/api/v1/activity` 审计时间线、平台管理员审计 JSON/CSV 导出与 Webhook + HMAC-SHA256 重试/死信
- WebDAV：独立 `cloudfile-dav` 服务、`/dav/`、Token Basic/Bearer、锁、版本覆盖、回收站、配额 507、限流、`/settings/webdav` 引导
- CLI：独立 `cloudfile-cli`（`cloudfile cli` 自动发现转交）；配置 profile/临时 Token、完整元数据/分享/回收站/版本/搜索/活动/文件请求命令、proxy/direct/分片并发/CRC64NVME/续传传输、快照+游标本地同步 pull/push/status/watch；Linux/Windows/Android 构建
- Web：WinUI 3 + OneDrive 单设计系统（light/dark/system）、BrandMark/favicon/PWA manifest/Service Worker（仅缓存静态壳）、稳定 ID 路由与响应式应用壳、Files/Search/Favorites/详情抽屉/Shares/Trash/Activity/Settings/WebDAV/Admin/认证/公开页统一重做；收藏/标签/评论乐观更新与失败回滚、评论硬删除确认、统一分页 20/50/100/200 默认 50、搜索 URL 仅保存筛选条件、详情抽屉 dialog 焦点/ARIA/移动端
- 设置/管理：主题、API Token、上传偏好、WebDAV 引导、管理员运维总览/空间配额/应急模式
- 运维：`/metrics`、请求 ID、分类限流/并发保护、多队列 Worker 隔离、任务归档与指标、生产 Web 静态镜像与 Compose 生产栈、备份恢复指南

**未实现/后续**
- **v0.12.0 已发布（大 A+B）**：A1 音视频/PDF/文本/Markdown/代码在线预览、公开分享二维码、文件请求中心、Webhook 管理 UI、审计检索与导出 UI、大目录 `>100` 虚拟滚动与 IndexedDB 上传续传持久化（零新增迁移；tag `bd0b17e`，Release run `53255970541`）；A2 后端 `ffmpeg`/`poppler` 缩略图延后。详见 [v0.12.0 验收](../v0.12.0-acceptance.md)。
- 公开分享水印/访问分析图表（当前仅计数/最近访问/审计）；文件请求可选审核/隔离目录与更强匿名限流；通知渠道扩展（邮件/IM/站内）
- WebDAV `PROPPATCH`/死属性、跨空间 MOVE/COPY、>5 GiB 分片 PUT、桌面客户端手工验收；搜索全文/标签/收藏（当前首批仅 `pg_trgm` 名称索引）
- Web 虚拟滚动、IndexedDB 上传续传持久化、审计检索页；ClamAV、视频/PDF/Office 预览、内容扫描/去重、未知大小流式上传、Tauri 桌面端、SDK；搜索不做文件内容/OCR 全文检索（已有 Playwright 路由 mock 截图视觉回归门禁，未接入完整后端 E2E）
- **v0.5.2 已发布**：M18 Redis 共享限流、M19 Nginx 分类边缘限速/真实 IP/429 透传/Compose 与外部 overlay 启动验证、M20 TOTP 安全中心（`/mfa`、账号安全中心、128-bit 恢复码、`/admin/security`）均已完成验收。M21 组织/多组织、M22 OIDC RBAC、M23 Passkey 仍冻结且不在发布声明中。M17 可观测性已取消，不再列入路线。
- **v0.5.9 已发布（F0）**：迁移不可变校验/旧库升级/一致性/并发测试、只读 `cloudfile db check`、PostgreSQL 备份恢复脚本与 CI 恢复演练、`cargo deny` 与当前源码镜像 Trivy 扫描；无新增迁移与 Web 界面变更。见 [F0 验收](../f0-acceptance.md)。
- **v0.10.1 已发布（P0-1）**：上传/外部 I/O 事务边界修复、CAS/lease 短事务、Worker/崩溃恢复、预览 pack claim/finalize、上传流超时/并发与 DB pool 防护、P0-2/P0-5/P0-6；迁移 `0028`；详见 [P0-1 验收](../p0-1-acceptance.md)。
- **v0.10.0 已发布（方向 1 基础批次）**：共享 Rust 客户端内核（`cloudfile-sdk`/`transfer`/`store`/`sync` + `cloudfile-client`）、CLI「内核库 + 外壳」拆分与同步状态 `version: 2` 干净格式（旧 v1 不兼容，需 `sync pull --reset`）、Web `PlatformProvider` 平台边界（13 张视觉基线零变化）；SQLite/内容缓存仅定义 trait/DDL/文档；默认零服务端 API/迁移变更。详见 [v0.10 规划](../v0.10-kernel-cli-web-plan.md) 与 [STATUS.md](../STATUS.md)。
- **v0.9.0 已发布（第二阶段增强）**：公开链接 UUIDv4 原链接查看/原地编辑/重新生成、API Token 编辑与永久删除、个人资料/头像裁剪/自定义状态、个人空间配额统计；迁移 `0026`/`0027`；详见 [v0.9.0 规范与验收](../v0.9.0-profile-links-storage.md) 与 [发布说明](Release-Notes.md)。
- **v0.8.1 已发布（Web 体验修复）**：字号/密度、详情二级 Tab、版本徽章、搜索/收藏视图与缩略图、活动分段加载、上传队列/目录上传、共享来源导航、设置二级页；无新增迁移（保持 `0001`–`0025`）；详见 [v0.8.1 规范与验收](../v0.8.1-web-experience.md) 与 [发布说明](Release-Notes.md)。
- **v0.8.0 已发布（F4）**：WinUI 3 + OneDrive 单设计系统与 light/dark/system、品牌/PWA、全站 Web 重做、异步/乐观/确认/分页/URL 筛选/无障碍/响应式、CLI 质量、独立测试与 Playwright 视觉回归门禁；无新增迁移（保持 `0001`–`0025`）；详见 [F4 验收](../f4-acceptance.md) 与 [发布说明](Release-Notes.md)。
- **v0.7.0 已发布（F3）**：统一权限内核/deny/过期/批量授权、空间+个人标签、个人收藏、扁平评论（硬删除）、统一搜索（名称/可见标签/评论/收藏）与 `include` 聚合；迁移 `0021`–`0025`；详见 [F3 验收](../f3-acceptance.md) 与 [发布说明](Release-Notes.md)。
- **v0.6.0 已发布（F2）**：统一 node 主表与引用/权限/回收站；`/api/v1` 多态路径与 `nodeType` 清理为 `nodeId` + `kind`；同步游标 v2；`0018`–`0020` 迁移；升级前停机备份，详见 [F2 验收](../f2-acceptance.md) 与 [API 契约](../api-contract.md) 第 13 节。
- **v0.5.13 已发布（F1）**：统一配置 schema/严格启动校验/失败退出、capabilities 同源配置、配置文档与 `.env.example` 生成/CI 漂移检查、生产/开发/测试差异矩阵；无新增业务 API/数据库迁移/Web 界面变更。见 [配置参考](../configuration.md) 与 [F1 验收](../f1-acceptance.md)。
- 计费/套餐/支付模块（当前无内置商业化计费）；当前生产支持 `v0.12.0`，M21-M23 冻结能力勿用于生产

## 5. 重要安全提示

- 开发默认密码仅用于本地开发，**生产必须替换**强密码与存储密钥，并启用 HTTPS + `CLOUDFILE_COOKIE_SECURE=true`。
- 对象存储管理端口、PostgreSQL、`/metrics` 默认不暴露公网；`/metrics` 仅内网抓取。
- 公开分享链接是“持有即可访问”的只读能力链接；启用密码/次数限制可降低泄露风险，泄露后仍应在详情/共享页立即撤销。
- 公开响应禁止缓存/索引/Referer；分享 token、密码与访问会话不写入日志；遇到异常流量查看限流/审计并撤销相关链接。
- 永久删除、清空回收站、撤销 Token/分享、调整配额、激活应急模式前请确认影响范围。
