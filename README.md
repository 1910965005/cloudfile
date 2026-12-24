# cloudfile

基于对象存储的云盘体系，采用模块化架构，以 API 为第一设计对象，再基于 API 构建 SPA Web 端及其他客户端。

## 当前阶段

架构设计已确定技术选型，进入阶段 0 工程骨架与兼容性验证。当前架构版本：**v0.4**。

## 核心方向

- 控制面与数据面分离：PostgreSQL 和 API 管理状态，对象存储承载文件数据。
- 元数据与实体文件分离：逻辑文件信息在数据库中，对象存储中只保存以系统生成 key 命名的不可变对象。
- 标识：内部实体统一使用 UUIDv7；逻辑 `file_id` 与物理 `blob_id` 分离，对象 key 由 `blob_id` 派生。
- 两种上传路径：服务端流式中转，或服务端签发预签名地址后由客户端直传对象存储。服务端提供默认策略，客户端可在允许范围内显式覆盖。
- 多用户与空间模型：支持个人空间、团队空间及空间间共享授权。
- 大文件：直传与中转统一采用逻辑分片 + S3 Multipart Upload，支持分片级续传；默认 100 MiB 阈值、16 MiB 自适应分片。
- 校验：使用 S3 原生校验和，首选 CRC64NVME，RustFS 不支持时回退 CRC32C/SHA-256。
- 认证：标准 OIDC 为普通用户主认证方式，默认内置本地管理员账号与本地应急模式。
- 预览：缩略图作为派生资产异步生成，通过 `PreviewStore` 抽象存储，目标形态为对象存储打包（pack）+ 缓存。
- 模块化单体起步：模块边界清晰，后续按需要拆分服务。
- API 优先：SPA、桌面端、移动端和 CLI 共用同一套 API。

## 技术选型

- 后端：Rust（Axum + Tokio + SQLx + aws-sdk-s3），自建 PostgreSQL 任务表。
- 契约：utoipa 生成并提交 OpenAPI，前端生成 TypeScript 客户端。
- 前端：React + TypeScript + Vite + pnpm，TanStack Query / Router，独立 `upload-core` 包。
- Worker / CLI：Rust；桌面端后续用 Tauri 2 复用 SPA。

## 文档

- [架构设计（当前 v0.4）](docs/architecture.md)：总体架构、身份与空间模型、上传下载体系、预览缩略图、数据模型、任务生命周期、技术选型与演进路线。
- [决策记录（v0.4）](docs/decisions.md)：D1-D10、O1-O8、T1-T8 决策、缩略图存储分析、方案对比与参考资料。

## 架构版本

- 每个架构策略版本在 `docs/architecture.md` 文首标明版本号并记录变更摘要。
- 历史版本通过 Git 标签保存：`arch-v0.1`、`arch-v0.2`、`arch-v0.3`、`arch-v0.4`。
- 当前工作区文件始终代表最新有效版本。
