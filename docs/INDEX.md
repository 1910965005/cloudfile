# cloudfile 文档中心

本目录是 cloudfile 的设计、决策、规划、运维、部署与用户文档中心。文档状态分为：**已实现（已发布）**、**部分实现（未验收）**、**规划中/冻结**、**已取消**、**草案/待确认**。当前实际状态统一以 [STATUS.md](STATUS.md) 为准；请按角色与目的查阅。

> 仓库根目录与 `docs/` 均不放置 `README.md`；项目说明见 [PROJECT.md](PROJECT.md)，Wiki 导航见 [wiki/Home.md](wiki/Home.md)。

## 1. 快速导航

| 读者 | 推荐阅读顺序 |
| --- | --- |
| 新用户 | [项目概览](PROJECT.md) → [Wiki 快速开始](wiki/Getting-Started.md) → [架构总览](wiki/Architecture-Overview.md) → [用户操作手册](wiki/User-Guide.md) → [共享指南](wiki/Sharing-Guide.md) → [WebDAV 连接指南](wiki/WebDAV-Guide.md) |
| 管理员 | [管理员手册](wiki/Admin-Guide.md) → [运维 Runbook](wiki/Operations-Runbook.md) → [生产部署指南](deployment.md) |
| 运维/部署 | [部署指南](deployment.md) → [Wiki 部署指南](wiki/Deployment-Guide.md) → [运维手册](operations.md) → [安全测试与基线](wiki/Security-Testing.md) → [故障排查 FAQ](wiki/Troubleshooting-FAQ.md) |
| 集成开发者 | [API 契约与接口规范](api-contract.md) → [API 指南](wiki/API-Guide.md) → [OpenAPI 契约](../openapi/openapi.json) → [cloudfile-cli 架构](cli-architecture.md) → [CLI 指南](wiki/CLI-Guide.md) |
| 开发者 | [当前状态](STATUS.md) → [低内存开发环境](development-environment.md) → [设计与工程标准](design-standards.md) → [架构设计](architecture.md) → [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md) → [架构总览](wiki/Architecture-Overview.md) → [决策记录](decisions.md) → [开发指南](wiki/Development-Guide.md) → [API 指南](wiki/API-Guide.md) |
| 架构/评审 | [设计与工程标准](design-standards.md) → [架构设计](architecture.md) → [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md) → [决策记录](decisions.md) → 专项架构设计文档 |
| 项目/预算 | [项目详细规划](project-planning.md) → [当前状态与任务规划 v0.9](roadmap.md) → [成本与价格文档](pricing-and-cost.md) |

## 2. 架构与专项设计（v0.9 实现基线 + v0.10 规划）

