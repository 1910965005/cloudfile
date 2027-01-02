# PROGRESS

> 当前阶段：`v0.12.1` 阶段 1 体验止血与体感统一发布准备中（PR #96–#97 已合并全绿，待打 tag 与 Release 验收）；上一正式版本：`v0.12.0`
> 版本状态：`v0.12.1` 准备发布（`release/v0.12.1`）；历史 `v0.12.0` 已发布（Release run `53255970541`，tag `bd0b17e`）；`v0.11.4` 已发布（Release run `53144577097`，tag `2f36a95`）；`v0.10.3` 已发布（Release run `53016782533`，tag `52021f9`）；`v0.10.2` 已发布（Release run `53011779415`，tag `f53cff7`）；`v0.10.1` 已发布（Release run `52857119699`，tag `227a6f0`）；`v0.10.0` 已发布（Release run `52671017757`）
> v0.12 详细规范：[docs/v0.12-preview-web-closure-plan.md](docs/v0.12-preview-web-closure-plan.md) · 决策：[docs/decisions.md](docs/decisions.md)（AB-D1–AB-D8）
> v0.10 详细规范：[docs/v0.10-kernel-cli-web-plan.md](docs/v0.10-kernel-cli-web-plan.md)
> v0.10 决策：[docs/decisions.md](docs/decisions.md)（KD1–KD14）
> 执行规则：本地只编辑文档/源码与格式化/静态检查；编译、测试、镜像构建全部在 GitHub Actions；每个 PR 独立分支/PR/merge commit，保留 merge commit，**全量 CI 绿灯后合并**；仅正式发布打 `vX.Y.Z` tag。

## v0.12.1 体验止血、全站体感统一与节点 UUID 搜索（发布准备中）

> 验收记录：[docs/v0.12.1-acceptance.md](docs/v0.12.1-acceptance.md)；零新增数据库迁移（保持 `0001`–`0028`）。

- [x] 后端 PR #96（merge `1564b1a`）：`AccessAuditDeduper` 10 分钟去重、`file.previewed`/`file.downloaded` 拆分、跳过 `start > 0` Range 与 WebDAV `HEAD`、移除 `preview.generated`/`preview.pack.sealed` 噪音审计、`/api/v1/search` 支持文件/目录 UUID 与 `scope=id`、OpenAPI/TS schema 同步
- [x] 前端 PR #97（merge `ca3e4d6`）：统一 `audit-actions.ts` 与可点击节点 ID 链接、`SearchPage` `scope=id`/表头/选中态、`SettingsLayout`/`AdminLayout` 持久化路由与自动滚入视野、回收站/收藏/公开分享/表格 hover 与复选框统一、安卓 WebDAV 及窄屏防溢出、`webdav?.endpoints` 空值保护、2 项 390px Playwright 回归测试
- [ ] `release/v0.12.1` 合并、打 tag `v0.12.1`、Release workflow 验证、本地容器验收与 backfill 回填

## v0.12.0 大 A+B：全格式在线预览与 Web 能力闭环（已发布）

**目标**：交付 A1 全格式在线预览（视频/音频/PDF/文本/Markdown/代码，含公开分享）与 B Web 能力闭环及性能优化（`/shares?tab=requests` 文件请求中心、复用 `qrcode.react` 二维码弹窗、`/admin/webhooks`、`/admin/audit`、大目录 `>100` 虚拟滚动、`upload-core` IndexedDB 断点续传持久化）。**零新增数据库迁移**（保持 `0001`–`0028`），A2（后端 `ffmpeg`/`poppler` 缩略图）延后，M21–M23 继续冻结。验收记录：[docs/v0.12.0-acceptance.md](docs/v0.12.0-acceptance.md)。

### AB-0 ~ AB-6 PR 进度表

| # | 批次 / PR | 分支 | 状态 | 核心交付 | 合并记录 / CI / 验证证据 |
| --- | --- | --- | --- | --- | --- |
| 0 | AB-0 文档先行 | `docs/v0.12-ab0-planning` | [x] 已合并 | `v0.12-preview-web-closure-plan.md`、`decisions.md`（AB-D1–AB-D8）、API 契约、架构、Web 指南、部署基线修正、STATUS/INDEX/PROJECT/Wiki | PR #88 / merge `a6c3380` / CI run `53228340169` |
| 1 | AB-1 后端增量 API | `feat/v0.12-ab1-inline-and-audit-api` | [x] 已合并 | `?disposition=inline` 安全白名单与 `nosniff`/`CSP: sandbox`、公开分享 Range 206 与下载计数保护、只读 `GET /api/v1/admin/audit`、OpenAPI/TS schema 同步 | PR #89 / merge `84aea91` / CI run `53235258693` |
| 2 | AB-2 全格式在线预览 | `feat/v0.12-ab2-rich-preview` | [x] 已合并 | `preview-utils` 分类扩展、统一多格式 `PreviewDialog`（安全 Markdown/HTML·SVG 源码/1 MiB Range）、文件/搜索/收藏/公开分享联动 | PR #90 / merge `da16df0` / CI run `53240616439` |
| 3 | AB-3 文件请求中心与二维码 | `feat/v0.12-ab3-requests-and-qr` | [x] 已合并 | `/shares?tab=requests`、`FileRequestDialog` MIME 预设与 P0-6 校验、`QrCodeDialog`（复用 `qrcode.react`） | PR #91 / merge `9e5da94` / CI run `53243821479` |
| 4 | AB-4 管理后台补全 | `feat/v0.12-ab4-admin-webhooks-audit` | [x] 已合并 | `/admin/webhooks`（CRUD/一次性 Secret/投递记录）与 `/admin/audit`（筛选/分页/展开/JSON·CSV 导出） | PR #92 / merge `b98db98` / CI run `53247974176` |
| 5 | AB-5 虚拟滚动与 IndexedDB 续传 | `feat/v0.12-ab5-virtual-and-idb-resume` | [x] 已合并 | `upload-core` IndexedDB 续传（24h 清理 + 三级降级）与提示；`FilesPage` `>100` 条虚拟滚动 | PR #93 / merge `95ee093` / CI run `53251063410` |
| 6 | AB-6 发布与验收回填 | `release/v0.12.0` + `docs/v0.12.0-release-backfill` | [x] 已发布 | 版本统一 `0.12.0`、验收文档、tag 发布、本地 `compose.images.yaml` 容器验收、回填文档 | PR #94 / merge `bd0b17e` / CI run `53254655967` / tag `v0.12.0` / Release run `53255970541` |

### 分步清单

