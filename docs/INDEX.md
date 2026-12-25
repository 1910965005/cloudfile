# cloudfile 文档中心

本目录是 cloudfile 的设计、决策、规划、运维、部署与用户文档中心。文档状态分为：**已实现**、**规划中/待实施**（设计中已确认但尚未编码）、**草案/待确认**。请按角色与目的查阅。

## 1. 快速导航

| 读者 | 推荐阅读顺序 |
| --- | --- |
| 新用户 | [项目概览](PROJECT.md) → [Wiki 快速开始](wiki/Getting-Started.md) → [用户操作手册](wiki/User-Guide.md) → [共享指南](wiki/Sharing-Guide.md) → [WebDAV 连接指南](wiki/WebDAV-Guide.md) |
| 管理员 | [管理员手册](wiki/Admin-Guide.md) → [运维 Runbook](wiki/Operations-Runbook.md) → [生产部署指南](deployment.md) |
| 运维/部署 | [部署指南](deployment.md) → [Wiki 部署指南](wiki/Deployment-Guide.md) → [运维手册](operations.md) → [故障排查 FAQ](wiki/Troubleshooting-FAQ.md) |
| 开发者 | [设计与工程标准](design-standards.md) → [架构设计 v0.8](architecture.md) → [决策记录 v0.8](decisions.md) → [开发指南](wiki/Development-Guide.md) → [API 指南](wiki/API-Guide.md) |
| 架构/评审 | [设计与工程标准](design-standards.md) → [架构设计 v0.8](architecture.md) → [决策记录 v0.8](decisions.md) → 专项架构设计文档 |
| 项目/预算 | [项目详细规划](project-planning.md) → [成本与价格文档](pricing-and-cost.md) → [当前状态与任务规划 v0.8](roadmap.md) |

## 2. 架构与专项设计（v0.8）

| 文档 | 状态 | 内容 |
| --- | --- | --- |
| [架构设计 v0.8](architecture.md) | 当前有效 | 总体架构、模块边界、各子系统与 v0.8 新增共享/版本/WebDAV/异步清理章节 |
| [决策记录 v0.8](decisions.md) | 当前有效 | D/O/T/P/W/S 与 v0.8 SH/RV/GW/AJ/R 决策、理由与取舍 |
| [设计与工程标准 v0.8](design-standards.md) | 当前有效 | 架构/URL/API/DB/存储/异步任务/安全/前端/部署/测试/文档标准与评审清单 |
| [共享与 WebDAV 网关架构](sharing-webdav-architecture.md) | 首期已实现（共享/版本/WebDAV/CLI/文件请求/搜索/活动/Webhook） | 内部/公开共享分层与路由、`/s/{token}/download` 契约、WebDAV 独立网关与 `/settings/webdav` 引导、7.1/7.2/7.3/7.5 衔接 |
| [文件版本架构](file-versions-architecture.md) | 首期已实现 | `file_version`、恢复语义、配额口径、策略与清理、API/Web/迁移/验收 |
| [异步复制与清理架构](async-copy-cleanup-architecture.md) | 首期已实现（任务队列/回收站批量/Webhook 见运维） | 文件夹异步复制 job、回收站批量/清空、高性能异步清理与任务治理 |
| [部署优化架构](deployment-optimization-architecture.md) | 实施中/部分完成 | 1-5 项早期完整部署优化设计（Web Phase 2/3、生产部署、阶段 11/12/13 概览） |
| [变更流与增量同步协议](sync-protocol.md) | 已实现首期 | 快照/游标/SSE/compaction 协议与实现说明 |
| [Web 界面需求与开发指南 v0.8](web-ui-guide.md) | 当前有效 | 路由、应用壳、文件页、管理后台、主题、v0.8 新界面要求（共享/下载/版本/WebDAV 引导/文件请求/搜索/活动） |
| [RustFS 兼容性测试记录](rustfs-compatibility.md) | 实测记录 | RustFS 1.1.0 兼容性验证结果 |

## 3. 规划、成本与运维

| 文档 | 内容 |
| --- | --- |
| [项目详细规划](project-planning.md) | 当前基线、v0.8 确认优先范围（7.1-7.6 + 1-6）、详细路线图/任务拆分/里程碑/风险 |
| [当前状态与任务规划 v0.8](roadmap.md) | 已交付阶段、v0.8 近期范围、阶段 8-13 任务验收 |
| [成本与价格文档](pricing-and-cost.md) | 成本公式、档位预算、假设参数示例、可选商业化定价、成本优化与采购清单 |
| [生产部署指南](deployment.md) | 生产 Compose、生产镜像、TLS 反代、直传模式、备份恢复、上线清单 |
| [运维手册](operations.md) | Prometheus 指标、请求 ID、限流、回收站/分享/预览/备份、v0.8 规划运维项 |
| [Wiki 操作手册首页](wiki/Home.md) | 用户/管理员/共享/WebDAV/部署/运维/开发/API/排障/发布说明 |

## 4. 文档维护要求

- 架构策略变化：更新 `architecture.md`、`decisions.md` 并按约定创建 `arch-vX.Y` 标签（当前 v0.8）。
- 新功能实施：先确认专项设计/决策，再实现迁移/API/任务/Web/测试与同步更新 OpenAPI、`.env.example`、运维/部署/Wiki/发布说明。
- 明确区分“已实现/规划中/待决策”，不得把尚未实现的规划能力描述为已上线功能。
- 每个里程碑在 `docs/wiki/Release-Notes.md` 记录标签、迁移、行为变更与验证结果；所有质量门禁遵循 [设计与工程标准](design-standards.md)。