| 文档 | 状态 | 内容 |
| --- | --- | --- |
| [v0.12.1 体验止血、全站体感统一与节点 UUID 搜索验收](v0.12.1-acceptance.md) | 发布准备中（PR #96–#97 已合并，待 Release 验收） | `AccessAuditDeduper` 去重、预览/下载拆分、UUID 搜索、全站 hover/复选框统一、持久化设置/管理导航与安卓 WebDAV 防溢出 |
| [v0.12 大 A+B：全格式在线预览与 Web 能力闭环规划](v0.12-preview-web-closure-plan.md) | 已完成并随 `v0.12.0` 发布 | A1 多格式在线预览（音视频/PDF/文本/MD/代码）、安全 `inline`、只读审计 API、文件请求中心、二维码、Admin Webhooks/Audit、大目录虚拟滚动、IndexedDB 续传、AB-0~AB-6 PR 拆分（零新迁移，A2 延后） |
| [v0.12.0 大 A+B 验收](v0.12.0-acceptance.md) | 已完成发布验收（`v0.12.0` tag `bd0b17e`，Release run `53255970541`） | PR #88–#94 实现范围、安全红线、CI 门禁与 Release/本地容器验收记录 |
| [v0.10 方向 1：共享 Rust 内核/CLI 拆分/Web 平台边界规划](v0.10-kernel-cli-web-plan.md) | K0–K7 已实施并验收（见验收记录） | 目标/非目标、内核 crate 边界与依赖、域服务下沉、v2 同步状态格式、SQLite/内容缓存 DDL 预留、SSE watch、强类型契约、Web `PlatformProvider`、13 个 PR 拆分与验收、风险与后续交接 |
| [架构设计](architecture.md) | 当前有效（v0.9.1 实现基线 + v0.10 规划第 34 节） | 总体架构、模块边界、各子系统、v0.8 首批能力实现收敛、v0.9 加固与 v0.10 客户端内核规划边界 |
| [架构总览（Wiki）](wiki/Architecture-Overview.md) | 当前有效 | 面向开发者/评审的架构摘要、进程拓扑、模块地图、核心数据流与数据模型速览 |
| [API 契约与接口规范](api-contract.md) | 当前有效（v0.6.0 F2） | 认证/scope、错误码、分页、异步 job/batch、能力 Token、Webhook、端点目录与 v0.6.0 破坏性变更/升级步骤 |
| [cloudfile-cli 架构与接口规范](cli-architecture.md) | 当前有效（CLI-1~CLI-9 + v0.10 规划第 17 节） | CLI 独立拆分与自动发现、配置/Token、命令/API 映射、传输/同步引擎、退出码、三平台构建与集成测试；v0.10 内核/外壳拆分、v2 状态与 SSE watch 规划 |
| [决策记录](decisions.md) | 当前有效（含 v0.10 KD1–KD14 与 v0.12 AB-D1–AB-D8） | v0.12 大 A+B 规划决策（AB-D1–AB-D8）、v0.10 基线与内核/CLI/Web 决策、历史 D/O/T/P/W/S/SH/RV/GW/AJ/R、C1–C7 决策；含 M17 取消与 M21-M23 冻结 |
| [设计与工程标准 v0.9](design-standards.md) | 当前有效 | 架构/URL/API/DB/存储/异步任务/安全/前端/部署/测试/文档标准与评审清单 |
| [共享与 WebDAV 网关架构](sharing-webdav-architecture.md) | 首期已实现（含 7.1/7.2 M11） | 内部/公开共享分层与路由、`/s/{token}/download` 契约、WebDAV 独立网关、文件请求/搜索/活动/Webhook 衔接 |
| [文件版本架构](file-versions-architecture.md) | 首期已实现 | `file_version`、恢复语义、配额口径、策略与清理、API/Web/迁移/验收 |
| [异步复制与清理架构](async-copy-cleanup-architecture.md) | 首期已实现 | 文件夹异步复制 job、回收站批量/清空、高性能异步清理与任务治理 |
| [部署优化架构](deployment-optimization-architecture.md) | 部分完成 | 早期部署优化设计（Web Phase 2/3、生产部署、阶段 11/12/13 概览） |
| [变更流与增量同步协议](sync-protocol.md) | 已实现首期 | 快照/游标/SSE/compaction 协议与实现说明 |
| [Web 界面需求与开发指南](web-ui-guide.md) | 当前有效 | 路由、应用壳、文件页、管理后台、主题、v0.9 交互收敛与新界面要求 |
| [RustFS 兼容性测试记录](rustfs-compatibility.md) | 实测记录 | RustFS 1.1.0 兼容性验证结果 |
| [全方位安全测试与加固](security-testing.md) | 当前有效 | 威胁模型、自动化安全测试矩阵、本轮修复发现与残余风险 |
| [低内存开发环境与 Actions 构建流程](development-environment.md) | 当前有效 | 2 核 2 GiB 主机本地禁止/允许操作、低内存依赖 Compose、Actions 镜像/artifacts 获取与资源保护 |
| [数据库迁移与升级规范](database-migrations.md) | 当前有效（F0+F2） | 已发布迁移不可变、append-only、expand/contract、v0.5.2 升级测试、并发迁移与 CI 校验 |
| [数据库数据不变量与 db check](data-invariants.md) | 当前有效（F0+F2） | 只读完整性检查、错误/警告分级、异常注入测试与修复边界 |
| [备份、恢复与恢复演练](backup-restore.md) | 当前有效（F0） | PostgreSQL 备份/恢复脚本、校验与 manifest、对象存储/TOTP 密钥边界、CI 恢复演练 |
| [供应链与镜像安全门禁](supply-chain.md) | 当前有效（F0） | `cargo deny` 依赖策略、当前源码镜像 Trivy 阈值、报告 artifact 与豁免复核规则 |
| [F0 迁移与数据安全网验收](f0-acceptance.md) | 当前有效（F0，v0.5.9） | F0-A–F0-D 验收矩阵、最终清单、边界与 v0.6 进入条件 |
| [配置参考与环境差异矩阵](configuration.md) | 当前有效（F1，生成文件） | 统一环境变量 schema、严格校验规则、生产/开发/测试差异矩阵与变量清单 |
| [F1 统一配置 Schema 验收](f1-acceptance.md) | 当前有效（F1，v0.5.13） | F1-A–F1-D 验收矩阵、严格校验/兼容性说明、生成模板/漂移检查清单 |
| [F2 统一 node 模型验收](f2-acceptance.md) | 历史验收（F2，v0.6.0） | F2-A–F2-E 验收矩阵、统一 node schema/引用/权限/回收站/API 破坏性清理、升级回滚与发布清单 |
| [F4 Web/CLI 体验与质量优化规范](f4-web-cli-optimization.md) | 已完成验收（F4，v0.8.0） | WinUI 3 + OneDrive 单设计系统、light/dark/system、品牌/PWA、全站 Web 页面重做、分页/URL 筛选/乐观更新/无障碍/响应式、CLI 质量、测试与发布记录 |
| [F4 Web/CLI 体验与质量优化验收](f4-acceptance.md) | 当前有效（F4，v0.8.0） | F4-A–F4-F 验收矩阵、独立测试与 Playwright 视觉回归、发布验证清单 |
| [v0.10.0 方向 1 基础批次验收](v0.10-acceptance.md) | 已完成验收（K0–K7；`v0.10.0`） | 共享内核、CLI 拆分与同步 v2、Web PlatformProvider、golden/视觉回归、13 PR 验证与发布收口 |
| [P0-1 上传/外部 I/O 事务边界修复验收](p0-1-acceptance.md) | 已完成发布验收（`v0.10.1` tag `227a6f0`，Release run `52857119699`） | 控制面/数据面分离与 CAS/lease、迁移 `0028`、预览 pack claim/finalize、上传流/DB 防护、P0-2/P0-5/P0-6 与测试清单 |
| [v0.9.0 公开链接/API Token/个人资料与配额增强](v0.9.0-profile-links-storage.md) | 已完成验收（v0.9.0） | 公开链接原链接/编辑、API Token 编辑/删除、头像/状态、个人空间配额、迁移 `0026`/`0027` |
| [v0.8.1 Web 体验修复规范与验收](v0.8.1-web-experience.md) | 已完成验收（v0.8.1） | 字号/密度、详情 Tab、搜索/收藏视图、活动分段加载、上传队列与目录上传、共享来源导航、设置二级页与第二阶段提醒 |
| [F3 后续功能与权限增强验收](f3-acceptance.md) | 当前有效（F3，v0.7.0） | F3-A–F3-F 验收矩阵、统一权限/deny/过期/批量授权、标签/收藏/评论、统一搜索与 include 聚合、迁移 `0021`–`0025` 与发布清单 |
| [v0.10.2 Web 交互与共享/回收站增强验收](v0.10.2-acceptance.md) | 已完成发布验收（`v0.10.2` tag `f53cff7`，Release run `53011779415`） | 文件选择/双击、网格缩略图、标签自动应用、共享信息/资料页、回收站只读详情、设置导航
| [v0.10.3 CLI 路径语义与命令体验验收](v0.10.3-acceptance.md) | 已完成发布验收（`v0.10.3` tag `52021f9`，Release run `53016782533`） | 默认空间/`default:` 别名、位置目标 upload、目录语义 download、自动父目录 mkdir、Windows shell 路径与帮助示例
| [v0.11.4 Web 体验/回收站/公开资料验收](v0.11.4-acceptance.md) | 已完成发布验收（`v0.11.4` tag `2f36a95`，Release run `53144577097`） | 悬停复选框与内联批量栏、网格 md 预览、实心文件夹图标、完整公开资料、回收站子页面/只读预览、上传队列 toggle、标签搜索多选、设置布局与导航防位移
| [当前状态](STATUS.md) | **唯一状态源** | `v0.12.1` 发布准备中、`v0.12.0` 上一已发布基线、M21-M23 冻结、M17 取消与已知缺口 |
| [v0.5.0 规划与设计](v0.5.0-planning.md) | M18/M19/M20 完成 | Redis 共享限流、Nginx 分类限速与 Compose 启动基线、TOTP；M17 已取消；Redis SSE 移出；组织/OIDC RBAC/Passkey 冻结 |