- [x] **AB-0**：完成全套规划文档、AB-D1–AB-D8 决策、API/架构/UI/部署/状态/索引/项目概览/Wiki 文档先行与静态链接校验（PR #88 / `a6c3380`）
- [x] **AB-1**：后端安全 `inline`、公开分享 Range 206 与计数保护、只读 `GET /api/v1/admin/audit` + Rust 集成测试 + `generated-api-contract` 同步（PR #89 / `84aea91`）
- [x] **AB-2**：统一多格式预览与公开分享预览 + Vitest 安全/交互测试 + 视觉回归通过（PR #90 / `da16df0`）
- [x] **AB-3**：文件请求中心、MIME 预设与 `QrCodeDialog` + Vitest + 视觉回归通过（PR #91 / `9e5da94`）
- [x] **AB-4**：`/admin/webhooks` 与 `/admin/audit` + Vitest（PR #92 / `b98db98`）
- [x] **AB-5**：IndexedDB 续传持久化 + `>100` 虚拟滚动（`update-web-lockfile.yml` 同步 `@tanstack/react-virtual`）+ 2000 条渲染测试与视觉基线零漂移（PR #93 / `95ee093`）
- [x] **AB-6**：release PR #94（merge `bd0b17e`，CI run `53254655967`）全量 CI 全绿；tag `v0.12.0` 指向 `bd0b17e`；Release run `53255970541` 成功（三平台 CLI+`SHA256SUMS`、GHCR 镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟）；本地容器已切换 `v0.12.0` 并验证 `/healthz` version 0.12.0、`/readyz` database/storage ok、Web 200、CLI `cloudfile-cli 0.12.0`、`db check` 19 项不变量 clean

## v0.11.4 Web 体验、回收站与公开资料（已发布）

> 分支：`fix/web-v0.11.4`；PR #85，CI run `53141974724` 全绿，merge `662a39a`；验收记录：[docs/v0.11.4-acceptance.md](docs/v0.11.4-acceptance.md)。

- [x] 复选框默认隐藏、悬停/聚焦/选中显示；批量栏并入命令栏避免文件列表下移
- [x] 列表 sm / 网格 md 预览；统一实心 `FolderIcon`（无浅黄底、放大占比）
- [x] 共享者完整公开资料（username/email/displayName/status/statusEmoji/statusText/avatar/createdAt），仅同租户登录用户、匿名 401、跨租户/停用 404
- [x] 回收站 `/trash/folder/$nodeId` 独立子页面、统一文件列表/网格、面包屑祖先、只读预览接口与详情抽屉
- [x] 上传队列双入口 toggle、点击外部关闭、Escape 关闭且任务不取消
- [x] 搜索标签可搜索多选 + tagIds URL/AND 过滤 + 已选 chips
- [x] 设置概览 3 列核心卡片 + 紧凑快捷入口；设置导航统一字重防位移
- [x] OpenAPI/TS schema、Vitest/Playwright 新测试、视觉基线更新；全量 CI 通过
- [x] release PR #86（merge `2f36a95`，CI run `53142885482`）全量 CI 全绿；tag `v0.11.4` 指向 `2f36a95`；Release run `53144577097` 成功（三平台 CLI+`SHA256SUMS`、GHCR 镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟）；本地容器已切换 `v0.11.4` 并验证 healthz version 0.11.4、readyz ok、Web 200、CLI 0.11.4、迁移 28、`db check` clean

## v0.10.3 CLI 路径语义、默认空间与命令体验（已发布）

> 分支：`fix/cli-v0.10.3`；PR #80，CI run `53012471798` 全绿，merge `b7f5839`；验收记录：[docs/v0.10.3-acceptance.md](docs/v0.10.3-acceptance.md)。

- [x] 默认空间解析优先个人空间，支持 `default:`/`personal:` 别名与 `ls` 无参数根目录
- [x] `download` 目录语义、自动创建目录提醒、尾随 `/`/`/.`、同名末段精确路径、`--output-file`
- [x] `upload` 末尾位置目标、Windows/Linux 路径解析、shell 反斜杠保留与 `--to` 兼容
- [x] `mkdir` 自动创建父目录、`-p/--parents` 兼容、`--parent-id` 替代冲突的 `--parent`
- [x] 帮助示例/描述、本地路径错误提示、CLI 指南/架构文档与 help golden 同步
- [x] 真实 API 集成测试/单元测试/全量 CI 通过（无 API/迁移变更）
- [x] release PR #83（merge `52021f9`，CI run `53014919637`）全量 CI 全绿；tag `v0.10.3` 指向 `52021f9`；Release run `53016782533` 成功（三平台 CLI+`SHA256SUMS`、GHCR 镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟）；本地容器已切换 `v0.10.3` 并验证 healthz version 0.10.3、readyz ok、Web 200、CLI 0.10.3、迁移 28、`db check` clean

## v0.10.2 Web 交互、共享信息与回收站详情（已发布）

> 分支：`fix/web-v0.10.2`；PR #79，CI run `53008178989` 全绿，merge `3127fc8`；验收记录：[docs/v0.10.2-acceptance.md](docs/v0.10.2-acceptance.md)。

- [x] 文件/目录单击选中、双击目录进入/文件预览或详情、空白清空、键盘与操作区隔离
- [x] 网格缩略图铺满/裁切容器并更新视觉基线
- [x] 标签新建自动应用到当前节点与已应用/可用分区引导
- [x] 共享页目录双击打开、来源路径/空间/共享者信息、共享者资料页 `/users/$userId` 与公开资料 API
- [x] 回收站只读详情/文件夹逐级浏览 API 与前端详情弹窗（根条目操作）
- [x] 设置概览按钮样式统一、设置导航精确选中态与回归测试
- [x] OpenAPI/TS schema 重新生成；Rust/Web/视觉/边缘/供应链/Compose 全量 CI 通过
- [x] release PR #81（merge `f53cff7`，CI run `53010251153`）全量 CI 全绿；tag `v0.10.2` 指向 `f53cff7`；Release run `53011779415` 成功（三平台 CLI+`SHA256SUMS`、GHCR 镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟）；本地容器已切换 `v0.10.2` 并验证 healthz version 0.10.2、readyz ok、Web 200、CLI 0.10.2、迁移 28、`db check` clean

## v0.10.1 P0-1 上传/外部 I/O 事务边界修复（已发布）

> 分支：`fix/p0-1-upload-control-data-plane`；基线 `main` `b7db17e`；发布迁移 `0028_upload_control_plane.sql`（已随 `v0.10.1` 发布写入已发布 manifest）；验收记录：[docs/p0-1-acceptance.md](docs/p0-1-acceptance.md)。

- [x] 新增 `0028` 迁移（上传状态/控制 token/lease、预览 pack claim 字段）与状态机/CAS helpers
- [x] `create_upload`/`upload_single_stream`/`complete_upload`/`upload_part_stream`/`abort_upload`/Worker 恢复去除事务内/行锁内 S3 I/O，加入 heartbeat/取消/超时/并发防护
- [x] `preview::seal_ready_previews` 改为短事务 claim + 事务外 pack 读写 + 短事务 finalize/过期恢复
- [x] P0-2 copy cleanup 重新锁行使用最新计数 + copy 回退流式化；P0-5 文件请求预留/原子提交；P0-6 allowedContentTypes 严格校验
- [x] DB pool 配置化与 `idle_in_transaction_session_timeout` 防护；配置 schema/docs/env 示例同步
- [x] CLI/Web 上传状态兼容；新增慢上传/并发/abort/lease/崩溃窗口/copy/preview/文件请求/DB 防护测试
- [x] PR #75 全量 CI run `52802239644` 全绿 → merge commit `e86b0b4` 合并保留分支；PR #76 回填 merge `544f1c2`（CI run `52804402240`）
- [x] release PR #77（merge `227a6f0`）全量 CI run `52855122086` 全绿；tag `v0.10.1` 指向 `227a6f0`；Release run `52857119699` 成功（三平台 CLI+`SHA256SUMS`、GHCR 镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟）；本地容器已切换 `v0.10.1` 并验证 healthz/readyz/CLI/迁移 28/`db check` clean

