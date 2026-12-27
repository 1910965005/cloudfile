# cloudfile 文档中心

本目录是 cloudfile 的设计、决策、规划、运维、部署与用户文档中心。文档状态分为：**已实现**、**规划中/待实施**（设计中已确认但尚未编码）、**草案/待确认**。请按角色与目的查阅。

> 仓库根目录与 `docs/` 均不放置 `README.md`；项目说明见 [PROJECT.md](PROJECT.md)，Wiki 导航见 [wiki/Home.md](wiki/Home.md)。

## 1. 快速导航

| 读者 | 推荐阅读顺序 |
| --- | --- |
| 新用户 | [项目概览](PROJECT.md) → [Wiki 快速开始](wiki/Getting-Started.md) → [架构总览](wiki/Architecture-Overview.md) → [用户操作手册](wiki/User-Guide.md) → [共享指南](wiki/Sharing-Guide.md) → [WebDAV 连接指南](wiki/WebDAV-Guide.md) |
| 管理员 | [管理员手册](wiki/Admin-Guide.md) → [运维 Runbook](wiki/Operations-Runbook.md) → [生产部署指南](deployment.md) |
| 运维/部署 | [部署指南](deployment.md) → [Wiki 部署指南](wiki/Deployment-Guide.md) → [运维手册](operations.md) → [安全测试与基线](wiki/Security-Testing.md) → [故障排查 FAQ](wiki/Troubleshooting-FAQ.md) |
| 集成开发者 | [API 契约与接口规范](api-contract.md) → [API 指南](wiki/API-Guide.md) → [OpenAPI 契约](../openapi/openapi.json) → [cloudfile-cli 架构](cli-architecture.md) → [CLI 指南](wiki/CLI-Guide.md) |
| 开发者 | [设计与工程标准](design-standards.md) → [架构设计 v0.9.1](architecture.md) → [架构总览](wiki/Architecture-Overview.md) → [决策记录 v0.9](decisions.md) → [开发指南](wiki/Development-Guide.md) → [API 指南](wiki/API-Guide.md) |
| 架构/评审 | [设计与工程标准](design-standards.md) → [架构设计 v0.9](architecture.md) → [决策记录 v0.9](decisions.md) → 专项架构设计文档 |
| 项目/预算 | [项目详细规划](project-planning.md) → [当前状态与任务规划 v0.9](roadmap.md) → [成本与价格文档](pricing-and-cost.md) |

## 2. 架构与专项设计（v0.9）

| 文档 | 状态 | 内容 |
| --- | --- | --- |
| [架构设计 v0.9.1](architecture.md) | 当前有效 | 总体架构、模块边界、各子系统、v0.8 首批能力实现收敛与下一阶段边界 |
| [架构总览（Wiki）](wiki/Architecture-Overview.md) | 当前有效 | 面向开发者/评审的架构摘要、进程拓扑、模块地图、核心数据流与数据模型速览 |
| [API 契约与接口规范](api-contract.md) | 当前有效 | 认证/scope、错误码、分页、异步 job/batch、能力 Token、Webhook 与端点目录 |
| [cloudfile-cli 架构与接口规范](cli-architecture.md) | 当前有效（CLI-1~CLI-5 首期） | CLI 独立拆分与自动发现、配置/Token、命令/API 映射、传输/同步引擎、退出码、三平台构建与集成测试 |
| [决策记录 v0.9](decisions.md) | 当前有效 | D/O/T/P/W/S/SH/RV/GW/AJ/R 与 v0.9 C1-C7 决策、理由与取舍 |
| [设计与工程标准 v0.9](design-standards.md) | 当前有效 | 架构/URL/API/DB/存储/异步任务/安全/前端/部署/测试/文档标准与评审清单 |
| [共享与 WebDAV 网关架构](sharing-webdav-architecture.md) | 首期已实现（含 7.1/7.2 M11） | 内部/公开共享分层与路由、`/s/{token}/download` 契约、WebDAV 独立网关、文件请求/搜索/活动/Webhook 衔接 |
| [文件版本架构](file-versions-architecture.md) | 首期已实现 | `file_version`、恢复语义、配额口径、策略与清理、API/Web/迁移/验收 |
| [异步复制与清理架构](async-copy-cleanup-architecture.md) | 首期已实现 | 文件夹异步复制 job、回收站批量/清空、高性能异步清理与任务治理 |
| [部署优化架构](deployment-optimization-architecture.md) | 部分完成 | 早期部署优化设计（Web Phase 2/3、生产部署、阶段 11/12/13 概览） |
| [变更流与增量同步协议](sync-protocol.md) | 已实现首期 | 快照/游标/SSE/compaction 协议与实现说明 |
| [Web 界面需求与开发指南](web-ui-guide.md) | 当前有效 | 路由、应用壳、文件页、管理后台、主题、v0.9 交互收敛与新界面要求 |
| [RustFS 兼容性测试记录](rustfs-compatibility.md) | 实测记录 | RustFS 1.1.0 兼容性验证结果 |
| [全方位安全测试与加固](security-testing.md) | 当前有效 | 威胁模型、自动化安全测试矩阵、本轮修复发现与残余风险 |
| [v0.5.0 规划与设计](v0.5.0-planning.md) | 设计基线（文档先行） | 多实例/Redis、可观测性 A、Nginx 限速/发布冒烟、TOTP、组织/多组织、OIDC 角色 RBAC、Passkey 后期 |

