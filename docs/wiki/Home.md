# cloudfile Wiki · 操作手册首页

欢迎使用 cloudfile 自托管云盘 Wiki。本 Wiki 面向最终用户、管理员、运维人员和开发者，按“快速开始 → 使用 → 管理 → 部署 → 运维 → 开发 → API → 排障”组织。

## 1. 项目速览

| 项目 | 内容 |
| --- | --- |
| 产品 | API-first、自托管、基于 PostgreSQL + S3 兼容对象存储的云盘 |
| 当前基线 | `main` / `02694ef`（标签 `stage11-collab`；v0.8 设计与标准文档随后同步） |
| 架构 | v0.8 文档基线（模块化单体 API + 生命周期 Worker + 独立预览 Worker + Web SPA；规划独立 WebDAV 网关） |
| 本地开发入口 | `http://127.0.0.1:5173` |
| API | `http://127.0.0.1:8080`（生产通过同源 `/api` 访问） |
| 开发账号 | 本地管理员 `admin` / `cloudfile-dev-admin-password`；Dex OIDC `admin@cloudfile.local` / `password`（仅开发环境） |

## 2. 文档导航

| 文档 | 适用读者 | 内容 |
| --- | --- | --- |
| [快速开始](Getting-Started.md) | 所有人 | 启动开发栈、登录、首次验证 |
| [用户操作手册](User-Guide.md) | 普通用户 | 登录、文件浏览/上传/下载/预览/重命名/移动/复制/回收站/分享/设置 |
| [共享操作指南](Sharing-Guide.md) | 用户/集成 | 内部共享/公开分享、`/s/{token}` 下载与 CLI/aria2、规划增强 |
| [Rust CLI 使用指南](CLI-Guide.md) | 用户/集成 | API Token、目录、分片/续传上传、续传下载、回收站/版本/分享/同步 |
| [WebDAV 连接指南](WebDAV-Guide.md) | 用户/客户端/运维 | WebDAV 端点、API Token 密码、Windows/macOS/rclone/Office 配置、`/settings/webdav` 引导（规划） |
| [管理员手册](Admin-Guide.md) | 平台管理员 | 运维总览、配额管理、应急模式、API Token 与审计 |
| [部署指南](Deployment-Guide.md) | 运维/部署人员 | 开发环境、生产 Compose、TLS 反代、直传模式、升级回滚 |
| [运维 Runbook](Operations-Runbook.md) | 运维/值班 | 健康检查、指标告警、日志与请求 ID、Worker/回收站/预览任务、备份恢复与故障处理 |
| [开发指南](Development-Guide.md) | 开发者 | 代码结构、容器内开发、迁移、测试门禁、契约生成、扩展方式 |
| [API 指南](API-Guide.md) | 集成开发者 | 认证、错误格式、接口分组、curl 示例、公开分享与同步 |
| [故障排查与 FAQ](Troubleshooting-FAQ.md) | 所有人 | 常见问题、日志定位、环境重置、已知限制 |
| [发布说明与里程碑](Release-Notes.md) | 所有人 | 阶段/标签、迁移、破坏性变更、测试与验证记录 |
| [文档中心](../INDEX.md) | 所有人 | 全部文档导航与状态说明 |
| [项目详细规划](../project-planning.md) | 项目负责人/开发 | 当前基线、v0.8 确认优先范围、详细路线图、任务拆分、里程碑、风险 |
| [设计与工程标准](../design-standards.md) | 所有人 | 架构/API/数据库/任务/安全/前端/测试/文档标准与评审清单 |
| [共享与 WebDAV 架构](../sharing-webdav-architecture.md)、[文件版本架构](../file-versions-architecture.md)、[异步复制与清理架构](../async-copy-cleanup-architecture.md) | 架构/开发 | v0.8 详细设计 |
| [成本与价格文档](../pricing-and-cost.md) | 负责人/财务/运维 | 部署成本模型、档位预算示例、可选商业化定价 |
| [架构设计 v0.7](../architecture.md)、[决策记录](../decisions.md)、[部署优化架构](../deployment-optimization-architecture.md) | 架构/开发 | 架构背景与设计决策 |