## v0.10.0 方向 1 基础批次（已完成并发布）

**目标**：交付共享 Rust 内核 `cloudfile-sdk`/`cloudfile-transfer`/`cloudfile-store`/`cloudfile-sync` + 薄聚合 `cloudfile-client`；CLI 完成内核/外壳拆分并把全部业务域编排下沉（同步状态切换为干净 `version: 2` JSON 格式，旧 v1 不兼容）；Web 建立 `PlatformProvider` 边界且 13 张视觉基线零变化。后续 Windows/Android 直接链接内核。

**基线约束**：以 `v0.9.0`（`main` `31539c3`）为起点；迁移 `0001`–`0027` 保持 append-only 不可变；默认零服务端 API/迁移变更，有明确收益的契约修正须在 PR 单列并同步全部消费者；SQLite 与内容缓存本批次只定义 trait/DDL/文档（不引入 `sqlx`/`rusqlite`/不实现）；不新增内容/OCR 全文检索、标签/收藏/评论不进公共 `sync_change`、M21–M23 冻结、不碰本地忽略文件。

### 13 个 PR 进度表

| # | 批次 / PR | 分支（建议） | 状态 | 核心交付 | 合并记录 / CI / 验证证据 |
| --- | --- | --- | --- | --- | --- |
| 1 | K0 规划与基线修正 | `docs/v0.10-k0-planning` | [x] 规划完成 | v0.10 规划文档、KD1–KD14 决策、架构/CLI/同步/Web/开发环境/索引/状态/进度基线修正 | PR #60 / merge `de5903e` / CI run `52649129575` 全绿 |
| 2 | K1 内核骨架与依赖边界 | `feat/v0.10-k1-kernel-scaffold` | [x] 实现完成 | 5 个内核 crate 骨架、`scripts/check-kernel-boundaries.sh`、Linux-only `kernel` CI job、crate 级文档 | PR #61 / merge `b50c785` / CI run `52650986154` 全绿 |
| 3 | K2a sdk 基础层 | `feat/v0.10-k2a-sdk-core` | [x] 实现完成 | transport/错误/retry/cancel/TLS trait、配置/profile 模型、CredentialStore/AuthResolver trait；CLI 兼容包装接入 | PR #62 / merge `b6177da` / CI run `52654103555` 全绿 |
| 4 | K2b sdk 认证与 SSE | `feat/v0.10-k2b-sdk-auth-sse` | [x] 实现完成（待合并记录回填） | 设备流 login/logout、CLI 文件 CredentialStore 接线、Token 过期/TokenSource 占位、SSE 客户端（解析/重连/取消） | PR 待填 / CI 待填 |
| 5 | K2c sdk DTO 与契约测试 | `feat/v0.10-k2c-sdk-dto-contract` | [x] 实现完成（待合并记录回填） | 核心域手写强类型 DTO、外围通用 JSON 服务封装基础、Rust↔OpenAPI 契约测试、生成器评估记录 | PR 待填 / CI 待填 |
| 6 | K3a transfer 内核 | `feat/v0.10-k3a-transfer-kernel` | [x] 实现完成（待合并记录回填） | 上传单次/分片/直传回退/并发/续传/CRC、下载 Range/版本、进度/取消/FileWriter 测试 | PR 待填 / CI 待填 |
| 7 | K3b CLI 切换 sdk+transfer | `feat/v0.10-k3b-cli-sdk-transfer` | [x] 实现完成（待合并记录回填） | CLI 网络/登录/传输切换内核，删除重复传输逻辑；现有 CLI/真实 API 测试全绿 | PR 待填 / CI 待填 |
| 8 | K4a store 与 v2 状态后端 | `feat/v0.10-k4a-store-state` | [x] 实现完成（待合并记录回填） | `StateStore` trait、JSON v2 模型/原子写/v1 报错、LocalFs/Clock、ContentCache trait、SQLite DDL 文档（无实现/无驱动） | PR 待填 / CI 待填 |
| 9 | K4b sync 内核与 CLI 切换 | `feat/v0.10-k4b-sync-kernel` | [x] 实现完成（待合并记录回填） | 同步引擎 pull/push/status/watch/raw/410/冲突、SSE+轮询兜底、CLI v2 状态与 `sync pull --reset`、删除旧 sync 逻辑、预留接口 | PR 待填 / CI 待填 |
| 10 | K5 CLI 外壳收口与黄金测试 | `feat/v0.10-k5-cli-shell` | [x] 实现完成 | 路径/域服务入口下沉 `cloudfile-client`、CLI 薄适配；golden fixtures/输出/退出码/配置/shell/sync v2/watch；兼容对照记录 | PR #69 / merge `4f12a1b` / CI run `52666383074` 全绿 |
| 11 | K6a Web platform 契约与 provider | `feat/v0.10-k6a-web-platform-contract` | [x] 实现完成 | `web/src/platform/` types/browser/fake/index（runtime+React hooks）、provider 单测、扩展点清单 | PR #70 / merge `c9a333d` / CI run `52667064747` 全绿 |
| 12 | K6b Web 接入改造与回归 | `feat/v0.10-k6b-web-platform-integration` | [x] 实现完成 | client/http/auth/env/PWA/media/files 最小收口；浏览器等价测试；未收口清单；13 张视觉基线无差异 | PR #71 / merge `e468556` / CI run `52667070045` 全绿 |
| 13 | K7 文档、验收与 `v0.10.0` | `docs/v0.10-k7-acceptance` | [x] 完成 | 版本统一 `0.10.0`、全套文档/Wiki/Release Notes、`docs/v0.10-acceptance.md`、全量 CI；tag `v0.10.0` + Release 验证 + 本地容器 + 证据回填 | PR #72 / merge `9351047` / CI run `52669031180` 全绿；tag `v0.10.0`；Release run `52671017757` 成功 |

### 分步执行指导（每个 PR 的完成清单）

> 通用步骤：`git fetch origin main` → 从当前 `origin/main`（上一 PR merge commit）建独立分支/worktree → 仅做本 PR 范围 → 本地只做静态检查/`rustfmt`/`git diff --check` → push 建 PR → 等全量 CI 绿灯（包括文档漂移/视觉回归/供应链/Compose）→ 合并保留 merge commit → 下一步再基于新 `main` 建分支。每步在 PR 描述与下表回填：范围、兼容性/破坏性影响、验证运行与结果、回滚方式。

