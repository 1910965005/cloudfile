# P0-1 上传/外部 I/O 事务边界修复验收记录

| 项目 | 内容 |
| --- | --- |
| 状态 | 已完成发布验收（`v0.10.1` tag `227a6f0`；Release workflow run `52857119699` 成功；本地容器已切换验收） |
| 基线 | `main` `b7db17e`（v0.10.0 release backfill 之后） |
| 分支/PR | `fix/p0-1-upload-control-data-plane` / PR #75 |
| 范围 | P0-1 上传控制面/数据面分离；同批 P0-2 copy 配额清理、P0-5 文件请求并发/原子提交、P0-6 `allowedContentTypes` 校验；预览 pack 封口短事务化；请求体超时/流并发限制；DB pool/事务防护；copy 回退流式化 |
| 版本 | `v0.10.1` |
| 迁移 | 新增 `0028_upload_control_plane.sql`；`0001`–`0027` 不可变；摘要已随 `v0.10.1` 写入 `scripts/released-migrations.sha256` |

## 1. 实现要点

- **上传状态机**：`upload_session.status` 扩展为 `preparing`/`created`/`uploading`/`verifying`/`committing`/`committed`/`failed`/`aborted`/`expired`；新增 `control_token`/`control_lease_expires_at`/`control_started_at`（不暴露到 `UploadSessionDto`）。
- **短事务控制面**：`create_upload` 的 multipart 创建、`upload_single_stream` 的流式 PUT、`complete_upload` 的 ListParts/Complete/HEAD 均在事务/连接/行锁之外执行；通过数据库 CAS/lease、心跳续租与本地取消注册表加速取消（数据库为唯一真相）。
- **并发/幂等语义**：同一 upload ID 并发 PUT/complete 返回 `409 upload_in_progress`；状态不允许返回 `409 upload_state_conflict`；`verifying` 重复 PUT 幂等成功且不重写对象；`committed` 重复 complete 幂等返回原文件。
- **失败策略**：短时传输/超时错误回到 `created` 保留 quota（策略 A）；确定性校验/缺失对象/元数据冲突进入 `failed` 并释放 quota、入队幂等 cleanup；提交中短时 S3 错误回到可重试状态；CompleteMultipartUpload 崩溃窗口通过 `NoSuchUpload` + `HEAD` 恢复。
- **Worker 恢复**：过期会话终态释放配额；stale `preparing` 通过 S3 `ListMultipartUploads`/abort 清理孤儿 multipart；stale `uploading` 恢复 `created`；stale `committing` 恢复 `verifying`，均不重复释放配额。
- **预览 pack**：`preview_asset`/`preview_pack` 使用 claim token/lease；短事务 claim 后事务外读取/上传 pack，短事务 CAS finalize；失败释放 claim，过期 claim 由后续执行回收，GC 不删除活跃 open claim。
- **上传流防护**：`CLOUDFILE_UPLOAD_STREAM_IDLE_TIMEOUT_SECONDS`（单帧 idle timeout）、`CLOUDFILE_UPLOAD_STREAM_TIMEOUT_SECONDS`（总时长/会话有效期上限）、`CLOUDFILE_UPLOAD_MAX_CONCURRENT_STREAMS`（独立进程级上传流信号量，超限 `503 server_busy` + `Retry-After`）。
- **连接池防护**：`CLOUDFILE_DB_MAX_CONNECTIONS`/`CLOUDFILE_DB_ACQUIRE_TIMEOUT_SECONDS` 可配置；连接建立时设置 `idle_in_transaction_session_timeout`（默认 30s）。
- **P0-2**：`copy_job::cleanup_job` 在短事务内重新锁行读取最新 `copied_bytes`/`quota_reserved_bytes`/`staging_node_id` 精确释放配额与清理 staging；copy 回退分支改为 S3 有界流式 GET/PUT。
- **P0-5**：公开文件请求按请求行锁 + 活跃关联上传会话预留 `maxFiles`/`maxTotalBytes`；最终文件元数据、blob、quota 结算与 `file_request` 计数/审计在同一事务提交；失败/abort/expire 释放预留；重复提交幂等。
- **P0-6**：`allowedContentTypes` 显式传入空数组或非法 pattern 返回 `400`，不再静默过滤成无限制；`None` 默认行为不变。
- **客户端兼容**：CLI `cloudfile-transfer` 与 Web `upload-core` 识别 `preparing`/`committing` 为活跃状态，提交中跳过重复传输并重试 complete；不改 Web 页面/样式/文案/交互与视觉基线。

## 2. 自动化测试覆盖（CI 已全部通过）