## 3. 规划、成本与运维

| 文档 | 内容 |
| --- | --- |
| [项目详细规划](project-planning.md) | 历史交付与路线、任务拆分、里程碑、风险；当前状态见 STATUS |
| [当前状态与任务规划 v0.9](roadmap.md) | 历史阶段交付、M6-M11 状态与后续任务；不再维护当前 v0.5 完成度 |
| [成本与价格文档](pricing-and-cost.md) | 成本公式、档位预算、假设参数示例、可选商业化定价、成本优化与采购清单 |
| [生产部署指南](deployment.md) | 生产 Compose、生产镜像、TLS 反代、直传模式、备份恢复、上线清单与 v0.5 部署边界 |
| [运维手册](operations.md) | 轻量 Prometheus 指标、请求 ID、限流、回收站/分享/预览/备份、队列与已知边界 |
| [Wiki 操作手册首页](wiki/Home.md) | 用户/管理员/共享/WebDAV/CLI/部署/运维/开发/API/排障/发布说明 |
| [发布说明与里程碑](wiki/Release-Notes.md) | 每个里程碑的迁移、行为变更与验证记录 |
| [v0.5.0 规划（Wiki）](wiki/v0.5.0-Plan.md) | 面向管理员/用户的 v0.5.x 已完成范围、安全边界与后续冻结项 |

