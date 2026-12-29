# PROGRESS

> 当前大阶段：F1 统一配置 schema
> 基线版本：v0.5.13（已发布）
> F1 版本规划：v0.5.10–v0.5.14（按批次使用；最终统一发布 v0.5.13；未使用版本保留）
> 大阶段出口：批次 F1-A–F1-D 全部通过并完成 F1 验收；v0.6.0 留给统一节点模型
> 最后更新：2026-12-29

## F1 版本与 PR 规划

| 批次 | PR 内容 | 预留版本 |
| --- | --- | --- |
| F1-A | 配置 schema、纯解析/严格校验、`config check/schema` CLI | v0.5.10 |
| F1-B | API/Worker/DAV/Preview 运行时接入与 capabilities 同源 | v0.5.11 |
| F1-C | 配置文档/.env.example 生成与漂移检查、环境差异矩阵 | v0.5.12 |
| F1-D | F1 文档、状态、版本与最终验收 | v0.5.13 |
| 备用 | 修复/追加 PR | v0.5.14 |

## 批次 F1-A：统一配置 schema 与严格解析

- [x] A1 统一环境变量 schema 声明、类型解析与聚合错误
- [x] A2 服务角色必填/可选矩阵与跨字段校验
- [x] A3 `cloudfile config check/schema` 命令与单测
- [x] A4 secret 脱敏与未知变量 warning/strict 策略
- [x] A5 清理未实现变量并接入 CI 校验

## 批次 F1-B：运行时接入与 capabilities 同源

- [x] B1 API/Worker/DAV/Preview/Migrate/DB check/Admin 启动统一解析配置
- [x] B2 AppState/Worker/DAV/Preview 配置注入，移除请求/Worker 路径直接读环境变量
- [x] B3 capabilities 从同一配置派生并保留 WebDAV readiness probe
- [x] B4 启动失败/capabilities/兼容性测试与现有测试迁移

## 批次 F1-C：配置文档/模板生成与漂移检查

- [x] C1 由 schema 生成 `docs/configuration.md` 与生产/开发/测试差异矩阵
- [x] C2 生成根 `.env.example`、`deploy/compose/.env.example`
- [x] C3 CI 生成文件 diff 与变量漂移检查
- [x] C4 edge 配置变量 schema/默认值/回归对齐

## 批次 F1-D：文档、状态、版本与最终验收

- [x] D1 更新部署/运维/开发/安全/Wiki 文档与 F1 验收文档
- [x] D2 版本统一 0.5.13 与兼容性说明
- [x] D3 全量 CI、Release tag 验证与 PROGRESS/STATUS/Release Notes 回填

## F0 历史版本与 PR 规划（已完成）

| 批次 | PR 内容 | 预留版本 |
| --- | --- | --- |
| F0-A | 迁移规范、旧库升级测试、结构一致性、并发迁移安全 | v0.5.4 |
| F0-B | 数据库不变量清单与只读 `db check` 命令 | v0.5.5 |
| F0-C | 备份/恢复脚本与 CI 恢复演练 | v0.5.6 |
| F0-D1 | `cargo deny` 供应链门禁 | v0.5.7 |
| F0-D2 | 当前源码镜像扫描门禁 | v0.5.8 |
| F0-D3 | F0 文档、版本与最终验收 | v0.5.9 |
| 备用 | 修复/追加 PR | v0.5.10 |

> 实际发布：F1 统一发布 `v0.5.13`（PR #31–#34，Release run `52414375948`）；F1 预留 `v0.5.10`–`v0.5.12`/`v0.5.14` 未单独发布。

> 实际发布：F0 统一发布 `v0.5.9`（PR #24–#29，Release run `52337521370`）；`v0.5.3`–`v0.5.8`、`v0.5.10` 未单独发布。

## 批次 F0-A：迁移安全网与升级测试

- [x] A1 迁移规范文档与已发布迁移不可变校验脚本
- [x] A2 v0.5.2 旧库种子、升级到最新迁移与数据保留测试
- [x] A3 新装库与升级库 schema 一致性及迁移幂等测试
- [x] A4 多进程并发启动迁移安全回归
- [x] A5 CI 接入迁移检查并记录验证证据

