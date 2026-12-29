# F1 统一配置 Schema 验收（v0.5.13）

| 项目 | 内容 |
| --- | --- |
| 状态 | 已完成（F1-A–F1-D）；`v0.5.13` 已发布并验证 |
| 版本 | `v0.5.13`（F1 统一配置 schema） |
| 基线 | 延续 F0 `v0.5.9`；无新增数据库迁移（仍为 `0001`–`0017`） |
| 验收记录 | [PROGRESS.md](../PROGRESS.md)、[STATUS.md](STATUS.md) |
| 发布验证 | `v0.5.13` Release run `52414375948` 成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release（4 assets）、单实例 HTTP 与 HTTPS/Caddy Compose 冒烟全部通过 |

## 1. 目标与范围

F1 在 F0 数据安全网之后、`v0.6.0` 统一节点模型之前统一服务端配置入口：

1. 环境变量声明、类型解析与默认值/范围集中在同一 schema；
2. API、Worker、DAV、Preview Worker、Migrate、DB check、Admin reset 启动严格校验并失败退出；
3. `/api/v1/system/capabilities` 的配置类字段从同一份已校验配置派生；
4. 生成并检查配置文档、根 `.env.example`、`deploy/compose/.env.example`；
5. 明确生产/开发/测试配置差异矩阵。

不在 F1 范围：新业务功能、数据库迁移、统一节点模型、动态热加载/配置中心/密钥管理服务；统一节点模型后续已在 `v0.6.0` F2 完成；M21–M23 继续冻结。

## 2. 验收矩阵

| 批次 | 交付物 | 自动化验证 |
| --- | --- | --- |
| F1-A 配置 schema 与严格解析 | `crates/cloudfile/src/config/schema.rs`、`ConfigSource`/类型解析/跨字段校验、`cloudfile config check/schema/docs/example`、[配置参考](configuration.md) | Rust 单测（默认值、非法 bool/int/range/URL/Redis/OIDC/TOTP、角色必填矩阵、secret 脱敏、未知变量 warning/`--strict`、schema 唯一性）；CLI 测试 `config_cli` |
| F1-B 运行时接入与 capabilities | `AppState`/Worker/DAV/Preview 配置注入；无请求/Worker 路径直接读服务端 `CLOUDFILE_*`；capabilities 从配置派生 | Rust 全量测试；`totp_config`/`api` capabilities 配置测试；源码直接环境变量读取扫描；当前源码/overlay 冒烟 |
| F1-C 文档/模板生成与漂移 | `docs/configuration.md` 生成、根 `.env.example`（dev）、`deploy/compose/.env.example`（prod）、生产/开发/测试矩阵、edge/compose 变量 schema 登记 | `OpenAPI contract + Web` 重新生成三份文件并 `git diff --exit-code`；Rust 测试扫描源码/Compose/edge 脚本变量声明；CLI backend `config check --role all --json`；源码栈 API 容器内 `config check --role api --json` |
| F1-D 文档/状态/版本/验收 | 本文档、STATUS/PROJECT/部署/运维/开发/安全/Wiki/Release Notes 同步、版本统一 `0.5.13` | 全量 CI + `v0.5.13` Release workflow（run `52414375948` 成功） |

## 3. 最终验收清单

- [x] 所有活跃 `CLOUDFILE_*` 与 Compose/edge/script/test/client 变量名/默认值/范围/角色/secret 在 schema 中声明
- [x] 非法已声明变量在启动前聚合报错并退出非 0；`CLOUDFILE_TOTP_*`/OIDC/Redis/URL/范围/跨字段规则严格校验
- [x] 未知 `CLOUDFILE_*` 默认 warning，`config check --strict` 失败；secret 在 Debug/错误/JSON 中脱敏
- [x] API/Worker/DAV/Preview/Migrate/DB check/Admin reset 统一解析配置；请求/Worker 路径无直接环境变量读取
- [x] capabilities 的 WebDAV/TOTP/限流/Redis 字段从同一已校验配置派生，WebDAV readiness probe 保留
- [x] `docs/configuration.md`、根 `.env.example`、`deploy/compose/.env.example` 由 schema 生成并通过 CI 漂移检查
- [x] 生产/开发/测试差异矩阵、解析规则、变量清单已生成并同步到文档/Wiki
- [x] 版本号统一升为 `0.5.13`（Rust crates、Cargo.lock、Web、OpenAPI、Compose 示例）
- [x] 全量 CI（Rust/契约/边缘/供应链/当前源码 overlay/备份恢复）通过
- [x] 创建 `v0.5.13` tag，Release workflow run `52414375948`（CLI 三平台归档/镜像/GitHub Release 4 assets/HTTP+HTTPS Compose 冒烟）成功并回填记录

## 4. 兼容性说明

- 之前部分变量非法时会静默回退或 clamp（如限流/上传/下载/版本/回收站/预览/sync/DAV/session/share/TOTP window）；F1 起启动失败并给出变量名与约束。
- 合法配置与默认值保持兼容；空字符串按未设置处理；`CLOUDFILE_DATABASE_URL` 优先于 `DATABASE_URL`，同时设置且不同只 warning。
- 新增本地运维命令 `cloudfile config check|schema|docs|example`；不新增业务 REST API。
- `edge-config.sh` 继续在 Nginx Web 镜像内使用 shell 严格解析；变量名/默认值由 schema 文档与漂移测试覆盖。
- 未实现/过期变量 `CLOUDFILE_SYNC_PULL_LIMIT`、`CLOUDFILE_SYNC_FALLBACK_POLL_SECONDS`、`CLOUDFILE_VERSION_MAX_TOTAL_BYTES_PER_FILE` 已从示例/文档移除。
- 未引入运行时 `CLOUDFILE_ENV` profile；prod/dev/test 差异通过 schema 生成模板与差异矩阵表达。
- `cloudfile-storage` 的 `S3Config::from_env` 仅保留为测试/底层兼容辅助；生产入口统一通过校验后的 `StorageConfig::to_s3_config()`。

## 5. 已知边界与后续

- 配置仍通过进程环境变量注入，不支持热加载/配置中心；修改需重启对应服务。
- `.env.example` 中 `CHANGE_ME*` 为占位符，生产启动前必须替换；生产示例直接用于启动会因占位密钥校验失败，这是预期行为。
- 镜像扫描/SBOM/cosign、ClamAV 等内容扫描与外部 DAST 仍不在范围。
- `v0.6.0` 统一节点模型（F2）已完成；后续 schema/迁移变更继续沿用 F0/F1 的迁移、校验、备份恢复与文档生成流程。