- [x] **K1**：新增 `crates/cloudfile-sdk`、`cloudfile-transfer`、`cloudfile-store`、`cloudfile-sync`、`cloudfile-client` 成员（edition 2024、version 0.9.0、publish=false、可空模块/边界文档）；实现 `scripts/check-kernel-boundaries.sh`（基于 cargo tree/metadata 禁止服务端 crate、CLI UI 依赖、`axum`/`sqlx`/`rusqlite`、反向依赖）；CI 新增 Linux-only `kernel` job 跑内核 fmt/clippy/测试+边界脚本；不改 CLI 行为。
- [x] **K2a**：sdk transport（hyper/hyper-rustls + `TlsRootsProvider` 默认 native roots 行为）、`KernelError`/`ApiError`、`RetryPolicy`、`CancellationToken`、verbose 回调、通用 JSON 方法；配置/profile 模型与 `CredentialStore`/`AuthResolver` trait；CLI 旧模块以薄包装委托内核，现有测试通过；新增 sdk 单测。
- [x] **K2b**：设备授权 login/logout 进 sdk，CLI 文件 CredentialStore（路径/0600/原子写）与 Token 优先级行为保持；`TokenSource` 仅占位不假刷新；SSE 客户端解析 `change`/`access_changed`、心跳、重连退避+抖动、取消与错误分类；`login_mock`/`cli_mock` 全绿。
- [x] **K2c**：核心域强类型 serde DTO + 服务方法；外围服务通用 JSON 封装基础；Rust DTO ↔ `openapi/openapi.json` 契约测试（path/必要字段/枚举存在，未知字段忽略）；若发现明确收益契约缺口按 KD12 单列同步消费者，否则记录后续项；OpenAPI 生成器评估写入 `decisions.md`。
- [x] **K3a**：`cloudfile-transfer` 实现上传单次/分片/直传回退/并发/续传/CRC64NVME 与下载代理/预签名/Range/版本/原子落盘；`ProgressSink`/`FileWriter`/取消/重试；mock transport/本地文件测试覆盖失败/回退/续传/原子替换。
- [x] **K3b**：CLI `upload`/`download`/`download-version` 等切换到内核 transfer；删除 `transfer.rs` 重复逻辑（保留薄适配）；`cli_mock`/`login_mock`/`cli_api` 传输/版本/续传/直传场景全绿；记录任何有意输出差异（应无）。
- [x] **K4a**：`cloudfile-store` 定义 `StateStore` trait、v2 状态模型、`JsonStateStore`（同路径 `.cloudfile-sync.json`、原子写、缺失/空文件、未知字段忽略、v1 报错提示 `sync pull --reset`）、`LocalFs`/`Clock`、`ContentCache` trait、SQLite DDL 文档常量；**不引入 sqlx/rusqlite、不实现 SQLite/缓存**；store 单测覆盖 v2/v1/损坏/原子写。
- [x] **K4b**：`cloudfile-sync` 实现 pull/push/status/watch/raw snapshot/changes/410/冲突/dry-run/delete；SSE 唤醒（debounce 250ms）+ 轮询兜底/降级告警一次/`--once` 不建 SSE/取消；CLI sync 切到内核 + v2 状态，新增可选 `sync pull --reset`，删除旧 `sync.rs` 逻辑；保留选择性同步/离线队列/SyncEvent 预留接口；测试覆盖 v1 拒绝、410、冲突、SSE/降级/取消、watch JSON `cycles/stopped/lastSummary`。
- [x] **K5**：所有域服务（auth/account/config profile 模型/spaces/nodes/path/传输/版本/trash/share/file-requests/search/activity/directory/members/quota/system/admin/webhook/sync/doctor 自检）下沉 `cloudfile-client`/sdk；删除 CLI 旧业务模块，仅留 args/output/color/shell/退出码/配置路径/展示；新增 golden fixtures（help/默认/`--detail`/`--json`/退出码/配置优先级/shell/sync v2/watch，动态字段归一化）与旧/新兼容性对照记录（明确列出 v1→v2 状态等破坏性项）；验证 `cloudfile cli` 自动发现；全量 CLI 测试通过。
- [x] **K6a**：新增 `web/src/platform/`：types（transport/auth/capabilities/files/media/environment）、browser provider、fake provider、`configurePlatform/getPlatform` + React context/hooks；最小 capabilities（`localFileAccess`/`offline`/`nativeSave`/`nativeDragDrop`/`streamingMedia`/`backgroundSync`/`notifications`/`serviceWorker`/`runtime`）；提供 fake 可替换/provider 单测；不新增运行时/Tauri 依赖，不改页面/视觉。
- [x] **K6b**：`api/client.ts`/`api/http.ts` fetch transport、`api/auth.ts` 会话/登录/登出/OIDC/设备授权、origin/base URL、PWA/SW 注册开关、媒体/API URL、外部打开/下载、capability 查询接入 platform；浏览器行为逐项等价测试；输出 platform 外剩余浏览器调用/未收口清单（upload-core XHR/fetch、文件选择/拖拽、Canvas、clipboard、localStorage、matchMedia 等登记后续）与 Tauri 扩展点清单；Vitest/类型检查/构建通过且 **13 张 Playwright 视觉基线零差异**。
- [x] **K7**：统一版本 `0.10.0`（workspace crate/Web/OpenAPI/配置 schema/文档示例）；更新 architecture/decisions/cli/sync/web/dev-env/PROJECT/STATUS/INDEX/roadmap/project-planning/Wiki/Release Notes；创建 `docs/v0.10-acceptance.md`；全量 CI 绿灯；合并后打 `v0.10.0` tag，验证 Release workflow、更新本地忽略的 `compose.images.yaml` 并重启容器验证，随后回填发布证据。

### 验证记录（合并时回填）

- [x] K0：PR #60 / merge commit `de5903e` / CI run `52649129575` 全绿（Rust、OpenAPI+Web、边缘、供应链、Compose 全通过）；`git diff --check` 与修改文档相对链接检查（0 missing）通过
- [x] K1：PR #61 / merge `b50c785` / CI run `52650986154` 全绿（新增 Kernel crates job 通过：边界脚本/fmt/clippy/测试）
- [ ] K2a/K2b/K2c：sdk 单测/契约测试、CLI mock/login 测试、生成器评估记录（K2a/K2b/K2c 实现中，待 CI/合并回填）
- [ ] K3a/K3b：transfer 单测、CLI 传输/真实 API 集成测试
- [ ] K4a/K4b：store v2/v1 测试、sync pull/push/410/冲突/watch/SSE 测试
- [x] K5：PR #69 / merge `4f12a1b` / CI run `52666383074` 全绿（全量 CLI 测试、golden/兼容性对照、自动发现、`--json` stdout 纯化）
- [x] K6a/K6b：PR #70 / merge `c9a333d` / CI `52667064747` 全绿；PR #71 / merge `e468556` / CI `52667070045` 全绿；platform 单测、Vitest/类型检查/构建、13 张视觉基线无差异、未收口清单
- [x] K7：PR #72 / merge `9351047` / CI run `52669031180` 全绿；`v0.10.0` tag 指向 `9351047`；Release run `52671017757`（attempt 1）成功：CLI 三平台归档 + `SHA256SUMS`、`cloudfile`/`cloudfile-web` 镜像、GitHub Release 4 assets 与 HTTP/HTTPS Compose 冒烟全部通过；本地容器已切换 `v0.10.0` 并验证 healthz/readyz/CLI 0.10.0/`sync pull --reset`

---

> 历史阶段：第二阶段 `v0.9.0` 已完成并发布（公开链接管理、API Token 编辑/删除、个人资料/头像/状态、个人配额统计）
> 基线版本：`v0.8.1` 已发布
> 详细规范：[docs/v0.9.0-profile-links-storage.md](docs/v0.9.0-profile-links-storage.md)

## 第二阶段 v0.9.0（已完成）

