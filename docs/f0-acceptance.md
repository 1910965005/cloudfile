# F0 迁移与数据安全网验收（v0.5.9）

| 项目 | 内容 |
| --- | --- |
| 状态 | 已完成（F0-A–F0-D）；`v0.5.9` 已发布并验证 |
| 基线 | 从 `v0.5.2` 升级；无新增数据库迁移（仍为 `0001`–`0017`） |
| 验收记录 | [PROGRESS.md](../PROGRESS.md)、[STATUS.md](STATUS.md) |
| 发布验证 | `v0.5.9` Release run `52337521370` 成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）、单实例 HTTP 与 HTTPS/Caddy Compose 冒烟全部通过 |

## 1. 目标与范围

F0 是进入 `v0.6.0` 统一节点模型（计划中的主要破坏性变更）前的迁移与数据安全网，包含：

1. 已发布迁移不可变校验、旧库升级测试、新旧 schema 一致性与并发迁移安全；
2. 只读数据库不变量检查 `cloudfile db check`；
3. 生产 PostgreSQL 备份/恢复脚本、校验与真实 CI 恢复演练；
4. `cargo deny` 与当前源码镜像漏洞扫描供应链门禁；
5. 文档、状态、版本与最终验收。

F0 不包含新业务功能、不新增数据库迁移、不引入统一节点模型实现；`v0.5.0` 未创建 tag，`v0.5.1`/`v0.5.2`/`v0.4.0` 为历史版本。F0 批次版本规划为 `v0.5.4`–`v0.5.10`，最终统一发布版本为 `v0.5.9`。

## 2. 验收矩阵

| 批次 | 交付物 | 自动化验证 |
| --- | --- | --- |
| F0-A 迁移安全网 | `scripts/check-migrations.sh`、`scripts/released-migrations.sha256`、`crates/cloudfile/tests/migration_safety.rs`、`tests/fixtures/v052_seed.sql`、[数据库迁移规范](database-migrations.md) | Rust job：迁移文件检查；v0.5.2 种子升级到最新、数据保留、新旧 schema 一致、重复迁移幂等、并发迁移锁测试 |
| F0-B 数据不变量 | `crates/cloudfile/src/integrity.rs`、`cloudfile db check [--json]`、`crates/cloudfile/tests/integrity_check.rs`、[数据不变量](data-invariants.md) | Rust job 异常注入测试；源码栈与备份恢复演练末尾执行 `cloudfile db check --json` |
| F0-C 备份恢复 | `scripts/backup-prod.sh`、`scripts/restore-prod.sh`、`scripts/test-backup-restore.sh`、[备份恢复](backup-restore.md) | `Current-source Compose + overlays`：真实建数据 → 备份（checksum+manifest）→ 删除 PG 卷 → 恢复 → 重启后验证登录/Token/文件内容/分享 → `db check` |
| F0-D1 依赖供应链 | `deny.toml`、CI `Supply chain gates`、[供应链门禁](supply-chain.md) | `cargo deny check`（advisory/许可证/重复版本/来源） |
| F0-D2 镜像扫描 | Trivy 扫描当前源码 `cloudfile`/`cloudfile-web` 镜像，报告 artifact；Web runtime 升级到 `nginx:1.30.9-alpine` 并构建时应用 Alpine 安全更新 | `Current-source Compose + overlays`：HIGH/CRITICAL 可修复漏洞阻断并上传 `trivy-image-reports` |
| F0-D3 文档版本验收 | 本文档、STATUS/运维/部署/安全/Wiki 同步、版本号统一 `0.5.9` | 全量 CI + `v0.5.9` Release workflow（run `52337521370` 成功） |

## 3. 最终验收清单

- [x] 已发布迁移 `0001`–`0017` 未修改，校验脚本通过
- [x] `v0.5.2` 旧库升级与全新库 schema 一致，幂等且并发启动安全
- [x] `cloudfile db check` 只读、支持 `--json`、error 非 0/warning 不阻断，异常数据可检出
- [x] 备份脚本生成 custom dump + SHA256 + manifest，恢复脚本校验 checksum 并默认拒绝覆盖非空库
- [x] CI 真实完成备份 → 全新 PostgreSQL → 恢复 → API/登录/Token/文件/分享/`db check` 验证
- [x] 对象存储、TOTP 密钥、外部 DB/S3 备份边界已文档化
- [x] `cargo deny` 与当前源码 HIGH/CRITICAL 镜像扫描进入 CI 并阻断失败
- [x] 版本号统一升为 `0.5.9`（Rust crates、Cargo.lock、Web、OpenAPI、Compose `.env.example`）
- [x] 文档、STATUS、PROGRESS 与供应链/备份/迁移/不变量文档同步
- [x] 创建 `v0.5.9` tag，Release workflow run `52337521370`（CLI 三平台归档/镜像/GitHub Release 4 assets/HTTP+HTTPS Compose 冒烟）成功并回填记录

## 4. 已知边界与后续

- `db check` 只诊断不自动修复；修复仍通过 Worker/领域逻辑并写审计。
- 备份脚本仅覆盖生产 Compose 内置 PostgreSQL；外部 PostgreSQL/S3 使用服务商原生工具；对象存储数据与 TOTP 加密密钥需独立备份/演练。
- 镜像扫描只覆盖 CI 构建的当前源码镜像，不替代运行时扫描；SBOM/cosign 后置。
- `deny.toml` 当前保留 `RUSTSEC-2026-0543`（chrono）临时豁免，后续依赖迁移需移除。
- M21 组织/多组织、M22 OIDC RBAC、M23 Passkey 继续冻结；不进入 F0 或当前发布声明。
- 下一大阶段 `v0.6.0` 统一节点模型尚未开始；破坏性 schema 变更必须沿用 F0 的迁移规范、旧库升级测试、备份恢复与不变量检查流程。