## 3. 角色与权限速查

| 角色/身份 | 能力范围 |
| --- | --- |
| 匿名访客 | 仅登录页、健康检查、公开分享页面 `/s/{token}` 与公开分享 API |
| 登录用户（普通） | 查看/操作自己拥有的个人空间及被授权团队空间；管理自己的 API Token/上传偏好/主题；访问 `/settings` |
| 空间 viewer（查看者） | 只读浏览、下载、预览；不能上传、新建文件夹、重命名、移动、复制、删除、分享 |
| 空间 editor（编辑者） | 在 viewer 基础上可上传、新建文件夹、重命名、移动、复制、删除（移入回收站）、恢复/永久删除自己有权限的回收站条目、创建/撤销分享链接 |
| 空间 admin / owner（管理员/所有者） | 在 editor 基础上管理空间成员角色；owner 额外处理所有者角色边界 |
| 平台管理员（`isPlatformAdmin`） | 可访问 `/admin/overview`、`/admin/quota`、`/admin/emergency`；查看运维摘要、调整空间配额、管理应急模式 |
| API Token | 通过 `Authorization: Bearer <token>` 调用 API；受 scopes（如 `spaces:read`/`spaces:write`）约束；应急模式与 API Token 界面需要浏览器会话 Cookie |

## 4. 功能状态速查

**已实现**
- 身份：本地管理员、OIDC（Dex/外部 IdP）、API Token、应急模式、会话 Cookie
- 文件：浏览、搜索过滤、排序、新建文件夹、上传（中转/直传/分片/续传）、下载（代理/直连/Range）、图片缩略图与预览灯箱
- 文件管理：重命名、移动（同空间）、复制（文件，同租户目录/空间）、移入回收站、恢复、永久删除、查看详情、拖拽上传、分享链接
- 回收站：文件/文件夹子树软删除与恢复、永久删除、保留期 Worker 自动清理、保留期配额语义
- 分享：只读公开链接、过期时间、撤销、公开只读页 `/s/{token}`（文件下载、文件夹浏览/下载）
- 设置/管理：主题（Fluent/Material/Apple 占位）、API Token、上传偏好、管理员运维总览/空间配额/应急模式
- 运维：`/metrics`、请求 ID、分类限流/并发保护、生产 Web 静态镜像与 Compose 生产栈、备份恢复指南

**未实现/预留**
- v0.8 首期已实现：内部共享 `/shares` 与统一公开下载、文件多版本、WebDAV 网关与 `/settings/webdav` 引导、Rust CLI、文件夹异步复制 job、回收站批量/清空与 S3 批量清理、文件请求 `/r/{token}`、搜索 `/search`、活动时间线 `/activity` 与 Webhook/签名投递；仍待后续：公开分享增强（密码/次数/固定版本/manifest/水印）、内部共享/文件请求/Webhook 管理 UI 增强、WebDAV `PROPPATCH`/跨空间 MOVE/COPY/客户端手工验收、搜索全文/trigram 索引、通知渠道与桌面端/SDK
- 后续：视频/PDF/Office 预览、内容扫描/去重、未知大小流式上传、Tauri 桌面端、PWA、OTel、多实例共享限流；Playwright/E2E 按决定暂缓
- 计费/套餐/支付模块（当前无内置商业化计费）

## 5. 重要安全提示

- 开发默认密码仅用于本地开发，**生产必须替换**强密码与存储密钥，并启用 HTTPS + `CLOUDFILE_COOKIE_SECURE=true`。
- 对象存储管理端口、PostgreSQL、`/metrics` 默认不暴露公网；`/metrics` 仅内网抓取。
- 公开分享链接是“持有即可访问”的只读能力链接，请仅分享给可信任对象；泄露后请在文件详情/分享对话框撤销。
- 永久删除、清空回收站、撤销 Token/分享、调整配额、激活应急模式前请确认影响范围。