## 3. 规划、成本与运维

| 文档 | 内容 |
| --- | --- |
| [项目详细规划](project-planning.md) | 当前基线、v0.9 收敛状态、7.1-7.6 与下一大进程任务拆分、里程碑、风险 |
| [当前状态与任务规划 v0.9](roadmap.md) | 已交付阶段、M6-M10 实现状态、M11 共享安全与授权管理、阶段 8-13 任务验收 |
| [成本与价格文档](pricing-and-cost.md) | 成本公式、档位预算、假设参数示例、可选商业化定价、成本优化与采购清单 |
| [生产部署指南](deployment.md) | 生产 Compose、生产镜像、TLS 反代、直传模式、备份恢复、上线清单 |
| [运维手册](operations.md) | Prometheus 指标、请求 ID、限流、回收站/分享/预览/备份、队列与告警 |
| [Wiki 操作手册首页](wiki/Home.md) | 用户/管理员/共享/WebDAV/CLI/部署/运维/开发/API/排障/发布说明 |
| [发布说明与里程碑](wiki/Release-Notes.md) | 每个里程碑的迁移、行为变更与验证记录 |
| [v0.5.0 规划（Wiki）](wiki/v0.5.0-Plan.md) | 面向管理员/用户的 v0.5.0 范围与安全说明 |

## 4. 测试与验证状态

- GitHub Actions CI（`.github/workflows/ci.yml`）在推送到 `main` 时自动执行：`Rust workspace + integration`（fmt、clippy、全量 SQLx 集成测试、RustFS 兼容套件）与 `OpenAPI contract + Web`（OpenAPI 漂移、TypeScript schema 漂移、Vitest、生产构建）。
- 最近一次全量 CI：提交 `af98ac3` **成功**（[run 52063884771](https://github.com/1910965005/cloudfile/actions/runs/52063884771)），覆盖 Rust 全量单元/集成（含安全回归套件）、cloudfile-dav、OpenAPI/TS schema 漂移、Web PWA 安全断言、生产构建与生产 Compose 模板校验。`v0.4.0` 已发布并验证 GitHub Release/GHCR；发布后 Compose 冒烟脚本已落地。详情见 [发布说明](wiki/Release-Notes.md) 与 [v0.5.0 规划](v0.5.0-planning.md)。
- 当前环境未接入自动化 Playwright E2E（按决定暂缓）；质量门禁由 Rust 测试、契约/类型漂移检查、Web Vitest 与容器冒烟承担。

## 5. 文档维护要求

- 架构策略变化：更新 `architecture.md`、`decisions.md` 与 `design-standards.md`，并按约定创建 `arch-vX.Y` 标签（当前 v0.9）。
- 新功能实施：先确认专项设计/决策，再实现迁移/API/任务/Web/测试，并同步更新 OpenAPI、`docs/api-contract.md`、`.env.example`、运维/部署/Wiki 与发布说明。
- 明确区分“已实现/规划中/待决策”，不得把尚未实现的规划能力描述为已上线功能；Wiki 与主文档保持同一基线。
- 每个里程碑在 `docs/wiki/Release-Notes.md` 记录标签、迁移、行为变更与验证结果；所有质量门禁遵循 [设计与工程标准](design-standards.md)。
- 不再在根目录或 `docs/` 下新增 `README.md`；GitHub 首页信息统一维护在 `docs/PROJECT.md`。
