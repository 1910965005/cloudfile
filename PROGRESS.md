# PROGRESS

> 当前大阶段：F0 迁移与数据安全网
> 基线版本：v0.5.9（已发布）
> F0 版本规划：v0.5.4–v0.5.10（按批次使用；未使用版本保留；必要时可追加）
> 大阶段出口：批次 F0-A–F0-D 全部通过并完成 F0 验收
> 最后更新：2026-12-29

## 版本与 PR 规划

| 批次 | PR 内容 | 预留版本 |
| --- | --- | --- |
| F0-A | 迁移规范、旧库升级测试、结构一致性、并发迁移安全 | v0.5.4 |
| F0-B | 数据库不变量清单与只读 `db check` 命令 | v0.5.5 |
| F0-C | 备份/恢复脚本与 CI 恢复演练 | v0.5.6 |
| F0-D1 | `cargo deny` 供应链门禁 | v0.5.7 |
| F0-D2 | 当前源码镜像扫描门禁 | v0.5.8 |
| F0-D3 | F0 文档、版本与最终验收 | v0.5.9 |
| 备用 | 修复/追加 PR | v0.5.10 |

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