- [x] 迁移 `0026_share_link_token.sql`（直接保存 UUIDv4 token，兼容旧 hash 链接）
- [x] 公开链接查看原链接/复制、旧链接重新生成、原地编辑状态/密码/次数/版本/过期时间、撤销/恢复
- [x] API Token 名称/过期时间行内编辑、已撤销默认折叠、永久删除
- [x] 迁移 `0027_user_profile.sql`（头像/状态字段）与头像 S3 上传/读取/删除
- [x] 个人资料/状态模板/自定义状态、内置头像回退、评论/成员/用户选择器展示
- [x] 个人空间配额/用量/文件数接口与设置/文件页展示
- [x] 独立 Web/Rust 测试、Playwright 视觉回归、OpenAPI/TS schema、文档与 `v0.9.0` 发布

**v0.9.0 验证记录**：PR #58（merge `4e60d38`）全量 CI run `52549273551` 通过（Rust workspace + integration 含新迁移升级/新 API 与头像集成测试、OpenAPI contract + Web 含 87 项 Vitest 与 13 张 Playwright 视觉回归对比、边缘限速、供应链门禁、当前源码 Compose/overlay/备份恢复）；`v0.9.0` tag 指向 `4e60d38`；Release workflow run `52550845328`（attempt 1）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets 与单实例 HTTP/HTTPS Compose 冒烟全部通过。新增迁移 `0026_share_link_token.sql`、`0027_user_profile.sql` 已追加到 `scripts/released-migrations.sha256`；无新增加密密钥配置。
---

> 历史阶段：v0.8.1 Web 体验修复已完成并随 `v0.8.1` 发布（纯前端；不改 API/数据库迁移）
> v0.8.1 基线：`v0.8.0` 已发布
> v0.8.1 详细规范：[docs/v0.8.1-web-experience.md](docs/v0.8.1-web-experience.md)

## v0.8.1 Web 体验修复（已完成）

- [x] 全局字号/密度 token 调整（100% 缩放下接近原 125% 观感；360/390/768/宽屏回归）
- [x] 文件详情抽屉二级 Tab（概览/标签/评论/版本历史，懒加载、键盘、ARIA、焦点）
- [x] 版本历史“当前”徽章布局修复
- [x] 搜索/收藏列表/网格切换、缩略图与共享偏好（搜索 URL 不写视图）
- [x] 活动时间线占满内容区、默认 50 条、20/50/100/200 与加载更多
- [x] 上传队列错误布局修复
- [x] 目录拖放/选择文件夹上传（递归创建目录、复用同名目录、相对路径、错误反馈）
- [x] 共享页打开目录保持“共享”导航高亮与返回共享入口
- [x] 设置页信息架构重做（概览等高校验 + 账户/会话/Token/上传二级页）
- [x] 独立测试、Playwright 视觉回归基线更新、全量 CI 与 `v0.8.1` 发布回填

**v0.8.1 验证记录**：PR #56（merge `fff0299`）全量 CI run `52518852442` 通过（Rust workspace + integration、OpenAPI contract + Web 含 Playwright 10 张视觉回归截图对比、边缘限速、供应链门禁、当前源码 Compose/overlay/备份恢复）；10 张视觉基线含新搜索网格/活动/设置概览/版本历史 Tab，并修复移动端收藏行布局。`v0.8.1` tag 指向 `fff0299`；Release workflow run `52520769959`（attempt 1）成功：CLI Linux/Windows/Android 归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets 与单实例 HTTP/HTTPS Compose 冒烟全部通过；无新增数据库迁移（保持 `0001`–`0025`）、无 API 契约变更。

### 第二阶段待讨论提醒（v0.8.1 完成并让用户测试后再讨论）