## 4. 测试与验证状态

- GitHub Actions CI（`.github/workflows/ci.yml`）在 PR/push 到 `main` 时执行：`Rust workspace + integration`（含迁移校验/升级测试、配置 schema/漂移测试、CLI mock 测试与 `config check --role all --json`）、`OpenAPI contract + Web`（含配置文档/`.env.example` 生成 diff 检查、Web 类型检查/Vitest/构建与 Playwright 视觉回归）、`Edge limits config + container regression`、`Supply chain gates`（`cargo deny`）与 `Current-source Compose + overlays`（含镜像扫描、源码/overlay 冒烟、API 容器内 `config check`、`db check` 与备份恢复演练）。
- 当前版本为 `v0.12.0` 大 A+B（已发布，tag `bd0b17e`，Release run `53255970541`；见 [v0.12.0 验收](v0.12.0-acceptance.md)）；历史 `v0.11.4` Web 体验/回收站/公开资料已发布（tag `2f36a95`，Release run `53144577097`；见 [v0.11.4 验收](v0.11.4-acceptance.md)）；历史 `v0.10.3` CLI 路径语义与命令体验已发布（tag `52021f9`，Release run `53016782533`）；历史 `v0.10.2` Web 交互与共享/回收站增强已发布（tag `f53cff7`，Release run `53011779415`）；历史 `v0.10.1` P0-1 上传事务边界修复已发布（tag `227a6f0`，Release run `52857119699`）；历史基线 `v0.10.0`（方向 1 基础批次，见 [v0.10 验收](v0.10-acceptance.md)）、`v0.9.0`（第二阶段增强 + v0.8.1 + F4 + F3 + F2 + F1 + F0 + M18/M19/M20）及更早版本。状态与验证结论统一记录在 [STATUS.md](STATUS.md)，不再在各文档复制“最近 CI 提交”。
- Playwright 视觉回归（路由 mock 截图，13 张 Linux 基线）已接入 `OpenAPI contract + Web` CI 门禁；v0.10 K6 要求 13 张基线零差异。现有质量门禁由 Rust 测试、契约/类型漂移检查、Web Vitest/独立测试、视觉回归、边缘容器回归与 Compose/当前源码/外部 overlay 冒烟承担；v0.10 K1 起增加 Linux-only `kernel` job（内核测试/边界检查）。未接入完整后端 Playwright E2E；已知缺口见 [STATUS.md](STATUS.md)。

## 5. 文档维护要求

- 架构策略变化：更新 `architecture.md`、`decisions.md` 与 `design-standards.md`，并按约定创建 `arch-vX.Y` 标签（当前 v0.9）。
- 新功能实施：先确认专项设计/决策，再实现迁移/API/任务/Web/测试，并同步更新 OpenAPI、`docs/api-contract.md`、`.env.example`、运维/部署/Wiki 与发布说明。
- 明确区分“已实现（已发布）/部分实现（未验收）/规划中/已取消/冻结/待决策”，不得把尚未实现或已取消的能力描述为已上线功能；Wiki 与主文档保持同一基线。
- 当前状态只在 [STATUS.md](STATUS.md) 维护，其他文档不复制“最新提交/最近 CI”摘要；未验收/冻结能力不得描述为生产可用。
- 每个里程碑在 `docs/wiki/Release-Notes.md` 记录标签、迁移、行为变更与验证结果；所有质量门禁遵循 [设计与工程标准](design-standards.md)。
- 不再在根目录或 `docs/` 下新增 `README.md`；GitHub 首页信息统一维护在 `docs/PROJECT.md`。