| 要求 | 测试位置 |
| --- | --- |
| 慢上传不阻塞 DB / 并发 PUT 409 / verifying 幂等 PUT | `crates/cloudfile/tests/upload.rs::slow_upload_does_not_hold_db_locks_and_rejects_concurrent_writer` |
| idle 超时 408 保留 quota；上传流并发上限 503 | `crates/cloudfile/tests/upload.rs::upload_stream_timeouts_and_concurrency_limit_release_resources` |
| abort during stream 取消/单次配额释放/清理 | `crates/cloudfile/tests/upload.rs::abort_during_stream_cancels_writer_and_releases_quota_once` |
| multipart complete 崩溃窗口（NoSuchUpload + HEAD） | `crates/cloudfile/tests/upload.rs::multipart_complete_crash_window_recovers_via_head` |
| committing lease 恢复 / 确定性失败释放 quota | `crates/cloudfile/tests/upload.rs::committing_lease_recovery_and_missing_object_failure` |
| multipart preparing 崩溃窗口 / 孤儿 multipart abort | `crates/cloudfile/tests/worker.rs::worker_recovers_stale_preparing_multipart_and_aborts_orphan` |
| copy job 失败清理最新计数/配额/ledger/staging | `crates/cloudfile/tests/async_jobs.rs::failed_copy_job_uses_fresh_counters_to_release_quota_and_staging` |
| 预览 pack 过期 claim 恢复与失败释放 | `crates/cloudfile-preview/tests/preview_worker.rs::preview_pack_recovers_expired_claims_and_releases_failed_claims` |
| `allowedContentTypes` 非法/空拒绝 | `crates/cloudfile/tests/m10_features.rs::file_request_rejects_invalid_allowed_content_types` |
| 公开文件请求并发预留/原子提交/失败释放 | `crates/cloudfile/tests/m10_features.rs::file_request_concurrent_uploads_reserve_capacity_and_commit_atomically` |
| 连接池配置与 idle-in-transaction 防护生效 | `crates/cloudfile/tests/db_pool.rs::db_connect_applies_pool_configuration_and_transaction_guard` + `config/mod.rs` 单测 |
| 现有上传/DAV/公开文件请求/复制/预览/Worker 回归 | `upload.rs`、`worker.rs`、`copy.rs`、`preview.rs`、`cloudfile-dav`、`cloudfile-preview`、`cli_api` 等既有测试 |

## 3. 验收清单

- [x] GitHub Actions 全量 CI（Rust fmt/clippy/测试/RustFS、OpenAPI+Web、边缘、供应链、Compose/overlay/备份恢复）全绿（CI run `52802239644`）
- [x] 迁移校验（`bash scripts/check-migrations.sh`）通过；`0028` 摘要已随 `v0.10.1` 写入 `scripts/released-migrations.sha256`
- [x] 配置文档/`.env.example` 生成漂移检查通过
- [x] PR #75 回填与 release PR #77（merge `227a6f0`，CI run `52855122086` 全绿）合并保留 merge commit；创建并推送 `v0.10.1` tag（指向 `227a6f0`）；Release workflow run `52857119699` 成功

## 4. 合并与验证记录

- 2026-12-30：提交 `44bf30c` 初版、`cf19625`/`f179d63`/`d10fd2a`/`ad4a344` 修复 S3 错误识别、类型与 clippy/测试编译问题。
- 2026-12-30：PR #75 全量 CI run `52802239644` 全绿（Kernel、Rust workspace + integration 含 fmt/clippy/全量数据库测试/RustFS、OpenAPI contract + Web 含 Vitest/类型检查/构建/13 张 Playwright 视觉基线、Edge limits、Supply chain、Current-source Compose + overlays/外部 DB/S3/Redis/备份恢复演练）。
- 2026-12-30：PR #75 以 merge commit `e86b0b4` 合并到 `main`；分支 `fix/p0-1-upload-control-data-plane` 保留；回填 PR #76 以 merge `544f1c2` 合并。
- 2026-12-31：release PR #77（merge `227a6f0`，CI run `52855122086`）完成 `v0.10.1` 版本统一（crates/Cargo.lock/Web/OpenAPI/配置 schema/生产 `.env.example`）、`0028` 写入已发布迁移 manifest 与文档同步；创建 `v0.10.1` tag。
- 2026-12-31：`v0.10.1` Release workflow run `52857119699`（attempt 1）成功：CLI Linux x86_64 / Windows x86_64 / Android arm64-v8a 归档 + `SHA256SUMS`、GHCR `cloudfile`/`cloudfile-web:v0.10.1` 镜像、GitHub Release 4 assets、单实例 HTTP + HTTPS/Caddy Compose 冒烟全部通过；本地忽略的 `compose.images.yaml` 已切换 `v0.10.1` 并重建 `api`/`dav`/`worker`/`worker-copy`/`worker-scan`/`preview-worker`/`web-image`，`/healthz` 返回 `version: 0.10.1`、`/readyz` database/storage ok、CLI `0.10.1`、迁移版本 `28`、`cloudfile db check` 19 项不变量全部通过。