以下需新增接口/迁移的能力已记录决策但**不包含在本阶段**，详见 [v0.8.1 规范](docs/v0.8.1-web-experience.md#第二阶段待讨论提醒)：

1. 公开链接：加密保存原 token、可查看原链接、原地编辑状态/密码/次数/版本/过期时间（9）
2. API Token：名称/过期时间原地编辑、撤销后隐藏/永久删除（10）
3. 个人资料：头像上传裁剪（未设置为内置头像/emoji/颜色）、自定义状态文字/emoji + 模板（12）
4. 个人配额统计：仅个人空间配额/已用/预留/文件数/文件夹数总览（13）

---

> 历史大阶段：F4 Web / CLI 体验与质量优化（WinUI 3 + OneDrive 单设计系统、全站 Web 重做、CLI 质量）
> 基线版本：v0.7.0（已发布）
> 版本规划：仅最终发布 `v0.8.0`；F4-A–F4-F 中间批次不单独打 tag，但保留独立分支/PR merge commit 供复核
> 大阶段出口：彻底移除旧多主题/旧视觉，建立单一 light/dark 设计 token 与 WinUI/OneDrive 全站界面；完成异步状态/乐观更新/评论确认/分页/URL 筛选/无障碍/响应式/CLI 格式化与测试；全量 CI、最终发版前视觉回归、`v0.8.0` 发布验收
> 最后更新：2026-12-29
> 详细规范：[docs/f4-web-cli-optimization.md](docs/f4-web-cli-optimization.md)

## F4 版本与 PR 规划

| 批次 | PR 内容 | 版本 |
| --- | --- | --- |
| F4-A | PR #49 / merge `1b9e8eb`；WinUI/OneDrive 单设计系统 token（light/dark/system）、品牌 Logo/favicon/PWA、基础样式重构、文档/PROGRESS、旧多主题移除 | 不单独发布（保留分支/commit） |
| F4-B | PR #50 / merge `9adbacf`；应用壳/导航/基础组件、FilesPage、FileDetailsDrawer 拆分（标签/评论/收藏区块）、请求层统一、异步/乐观更新/评论确认/无障碍/移动端 | 不单独发布（保留分支/commit） |
| F4-C | PR #51 / merge `8ef6c9c`；SearchPage（URL 筛选、清空、摘要、分页）、FavoritesPage（分页/乐观取消）、共享/回收站/活动页面统一重做 | 不单独发布（保留分支/commit） |
| F4-D | PR #52 / merge `629e737`；登录/MFA/设备授权、公开分享、文件请求、设置/安全/WebDAV、管理后台统一重做 | 不单独发布（保留分支/commit） |
| F4-E | PR #53 / merge `043d901`；CLI 默认表格稳定、`--detail` 扩展、`--json` 完整、空态/长文本/错误/参数校验/help 与测试 | 不单独发布（保留分支/commit） |
| F4-F | PR #54 / merge `bb65119`；独立 Web/CLI 测试补强、可访问性/移动端（360/390/768/宽屏）、最终发版前截图/视觉回归、文档验收、`v0.8.0` 发布 | v0.8.0 |

## 批次 F4-A：设计系统、主题与品牌基础

- [x] A1 重写 `web/src/theme/tokens.css`：单一 WinUI/OneDrive 设计 token，仅 light/dark 两套颜色与 system 模式；移除 Fluent/Material/Apple 多主题
- [x] A2 重写 `ThemeProvider` 与首屏脚本：light/dark/system、持久化、动态 `theme-color`/`color-scheme`、移除旧 `cloudfile.theme` 多主题状态
- [x] A3 新品牌 Logo/`BrandMark`、favicon、PWA `manifest.webmanifest` 图标与主题色同步
- [x] A4 重写基础样式设计系统（表面/按钮/输入/表格/菜单/Dialog/Toast/抽屉/响应式/焦点/减少动画）
- [x] A5 更新设置页外观选择为 light/dark/system；移除旧主题卡与相关测试依赖
- [x] A6 建立 F4 规划文档、PROGRESS、STATUS/INDEX/Web 指南/设计规范基线并记录验证

## 批次 F4-B：应用壳、核心文件页与详情体验

- [x] B1 WinUI/OneDrive 应用壳与导航重做：左侧导航/空间列表/顶部命令栏/移动端抽屉与焦点键盘
- [x] B2 统一 Web API 请求层与共享状态组件（错误/重试/空态/骨架/Toast/分页/确认/标签 chip）
- [x] B3 重做 FilesPage 列表/网格/工具条/位置栏/批量条/上传/预览，收藏按行 pending/乐观更新
- [x] B4 拆分 FileDetailsDrawer：基础详情/收藏/标签/评论区块，独立加载/错误/重试
- [x] B5 标签/评论乐观更新、按条目 pending、失败回滚、评论硬删除确认、草稿保留
- [x] B6 详情抽屉 dialog 无障碍（焦点陷阱/恢复/Escape/aria）+ 360/390/768/宽屏响应式

## 批次 F4-C：搜索、收藏、共享、回收站与活动页面

- [x] C1 共享分页组件与档位 20/50/100/200（默认 50）接入 FavoritesPage、SearchPage、详情评论
- [x] C2 SearchPage 重做：筛选进 URL（仅筛选条件）、清空筛选、标签筛选加载/错误态、命中摘要/标签/评论片段
- [x] C3 FavoritesPage 重做：分页、乐观取消、按行 pending、空/错误/加载态
- [x] C4 SharesPage/TrashPage/ActivityPage 统一 WinUI/OneDrive 风格、响应式与错误反馈
- [x] C5 搜索/收藏/共享/回收站/活动独立交互测试与移动端检查

## 批次 F4-D：认证、公开页面与设置/管理页面

- [x] D1 LoginPage/MfaPage/DeviceAuthorizationPage 统一单设计系统与移动端优先布局
- [x] D2 PublicSharePage/PublicFileRequestPage/公开下载错误态统一设计系统与无障碍
- [x] D3 SettingsPage/SecurityPage/WebdavSettingsPage 统一重做（保留 light/dark/system 外观选择）
- [x] D4 AdminPage/AdminQuotaPage/AdminSecurityPage/AdminEmergencyPage 统一重做与确认/反馈
- [x] D5 公开/认证/设置/管理页面独立测试与响应式/无障碍验收

## 批次 F4-E：CLI 体验与质量

- [x] E1 默认人类可读表格列保持稳定；空结果/多行长文本/输出格式化统一
- [x] E2 `search --detail` 增加命中字段/标签/收藏/评论数/评论片段；`--json` 始终完整原始响应
- [x] E3 新命令参数校验与 help 文案补齐（tags set-node 至少一组、tags update 清空颜色、comments 长文本等）
- [x] E4 CLI 格式化/参数解析/`--json` 一致性与错误上下文测试；CLI 指南同步

## 批次 F4-F：测试、文档、验收与 v0.8.0 发布

- [x] F1 Web 独立测试文件与共享 mock 工具：新增页面/区块/错误重试/乐观回滚/确认/分页/URL 筛选/键盘/aria 测试
- [x] F2 可访问性与响应式验收：360/390/768/桌面宽屏、焦点可见、对比度、减少动画、无横向滚动
- [x] F3 最终发版前引入截图/视觉回归测试并接入 CI 门禁
- [x] F4 全量 CI（Rust/OpenAPI+Web/边缘/供应链/当前源码/overlay/备份恢复）、CLI/Web 回归与文档收口
- [x] F5 版本统一 `0.8.0`，更新 OpenAPI/TS schema/配置示例；创建 `v0.8.0` tag 并完成 Release workflow 验证与回填

**F4-F 验证记录**：PR #54（merge `bb65119`）全量 CI 通过（Rust、OpenAPI contract + Web 含 Playwright 6 张视觉回归截图对比、边缘限速、供应链门禁、当前源码 Compose/overlay/备份恢复）；`v0.8.0` tag 指向 `bb65119`；Release workflow run `52493020672`（第 2 次尝试）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 镜像、GitHub Release 4 assets（3 平台归档 + `SHA256SUMS`）与 HTTP/HTTPS Compose 冒烟全部通过（首次 Compose smoke 的 HTTPS 因 runner 宿主 443 端口占用失败，仅重跑该 job 后通过）。

## F3 版本与 PR 规划（已完成）

## F3 版本与 PR 规划

| 批次 | PR 内容 | 版本 |
| --- | --- | --- |
| F3-A | 统一权限内核、有效权限解释、搜索共享节点可见性修复、`node_grant` 过期/显式 deny/批量授权 | PR #42 / merge `711f3de`（分支 `feat/f3-a-authz` 保留） |
| F3-B | 空间标签字典 + 个人标签、节点标签批量替换、复制标签/移动保留语义 | PR #43 / merge `8d94284`（分支 `feat/f3-b-tags` 保留） |
| F3-C | 个人收藏（file/folder）、回收站隐藏/恢复/purge、收藏列表 | PR #44 / merge `53ce02b`（分支 `feat/f3-c-favorites` 保留） |
| F3-D | 扁平评论、硬删除、评论列表/创建/编辑/删除、回收站/purge/审计 | PR #45 / merge `8c78bd3`（分支 `feat/f3-d-comments` 保留） |
| F3-E | 统一搜索（名称/标签/评论/收藏）、读取聚合 include、索引与分页 | PR #46 / merge `379c1d4`（分支 `feat/f3-e-search` 保留） |
| F3-F | Web/CLI/OpenAPI/文档、完整回归、升级测试、`v0.7.0` 验收与发布 | PR #47 / merge `7f1b55d`（分支 `feat/f3-f-clients` 保留）→ `v0.7.0` |

## 批次 F3-A：统一权限内核与权限增强

- [x] A1 新增 `authz` 模块：统一 Permission/节点有效权限/祖先链 allow+deny+过期计算，替换 metadata effective_role 内部实现
- [x] A2 迁移 `0021_authz_enhancements.sql`：`node_grant.effect(allow/deny)`、`expires_at` 与索引；过期授予不参与有效权限
- [x] A3 权限增强 API：单节点 grant 支持 `effect/expiresAt`；`POST/DELETE /api/v1/grants/bulk` 原子批量授权/撤销（≤200 项）
- [x] A4 `GET /api/v1/nodes/{node_id}/permissions/effective`：返回当前用户有效角色、基础角色、来源与生效/过期 grant 解释
- [x] A5 修复 `/api/v1/search` 权限过滤：包含 `node_grant` 共享/继承节点，排除 deny/过期/staging/回收站；批量权限查询避免逐行 N+1
- [x] A6 权限矩阵/跨租户/deny/过期/批量原子性/搜索共享节点测试；`db check` 增加 grant 过期/effect 检查

## 批次 F3-B：标签（空间级字典 + 个人标签）

- [x] B1 迁移 `0022_tags.sql`：`tag`（space/personal scope）与 `node_tag`，唯一约束/索引/FK
- [x] B2 标签领域与 API：空间标签 CRUD、个人标签 CRUD、节点标签读取与批量替换 `PUT /api/v1/nodes/{node_id}/tags`
- [x] B3 权限：空间 viewer+ 读、editor+ 打空间标签/创建空间标签、admin/owner 改删空间标签；个人标签仅本人可见/可管理；共享节点可打个人标签
- [x] B4 生命周期：回收站保留、恢复恢复、purge 级联删除赋值；复制节点复制标签（目标空间同名复用/创建，复制操作者个人标签）；移动保留
- [x] B5 标签审计、`db check` 不变量、集成测试与 Web/CLI 基础支持

## 批次 F3-C：个人收藏

- [x] C1 迁移 `0023_favorites.sql`：`favorite(user_id,node_id)` PK/索引/FK
- [x] C2 收藏 API：`GET /api/v1/favorites`、`PUT/DELETE /api/v1/nodes/{node_id}/favorite`
- [x] C3 仅允许 viewer+ 活跃节点；回收站隐藏、恢复恢复、purge 删除；节点详情/搜索返回 favorite
- [x] C4 收藏分页/权限/跨租户/生命周期测试与 Web/CLI 支持

## 批次 F3-D：扁平评论（硬删除）

- [x] D1 迁移 `0024_node_comments.sql`：`node_comment`（扁平结构、硬删除、审计保留）
- [x] D2 评论 API：`GET/POST /api/v1/nodes/{node_id}/comments`、`PATCH/DELETE /api/v1/comments/{comment_id}`
- [x] D3 权限/生命周期：viewer+ 可评论，作者可编辑/删除，空间 admin/owner/平台管理员可删除他人评论；回收站隐藏、恢复恢复、purge 删除；不做匿名/公开分享评论/提及/通知
- [x] D4 评论长度/纯文本安全/分页/审计/`db check`/集成测试与 Web/CLI 支持

## 批次 F3-E：统一搜索与读取聚合

- [x] E1 迁移 `0025_search_indexes.sql`：标签名/评论正文 trigram 索引及相关组合索引
- [x] E2 `/api/v1/search` 扩展：保留现有参数/字段；支持 `scope=all|name|tag|comment|favorite`、`tagIds`、`favorite`、`hasComments`；返回 `tags/favorite/commentCount/matchedFields/commentSnippet?`
- [x] E3 单 SQL/批量聚合：匹配节点名+空间/个人标签+评论正文，按节点合并去重，权限过滤统一 authz，排序 name>tag>comment 后 updatedAt/nodeId
- [x] E4 读取聚合：搜索默认返回摘要；文件/目录列表与详情支持 `include=tags,favorite,commentCount`，不逐行 HTTP/SQL 查询；评论仅打开时按页加载
- [x] E5 搜索/索引/权限/分页/聚合查询测试与 Web/CLI 搜索更新

## 批次 F3-F：客户端、文档、验收与 v0.7.0 发布

- [x] F1 Web：标签管理/节点标签、收藏列表与 toggle、评论列表/编辑/删除、搜索筛选与摘要展示、文件列表/详情 include 聚合
- [x] F2 CLI：tags/favorites/comments/search 命令与 API 对齐；同步不引入评论/收藏/标签公共变更流
- [x] F3 OpenAPI/TS schema、API/架构/数据模型/权限/搜索/迁移/不变量/部署/运维/Wiki/Release Notes 文档更新，新增 `docs/f3-acceptance.md`
- [x] F4 完整回归/旧库升级（v0.6.0→最新）/schema parity/幂等/并发、F0 备份恢复演练、Compose 冒烟
- [x] F5 版本统一 `0.7.0`，创建 `v0.7.0` tag 并完成 Release workflow 验证与回填


## F3 合并与发布验证记录（2026-12-29）

- **合并方式**：F3-A 使用 squash merge（`711f3de`）；F3-B–F3-F 使用 merge commit（`8d94284`、`53ce02b`、`8c78bd3`、`379c1d4`、`7f1b55d`）以保留中间分支/提交链供复核；所有远程 F3 分支保留，未创建中间 tag。
- **PR 全量 CI（Rust workspace + integration、OpenAPI contract + Web、Edge limits、Supply chain、Current-source Compose + overlays）**：PR #42 全绿；PR #43 `a2884e4` 全绿；PR #44 `cecedae` 经 RustFS 临时故障重跑 Rust job 后全绿；PR #45 `2860926` 全绿；PR #46 `40f95de` 全绿；PR #47 `4ea27d0` 全绿。测试覆盖 `f3_authz`、`f3_tags`、`f3_favorites`、`f3_comments`、`f3_search`、`migration_safety`（v0.5.2 种子升级到 `0025`、schema parity、幂等/并发）、`integrity_check` 与 Web/CLI 回归；`docs/configuration.md`/Compose `.env.example` 生成漂移检查通过。
- **迁移与校验**：后续迁移 `0021`–`0025` append-only；`scripts/released-migrations.sha256` 已追加 `0021`–`0025` 校验值；`bash scripts/check-migrations.sh` 通过（25 migrations）。
- **发布**：创建并推送 `v0.7.0` tag（目标 `7f1b55d`）；Release workflow run `52467649714` 验证 CLI 三平台归档/`SHA256SUMS`、`cloudfile`/`cloudfile-web` 镜像、GitHub Release（4 assets）与单实例 HTTP/HTTPS Compose 冒烟。发布后回填文档提交（本提交）记录验收结果；`docs/f3-acceptance.md`、`docs/STATUS.md`、`docs/wiki/Release-Notes.md` 同步更新。


## F2 版本与 PR 规划（已完成）

| 批次 | PR 内容 | 版本 |
| --- | --- | --- |
| F2-A | 单一 node 表扩展/回填、临时双向触发器、迁移预检与升级测试 | 不单独发布 |
| F2-B | 领域核心/权限/回收站统一切到 node | 不单独发布 |
| F2-C | share/grant/sync/DAV/版本/上传/文件请求/复制统一 node 引用与 0019 迁移 | 不单独发布 |
| F2-D | `/api/v1` 多态路由/字段破坏性清理、sync 协议、Web/CLI/OpenAPI/文档同步 | 不单独发布 |
| F2-E | 0020 移除旧表/触发器、最终升级/恢复演练、文档、版本 v0.6.0 验收与 Release | v0.6.0 |

## 批次 F2-A：node schema 扩展、回填与迁移安全网

- [x] A1 新增 `0018_unified_node_model.sql`：单一 `node` 主表、kind/字段约束、父节点 folder 约束、统一名称唯一索引、搜索/回收站/空间索引
- [x] A2 回填 file/folder 到 node（保留 UUID/parent/名称/时间/删除/回收站/staging/版本/blob 字段）
- [x] A3 迁移前预检：跨类型同名冲突、非法父子/租户/空间关系、关键多态孤儿引用；失败时明确报错且不产生半成品
- [x] A4 添加临时 file/folder ↔ node 双向同步触发器（带递归保护，仅供中间 PR 保持 CI/旧代码可用）
- [x] A5 扩展 v0.5.13 升级种子与测试：升级到最新 node 模型、数据/引用完整性、新旧 schema 一致、幂等、并发迁移、冲突失败用例
- [x] A6 `db check` 增加 node 与旧表临时同步一致性检查并更新文档

## 批次 F2-B：领域核心、权限与回收站统一

- [x] B1 `metadata` 全面切到 `Node`/`NodeKind`：创建、读取、重命名、移动、列表、路径解析、统一名称冲突
- [x] B2 `quota`/`version`/`upload`/`copy`/`copy_job`/`file_request`/`search` 统一使用 node
- [x] B3 权限：`node_grant.node_id` + node 祖先链递归查询；移除 folder/file 双分支授权逻辑并保留团队/用户/空间角色语义
- [x] B4 回收站：统一 node 递归 subtree trash/restore/purge；配额/blob/版本/预览/grants/DAV/upload session 清理语义一致
- [x] B5 `file_request` 删除节点时改为撤销：保留请求/上传历史，置 `revoked_at`，解除节点引用，公开接口 404
- [x] B6 事件行为：`trash_file`/`trash_folder` 等统一为节点操作；`db check` 更新 node 不变量并覆盖异常注入测试

## 批次 F2-C：统一引用迁移与模块切换

- [x] C1 新增 `0019_unify_node_references.sql`：`node_grant`、`share_link`、`file_version`、`upload_session`、`upload_version_target`、`file_request`、`dav_lock`、`sync_change`、`trash_batch_item`、`copy_job` 引用统一到 node
- [x] C2 迁移前校验跨租户/不存在/kind 不匹配引用；历史 tombstone 与已 purge 节点保留无硬外键的事件记录
- [x] C3 share/grant 查询 join node 并派生 kind；分享固定版本仅允许 file；node 删除级联/清理规则明确
- [x] C4 sync：snapshot/change 使用 node 单表；保留 tombstone kind；为破坏性协议升级准备 `v2` 游标与新字段
- [x] C5 DAV：`dav_lock.node_id` 统一引用 node（未知路径锁保留 `node_path`）；移动/重命名/删除/过期清理语义回归
- [x] C6 更新版本、上传、文件请求、复制、配额、搜索与相关 API/集成测试

## 批次 F2-D：API 破坏性清理、协议与客户端同步

- [x] D1 直接修改 `/api/v1`（不新增 `/api/v2`）：移除 route 中的 `node_type`；`/nodes/{node_id}/share-links`、`/nodes/{node_id}/grants`、`/trash/{node_id}` 等统一为 node id
- [x] D2 DTO 统一 `nodeId` + `kind`，移除 `nodeType` 重复字段；保留 `/files/{id}`、`/folders/{id}` 等文件/目录专属操作端点
- [x] D3 sync 协议破坏性升级：`nodeId` + `kind` 字段、页面 token 和游标升级 `v2:<generation>:<seq>`；旧游标返回 `410 reset_required`
- [x] D4 更新 OpenAPI/TS schema/Web 调用与测试、CLI 命令与同步客户端、API 契约与 sync 协议文档
- [x] D5 文档明确列出 v0.6.0 全部破坏性变更、SQL 迁移前置检查和备份/停机恢复步骤

## 批次 F2-E：契约清理、最终验收与 v0.6.0 发布

- [x] E1 新增 `0020_drop_legacy_node_tables.sql`：移除 `file`/`folder` 表、旧多态列、临时同步触发器，保留必要历史/审计/墓碑语义
- [x] E2 最终升级测试：v0.5.13 种子 → 最新 schema，覆盖 node/权限/回收站/分享/版本/上传/文件请求/DAV/sync/copy 数据保留与 schema parity
- [x] E3 完整业务回归：权限继承、回收站子树、分享固定版本、node 移动/复制、WebDAV、sync 全量/增量/恢复、搜索、file_request 撤销
- [x] E4 F0 备份恢复演练、db check、配置校验与当前源码/overlay Compose 冒烟通过
- [x] E5 更新 STATUS/PROJECT/架构/API/迁移/不变量/部署/运维/Wiki/Release Notes，新增 `docs/f2-acceptance.md`
- [x] E6 版本统一 `0.6.0`，更新 OpenAPI/Web/crates/配置示例；创建 `v0.6.0` tag 并完成 Release workflow 验证

## F1 历史版本与 PR 规划（已完成）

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

- 2026-12-29：F2-E（E1–E6）完成，PR #40；新增 `0020_drop_legacy_node_tables.sql` 移除旧 `file`/`folder` 表与临时同步触发器/函数；最终升级测试（数据/新引用保留、旧表/触发器清除、fresh/upgrade schema parity、幂等、并发、同名冲突中止）与 `db check` 统一 node 不变量通过；版本统一 `0.6.0`（crates/Cargo.lock/Web/OpenAPI/配置示例），更新 STATUS/PROJECT/架构/API/迁移/不变量/部署/运维/安全/规划/Wiki/Release Notes 并新增 `docs/f2-acceptance.md`；全量 CI（Rust、OpenAPI/Web、边缘、供应链、当前源码/overlay/备份恢复演练）通过；创建并推送 `v0.6.0` tag，Release workflow run `52453346243` 成功（CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets、HTTP/HTTPS Compose 冒烟）；`scripts/released-migrations.sha256` 已追加 `0018`–`0020` 摘要。
- 2026-12-29：F2-B/F2-C（B1–B6、C1–C6）完成，PR #38；新增 `0019_unify_node_references.sql`（统一 node_grant/share_link/file_version/upload_version_target/upload_session/file_request/dav_lock/copy_job 引用、移除活跃多态列、kind 校验触发器、`file_request` 可空引用）；metadata/quota/version/upload/copy/copy_job/file_request/search/trash/integrity 全部切换到 node；权限祖先递归与统一回收站子树语义；file_request 永久删除置 `revoked_at`+解除引用+公开接口 404；sync v2 游标（旧 v1 返回 410）；全量 CI（Rust、OpenAPI/Web、边缘、供应链、当前源码/overlay/备份恢复）通过。
- 2026-12-29：F2-D（D1–D5）完成，PR #39；`/api/v1` 直接移除多态路径 `node_type`（`/nodes/{node_id}/share-links|grants`、`/trash/{node_id}`），Share/Grant/Search/Trash/Sync DTO 统一 `kind`+`nodeId`，保留 `/files/{file_id}`/`/folders/{folder_id}` 语义端点；sync 协议 v2 与旧游标 410；Web/CLI/OpenAPI/schema/API/sync/迁移/部署/Wiki/冒烟与备份恢复脚本同步更新；全量 CI（Rust、OpenAPI/Web、边缘、供应链、当前源码/overlay/备份恢复）通过。
- 2026-12-29：F2-A（A1–A6）完成，PR #36；新增 `0018_unified_node_model.sql`（单一 node 表、类型/字段/父目录约束、统一名称唯一索引与搜索/回收站/空间索引、旧 file/folder 回填、跨类型同名/ID 冲突预检、临时双向同步触发器）、`node_model` 触发器/冲突迁移测试与 v0.5.13 升级断言；`db check` 新增 `node_legacy_sync_drift` 检查；全量 CI（Rust、OpenAPI/Web、边缘、供应链、当前源码/overlay/备份恢复）通过。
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