## 批次 F0-B：数据不变量与诊断

- [x] B1 只读 `cloudfile db check` / JSON 输出与退出码
- [x] B2 多态引用、版本、Blob、配额、上传、任务、同步、生命周期检查
- [x] B3 数据不变量文档与异常数据注入测试
- [x] B4 CI/源码栈冒烟接入 db check

## 批次 F0-C：备份、恢复与演练

- [x] C1 生产备份/恢复脚本、SHA256 与迁移版本 manifest
- [x] C2 CI 备份 → 全新数据库恢复 → 启动 API → 文件/分享验证
- [x] C3 对象存储/TOTP 密钥边界与恢复运维文档

## 批次 F0-D：供应链与发布门禁

- [x] D1 `deny.toml` 与 `cargo deny` CI 门禁
- [x] D2 当前源码镜像扫描与报告/阈值策略
- [x] D3 F0 文档、状态、版本与最终验收

## 完成记录

- 2026-12-29：F1-D（D1–D3）完成，PR #34/#35；版本统一升级为 `0.5.13`（crates/Cargo.lock/Web/OpenAPI/schema/生成模板），新增 F1 验收与配置参考文档，同步 STATUS/部署/运维/开发/安全/规划/Wiki/Release Notes 文档并记录严格配置校验兼容性说明；PR #34 全量 CI（Rust、OpenAPI/Web 含配置文档与模板 diff、边缘回归、供应链、当前源码/overlay/API 容器 config check/备份恢复演练）通过；创建并推送 `v0.5.13` tag，Release workflow run `52414375948` 成功，CLI 三平台归档与 SHA256SUMS、正式 `cloudfile`/`cloudfile-web` 镜像、GitHub Release（4 assets）与 HTTP/HTTPS/Caddy Compose 冒烟全部通过；F1-A–F1-D 全部完成。
- 2026-12-29：F1-C（C1–C4）完成，PR #33；新增配置文档/`docs/configuration.md`、根 `.env.example`（dev）、`deploy/compose/.env.example`（prod）生成命令与 CI diff 检查；新增生产/开发/测试差异矩阵、schema 变量漂移与运行时直接读环境变量扫描测试；源码栈 API 容器内执行 `cloudfile config check`；OpenAPI/Web、Rust、边缘与当前源码/backup drill CI 全绿。
- 2026-12-29：F1-B（B1–B4）完成，PR #32；API/Worker/DAV/Preview/Migrate/DB check/Admin reset 启动统一解析并严格校验配置；AppState/Worker/DAV/Preview 注入配置并移除请求/Worker 路径直接读环境变量；capabilities 从同一校验配置派生并保留 WebDAV readiness probe；更新 TOTP/API/版本/回收站等测试并全量 CI（含当前源码与备份恢复演练）通过。
- 2026-12-29：F1-A（A1–A5）完成，PR #31；新增统一环境变量 schema（覆盖运行时/edge/compose/script/test/client 元数据）、纯 ConfigSource 解析与严格类型/范围/URL/跨字段校验、角色必填矩阵、secret 脱敏、未知变量 warning/`--strict` 与 `cloudfile config check/schema` 命令及单测/CLI 测试；清理未实现 sync/version 示例变量；Rust、OpenAPI/Web、边缘、供应链与当前源码/backup drill CI 全绿。
- 2026-12-29：F0-D3（D3）完成，PR #29/#30；版本统一升级为 `0.5.9`（crates/Cargo.lock/Web/OpenAPI/Compose `.env.example`），新增 F0 验收与供应链门禁文档，同步 STATUS/部署/运维/安全/Wiki/规划文档并移除过期供应链缺口描述；PR #29 全量 CI（Rust、OpenAPI/Web、边缘回归、供应链、当前源码/overlay/镜像扫描/备份恢复演练）通过；创建并推送 `v0.5.9` tag，Release workflow run `52337521370` 成功，CLI 三平台归档与 SHA256SUMS、正式 `cloudfile`/`cloudfile-web` 镜像、GitHub Release（4 assets）与 HTTP/HTTPS/Caddy Compose 冒烟全部通过；F0-A–F0-D 全部完成，`PROGRESS.md` 全部勾选。
- 2026-12-28：F0-D2（D2）完成，PR #28；CI 对当前源码 `cloudfile` 与 `cloudfile-web` 镜像执行 Trivy HIGH/CRITICAL（仅未修复项忽略）扫描，失败阻断并上传报告 artifact；Web 镜像与边缘回归升级到 `nginx:1.30.9-alpine`，Web 镜像构建时应用 Alpine 安全更新。
- 2026-12-28：F0-D1（D1）完成，PR #27；新增 `deny.toml` 供应链策略与 CI `Supply chain gates` 的 `cargo deny check` 门禁。
- 2026-12-28：F0-C（C1–C3）完成，PR #26；新增 PostgreSQL 备份/恢复脚本（custom dump、SHA256、迁移版本 manifest、空库校验/--force）、对象存储/TOTP 密钥/外部依赖边界文档与 CI 真实备份→换卷→恢复→API 验证演练。
- 2026-12-28：F0-B（B1–B4）完成，PR #25；新增只读 `cloudfile db check`（人类/JSON 输出与退出码）、16 项数据库不变量检查、数据不变量文档与异常注入测试，并接入当前源码/overlay 冒烟。
- 2026-12-28：F0-A（A1–A5）完成，PR #24；新增数据库迁移规范与已发布迁移不可变校验、v0.5.2 种子升级/新旧结构一致性/幂等/并发迁移安全测试，并接入 CI。
- 2026-12-28：M20（A1–D5）完成并随 `v0.5.1` 发布；PR #9–#16，Release workflow run `52270783162` 成功；未创建 `v0.5.0` tag。
- 2026-12-28：M19 批次 A（A1–A6）完成，PR #18；冻结路由分类、按分类限速/连接/带宽变量、显式受信代理默认空、边缘 429 JSON 与 API 429 原样透传契约；规划/部署/架构/API 契约与 `.env.example` 已同步，M19 标记解冻开发中。
- 2026-12-28：M19 批次 B（B1–B5）完成，PR #19；Nginx 分类限速/连接/带宽配置生成、显式受信代理、SSE/上传/下载/DAV 路由分离与 429 透传实现完成，`nginx -t` 配置矩阵在 CI 校验。
- 2026-12-28：M19 批次 C（C1–C5）完成，PR #20；新增真实 Nginx 容器边缘回归与 CI 任务，覆盖默认关闭、分类隔离、边缘/上游 429 契约、上传下载/SSE/WebDAV/公开分享流式、带宽/并发限制、受信代理真实 IP 与伪造 XFF 防护；下载/分享与 DAV 使用有界内存响应缓冲使 `limit_rate` 生效，SSE 保持关闭缓冲。
- 2026-12-28：M19 批次 D（D1–D5）完成，PR #21；修复外部 DB/S3 overlay 依赖保留与 Redis overlay 注释，新增当前源码栈、开启边缘限速源码栈、外部 PostgreSQL、外部 S3 及组合 overlay 真实启动冒烟与 CI 任务；同步生产环境变量模板和部署说明。
- 2026-12-28：M19 批次 E1–E2 完成，版本号统一升级为 0.5.2，OpenAPI 版本同步，STATUS/规划/部署/运维/安全/架构/API 契约/Wiki/发布说明全部更新为 M18+M19+M20 已发布与 M21-M23 冻结；PR #22。
- 2026-12-28：M19 批次 E3–E5 完成，PR #23 记录发布验证；PR #22 全量 CI（Rust、OpenAPI/Web、边缘配置/容器回归、当前源码/外部 overlay）通过；创建并推送 `v0.5.2` tag，Release workflow run `52298063064` 成功，CLI 三平台归档、正式镜像、GitHub Release（4 assets）与 HTTP/HTTPS Caddy Compose 冒烟全部通过；未创建 `v0.5.0` tag，`PROGRESS.md` 全部勾选。
<!-- 每完成一个小阶段并验证后，勾选对应复选框并追加一句完成记录；未验证不得勾选。 -->
