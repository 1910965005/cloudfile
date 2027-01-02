# cloudfile 决策记录（v0.10 规划）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 当前有效；v0.10 方向 1 规划决策（KD1–KD14）已实施；v0.12 大 A+B 规划决策（AB-D1–AB-D8）已确认，AB-1–AB-5 待实施 |
| 日期 | 2026-12-30（v0.10 K0 规划基线；历史 v0.8 决策保留） |
| 对应架构 | [架构设计](architecture.md)（v0.9.1 实现基线 + v0.10 客户端内核规划） |
| 规划与标准 | [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)、[项目详细规划](project-planning.md)、[设计与工程标准](design-standards.md)、[共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md)、[Web 指南](web-ui-guide.md)、[同步协议](sync-protocol.md) |
| 说明 | 记录 D1-D10、O1-O8、T1-T8、P1-P7、W1-W8、v0.7 S1-S6、v0.8 SH/RV/GW/AJ/R、v0.9 C1-C7 及 v0.10 KD1-KD14 的结论、理由与取舍；具体接口与表结构以实现/专项设计文档为准 |

## 决策总览

| 编号 | 决策 | 结论摘要 |
| --- | --- | --- |
| D1 | 多用户与个人/团队空间 | 租户 + 用户 + 团队 + 个人/团队空间 + 成员角色 + 共享授权 |
| D2 | 技术底座 | PostgreSQL + S3 兼容接口；开发环境使用 RustFS |
| D3 | 上传/下载模式选择 | 服务端默认策略，客户端在允许范围内显式覆盖，服务端最终决策 |
| D4 | 大文件上传 | 服务端到对象存储使用 S3 Multipart；客户端到服务端使用统一逻辑分片协议，分片级续传；字节级续传后续再评估 tus |
| D5 | 唯一文件 ID | 第一版只记录系统生成的唯一文件 ID；具体方案在 O1 中确定为 UUIDv7 |
| D6 | 第一版范围 | 先完成上传、下载、元数据及基础权限闭环；其他能力后续扩展 |
| D7 | 认证 | OIDC 优先，cloudfile 维护用户投影、团队与授权；默认内置本地管理员账号和本地应急模式 |
| D8 | 大小声明与追加写 | 常规上传声明大小；未知大小仅支持有上限的代理流式上传；持续追加写后续按 O7 设计 |
| D9 | 生命周期 | 数据库任务表驱动异步处理；对象存储生命周期规则只作兜底 |
| D10 | 校验和内容哈希 | 存储完整性优先 S3 原生校验（O4 确定为 CRC64NVME 优先）；BLAKE3 仅作为后续概念预留，第一版不计算 |
| O1 | 标识与对象 key | 所有内部实体使用 UUIDv7；逻辑 file_id 与 blob_id 分离；blob_id 派生对象 key |
| O2 | 内容指纹 | 第一版不计算、不存储 BLAKE3；保留扩展接口 |
| O3 | 分片与限额默认值 | 100 MiB 阈值、16 MiB 自适应分片、SPA 4/原生 8 并发、5 TiB 上限等 |
| O4 | S3 校验算法 | 首选 CRC64NVME；RustFS 不支持时回退 CRC32C，必要时 SHA-256 |
| O5 | 共享扩展接口 | 跨租户共享、公开链接、访客与配额归属保留接口，第一版不实现 |
| O6 | 本地管理员与应急模式 | 默认内置本地管理员账号与限时应急模式；本地管理员使用 Argon2id，普通用户默认无本地密码 |
| O7 | 持续追加写 | 默认后续采用未封口分片追加会话；高频小追加再评估分段对象+清单 |
| O8 | API Token | 高熵不透明令牌，服务端仅存哈希；支持范围、过期、撤销、轮换；默认 90 天 |

| T1 | 后端语言与运行时 | Rust stable + Axum/Tokio/tower-http；模块化单体 |
| T2 | API 契约 | utoipa 生成 OpenAPI 3.1 并提交契约；前端生成 TS 客户端 |
| T3 | 元数据层 | PostgreSQL + SQLx + 内嵌迁移；不使用 ORM |
| T4 | 后台任务 | 自建 D9 任务表 + SKIP LOCKED 租约；River Rust/apalis 备选 |
| T5 | 对象存储 | 官方 aws-sdk-s3；显式 CRC64NVME 与 RustFS 兼容测试 |
| T6 | Web 前端 | React + TypeScript strict + Vite + pnpm；TanStack、shadcn/ui、upload-core |
| T7 | Worker/CLI/桌面 | Rust 预览 Worker、CLI；桌面端后续 Tauri 2 复用 SPA |
| T8 | 工程与观测 | tracing + 轻量 Prometheus + 请求 ID；不引入 OTel/复杂观测性（M17 已取消）；Rust/前端自动化测试与 Compose 开发环境 |
| P1 | Web 渐进升级 | 保留现有 React 基线与手写 CSS，阶段 8/9 逐步引入路由/虚拟列表/统一组件体系，不在阶段 7 前全量重写 |
| P2 | upload-core 包化 | 先保持独立源码模块边界，阶段 9 抽为 workspace 包并增加 IndexedDB 持久化 |
| P3 | 服务端会话认证 | 继续使用 HttpOnly Cookie、SameSite/Origin 校验与后端 PKCE；不在浏览器保存 OIDC token |
| P4 | Worker 拆分 | 生命周期 Worker 保留 `cloudfile worker` 子命令；预览处理拆为独立 Worker 进程/镜像与受限子进程 |
| P5 | 可观测性分步 | 阶段 7 前保持结构化日志与运维摘要，阶段 8 增加轻量 Prometheus/限流/并发保护；M17 复杂观测性（OTel/Grafana/告警模板）已取消 |
| P6 | 单存储实例 | 保留单 bucket + `CLOUDFILE_S3_PUBLIC_ENDPOINT`，多后端/能力矩阵按需在后续阶段引入 |
| P7 | 删除与回收站 | 当前逻辑删除后立即清理无引用 blob；阶段 11 引入回收站时改为延迟清理并支持恢复 |
| W1 | Web 路由方案 | 采用稳定 ID 目录路由 `/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}`；视图/排序用查询参数 |
| W2 | 应用壳与页面分区 | Nextcloud 式一站式应用壳；`/login`、`/files`、`/settings`、`/admin/*` 分离，角色驱动显示 |
| W3 | 文件界面参考 | 视觉与空间感参考 Proton Drive，文件管理交互吸收 Microsoft OneDrive |
| W4 | 主题架构 | 浅色/深色/自动三模式；默认 Windows Fluent；语义 Token 模块化，预留 Material 3 与 Apple HIG |
| W5 | 前端工程栈 | Tailwind + shadcn/Radix + TanStack Router/Query/Virtual + React Hook Form/Zod + lucide；渐进迁移 |
| W6 | 权限与能力边界 | UI 按空间角色/平台管理员控制；未完成后端能力不展示假功能，预留导航与占位态 |
| W7 | WebDAV 边界 | WebDAV 使用独立 `/dav/...` 协议入口与独立认证，路径在协议层解析到稳定 ID 并复用领域服务，不影响 SPA 路由 |
| W8 | 预览实现收敛 | 阶段 7 首期使用独立预览 Worker + 纯 Rust `image` 库处理静态图片与单对象存储；pack/视频/PDF 与 libvips/ffmpeg/poppler 按后续指标引入 |
| S1 | 持久化变更日志 | 空间级 `sync_change` + `space_sync_state`；业务变更同事务追加 upsert/delete 墓碑、行锁分配单调 seq、事务性 `pg_notify` |
| S2 | 游标与快照协议 | 游标 opaque `v1:<generation>:<seq>`；快照+增量分页拉取；禁止 offset；过期/换代返回 `410 sync_reset_required` |
| S3 | 通知只做唤醒 | PostgreSQL LISTEN/NOTIFY + SSE `/api/v1/sync/events` 仅推送 `spaceId/seq`/access 提示；通知丢失由重连/轮询补拉 |
| S4 | Checkpoint/Compaction | 后台 `sync.compact_space` 将日志折叠为新一代快照、推进 generation/base_seq、清理旧代与过期日志；旧游标 410 重同步 |
| S5 | 高性能策略 | 保留窗口、阈值触发、同节点折叠、分区/旧分区清理、快照分页/物化、紧凑 payload、通知合并与慢客户端背压按指标启用 |
| S6 | 统一客户端同步 | snapshot → SSE hint → debounce pull → 本地事务应用+cursor；幂等、按需下载内容、权限变化刷新空间；Web 可只做 Query 失效 |
| SH1 | 共享分层 | 内部共享=租户内权限模型（成员角色/节点 grant）；公开分享=匿名只读能力链接（token 哈希/过期/撤销/审计）；二者不混用 |
| SH2 | 共享路由 | 内部共享总览 `/shares`（tabs received/outgoing/public），内容继续用 `/files/space/{spaceId}/folder/{folderId}`；公开只读页 `/s/{token}`；不采用 `/share`、`/public/share` |
| SH3 | 内部共享边界 | 被授权节点作为共享根/智能面包屑边界，不暴露无权祖先；补充 received/outgoing/授权列表 API；`/shares` 展示授权根与成员/授权管理 |
| SH4 | 公开分享双入口 | `/s/{token}` 默认 Web 只读页；统一 `/s/{token}/download` 供 CLI/aria2（文件字节；文件夹默认流式 zip，可 tar.gz），API 对应 `/api/v1/public/shares/{token}/download` |
| SH5 | 选择内部条目/兼容参数 | `download` 支持 `entry`（稳定 ID，推荐）或 `path`（相对共享根、严格防越界），互斥；`/s/{token}?download=1` 由边缘 302 到下载路径并保留参数；`/s/*/download` 不落 SPA |
| SH6 | 公开分享安全 | token 仅存哈希、无效统一 404、公开下载独立限流+归档/大小/时间上限、no-store/no-referrer/noindex、不读取用户 Cookie 身份；审计公开下载 |
| SH7 | 公开分享增强（7.1） | 后续：密码保护、次数限制、固定版本、访问统计/管理页、可选水印/二维码等；默认只读、默认跟随最新版本 |
| RV1 | 文件版本模型 | 新增 `file_version` 含全部版本，`file` 保留当前 blob/当前版本指针；版本号文件内单调递增；迁移回填 v1 |
| RV2 | 版本恢复语义 | 恢复旧版本生成新版本（`source=restore`、`restored_from_version_id`），保留线性历史；当前版本不可删除 |
| RV3 | 版本配额口径 | 首期所有保留版本按逻辑大小计入空间配额；删除版本/永久删除释放并清理无引用 blob/预览；对账覆盖版本与回收站；后续去重再评估唯一 blob 计费 |
| RV4 | 版本策略 | 全局默认启用、保留最近 10 个/90 天；超量或超期历史版本由 `version.cleanup` 分批清理；后续空间级覆盖/固定标签 |
| RV5 | 版本交互 | 上传新版本复用上传会话（targetFileId，支持单次/分片/中转/直传/续传）；Web 详情抽屉版本历史时间线（下载/预览/恢复确认/删除历史），文件列表仅小徽标 |
| GW1 | WebDAV-only 网关 | 当前只实现 WebDAV 网关；**不做通用 S3 网关，也不做 SFTP/FTP/SMB/NFS 网关**，需要时另行立项 |
| GW2 | WebDAV 形态 | 独立 Rust 服务 `cloudfile-dav`（同 workspace，复用 `cloudfile` 领域库/DB/存储/任务/审计），独立容器/进程，反代挂 `/dav/`，不塞入 API 进程、不做 REST 二次代理 |
| GW3 | WebDAV 认证/路径 | 不复用 Cookie；API Token/应用专用密码 Basic/Bearer（TLS）；路径 `/dav/spaces/{spaceId}/...` 与 `/dav/me/...`；权限/配额/回收站/版本/同步/审计复用领域逻辑 |
| GW4 | WebDAV 协议范围 | OPTIONS/PROPFIND(Depth 0/1 限 Infinity)/PROPPATCH/GET/HEAD/Range/PUT/MKCOL/DELETE(回收站)/MOVE/COPY/LOCK/UNLOCK；排他锁持久化 `dav_lock`；独立限流/大小上限/错误映射 |
| GW5 | WebDAV Web 引导 | 新增 `/settings/webdav`：从 capabilities API 读取启用状态；展示真实端点、Token 创建/管理、各客户端配置示例、可选真实连接检查、HTTPS/撤销/安全提示；未启用不造假 |
| AJ1 | 文件夹异步复制 | `POST /folders/{id}/copy` → 202 + copyJobId；`copy_job` + `copy` 独立队列分批执行；临时/隐藏根完成后原子改名，失败/取消清理节点/新 blob/配额 |
| AJ2 | 复制配额/对象 | 复制前统计上限并预占目标配额（台账扩展/对账覆盖）；优先 S3 CopyObject 回退流式；每批短事务写同步/审计/指标 |
| AJ3 | 回收站批量/清空 | 新增 `DELETE /api/v1/trash` 与批量 purge/restore（202 + batch/job 状态/逐项结果）；权限按条目空间 editor+；恢复逐项报错不吞错 |
| AJ4 | 高性能清理 | 过期 sweep 只发现并入队，不阻塞删除；任务/子树拆批、短事务、不在事务内做对象存储 I/O；S3 批量 `delete_objects`/`copy_object`；批量 SQL/引用查询 |
| AJ5 | 队列与任务治理 | 队列隔离 cleanup/preview/copy/scan，可配 Worker 并发/租约/优雅停机；归档清理已完成/取消旧任务、保留死信；补队列/最老任务/耗时/清理指标；按指标再评估分区/外部队列 |
| R1 | E2E 暂缓 | 按用户决定 Playwright/E2E 暂不纳入当前路线，后续另行恢复排期 |
| R2 | 7.1-7.6 优先 | 先完善：7.1 公开分享增强、7.2 内部共享完善、7.3 文件请求/投递链接、7.4 后端搜索、7.5 WebDAV+CLI、7.6 活动/Webhook 通知；与 1-6 已确认能力合并排期 |
| R3 | 设计标准 | 新增 `docs/design-standards.md` 作为架构/API/DB/任务/安全/前端/测试/文档统一标准与评审清单 |
| KD1 | v0.10 基线 | 以 `v0.9.0`（`main` `31539c3`）为规划起点；13 张视觉基线；迁移 `0001`–`0027` 保持不可变 append-only |
| KD2 | 共享内核 crate | `cloudfile-sdk`/`transfer`/`store`/`sync` 四个独立 crate + 薄聚合 `cloudfile-client`；依赖方向由 CI 强制；内核禁止依赖服务端/CLI UI/SQLite 驱动 |
| KD3 | 域服务下沉 | 所有业务域服务进入内核（含 share/file-requests/admin/webhook）；CLI 只保留参数/输出/shell/退出码/配置路径实现 |
| KD4 | 强类型 DTO | 核心域手写强类型 serde DTO；外围域服务内部通用 JSON 封装；契约测试校验 OpenAPI；生成器只评估不引入 |
| KD5 | CLI 同步状态 v2 | 放弃 `.cloudfile-sync.json` v1 兼容；使用新的干净 `version: 2` 格式；旧状态报错并提示 `sync pull --reset`，不自动迁移 |
| KD6 | SQLite 与内容缓存预留 | 本批次只定义 trait、DDL 与文档；不引入 `sqlx`/`rusqlite`、不实现 SQLite/内容缓存；CLI 不使用 SQLite |
| KD7 | 取消与异步 trait | 允许 `tokio-util` `CancellationToken`；不引入 `async-trait`；SQLite/缓存辅助依赖暂不引入；新增依赖须 `cargo deny` |
| KD8 | 重试与 SSE 退避 | CLI 普通 REST 默认保持现状（幂等重试、POST 不重试）；SSE 独立指数退避+抖动，失败降级不改变 REST 失败语义 |
| KD9 | 同步 `watch` SSE | 不新增 watch 参数；SSE 唤醒 + 固定轮询兜底；404/断开降级纯轮询并 stderr 告警一次；`--once` 不建 SSE；输出 `cycles/stopped/lastSummary` 保持 |
| KD10 | CLI 兼容边界 | 允许有明确收益的破坏性调整（含命令/输出）；无收益不改；K5 建 golden 新基线并记录旧/新对照与破坏性清单 |
| KD11 | Web 平台边界 | 全局 runtime provider + React hook；browser provider 行为等价、fake 可注入；最小 capabilities；13 张视觉基线零变化；不收口 upload-core/拖放等登记后续 |
| KD12 | 服务端/API/迁移规则 | 默认零服务端变更；有明确收益可改/可破坏但必须单列说明、同步全部消费者；已发布迁移不可改，新变更新增迁移并保持升级 |
| KD13 | 边界分层 | sdk=API/认证/DTO/错误/SSE/配置/路径；transfer=传输；store=状态 trait+JSON v2+预留；sync=同步引擎/watch；client=聚合与高层服务域 |
| KD14 | 13 PR 与发布 | K0–K7 共 13 个独立分支/PR/merge commit；每 PR 全量 CI 绿灯后合并；中间不打 tag，仅最终 `v0.10.0` 发布 |

> v0.3 的完整决策说明与缩略图存储分析见下文 O1-O8 和“预览缩略图架构”；v0.4 技术选型见文末 T1-T8；v0.5 规划重基线决策见 P1-P7；v0.6 Web 界面与主题决策见 W1-W8；v0.7 同步协议决策见 S1-S6；v0.10 客户端内核/CLI/Web 规划决策见下文 KD1-KD14 与 [v0.10 规划](v0.10-kernel-cli-web-plan.md)。

---

## D1 多用户与个人/团队空间

### 结论

采用以下领域模型：

- `tenant`：租户隔离边界。单组织部署可用默认租户，SaaS 或多组织部署可划分多个租户。
- `user`：cloudfile 内的用户投影主体。
- `team`：租户内的用户集合，拥有一个或多个团队空间。
- `space`：顶层文件容器，分为个人空间和团队空间。
  - 个人空间归属于用户，用户离组不影响个人空间。
  - 团队空间归属于团队，成员变动不删除空间文件。
- 成员关系：空间成员按角色区分所有者、管理员、编辑者、查看者等。
- 共享授权 `grant`：将文件或目录的访问权授予用户、团队等主体。共享不移动节点，也不复制物理对象。
- 权限沿目录树继承；共享视图是按授权计算出来的虚拟视图。

### 理由

- 如果直接把文件归属挂在用户下，团队文件在成员离开时容易产生归属争议；将团队空间作为独立所有者更稳妥。
- 共享使用授权关系而不是复制文件，便于撤销权限、避免数据重复和配额混乱。
- 预留租户边界可以避免未来多组织场景下进行大规模数据迁移。
- 第一版先把模型和基础权限做对，完整分享 UI、公开链接、访客、跨租户共享按 D6 后续扩展。

### 后续需细化

- 空间配额归属：共享给他人的文件是否计入接收方配额。
- 跨租户共享与访客模型。
- 团队内部管理员和空间角色的精确权限矩阵。

---

## D2 技术底座

### 结论

- 元数据库：PostgreSQL。
- 对象存储接口：S3 兼容 API。
- 开发与测试环境：RustFS 提供本地 S3 接口。
- 生产环境：可替换为其他兼容 S3 的对象存储服务，应用只依赖存储适配层。

### 理由

- PostgreSQL 提供强事务、约束、JSON 能力、成熟的备份与迁移工具，适合作为控制面唯一状态库；任务表也可先直接基于 PostgreSQL 实现。
- S3 API 是事实标准，开发与生产切换成本较低。
- RustFS 适合本地开发，但不能假设其与 AWS S3 完全一致，需要对用到的 API 做兼容性测试。

### 兼容性注意事项

RustFS 官方文档说明其提供常见 S3 数据面能力，包括分片上传、预签名 GET/PUT、校验和等，同时列出了兼容性差异（例如 POST 表单上传的校验和、部分分片边界行为等）。因此实施前应建立与目标 RustFS 版本对应的兼容性测试清单，重点覆盖本项目实际使用的分片、ListParts、预签名、校验和、CORS 和 Range。

参考：

- [RustFS S3 协议文档](https://docs.rustfs.com/en/administration/protocols/s3)
- [RustFS tusd 集成与 S3 分片后端](https://docs.rustfs.com/en/developer/integration/others/tusd)

---

## D3 策略选择

### 结论

- 服务端配置默认策略和允许模式集合，而不是让每个客户端自行决定。
- 客户端创建上传/下载会话时可请求偏好模式，并可声明是否允许回退。
- 服务端返回实际采用模式及原因；客户端显式请求不被允许且不允许回退时，返回明确错误，不静默切换。

决策顺序：

1. 客户端显式请求且模式被允许：采用客户端请求。
2. 未指定：采用服务端默认模式。
3. 请求不被允许且允许回退：采用默认模式，并在响应中说明。
4. 请求不被允许且不允许回退：拒绝。

### 理由

- 直传和中转在安全约束、配额控制、网络可达性上有差异，必须由服务端掌握最终控制权。
- 客户端覆盖可满足局域网、特定网络环境或调试需要。
- 明确返回实际模式可以避免客户端按错误路径解析响应。

---

## D4/D8 分片上传、大小声明与持续追加写

### 先回答核心问题

**问题 1：直传大文件用对象存储多分片上传，那么代理模式下对象存储这一段也是分片上传吗？**

建议：**是。** 无论直传还是代理，服务端到对象存储这一段都使用 S3 Multipart Upload 处理大文件。直传时对象存储直接接收客户端的分片；代理时 API 服务把客户端的分片流式转发为 S3 `UploadPart`。

**问题 2：代理模式下，用户到服务器这一段的分片上传和断点续传需要客户端自己实现吗？**

建议：**客户端需要承担上传管理器的职责，但协议和状态由服务端配合提供。**

- 客户端负责：按服务端给出的分片大小切分文件、控制并发、失败重试、记住会话 ID、查询已上传分片、补传缺失分片、通知完成。
- 服务端负责：创建和维护 S3 Multipart Upload、生成分片计划、签发直传分片地址或提供代理分片接口、转发分片、最终校验和 CompleteMultipartUpload。
- 对浏览器 SPA，上传管理器可以作为可复用前端模块实现；桌面和移动端使用相同协议。不能依赖代理自动获得“字节级断点续传”。

### 推荐方案：统一逻辑分片协议

核心思想是把“客户端到 cloudfile 的传输分片”抽象成与存储后端无关的逻辑分片，并在服务端映射到 S3 分片：

```text
直传：
客户端 --逻辑分片 n + 预签名 URL--> 对象存储 S3 Multipart

代理：
客户端 --逻辑分片 n--> API 服务 --S3 UploadPart--> 对象存储 S3 Multipart
```

- 一个逻辑分片对应一个 S3 part number。
- 分片号从 1 开始连续编号，遵循对象存储限制：通常除最后一片外不小于 5 MiB，单片不超过 5 GiB，最多 10000 片。
- 直传模式由服务端为每个分片签发预签名 UploadPart URL；客户端直接上传。
- 代理模式由服务端提供分片上传接口；服务端流式转发到 S3 `UploadPart`，不缓存整个文件。
- 最终由服务端调用 `CompleteMultipartUpload`；客户端上传所有分片后调用 cloudfile 的完成接口。
- 客户端可调用会话状态接口获取已上传分片，只补传缺失分片，实现**分片级续传**。
- 断在某个分片中间时，该分片不完整，客户端重传该分片。
- 直传模式下分片 ETag 从对象存储返回；服务端完成前通过 `ListParts` 等接口校验实际已上传分片，不能只信任客户端上报。

### 方案对比

| 方案 | 客户端到服务端 | 服务端到对象存储 | 续传粒度 | 优点 | 代价 |
| --- | --- | --- | --- | --- | --- |
| A. 单流 + 服务端内部自动分片 | 一条流式请求 | 服务端接收流并内部组成 S3 分片 | 无（或连接级重传） | 客户端简单 | 网络中断可能重传整文件；服务端需要管理缓冲和状态；难与直传统一 |
| B. 统一逻辑分片（推荐） | 逻辑分片 PUT | S3 分片上传 | 分片级 | 与直传共用上传管理器；可重试、可查询、可并行 | 客户端需要实现或引入上传管理器；分片中断重传整片 |
| C. tus 协议桥接 | tus PATCH + offset | 服务端桥接到 S3 分片 | 字节级 | 断点恢复精细；已有开源实现 | 服务端桥接复杂，需要持久化未满一片的缓冲或状态；与直传分片模型不一致 |
| D. 代理 S3 协议 | 客户端说 S3 协议，服务端代为签名/转发 | S3 | S3 分片级 | 语义统一 | 暴露复杂 S3 细节和签名逻辑；浏览器不适合保存 S3 凭据；不是推荐路线 |

v0.2 选择 **B**。C（tus）保留为后续增强选项，适用于对不稳定网络下字节级续传要求很高的场景；需要单独设计服务端桥接和持久化缓冲。

### 直传模式细节

1. 客户端创建会话，声明总大小、目标空间/目录和校验信息。
2. 服务端创建 S3 Multipart Upload，生成对象 key，保存 multipart upload ID。
3. 服务端返回分片大小、分片数、各分片预签名 URL（或按需签发）。
4. 客户端上传各分片到对象存储；失败的分片可以单独重试。
5. 预签名 URL 过期后，客户端向服务端重新申请对应分片的 URL。
6. 客户端调用完成接口。
7. 服务端确认所有分片已上传、大小/校验值符合要求，调用 CompleteMultipartUpload，然后提交元数据。

### 代理模式细节

1. 客户端创建会话，声明总大小等。
2. 服务端创建 S3 Multipart Upload，返回分片大小、分片数、代理分片上传地址。
3. 客户端把每个分片上传到 API 服务。
4. API 服务以流式方式调用 S3 UploadPart；通过背压控制单请求内存，不把完整文件写入本地磁盘。
5. 若服务端到 S3 的分片写入失败，则该分片失败，由客户端重试整个逻辑分片；服务端不需要无限内部重试。
6. 客户端查询会话状态，获取已成功分片。
7. 客户端调用完成接口，服务端校验后合并并提交元数据。

代理模式下服务端是否短暂缓冲单个分片用于内部重试，是一个实现级优化，不影响协议语义。

### 大小声明：一般应用怎么处理？

- 在 Web 浏览器中，文件选择器和拖拽上传会提供 `File.size`；桌面和移动端文件系统也能在读取前获得文件大小。因此普通“选文件上传”场景，**客户端通常知道总大小**。
- 常规表单上传通常带 `Content-Length`。但 HTTP 也允许 chunked transfer 或流式请求体不预先给出总大小。
- 对预签名直传：S3 PutObject 和 UploadPart 都按请求体的实际长度处理，单次 PutObject 通常需要明确的请求长度；S3 分片上传虽然可以在不知道最终总大小时开始上传，但把未知总大小可靠映射到配额预占、分片计划和预签名策略会更复杂。因此建议直传模式要求声明总大小。
- 对服务端代理：服务端可以接收无 `Content-Length` 的流式请求体，但必须自行限制上限、计数和管理分片缓冲。

### cloudfile 的处理策略

| 场景 | 是否支持 | 策略 |
| --- | --- | --- |
| 普通文件上传（浏览器/桌面/移动端） | 第一版支持 | 必须声明精确总大小；进行配额预占、分片计划、完成后大小校验 |
| 未知大小的一次性流式上传 | 可选支持，仅代理模式 | 请求必须声明 `max_bytes` 上限；服务端按上限预占或限额，流式接收并计数，结束后按实际大小结算；超过上限立即中止；不支持直传 |
| 持续追加写 | 第一版不支持为普通文件上传 | 已提交对象不可变。后续建模为保持打开的追加会话，分片连续追加，关闭时封口为一个对象；或分段对象 + 清单 |
| 对已提交文件追加内容 | 不支持 | 通过新上传覆盖为逻辑新版本或以后引入版本管理，不修改原对象 |

对于“未知大小但最终一次性完成”的上传，服务端可以把流按 S3 分片大小切分，在内存中只缓冲一个未满的分片，满片后调用 UploadPart，最后以不足一片的数据完成。它不需要预先知道总大小，但需要一个最大上限保护系统；端到端能否恢复取决于客户端是否实现可靠的流式协议，第一版不承诺字节级续传。

### 相关参考

- [Amazon S3 Multipart Upload 概览](https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html)
- [Amazon S3 Multipart Upload 限制](https://docs.aws.amazon.com/AmazonS3/latest/userguide/qfacts.html)
- [tus 可恢复上传协议](https://tus.io/)
- [tusd 的 S3 后端与 RustFS 集成说明](https://docs.rustfs.com/en/developer/integration/others/tusd)

---

## D5 唯一文件 ID

### 结论

- 第一版要求系统中存在系统生成的唯一文件标识和物理对象标识，用于逻辑文件关联和对象 key。
- 标识不依赖原始文件名，不复用，不由用户指定。
- v0.2 暂不决定具体生成算法；v0.3 由 [O1](#o1-标识与对象-key) 细化为：内部实体统一使用 UUIDv7，逻辑 `file_id` 与物理 `blob_id` 分离，对象 key 由 `blob_id` 派生。
- 第一版不把内容哈希作为对象寻址和去重的前置条件。

### 说明

需要区分三个概念：

1. **唯一文件 ID / 对象 ID**：标识记录或对象，通常由系统生成，不表达内容。
2. **存储校验和**：对象存储用于传输和存储完整性的校验值，例如 CRC64NVME、CRC32C、SHA-256。
3. **内容指纹**：对文件字节内容计算的哈希，用于去重、内容寻址或完整性复核，例如 BLAKE3、SHA-256。

第 1 项的具体算法在 v0.3 的 O1 中确定为 UUIDv7；第 3 项在 O2 中明确不作为第一版能力，只保留概念与扩展位置。

---

## D6 第一版范围

### 结论

第一版围绕以下闭环交付：

- 标准 OIDC 登录与基础用户投影，以及 v0.3 加入的本地管理员账号与本地应急模式。
- 个人/团队空间与基础权限。
- 上传（中转、直传、分片、分片级续传）。
- 下载（中转、预签名、Range）。
- 文件/目录元数据、配额和校验状态。
- 任务表驱动的过期会话与对象清理。

后续扩展：完整分享协作界面、公开链接、访客与跨租户共享、回收站、文件版本、字节级断点续传、持续追加会话、缩略图与预览、内容安全扫描、去重。v0.3 已确定缩略图的架构与存储方向，作为上传/下载闭环后的首批扩展。

### 理由

上传、下载和元数据是云盘的最小完整价值闭环。先在闭环中验证身份、权限、配额、存储适配、校验和任务清理，再叠加分享和版本等能力，避免同时引入过多状态维度。

---

## D7 认证方式：OIDC 优先与本地目录的关系

### 先厘清两个参考产品的实际做法

#### OpenCloud（接近“全部走 OIDC”）

OpenCloud 支持两种身份来源：

- 使用外部 OIDC Identity Provider，例如 Keycloak；客户端使用 Authorization Code Flow + PKCE；OIDC 用户可以通过自动预配映射为 OpenCloud 的用户，也可以由外部 LDAP 共享目录提供用户。
- 使用内置 IDP/LDAP 组件服务小型部署。

因此更准确的说法不是“OpenCloud 没有本地目录”，而是：**OpenCloud 一般以 OIDC 作为登录认证入口，本地或外部 LDAP 保存用户/组投影，通常不把本地密码登录作为主要方式。** 当使用外部 IDP 时，OpenCloud 会做用户映射、自动预配、角色 claim 映射，并可用 WebFinger 下发各客户端 OIDC 配置。

参考：

- [OpenCloud：Internal and External IDP](https://docs.opencloud.eu/docs/next/admin/configuration/authentication-and-user-management/)
- [OpenCloud：Integrating external OpenID Connect Identity Providers](https://docs.opencloud.eu/docs/next/admin/configuration/authentication-and-user-management/external-idp/)

#### Nextcloud（OIDC 对接已有用户体系）

Nextcloud 自身有本地用户后端，也支持 LDAP 等多用户后端；通过 `user_oidc` 应用接入外部 OIDC：

- 可以由 `user_oidc` 自动创建和预配用户；
- 可以关闭自动预配，让 LDAP 或本地后端继续管理用户，OIDC 只负责认证；
- 支持“软自动预配”：已有用户复用并更新属性，不存在的用户才新建；
- 支持组预配或组映射，也支持把 OIDC ID/Access Token 作为 API Bearer Token 校验。

参考：

- [Nextcloud：User authentication with OpenID Connect](https://docs.nextcloud.com/server/stable/admin_manual/configuration_user/user_auth_oidc.html)
- [Nextcloud user_oidc README](https://github.com/nextcloud/user_oidc/blob/main/README.md)

### 三种可选模式

| 维度 | A. OIDC 优先 + 本地用户投影（OpenCloud 式） | B. OIDC 叠加本地用户目录（Nextcloud 式） | C. 内置 IdP 或自建密码体系 |
| --- | --- | --- | --- |
| 身份来源 | 普通用户以外部 OIDC 为主入口；另设本地管理员应急入口（v0.3） | 本地账号、LDAP、OIDC 可并存 | cloudfile 自己保存密码或内置 IdP |
| 本地目录的角色 | 只保存用户投影、团队、权限等业务数据 | 本地目录本身是登录账号来源之一 | 需要承担密码、重置、MFA 等能力 |
| 账号生命周期 | 自动预配、审批或 SCIM/目录同步 | 自动预配、预先存在或手工绑定均可 | 完全自行管理 |
| 账号绑定复杂度 | 低到中；以 `(issuer, subject)` 为准 | 高；同邮箱/多后端/历史账号容易冲突 | 中到高 |
| 安全责任 | 密码、MFA、登录风控主要交给 IdP | 应用仍承担本地密码和 MFA 的一部分责任 | 应用承担全部认证安全责任 |
| 运维成本 | 依赖 IdP 可用性，部署需配置 OIDC | IdP 不可用时本地账号仍可使用 | 无外部依赖，但认证功能要自己维护 |
| 适用场景 | 组织已有 IdP、SaaS、API 优先、多客户端 | 自托管、既有本地用户、渐进迁移、混合来源 | 小型独立部署；也可用简单外部 IdP 替代 |

### 推荐：A 为基础，加入受限的本地管理员与应急模式（v0.3 更新）

v0.2 选择 OIDC 优先 + 本地用户投影；v0.3 按 O6 补充默认本地管理员和本地应急模式：

- 外部的 Keycloak、Authentik、Entra ID 等标准 OIDC Provider 负责普通用户认证与 MFA。
- cloudfile 数据库保存用户投影、`(issuer, subject)` 身份绑定、团队、空间和授权；这些是业务数据，不是普通用户的密码目录。
- **默认内置本地管理员账号**：初始化部署时设置凭据，不设出厂默认密码；本地管理员凭据与普通 OIDC 用户隔离，使用 Argon2id 等强密码哈希保存。
- **默认内置本地应急模式**：当 OIDC IdP 不可用、配置错误或首次初始化时，本地管理员可通过独立本地入口登录并执行恢复操作。应急模式由本地管理员或本地运维入口显式激活，限时或自动退出，产生高优先级审计和告警；本地管理员入口限速、审计，可选 IP 白名单和额外 MFA。
- 普通用户默认仍然没有本地密码登录；后续如需允许普通本地账号，可作为可选认证方式扩展，而不改变用户、空间和权限模型。
- 本地管理员与应急模式不等于把 Nextcloud 式的多用户后端并存作为默认：不默认引入本地用户目录、LDAP 多后端并存和邮箱自动合并。
- 开发环境使用轻量 OIDC 测试提供方或容器化 IdP，不自行实现 OIDC Provider。

### 为什么普通用户仍以 OIDC 为主、只保留本地管理员

- B 的灵活性来自多身份源并存，但会引入普通用户的账号绑定、重复账号、邮箱变更和“同邮箱是否同一人”的判断问题。仅凭邮箱自动合并会带来账号接管风险。
- 让所有普通用户都使用本地密码意味着应用需要承担完整密码体系、重置、防爆破、MFA、会话吊销责任，与 API 优先、多客户端的定位不符。
- 本地管理员和应急模式只服务少量特权账号，范围可控，又解决 IdP 故障时无法登录的运维风险。
- API-first 的云盘通常需要 CLI、桌面端和第三方集成，标准 OIDC 授权码 + PKCE、设备码/回环流程以及 API Token 的模型更清晰。

### 账号绑定规则

- 外部身份主键：`(oidc_provider/issuer, subject)`。
- 同一用户可绑定多个外部身份，但绑定必须由已登录用户主动发起或管理员操作。
- 不依据邮箱自动合并账号；邮箱只作为可验证的联系属性。
- 自动预配可以配置为开启、需审批或关闭；团队和空间成员关系默认由 cloudfile 管理，平台角色可选择从 OIDC claims 映射。

---

## D9 数据库任务表驱动生命周期

### 结论

使用 PostgreSQL 中的任务表作为后台异步处理和生命周期管理的主机制。对象存储自带生命周期规则只作为防泄漏兜底，不作为业务状态判断依据。

### 任务表核心字段方向

| 字段类别 | 作用 |
| --- | --- |
| 标识与类型 | task id、task type、业务引用（session/blob/space 等） |
| 调度 | priority、available_at、status |
| 领取 | lease_owner、lease_until，或等价的受控领取机制 |
| 重试 | attempts、max_attempts、last_error、next_retry_at |
| 幂等 | idempotency_key / dedupe_key |
| 时间 | created_at、updated_at、finished_at |

### 执行约定

- 业务状态变更与任务入队尽量处于同一事务；或通过 outbox 可靠写入任务表。
- Worker 使用租约或 `FOR UPDATE SKIP LOCKED` 一类机制领取，多个 Worker 不重复执行同一任务。
- 长任务续租；Worker 崩溃后租约过期，任务可被其他 Worker 接管。
- 任务执行必须幂等，重复执行不产生重复记录或误删有效对象。
- 失败采用指数退避加抖动，超过最大次数进入失败/死信并告警，支持人工重放。
- 按类型划分优先级或独立队列，清理类任务不得无限占用资源。
- 指标至少包含：各类型积压数、最老任务等待时间、失败率、重试次数、死信数。

### 典型任务

- 过期上传会话：AbortMultipartUpload、验证分片和临时对象已清理、释放配额预占。
- 孤儿对象清理：处理对象已写入但元数据未提交的情况。
- 软删除清理：元数据删除后异步清理不再被引用的 blob。
- 配额对账：修正异常预占和结算。
- 异步校验：补做内容哈希或完整性确认。

选择数据库任务表的理由：第一版数据量下无需额外消息队列，事务一致性和可查询性更好；未来规模增大时可把任务执行框架替换为独立队列，但保留相同的幂等任务语义。

---

## D10 校验和内容哈希算法

### 结论

将校验分成两层，不混用：

1. **存储/传输完整性校验：使用 S3 原生校验和**
   - 默认（O4）：`CRC64NVME`，AWS S3 推荐且作为新默认的完整对象校验算法，速度快、硬件友好。
   - 兼容性回退：RustFS 目标版本不支持 `CRC64NVME` 时使用 `CRC32C`；合规要求或后端要求时使用 `SHA-256`。
   - 每个分片记录分片校验值，完成时记录完整对象校验值或复合校验值。
   - 具体选择由存储适配层按后端能力配置记录，并通过 RustFS 兼容性测试矩阵验证。
   - **ETag 不是文件内容哈希**；MD5 不作为安全校验或去重依据。
2. **应用层内容指纹：第一版不启用，BLAKE3 仅作概念预留（O2）**
   - 前期曾提出 BLAKE3 作为未来去重、内容寻址或额外内容完整性确认的方向。
   - 经确认第一版并**不需要**内容指纹，只把它作为概念和扩展接口保留；不计算、不存储 BLAKE3，也不以内容哈希做对象 key 或去重。
   - BLAKE3 是密码学哈希，内部为 Merkle 树，支持 SIMD 和多线程并行；它不是 S3 标准校验算法，未来启用时需要应用层计算和验证。
   - 数据模型可预留 `content_hash_algorithm`、`content_hash`、`content_hash_verified` 等字段，但第一版不填充。

### “同一个文件可以并行”的哈希是否适用？

适用，但要区分目标：

- **BLAKE3**：因 Merkle 树结构，天然适合并行和增量计算，是大文件内容指纹的推荐方向；Bao 等工具基于 BLAKE3 提供可验证流式读取。
- **S3 分片校验**：S3 传输本身已经是分片级的，分片校验可以随分片并行计算；完成时再形成完整对象校验值。这属于存储完整性层，不等同于去重用的内容指纹。
- **XXH3 / XXHash64 等**：速度极快，但属于非密码学哈希，抗碰撞能力不足，不应用于安全或去重；即使某些 S3 目标支持 XXHash 校验，也应按其兼容性使用，不应当作内容身份。

### 算法对比

| 算法 | 类型 | 速度/并行 | 适合用途 | 注意事项 |
| --- | --- | --- | --- | --- |
| CRC64NVME / CRC32C | 非密码学校验 | 快，硬件友好 | S3 传输/存储完整性 | 不用于去重或安全对抗；需确认后端支持 |
| SHA-256 | 密码学哈希 | 中等，可并行分块 | 合规、内容指纹备选、S3 校验 | 可作为 BLAKE3 的兼容/合规回退 |
| BLAKE3 | 密码学哈希 | 很快，Merkle 树并行 | 大文件内容指纹、未来去重、可验证流式读取 | 非 S3 原生；非 FIPS 场景需评估 |
| MD5 | 已不安全的哈希 | 快 | 不推荐 | 碰撞风险；不能作为安全校验或去重依据 |
| XXH3 / xxHash | 非密码学哈希 | 极快 | 非对抗性快速指纹、缓存键等 | 不作为安全校验或去重依据 |

### 第一版落地建议

- 上传时启用 S3 分片校验和与完整对象校验和：默认 `CRC64NVME`，RustFS 不支持时回退 `CRC32C`，必要时 `SHA-256`。
- 直传模式下客户端可提交分片校验值，服务端校验或由对象存储校验；不把客户端声明值直接当成已验证值。
- 代理模式下服务端流式转发时依赖 S3 校验和或按需计算存储校验值；第一版不计算 BLAKE3。
- 内容指纹未来启用时记录“算法 + 值 + 来源 + 校验状态”，避免算法更换时无法解释历史数据。

参考：

- [Amazon S3：Checking object integrity](https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity.html)
- [BLAKE3 官方规范与实现](https://github.com/BLAKE3-team/BLAKE3)
- [Bao：基于 BLAKE3 的可验证流式读取](https://github.com/oconnor663/bao)

---

# v0.3 补充决策（O1-O8）

## O1 标识与对象 key

### 结论

- 所有内部实体 ID 统一使用服务端生成的 **UUIDv7**（RFC 9562），包括用户、空间、文件、blob、上传会话、任务等。
- 逻辑文件的 `file_id` 与物理对象的 `blob_id` **不共用同一个值**：
  - `file_id` 标识逻辑文件，用于 API、目录树和权限；文件内容替换或新版本时保持不变。
  - `blob_id` 标识一个不可变物理对象；内容变化产生新 blob。
- 对象存储 key 由 `blob_id` 派生，例如 `blobs/{blob_id}`（前缀可配置）。blob 的数据库主键和对象存储 key 因此统一对应，同时不需要额外映射。
- 原始文件名、空间名、目录路径不进入对象 key；key 永不复用。

### 为什么这样设计

- UUIDv7 按时间有序，对 PostgreSQL B-tree 索引、日志和追踪更友好，同时保持全局唯一。
- 如果让 `file_id` 直接等于对象 key，文件内容替换或版本更新时就必须覆盖或重命名对象，破坏不可变性；分开后元数据引用关系更清晰。
- 如果 blob ID 与对象 key 完全无关，就需要维护第二套映射或重复查询；由 `blob_id` 派生 key 最简单。
- UUIDv7 包含时间信息，但不把 ID 当作秘密；授权必须独立校验。若未来对外 ID 需要更强不可枚举性，可在 API 层增加外部标识。

### 结论对已有 D5 的影响

D5 原本只确定“第一版记录唯一文件 ID，具体方案待定”；O1 将其细化为 UUIDv7 和 file/blob 双标识模型。第一版仍不启用内容哈希作为寻址或去重方式。

---

## O2 内容指纹与 BLAKE3

### 结论

第一版**不需要计算、存储或以 BLAKE3 作为去重依据**。用户确认 BLAKE3 只是概念提出，不是当前需求。

- 第一版不生成内容指纹，不启用去重，不把文件哈希写入对象 key。
- 数据模型、存储适配层和未来去重模块可保留内容指纹接口/字段位置，避免以后大改。
- 传输与存储完整性由 S3 原生校验和负责（见 O4）；内容指纹和存储校验值不是同一个概念。
- 未来若启用内容指纹，BLAKE3（Merkle 树、并行计算）仍是候选方向；启用前需单独评估去重语义、跨用户隐私和配额归属。

---

## O3 分片、并发与限额默认值

### 结论

采用以下初版默认值；均为策略配置项，压测后可微调，不改变协议语义：

| 参数 | 默认值 | 依据/说明 |
| --- | --- | --- |
| 单次上传阈值 | 100 MiB | AWS S3 文档建议对象达到约 100 MB 时考虑分片上传；低于等于阈值走单次上传，零字节文件走单次上传 |
| 分片大小 | 16 MiB 起步，自适应 | 取 `max(16 MiB, ceil(总大小 / 10000))` 并按 MiB 向上取整；S3 约束：除最后一片外至少 5 MiB、单片最大 5 GiB、最多 10000 片 |
| 客户端分片并发 | SPA 4，桌面/CLI 8，最大 16 | 浏览器连接和内存较受限，原生客户端可更高；代理入口另设服务端并发保护 |
| 单文件业务上限 | 5 TiB | 默认业务限额，可配置；不得超过存储后端实际最大对象限制 |
| 预签名 URL 有效期 | 15 分钟 | 过期后重新签发；不持久化到客户端磁盘 |
| 上传会话空闲过期 | 24 小时 | 无进度后由任务中止分片并释放配额 |
| 上传会话绝对有效期 | 7 天 | 超长上传可通过策略配置调整；过期后必须重新创建会话 |

### 说明

- 自适应分片公式保证在 10000 片限制下尽可能使用较小分片；例如 5 TiB 对象按公式向上取整后约为 537 MiB 分片。
- 分片大小计算由服务端完成并返回给客户端；客户端不自行改变分片边界，避免和服务端 part number 对不上。
- 预签名 URL 有效期和上传会话有效期是两回事：前者限制一次请求的凭证时间，后者限制整个会话的生命周期。
- 这些是起点默认值，不是性能保证；上线前需要根据网络带宽、对象存储延迟和代理容量进行压测校准。

参考：

- [Amazon S3 Multipart Upload 概览](https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html)
- [Amazon S3 Multipart Upload 限制](https://docs.aws.amazon.com/AmazonS3/latest/userguide/qfacts.html)

---

## O4 校验算法

### 结论

- 默认选择 **`CRC64NVME`**：AWS S3 当前推荐并作为新默认的完整对象校验算法，速度快、硬件友好，支持在分片上传完成后形成完整对象校验值。
- 若目标 RustFS 版本不支持 `CRC64NVME`，回退顺序为：
  1. `CRC32C`（默认回退，硬件加速、速度快、兼容性通常更好）；
  2. `SHA-256`（合规要求或后端要求时）。
- 由存储适配层维护“后端 → 支持的校验算法”能力矩阵，并在上传会话/ blob 上记录实际使用的算法；不把算法硬编码在业务逻辑中。
- 第一版不计算 BLAKE3 或其他内容指纹；MD5 不用于安全或去重；ETag 不当作内容哈希。

### 为什么不是直接用最“新”的哈希做校验

- 存储完整性的首选是对象存储原生支持并可随分片验证的算法，避免应用层额外读取整个对象。
- BLAKE3 虽快且适合并行内容指纹，但不是 S3 原生校验算法，第一版也没有去重需求（O2），因此只作为未来扩展。
- 若合规场景要求 FIPS 等标准，使用 `SHA-256` 作为该部署的配置选项。

参考：

- [Amazon S3：Checking object integrity](https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity.html)

---

## O5 共享扩展接口

### 结论

跨租户共享、公开链接、访客访问、按共享关系归属配额等能力在第一版不实现，但保留扩展接口：

- `grant` 的主体类型保留扩展空间，不仅限“用户/团队”；后续可加入租户外主体、访客等。
- 公开分享不并入 `grant` 语义，预留单独的 `share_link` 资源（令牌、有效期、密码、下载限制、撤销状态等）。
- 配额结算保留“来源空间/贡献者/接收方”归属策略接口，第一版按空间归属，跨空间共享的配额规则以后通过策略扩展。
- 权限判定统一经过授权模块，不在各业务模块里写“只允许本空间”的硬编码，避免以后开放共享时到处改逻辑。
- 跨租户访问仍受租户隔离硬边界保护，扩展时需显式开通和审计。

---

## O6 本地管理员与应急模式

### 结论

按用户要求，系统**默认内置本地管理员账号和本地应急模式**；普通用户仍以 OIDC 为主，且默认不提供本地密码登录。

### 本地管理员

- 部署初始化时创建本地管理员账号（用户名可配置）；**不设置固定出厂密码**，初始化时必须设置强密码或通过本地运维命令重置。
- 凭据以 Argon2id 等强密码哈希保存，位于独立 `local_credential` 记录；不存明文，不进入日志。
- 本地管理员使用独立本地登录入口，不依赖外部 OIDC IdP；适合首次初始化和 IdP 不可用时登录。
- 本地管理员入口限速、失败锁定/退避、审计，可选 IP 白名单、额外 MFA；所有本地登录记录高优先级审计。
- 本地管理员拥有平台管理权限，但默认不做日常普通用户登录的替代路径。

### 本地应急模式

- 应急模式是内置能力，用于 OIDC IdP 故障、错误配置导致无法登录时的恢复：激活后允许本地管理员执行恢复操作（如修正 OIDC 配置、检查任务和系统状态）。
- 由本地管理员或本地运维入口显式激活；默认带有自动退出时间（例如 30 分钟，可配置），不能长期常开。
- 激活、使用关键恢复操作和退出都产生审计事件和高优先级告警；界面/日志应明确当前处于应急状态。
- 应急模式不绕过数据库授权、不关闭审计、不开放普通用户本地密码登录。

### 数据与安全边界

- `user` 记录保留认证来源属性；本地管理员是本地凭据主体，也可与 OIDC 身份绑定，但应急路径必须始终能使用本地凭据。
- 普通用户的 OIDC 账号不能仅凭邮箱自动合并到本地管理员账号。
- 未来若需要普通本地账号，复核认证策略后作为可选扩展；默认关闭。

---

## O7 持续追加写的默认模型

### 结论

第一版不实现持续追加写，只保留扩展接口。后续默认采用**未封口的分片追加会话（append session）**，而不是对已提交对象原地追加：

1. 客户端创建追加会话，声明 `max_bytes`、TTL、目标路径，服务端预占配额并创建 S3 Multipart Upload。
2. 每个追加会话同一时刻只允许一个写租约（单写者）；客户端按单调递增的 offset 追加数据，服务端检查 offset 连续性。
3. 服务端累积未满最小分片（5 MiB 以下）的尾部数据；满一个分片后调用 S3 `UploadPart`。尾部暂存计入会话状态，可通过受控临时存储或内存缓冲（限制并发会话数）实现。
4. 会话追加期间不进入用户文件树；只有客户端封口（seal/complete）后才调用 CompleteMultipartUpload 并提交元数据，文件可见。
5. 超时未封口、被取消或配额超限的会话由任务中止 Multipart 并清理，释放预占。
6. 封口后对象不可再追加；后续修改通过新版本或新上传完成。

### 备选与取舍

- **分段对象 + 清单**：每次追加写为新分段对象，DB 清单记录顺序，读取时按清单拼接/范围读取，封口后可后台合并为一个对象。适合高频小追加、长日志或流式采集；但读取路径、缓存、校验和清单管理更复杂。
- **未封口分片会话**：与现有 S3 分片上传模型一致，最终得到一个普通对象，读取路径简单；代价是需要维护小追加的尾部缓冲和最小分片限制。
- 因此默认选择未封口分片会话；若未来出现高频小追加需求，再评估分段对象模式，不应将其与普通文件上传混为一谈。

---

## O8 API Token

### 结论

采用主流个人访问令牌（Personal Access Token，PAT）/应用令牌模式：

- **格式**：高熵随机不透明令牌，例如带固定前缀和 token 标识（prefix）的字符串，方便服务端查找和防止误泄露；具体前缀格式在 API 契约阶段定稿。
- **只展示一次**：创建时返回完整令牌，之后客户端无法再取回；服务端只保存哈希（如 HMAC-SHA256/SHA-256）和前缀/末位用于识别，不保存明文。
- **验证**：根据前缀/标识查表，常量时间比较哈希，再校验过期、撤销、用户状态和 scope；令牌本身不是 JWT，不依赖无法即时撤销的签名会话。
- **权限**：最小权限 scope，例如文件读取、文件写入、上传管理、空间管理等；绑定到用户主体，可按需限制到特定空间（后续细化）。
- **有效期**：默认 90 天，最长 1 年；支持自定义更短时间；管理员可强制撤销。
- **轮换**：新建新令牌 → 替换客户端配置 → 撤销旧令牌；旧令牌可设置短暂重叠期。
- **审计与治理**：记录创建、最后使用时间、来源 IP/客户端（可用时）、scope、过期和撤销；令牌只在 HTTPS 传输，不写日志。
- **使用边界**：浏览器 SPA 使用 OIDC 会话/安全 Cookie，不把 PAT 放入 `localStorage`；CLI、脚本、第三方集成使用 PAT；第三方 OAuth2 授权服务器流程作为后续独立能力。
- **速率限制**：按令牌和用户维度限流；异常使用可自动禁用并告警。

参考类似实现：GitHub fine-grained PAT、GitLab PAT、Nextcloud app passwords 等，它们都采用“可撤销、按范围、可过期、只展示一次”的基本模式。

---

## 预览缩略图架构分析

详细架构见 [架构设计第 7 节](architecture.md#7-预览与缩略图)，这里补充分析依据。

### 缩略图应该放哪里

缩略图是派生数据，可重建，不应该当作主文件 blob 一样管理：

| 方案 | 分析 |
| --- | --- |
| PostgreSQL 存 `bytea` | 小规模简单，但大量缩略图会膨胀数据库、WAL 和备份，请求压力也压到数据库；不适合作为默认长期方案 |
| 每个缩略图一个 S3 对象 | 实现最简单，CDN/预签名友好；但小对象数量达到百万级时，PUT/GET 请求数量、元数据、列举和延迟开销明显，这就是对象存储的“小文件问题” |
| 打包成不可变 pack | 把许多缩略图拼进少量大对象，数据库记录 `pack_id + offset + length`；大幅减少对象数量和请求次数；需要 pack 写入、Range 读取、缓存和 GC，复杂度中等 |
| 本地磁盘/内存 | 适合作为热缓存；多节点不共享、重启易丢，不能作为唯一存储 |

### 推荐

- **元数据在 PostgreSQL，字节在对象存储；默认目标形态是 pack 打包存储 + 缓存。**
- 通过 `PreviewStore` 接口隔离底层：可先实现单对象后端快速上线，再切换 pack。评审建议是：如果不希望一开始承担 pack 的复杂度，第一版先做单对象后端是合理的；但 API 和生成器必须从第一天就与存储形态解耦，并把 pack 作为明确的规模扩展路径。
- 不建议把缩略图大量塞进主数据库；也不建议为每个缩略图创建多种尺寸，默认 `sm` + 按需 `md` 即可。
- 生成在隔离 Worker 中异步执行，支持图片、视频首帧、PDF 首页；Office 预览后续通过独立转换组件。
- 缩略图访问必须先校验请求文件/节点的读取权限；默认不计入用户配额；随源 blob 失效由任务清理。

参考：

- [MinIO：The Small Files Problem](https://www.min.io/blog/challenge-big-data-small-files)
- [Nextcloud：preview 数据库记录与实际预览文件不同步案例](https://github.com/nextcloud/server/issues/63513)（说明派生预览需要独立重建/同步机制）

---

# v0.4 技术选型决策（T1-T8）

## T1 后端语言与运行时：Rust

### 结论

- 后端主语言选择 **Rust**（stable，edition 2024），通过 `rust-toolchain.toml` 固定工具链版本。
- Web 框架采用 **Axum + Tokio + tower / tower-http**；模块化单体，通过 Cargo workspace 组织 API、Worker、CLI 和共享领域/适配库，最终形成可按子命令运行的单二进制集合。
- HTTP 流式端点使用原生 `http` body stream 和背压，不使用会整体缓冲请求体的 extractor；流式传输不缓存完整文件。

### 理由

- AI 辅助显著降低了 Rust 的样板与学习成本，而借用检查、类型系统、单二进制、无 GC 和可预测内存占用对数据面、安全边界和长期维护仍然有实际价值。
- Axum 基于 Tokio 与 tower 生态，中间件、追踪、请求体流和优雅停机成熟，适合 API 与流式代理并存。
- 与 Go 相比，Rust 的编译时间更长、异步约束更复杂；通过 workspace 拆分、增量检查、固定 crate 版本、严格 CI 和“主服务禁止 unsafe”来控制风险。

参考：

- [Axum](https://github.com/tokio-rs/axum)
- [Tokio](https://tokio.rs/)
- [Rust 官方文档](https://doc.rust-lang.org/)

---

## T2 API 契约：utoipa 生成 OpenAPI

### 结论

- Rust 侧采用 **`utoipa`** 从 DTO 和路由生成 OpenAPI 3.1，并将生成的 **`openapi/openapi.json`** 提交到仓库，作为前端和外部客户端的正式契约。
- 前端使用 `openapi-typescript` + `openapi-fetch` 生成类型安全客户端；生成物纳入版本控制并检查漂移。
- CI 进行 OpenAPI 规范检查（Spectral）和破坏性变更检查（`oasdiff`）；运行时提供契约查看/下载入口（按环境决定是否公开）。

### 取舍

Rust 的 spec-first 工具链不如 Go 顺畅，因此选择“代码定义 DTO 与路由 → 生成契约 → 提交契约作为多客户端权威”。这与 API 优先原则一致，但契约文件由生成产生，而不是手写源头。若未来外部合作方需要严格的 spec-first 流程，可在契约稳定后增加 spec-first 评审环节。

---

## T3 元数据层：PostgreSQL + SQLx

### 结论

- 数据库使用 PostgreSQL。
- 数据访问使用 **SQLx**：异步、编译期检查 SQL（CI 使用离线元数据）、显式 SQL 事务，不引入 ORM。
- 迁移使用 SQLx 内嵌迁移脚本，随二进制发布，通过子命令/启动流程执行；迁移脚本纳入代码评审和 CI。
- 所有主要实体 ID 使用 UUIDv7，在应用层生成（`uuid` crate）。

---

## T4 后台任务：自建 D9 任务表

### 结论

按架构 D9 自建 PostgreSQL `task` 表，不把任务队列作为外部服务或新依赖：

- 任务包含类型、业务引用、payload、优先级、状态、可用时间、租约持有者/到期时间、尝试次数、最大重试、退避时间、幂等/去重键和错误信息。
- 领取使用 `FOR UPDATE SKIP LOCKED`；长任务续租；业务状态变更与任务入队放在同一数据库事务中（或同事务 outbox）。
- 失败按指数退避加抖动重试，超过最大次数进入终态失败（`dead`）并告警，可人工重放；任务执行必须幂等。
- River Rust 客户端和 `apalis-postgres` 作为后续压测或复杂度上升时的备选；第一版不引入。

### 为什么不在第一版用 River

- River 的 Rust 客户端相对较新，且独立死信队列属于 Pro；我们的任务语义与上传会话、配额、blob 状态强耦合，需要业务字段与可控的终态失败处理。
- 任务类型有限、规模可控，SQLx 下自建租约队列的实现和测试成本可接受，且与 D9 的接口最贴合。

---

## T5 对象存储：aws-sdk-s3

### 结论

- 使用官方 **`aws-sdk-s3`**，通过配置 endpoint、region、path-style、凭据访问 AWS S3 和 RustFS 等兼容服务。
- 不依赖 SDK 默认校验算法：按 O4 显式指定 **CRC64NVME**，并在后端能力不支持时按配置回退 CRC32C/SHA-256；具体行为由兼容性测试确定。
- 存储适配层隔离预签名、单次 PUT、Multipart、ListParts、Complete/Abort、HEAD/Range/Delete 以及校验能力；业务模块不直接调用 SDK。
- 固定 RustFS 测试版本并纳入 CI/集成测试；RustFS 历史版本曾出现 CRC64NVME multipart 完整对象校验值不一致等兼容问题，必须实际验证。

### 待验证

- RustFS 对 >16 MiB `PutObject`、分片 CRC64NVME、预签名、Range、CORS 的实际行为；
- Axum 流式请求体到 S3 `UploadPart` 的流式校验和、背压与内存上限；
- 浏览器直传场景的 CRC64NVME 分片校验值计算（JS 或 Rust/WASM 辅助）及预签名请求头。

---

## T6 Web 前端：React + TypeScript

### 结论

- **React + TypeScript strict + Vite + pnpm**。
- 数据请求与路由：TanStack Query、TanStack Router；大型文件列表使用 TanStack Virtual。
- UI 基础：shadcn/ui + Tailwind CSS；表单使用 React Hook Form + Zod；图标使用 lucide。
- API 客户端：OpenAPI 生成的类型 + `openapi-fetch`，上层用 TanStack Query 封装业务 hooks。
- 认证：OIDC Authorization Code + PKCE（`oidc-client-ts`）；不把令牌放入 `localStorage`；具体会话存储与刷新策略在认证设计中细化。
- 上传管理器作为独立包 `upload-core`：分片切分、并发池、单分片重试/退避、XHR 进度、IndexedDB 持久化、刷新后向服务端查询已传分片；可被 SPA 和后续 Tauri 复用。
- 纯 Rust UI（Leptos/Dioxus/Yew）暂不采用：单语言收益不足以抵消组件生态、浏览器 API（File/IndexedDB/XHR）、可访问性与测试成熟度差距。

---

## T7 Worker、CLI 与桌面端

### 结论

- **预览 Worker**：独立 Rust 进程/容器，通过 `libvips`、`ffmpeg`、`poppler` 处理图片、视频首帧、PDF 首页；输出 `sm` / `md` WebP，剥离 EXIF，使用资源限制与子进程超时隔离不可信输入。pack 写入器使用 Rust。
- **CLI**：Rust + `clap`，单二进制；通过同一 API 工作，不与服务端共享数据库访问。可复用仓库内的 API DTO crate，外部调用以 OpenAPI 契约和 token 为准。
- **桌面端**：第一版不实现；后续使用 **Tauri 2** 复用 React SPA，Rust 只承担原生壳与本地文件能力，上传仍走统一 API 协议。移动端先评估 PWA。
- Office 文档预览不属于首批 Worker 范围，未来使用独立 LibreOffice 转换容器。

---

## T8 工程、测试与观测

### 结论

- 日志：`tracing` + `tracing-subscriber` JSON 输出；请求追踪 ID 贯穿 API、任务和存储调用。
- 指标与追踪：仅保留轻量 Prometheus 指标、请求 ID 与结构化日志；原 OpenTelemetry 计划已由 V5-2 取消，不再引入复杂观测性组件；健康检查 `/healthz`。
- Rust 质量门禁：`cargo fmt --check`、`cargo clippy -D warnings`、`cargo nextest`、`cargo deny`（依赖许可证/漏洞/重复版本）；主服务 crate 禁止 `unsafe`。
- 测试：SQLx 数据库测试；PostgreSQL + RustFS 集成测试；任务并发/租约测试；前端 Vitest + Testing Library + Playwright E2E；OpenAPI 生成物漂移检查。
- 开发环境：Docker Compose 提供 PostgreSQL、固定版本 RustFS 与轻量 OIDC（Dex 或 Keycloak）；版本固定并纳入兼容性矩阵。
- 前端质量门禁：TypeScript `tsc --noEmit`、构建、Lint/格式化、单测与 E2E。

---

## v0.5 规划重基线决策（P1-P7）

这些决策以阶段 0-6 已交付实现为基线，明确哪些 v0.4 目标继续保留、哪些按现状渐进收敛；详细阶段规划见 [roadmap.md](roadmap.md)。

### P1 Web 工程渐进升级

- **结论**：保留当前 React + TypeScript + Vite + TanStack Query + 手写 CSS 的可运行基线；阶段 8/9 再逐步引入 TanStack Router/Virtual、统一组件与样式体系（Tailwind/shadcn 或等价轻量方案）、表单校验与 E2E。
- **理由**：当前上传、下载和空间浏览已可用，阶段 7 的重点是预览链路；先补功能与测试再做 UI 框架迁移，避免同时引入依赖和回归风险。

### P2 upload-core 包化时机

- **结论**：`web/src/upload-core` 保持独立模块边界和零 React 依赖；阶段 9 抽为 pnpm workspace 包，并将续传元数据从 `localStorage` 升级为 IndexedDB。
- **理由**：当前持久化内容仅为上传会话指纹和 ID，`localStorage` 足够且跨刷新可用；等桌面端/PWA 复用需求明确后再确定包发布与接口形态。

### P3 服务端会话认证

- **结论**：保留服务端 HttpOnly 会话 Cookie、SameSite/Origin 校验与后端 PKCE 流程；`oidc-client-ts` 不作为浏览器端必选依赖。
- **理由**：浏览器不保存 OIDC token 能减少 XSS 泄露面，现有实现已通过 OIDC 假提供方和会话测试。

### P4 Worker 拆分策略

- **结论**：生命周期 Worker 继续作为 `cloudfile worker` 子命令与 API 共用镜像；阶段 7 的预览解码必须运行在独立预览 Worker 容器/进程内，使用受限子进程，不与 API/生命周期 Worker 混合。
- **理由**：清理和扫描是纯 Rust/数据库/存储操作，职责轻量；媒体解码处理不可信输入，需要独立依赖、资源限制与崩溃隔离。

### P5 可观测性分步落地

- **结论**：以结构化 `tracing` 日志、死信 `error` 日志和 `GET /api/v1/admin/ops/summary` 作为基础运维手段；阶段 8 增加轻量 Prometheus 指标、请求/任务 ID 贯穿、限流与并发保护。M17 复杂观测性（OTel/Grafana/告警模板）已取消，不引入追踪后端依赖。
- **理由**：先保证生命周期正确性与死信可见；轻量指标与日志已满足运维基线，避免为复杂观测性增加依赖与维护成本。

### P6 单存储实例

- **结论**：当前使用单 bucket 配置，并拆分内网 `CLOUDFILE_S3_ENDPOINT` 与浏览器签名用 `CLOUDFILE_S3_PUBLIC_ENDPOINT`；多存储后端与能力矩阵表按后续需求引入。
- **理由**：直传兼容性已在单实例 RustFS 验证；多后端选择、迁移与路由策略需要独立设计，不与预览存储抽象混淆。

### P7 删除语义与回收站

- **结论**：当前 `delete_file` 为逻辑删除，立即释放配额并在无引用时清理 blob 对象；阶段 11 引入回收站时改为延迟清理（保留期后 purge）并支持恢复未过期文件。
- **理由**：先保证配额和对象不泄漏；恢复语义涉及任务取消/延迟、版本与配额占用策略，作为独立阶段设计。

---

## v0.6 Web 界面与主题决策（W1-W8）

这些决策以已交付的阶段 0-7 首期（标签 `stage7-preview`）为基线，定义 Web 端从过渡页面升级为完整网盘应用架构。完整需求、组件约定与实施阶段见 [web-ui-guide.md](web-ui-guide.md)。

### W1 路由方案：稳定 ID 路径

- **结论**：规范路由采用 `/files`、`/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}`；目录重命名/移动不影响 URL 稳定性；`view`、`sort`、`order`、`q` 只作为查询参数。`/home` 留给未来工作台/概览；不以 `?dir=/a/b` 或真实目录名路径作为 canonical URL。
- **理由**：目录名称会随重命名/移动变化，纯路径会破坏旧链接并需要后端路径解析及编码/大小写/Unicode 处理；稳定 ID 路由与现有 `folder_id` API 匹配，也适合未来共享/回收站等虚拟集合。地址栏可读性通过面包屑与可选的未来别名满足。

### W2 应用壳与页面分区

- **结论**：采用 Nextcloud 式一站式应用壳：未登录 `/login`，登录后 `/files` 为主应用，`/settings` 为个人设置，`/admin/*` 为平台管理员后台；左侧全局导航 + 顶部上下文栏 + 主工作区 + 上传抽屉/详情抽屉/预览灯箱等浮层。共享、回收站等未完成模块只在导航预留位置，不放置假功能。
- **理由**：文件、设置、管理后台职责和权限不同，分区可避免当前单页堆叠结构，并为后续扩展提供稳定框架。

### W3 文件主界面设计基准

- **结论**：视觉与空间感参考 Proton Drive（克制留白、层次、详情与预览），文件管理交互吸收 Microsoft OneDrive（顶部命令栏、列表/网格、选择与操作菜单、详情面板、响应式）。列表/网格切换、搜索过滤、排序、新建文件夹、上传队列抽屉、拖拽上传、图片预览灯箱、文件详情抽屉与权限态纳入统一文件页。
- **理由**：Proton 的简洁观感适合网盘主界面，OneDrive 的成熟文件操作结构覆盖面完整；组合后避免过度装饰或交互缺失。共享/外链/评论等协作功能按后端能力后置。

### W4 主题系统：三模式 + 默认 Fluent + 模块化主题包

- **结论**：必须支持 `light` / `dark` / `system` 自动模式；默认主题为 Windows Fluent（浅色/深色独立设计，Mica/Acrylic 灵感但限制在导航/浮层等局部）。使用语义 Token + `data-theme`/`data-mode`，预留 Google Material 3 与 Apple HIG / Liquid Glass 主题包；组件禁止硬编码颜色/阴影。
- **理由**：主题与模式正交，Token 化后可无侵入新增主题并统一保证对比度、焦点与降级（`prefers-reduced-motion`、`prefers-reduced-transparency`）。大面积模糊会影响性能与表格可读性，需克制并支持不透明回退。

### W5 前端工程栈与渐进迁移

- **结论**：采用 React + TypeScript strict + Vite + pnpm、TanStack Router/Query/Virtual、Tailwind CSS + shadcn/Radix、React Hook Form + Zod、lucide、OpenAPI 生成类型 + `openapi-fetch`；`upload-core` 保持独立模块并阶段 9 抽包/IndexedDB。按 Phase 1-4 渐进迁移，先搭应用壳、路由与 Fluent 主题，再完善文件交互、设置/管理后台与后端依赖模块。
- **理由**：统一组件、路由与主题基础可减少后续重复开发；渐进迁移保障已交付的上传/下载/预览不回归。

### W6 权限感知 UI 与诚实能力边界

- **结论**：UI 按空间角色（viewer/editor/admin/owner）与平台管理员身份显示/禁用操作；`/admin/*` 仅平台管理员可访问。未具备后端 API 的功能（共享、回收站、搜索、批量、配额管理、用户/审计管理等）隐藏或显示“规划中”，不渲染虚假数据/按钮。
- **理由**：权限应在交互层提前体现且仍以服务端校验为最终边界；诚实的能力边界避免用户误以为功能已完成。

### W7 WebDAV 未来边界

- **结论**：WebDAV 使用独立协议命名空间（建议 `/dav/spaces/{spaceId}/...`、`/dav/files/{username}/...`）与独立认证（API Token/应用专用密码），不依赖 SPA 的 `/files/...` 路由；协议层按路径名解析到真实 `folder_id`/`file_id`，复用元数据、权限、配额、上传/下载与审计服务。
- **理由**：SPA 路由稳定 ID 与 WebDAV 路径协议互不约束；稳定内部 ID 有利于目录重命名/移动与未来协议适配，浏览器端无需为 WebDAV 做路径解析。

### W8 预览首期实现收敛

- **结论**：阶段 7 首期聚焦静态图片（JPEG/PNG/WebP/GIF）与单对象存储：独立 `cloudfile-preview` Worker 使用纯 Rust `image` 库（带大小/像素/分辨率限制、EXIF 方向处理与重编码剥离元数据），WebP lossless 优先/JPEG 回退；API 提供状态与内容端点并在上传/删除时联动任务。pack 后端、热缓存、视频首帧与 PDF 后续按指标引入 `ffmpeg`/`poppler`/`libvips`。
- **理由**：纯 Rust 图像库可在现有容器与依赖条件下完成首期目标，无需额外系统媒体包；独立 Worker 隔离解码进程，后续可替换或扩展媒体后端而不影响 API。

---

## v0.7 变更流与增量同步决策（S1-S6）

这些决策以阶段 0-7 首期交付为基线，定义所有客户端（Web/桌面/移动/CLI/未来 WebDAV）共用的增量同步基础设施。完整协议、数据模型、API、失败场景与阶段 10 实施拆分见 [sync-protocol.md](sync-protocol.md)。

### S1 持久化变更日志与事务一致性

- **结论**：新增 `space_sync_state` 与 `sync_change`。所有文件/文件夹写操作（创建、上传提交、重命名、移动、删除及未来恢复/复制/版本）必须在同一数据库事务中调用统一 `append_space_change`：通过 `space_sync_state` 行锁分配空间单调 `seq`、插入 `upsert`/`delete` 墓碑与紧凑 payload、执行事务性 `pg_notify`。事务回滚不产生事件/通知。
- **理由**：持久化日志是同步真相，通知丢失可补拉；同事务保证不漏记、不记录幽灵事件；行锁分配序号保证同空间提交顺序与 seq 顺序一致，避免并发提交导致游标漏事件。payload 不存文件字节/预览，控制日志体积。

### S2 游标与快照+增量协议

- **结论**：游标对外不透明 `v1:<generation>:<seq>`，每空间独立；客户端先取一致快照（首期可 REPEATABLE READ 读取业务表与当前 seq；大规模用 `sync_snapshot_entry` 物化），再通过 `GET /spaces/{space_id}/changes?cursor=&limit=` 按 `(space_id, seq)` 无 offset 分页拉取。游标非法 400，权限失败 403/404，换代/过期/`seq < pruned_through_seq` 返回 `410 sync_reset_required`，客户端清空本地空间缓存并重新 snapshot。
- **理由**：不透明游标允许未来升级格式；快照+增量让新设备快速初始化；禁止 offset 避免深分页性能退化；显式 410 比重置游标安全，避免本地缓存与 cursor 错位。

### S3 通知只作唤醒：LISTEN/NOTIFY + SSE

- **结论**：PostgreSQL `pg_notify`（事务提交后投递）广播到各 API 实例的 `LISTEN cloudfile_sync`，再通过 SSE `GET /api/v1/sync/events` 向经认证的客户端推送 `{spaceId, seq}` 或 `access_changed` 提示；不发送节点元数据/文件名/内容。支持心跳、断线重连、连接/队列限制与慢客户端断开；客户端重连/进入前台/定时轮询按 cursor 补拉兜底。首版优先 SSE，不引入 WebSocket。
- **理由**：通知是可丢失、可重复的优化层，拉取才是正确性保证；SSE 基于 HTTP、代理友好、浏览器原生重连；多实例通过 PostgreSQL NOTIFY 天然广播，无需额外消息中间件。

### S4 Checkpoint / Compaction 分代快照

- **结论**：后台任务 `sync.compact_space` 在日志行数/最老时间超阈值时锁定空间状态，将当前状态折叠为新 generation 快照并推进 `base_seq`，原子切换 `generation/base_seq`，随后清理旧代日志/快照并推进 `pruned_through_seq`。首版旧 generation 游标统一返回 `410` 重新 snapshot，不长期维护双代；`sync.prune_changes` 按保留窗口清理旧日志。
- **理由**：将“主视图 + 增量日志”定期合并进新快照可控制日志规模、保持增量查询延迟并简化客户端状态；旧游标显式 410 保证正确性。多代并存/宽限窗口复杂度高，待指标证明需要后再引入。

### S5 高性能与容量治理

- **结论**：保留窗口可配置（默认 30 天）；compaction 阈值可配置；payload 紧凑且排除文件字节/预览/配额/审计；拉取批量上限与索引范围扫描；后续按指标启用同节点变更折叠（允许 seq 不连续）、按空间/时间分区与 `DROP PARTITION` 清理、快照分页缓存/物化、客户端 debounce 拉取与通知合并、慢客户端背压与连接限制；监控日志量、最老时间、compaction 耗时、410 次数、SSE 连接/延迟与 pull 耗时。
- **理由**：不同规模下瓶颈不同，先保证协议正确与简单保留策略，再以真实指标驱动复杂优化，避免过度设计。

### S6 统一客户端同步状态机

- **结论**：所有客户端遵循同一状态机：`/spaces` → 未初始化空间 snapshot + cursor → 建立 SSE → 通知/重连/前台/轮询触发按 cursor 拉取 → 本地事务应用 upsert/delete 并推进 cursor → 410 清空空间缓存并重新 snapshot；权限变化刷新 `/spaces` 并清理无权空间。客户端 `seq <= cursor` 幂等跳过；重命名/移动不重新下载内容，仅新增/内容变化按需下载。Web 可只消费通知做 TanStack Query 缓存失效；桌面/移动端复用同一协议与本地存储。
- **理由**：统一协议避免各端重复实现与语义漂移；本地事务保证“变更+cursor”原子；JSON 元数据增量同步 + 内容按需下载实现高性能同步，而不是每次全量扫描或重传文件。


---

## v0.8 共享、版本、WebDAV 与异步架构决策（详细说明）

### 共享与公开下载（SH1-SH7）

- **SH1-SH3**：内部共享与公开分享使用不同授权与访问路径；内部共享复用空间成员/节点 grant，授权根作为面包屑/访问边界，`/shares` 汇总 received/outgoing/public，浏览仍走 `/files/space/{spaceId}[/folder/{folderId}]`。这样避免同一内容多套 canonical URL，并防止被授权者看到无权祖先目录。
- **SH4-SH6**：公开分享默认 `/s/{token}` Web 只读页；CLI/aria2 使用 `/s/{token}/download`（文件字节；文件夹默认流式 ZIP，支持 tar.gz；`entry` 稳定 ID 或 `path` 相对路径选择内部条目，互斥防越界），同时兼容 `?download=1` 由边缘 302 到下载路径以便在旧链接追加参数。`/s/*/download` 不落 SPA；公开访问无 Cookie 身份、统一 404、no-store/no-referrer/noindex、独立下载限流与归档上限、审计。
- **SH7**：7.1 公开分享增强包括密码保护、次数限制、固定版本、访问统计/管理页、可选水印/二维码；默认只读与默认跟随最新版本；固定版本与版本清理的交互需在实现时明确。

### 文件版本（RV1-RV5）

- `file_version` 保存包括当前版本在内的全部版本；`file` 保留当前 `blob_id`/版本定位以兼容现有读路径；版本号文件内递增；恢复旧版本生成新版本，保持线性历史可再次恢复/审计。
- 配额采用**所有保留版本按逻辑大小计入**（首期），删除历史版本/永久删除释放配额并清理无引用 blob/预览；对账覆盖版本+回收站保留文件；后续去重（BLAKE3）时再评估唯一 blob 计费。
- 全局默认启用、保留最近 10 个版本/90 天，超量或超期由 `version.cleanup` 分批清理；支持后续空间级策略覆盖、固定/标签；Web 在详情抽屉提供版本历史时间线（上传新版本入口、下载/预览旧图/恢复确认/删除历史），主列表仅小徽标。
- 上传新版本复用上传会话（`targetFileId`），覆盖现有文件时在完成事务原子切换/结算/同步/预览/审计；失败不破坏当前版本；分享默认当前版本。

### WebDAV 网关（GW1-GW5）

- **只做 WebDAV 网关**，不实现通用 S3/SFTP/FTP/SMB/NFS 网关（避免语义不匹配/绕过配额/权限/回收站/版本/同步与维护多套真相；如确有需求另行评估）。
- 独立 `cloudfile-dav` Rust 服务复用 `cloudfile` 领域库与 DB/存储/任务，反代 `/dav/`；路径 `/dav/spaces/{spaceId}/...`、`/dav/me/...`；使用独立 API Token/应用专用密码认证（Basic/Bearer，TLS），禁止浏览器 Cookie。
- 协议覆盖 OPTIONS/PROPFIND/PROPPATCH/GET/HEAD/Range/PUT/MKCOL/DELETE/MOVE/COPY/LOCK/UNLOCK；DELETE 进回收站、PUT 覆盖按版本策略；排他锁持久化 `dav_lock`；配额 507/冲突 409/无权 404/限流 429/503；流式大文件不整读内存。
- Web `/settings/webdav` 根据实际 capabilities 显示启用状态与真实端点，提供 Token 快捷创建/管理、Windows/macOS/rclone/Cyberduck/Office/curl 配置示例、可选真实连接检查与安全提示；未启用不显示假成功。

### 异步复制/回收站/高性能清理（AJ1-AJ5）

- 文件夹复制统一异步 job（`POST /folders/{id}/copy` → 202 + copyJobId；`copy_job` 状态/进度；独立 `copy` 队列 Worker 分批执行）：临时/隐藏目标根完成后原子改名；失败/取消清理已创建节点/新 blob/配额；启动前统计上限并预占目标配额（配额台账/对账扩展）；优先 S3 CopyObject，回退流式；冲突默认 fail 409（后续可 rename）、同租户权限控制。
- 回收站新增清空与批量 purge/restore（202 + batch/job 状态/逐项结果；权限按条目空间 editor+；恢复逐项报告冲突/父目录缺失）；过期 sweep 只查询到期根并按批入队，不在 sweep 事务内大量删除。
- 清理架构：任务/子树拆批（节点/字节/时间预算）、短事务、不在事务/行锁内做对象存储 I/O；S3 批量 `delete_objects`（≤1000 key，NotFound 幂等）与 `copy_object`；引用查询/批量 SQL；队列隔离与 Worker 并发/租约/优雅停机；归档/清理已完成/取消旧任务、保留死信；补齐指标与日志；按指标再评估分区/外部队列。

### 路线与标准（R1-R3）

- 按用户确认：优先实现/完善 7.1-7.6（公开分享增强、内部共享完善、文件请求/投递链接、搜索、WebDAV+CLI、活动/Webhook 通知），与 1-6 已确认事项合并排期；E2E 暂不纳入。
- 新增 [设计与工程标准](design-standards.md) 统一约束后续设计/实现/评审/文档；专项详细设计见 [共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md)。

---

## v0.9 实现收敛与接口契约加固决策（C1-C7）

- **C1 队列隔离与异步语义**：长耗时/外部网络任务不得阻塞主 API；`copy`（worker-copy）、`scan`（worker-scan）、`preview`（preview-worker）、`cleanup`（主 worker）按队列隔离。文件夹复制、回收站批量等创建接口统一返回 202，状态通过查询端点或 SSE 提示获取；失败/取消在批次边界清理 staging、对象与配额，不留下可见半成品。
- **C2 删除引用完整性**：永久删除文件夹前必须终止并解绑引用该文件夹/子树的活跃 `upload_session`（释放预留配额并入队清理对象），解决 `upload_session_parent_same_space` `ON DELETE RESTRICT` 导致的 500；批量清理先短事务删元数据，再在事务外按 ≤1000 key 调用 S3 `DeleteObjects`，失败键回流 `file.cleanup`。
- **C3 接口契约单一来源**：OpenAPI 由 Rust DTO/utoipa 生成并提交，Web 类型只由契约生成；跨模块统一约定（认证/scope、错误码、分页、202 job/batch、能力 Token 404、SSE、Webhook 签名）记录在 `docs/api-contract.md`，端点目录与 [设计与工程标准](design-standards.md) 保持一致。
- **C4 文档与 Wiki 入口**：根目录与 `docs/` 不保留 `README.md`（避免 GitHub 自动展示旧内容）；项目说明位于 `docs/PROJECT.md`、文档索引位于 `docs/INDEX.md`、Wiki 导航位于 `docs/wiki/Home.md`。所有规划/实现状态必须显式标注，Wiki 与主文档同步更新。
- **C5 Web 体验与可访问性**：位置栏融合面包屑与路径输入（后端 `folders/resolve` 解析，不在前端复制路径算法）；长文件名在列表/网格/搜索省略、详情最多多行不溢出；搜索按类型图标/类型列并支持进入/详情直达；登录页仅保留居中登录卡片与紧凑服务状态；移动端侧边栏使用 `100dvh`、安全区 padding 与独立滚动，保证 Android Chrome 地址栏变化时底部退出登录可见。
- **C6 下一大进程（M11，7.1/7.2 首期）**：在进入媒体预览/全文搜索前，先完成共享安全与授权管理增强——公开分享密码保护（Argon2 哈希 + 短时访问会话，Cookie 或 `X-Share-Access`）、访问/下载次数限制、固定文件版本（活跃分享固定时禁止删除/清理）、访问统计、递归 manifest/aria2；内部共享目录查找、节点授权写入 UI、团队空间成员列表/管理 UI。水印/二维码与预览扩展保持后续项，不虚假上线。
- **C7 安全与审计边界**：分享密码/访问会话/令牌不落明文日志；能力 Token 的无效/过期/撤销/次数耗尽统一 404；公开响应禁止索引/缓存；新增公开/授权接口必须带限流、权限、审计与回归测试；敏感管理动作仍要求浏览器会话且写 `audit_log`。

---

## v0.10 方向 1 基础批次决策（KD1-KD14，2026-12-30 确认）

规划详情、公共 API/边界、状态格式与 13 个 PR 拆分见 [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)。本节记录关键取舍：

- **KD1 基线**：以 `v0.9.0` + 文档回填（`main` `31539c3`）为起点；当前 Web 视觉回归为 13 张；迁移 `0001`–`0027` 保持不可变。
- **KD2 内核划分**：`cloudfile-sdk`、`cloudfile-transfer`、`cloudfile-store`、`cloudfile-sync` 为四个独立 crate，`cloudfile-client` 只做 re-export 与高层服务。依赖方向：`client → sync/transfer/sdk/store`、`sync → sdk/transfer/store`、`transfer → sdk/store`；内核 normal dependencies 禁止服务端 crate、CLI UI 依赖与 `axum`/`sqlx`/`rusqlite`。这样 CLI/未来桌面/移动共享唯一业务逻辑来源，同时保持边界可被 CI 检查。
- **KD3 域服务边界**：所有域业务编排进入内核服务——除 auth/spaces/nodes/上传下载/版本/回收站/搜索/活动/同步外，share（内部授权/公开链接/公开访问辅助）、file-requests、directory/members、quota/system、admin 与 webhook 均由内核服务调用公开 REST API 提供；CLI 不保留第二套网络/业务逻辑。CLI 保留 clap 参数/help、输出/颜色、交互 shell、退出码/错误渲染、配置路径/0600 存储、doctor 展示层。
- **KD4 DTO 与契约**：核心域（认证/设备流、spaces、nodes、上传会话、版本、sync、配额、搜索、活动）手写强类型 serde 模型；外围域（admin、公开分享、file-requests、webhook、directory/members）由服务层内部通用 JSON 封装；未知字段忽略保持前向兼容。契约测试校验核心 DTO 对应 OpenAPI path/必要字段/枚举。OpenAPI 生成器（如 progenitor）只做评估写入决策，不引入；发现服务端契约缺口按 KD12 处理。
  - **K2c 生成器评估结论（2026-12-30）**：评估 `progenitor`/`openapi-typescript` 类生成方案后，本批次不引入 Rust OpenAPI 生成器。原因是：当前核心域模型数量有限，手写 DTO 可精确匹配现有错误处理与凭据流程；生成代码会引入额外的构建期/运行期依赖并对 `openapi.json` 的覆盖范围提出更高要求，且与本批次“低内存本地开发、CI 增量可控、外围域继续通用 JSON”的目标不符。保留 `openapi/openapi.json` 作为唯一契约真相，通过 `cloudfile-sdk` 契约测试校验核心 DTO 路径/必要字段/枚举存在性；后续若核心域模型显著扩大再单独评审生成器。
- **KD5 同步状态 v2（破坏性）**：CLI 放弃旧 `.cloudfile-sync.json` `version: 1` 兼容，改为新的干净 `version: 2` 格式（同一路径）；移除 `nodeType` 别名、`localFiles` 绑定 `nodeId`、严格校验版本；旧 v1 文件不自动迁移，报错并提示 `sync pull --reset`（新增可选 flag）或删除后重新同步。理由：旧格式绑定大量兼容代码且不适合后续客户端状态模型；继续保留会拖慢内核状态抽象。原子写/缺失文件行为/未知字段忽略保持健壮性。
- **KD6 SQLite 与内容缓存只预留**：本批次 `cloudfile-store` 只定义 `StateStore`/`ContentCache`/`LocalFs`/`Clock` trait、数据类型、SQLite 目标 DDL 文档与自检接口；**不引入 `sqlx`/`rusqlite`、不实现 SQLite 迁移/CRUD、不实现内容缓存读写/LRU**；CLI 默认只使用 JSON v2 状态后端。后续 Windows/Android 批次按功能/依赖评估再实现，避免本批次膨胀与平台交叉编译风险。
- **KD7 新依赖**：允许引入 `tokio-util` 的 `CancellationToken`；SQLite 驱动与缓存依赖本批次不引入；尽量使用原生 async trait 或手写返回 future 的 trait，不引入 `async-trait`；所有新增依赖必须通过 `cargo deny`，并在 PR 列明体积/许可证影响。保持现有 `hyper` + `hyper-rustls` + native roots HTTP/1 行为。
- **KD8 重试/退避**：内核提供可配置 `RetryPolicy`；CLI 普通 REST 默认保持现状（现有幂等重试/退避，POST 不自动重试），不改变普通命令失败语义/退出码；SSE 重连使用独立指数退避（1s→30s + 抖动）。
- **KD9 `sync watch` SSE**：不新增 watch CLI 参数；启动建立 SSE `/api/v1/sync/events`（认证），收到 `change`/`access_changed`/`resync` 触发 debounce pull（内部固定 250ms）并保留固定周期轮询兜底；SSE 404/断开/网络失败自动降级纯轮询并在 stderr 告警一次，不让命令失败；`--once` 不建立 SSE；成功 pull 计入现有 `cycles`；输出 JSON `cycles/stopped/lastSummary` 与日志写 stderr 保持；Ctrl-C 取消优雅退出。
- **KD10 CLI 兼容边界**：允许有明确收益的破坏性调整（包括命令/输出），不为了改而改；无明确收益时默认保留现有命令语法/help/默认/`--detail`/`--json`/退出码/配置/profile/Token 优先级/0600/自动发现/shell/传输语义。每项破坏性变更在 PR 与兼容性对照记录中列出理由、旧/新差异；K5 建立新 golden 基线，动态字段归一化比较。
- **KD11 Web `PlatformProvider`**：`web/src/platform/` 提供 `PlatformProvider`（transport/auth/capabilities/files/media/environment）；全局 runtime `configurePlatform()`/`getPlatform()` + React `PlatformProvider`/`usePlatform()`/`useCapabilities()`；App 安装 browser provider，测试注入 fake 并在 `afterEach` 恢复。最小 capabilities：`localFileAccess`、`offline`、`nativeSave`、`nativeDragDrop`、`streamingMedia`、`backgroundSync`、`notifications`、`serviceWorker`、`runtime: "web"|"tauri"`；浏览器全 Web 能力、不隐藏入口。本批次收口 `api/client.ts`/`api/http.ts` transport、`auth.ts` 会话/登录/登出/OIDC/设备授权、origin/base URL、PWA/SW 注册开关、媒体/API URL、外部打开/下载、capability 查询；`upload-core` XHR/fetch、文件选择/拖拽/`webkitGetAsEntry`、Canvas/头像裁剪、`URL.createObjectURL`、剪贴板、拖拽、localStorage 偏好、主题 `matchMedia`、零散 window/navigator 登记后续。transport 支持 `RequestInit`（含 `AbortSignal`）；流式上传/progress、Range 本地媒体端点、IPC transport 仅记录扩展点清单，不塞空方法；不新增 Web 运行时依赖/Tauri 依赖，不改 `schema.d.ts`/`openapi.json`（KD12 除外），13 张视觉基线不更新。
- **KD12 服务端/API/迁移**：默认零服务端 API/迁移变更；只有在有明确收益时才改，可破坏但必须在对应 PR 单列并同步所有消费者/文档/测试/OpenAPI/TS schema；不为改而改。已发布迁移 `0001`–`0027` 不可修改；新 schema 变更新增迁移、更新 `scripts/released-migrations.sha256` 并保持从 `v0.9.0` 升级可执行。继续不新增内容/OCR 全文检索、标签/收藏/评论不进 `sync_change`、M21–M23 冻结。
- **KD13 模块分层**：`cloudfile-sdk` 管 API/认证/错误/重试/取消/配置模型/SSE/核心 DTO/路径服务；`cloudfile-transfer` 管传输；`cloudfile-store` 管状态 trait + JSON v2 + 预留 DDL/缓存 trait/LocalFs/Clock/自检；`cloudfile-sync` 管同步状态机/watch/事件/预留选择性同步与离线队列接口；`cloudfile-client` 管聚合与所有域高层服务。
- **KD14 13 PR 与发布**：K0 规划、K1 骨架、K2a/K2b/K2c sdk、K3a/K3b transfer+CLI、K4a/K4b store/sync+CLI、K5 CLI 收口+golden、K6a/K6b Web platform、K7 文档/验收/`v0.10.0`（已按 13 PR 分批实施，验收见 [v0.10 验收](v0.10-acceptance.md)）；每 PR 独立分支/PR/merge commit，全量 CI 绿灯后合并，中间不打 tag。K7 合并后按既有流程打 `v0.10.0` tag、验证 Release workflow、更新本地容器镜像与文档证据回填。

---

## v0.12 大 A+B（全格式预览与 Web 能力闭环）规划决策（AB-D1–AB-D8，2027-01-02 确认）

规划详情、接口规格、前端组件与 PR 拆分见 [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md)。本节记录关键取舍：

- **AB-D1 基线与零迁移约束**：以 `v0.11.4`（`main` `831e2ba`）为起点，保持迁移 `0001`–`0028` 不可变且本轮 **零新增数据库迁移**；不修改 CLI 行为与客户端内核协议；M21–M23 继续冻结、M17 保持取消。
- **AB-D2 只做 A1，A2 后端缩略图延后**：本轮交付前端在线流式播放音视频 + PDF/文本/Markdown/代码安全预览（A1）；**不向主 `cloudfile` 生产镜像引入 `ffmpeg`/`poppler`**（A2），避免镜像体积剧增与 Trivy HIGH/CRITICAL CVE 频繁阻断。A2 后续如需落地应独立评估可选媒体 Worker 镜像。
- **AB-D3 安全白名单 `?disposition=inline` 与 XSS 隔离**：下载与公开分享内容端点默认维持 `attachment` 向后兼容；仅白名单 MIME（PDF、音视频、安全图片、`text/plain`）允许 `inline`，并强制下发 `X-Content-Type-Options: nosniff`（对 `application/pdf` 与 `text/plain` 附加 `Content-Security-Policy: sandbox`）。`text/html`、`image/svg+xml`、`application/javascript` 等永远强制 `attachment`；前端一律按源码文本预览，禁用 `dangerouslySetInnerHTML`，Markdown 渲染禁用原始 HTML；文本/代码预览上限 1 MiB（`Range: bytes=0-1048575`）。
- **AB-D4 公开分享 Range 206 与下载计数保护**：公开分享单文件内容端点补齐单字节 `Range`（`206 Partial Content` + `Accept-Ranges: bytes`）以支持音视频拖拽进度；仅在无 `Range` 头或 `range.start == 0` 时累加公开分享下载次数，防止中段播放请求耗尽次数限制。
- **AB-D5 只读审计查询与导出职责分离**：新增 `GET /api/v1/admin/audit`（平台管理员、分页/筛选、**不写入 `audit.exported`**），专供管理后台检索翻页；原 `GET /api/v1/admin/audit/export` 继续专职 JSON/CSV 导出并记录 `audit.exported`，避免页面翻页污染审计日志。
- **AB-D6 前端轻量依赖策略**：二维码弹窗直接复用已安装的 `qrcode.react`（零新依赖）；大目录虚拟滚动仅引入轻量的 `@tanstack/react-virtual`（低内存 VPS 通过 `.github/workflows/update-web-lockfile.yml` 同步 lockfile）；不引入 Monaco/CodeMirror 等重型编辑器或 Tauri 依赖。
- **AB-D7 虚拟滚动阈值与 IndexedDB 三级降级**：`FilesPage` 仅在目录条目数 `>100` 时启用虚拟滚动，`<=100` 保持原渲染路径以保证 14 张现有视觉基线零漂移；`upload-core` 引入 `IndexedDbUploadSessionStore`（24h 过期自动清理 + 兼容旧 `localStorage`），并保留 `IndexedDB` → `LocalStorage` → `Memory` 自动降级。
- **AB-D8 文档先行与小步 PR 节奏**：先合并 AB-0 文档先行 PR（规划、决策、API 契约、架构、UI 规范、部署漂移修正、STATUS/PROGRESS/INDEX/PROJECT/Wiki），再按 AB-1（后端 API）→ AB-2（全格式预览）→ AB-3（文件请求中心与二维码）→ AB-4（Admin Webhooks/Audit）→ AB-5（虚拟滚动与 IndexedDB 续传）→ AB-6（`v0.12.0` 发布验收与回填）分批推进，每个 PR 全部 6 个 CI job 绿灯后保留 merge commit 合并。

---

## v0.5.0 决策（文档冻结基线，2026-12-28 修订）

- **V5-1 部署边界**：只维护 Compose 组，不做 Helm/K8s；`v0.4.0` 为当前唯一生产支持版本。
- **V5-2 可观测性（已取消）**：放弃 M17 可观测性 A 的全部内容，不实施 OTel/OTLP、Grafana Dashboard、Prometheus 告警规则模板或其他复杂观测性。保留既有 `/healthz`、`/readyz`、`/metrics`、请求 ID 与结构化日志作为最低运维基线。
- **V5-3 Redis 依赖**：Redis 是可选增强依赖；单实例可不启用；显式多实例模式必须配置且能连接 Redis 才允许启动；运行时 Redis 异常时共享限流回退进程内限流并告警，不阻断主服务。
- **V5-4 Redis 范围（2026-12-28 收敛）**：Redis 在 v0.5.0 只用于共享限流，不用于 SSE、会话、权限或元数据缓存。Redis SSE Pub/Sub 移出 v0.5.0，后续单独评审；跨实例 SSE 继续使用已验证的 PostgreSQL `LISTEN/NOTIFY`。预留的 SSE Pub/Sub 指标随范围收敛清理，不再计为 M18 交付内容。
- **V5-5 边缘限速**：按 API、认证、下载/分享、WebDAV 分类限速；默认关闭；API 与边缘统一 429 JSON 并保留准确 `Retry-After`；不改写上游 429；上传与直传 S3 限速不做。
- **V5-6 发布冒烟**：发布 tag 后自动拉起单实例 HTTP/HTTPS 栈验证 `/readyz`、基础流程与安全头；CI 还必须能用当前源码 overlay 启动真实栈，不能只做 `compose config`。
- **V5-7 TOTP**：可选启用；secret 加密存储；恢复码只存哈希；挑战与验证码消费必须原子且一次性；失败限流；平台管理员可在本租户重置并写审计；唯一管理员丢失凭据走服务器侧 break-glass CLI；缺少 Web 流程与测试前不得启用。
- **V5-8 OIDC RBAC**：角色精确映射、claim 可配置、DB 存储、登录同步覆盖本地手工授予、自动平台管理员需显式配置并审计；**冻结，未进入当前实现排期**。
- **V5-9 组织**：新增组织实体、多组织切换与组织管理员；**冻结，需单独身份模型评审**。
- **V5-10 Passkey**：在 TOTP 完整验收并稳定后实施；**当前冻结**。
- **V5-11 供应链**：`cargo deny` 与镜像扫描优先进入 CI，SBOM/cosign 后置；已在 F0/v0.5.9 完成：CI `Supply chain gates` 执行 `cargo deny check`，`Current-source Compose + overlays` 扫描当前源码 `cloudfile`/`cloudfile-web` 镜像，策略见 [供应链门禁](supply-chain.md)。
- **V5-12 单项解冻与文档优先**：按里程碑单项解冻；M18 Redis 共享限流、M19 边缘限速与 Compose 启动基线、M20 TOTP 均已完成并通过验收并随 `v0.5.2` 发布（记录见 [PROGRESS.md](../PROGRESS.md)）；M21-M23 继续冻结。文档、API 契约、部署与实际代码必须先对齐；未验收的部分实现不得默认启用、不得进入发布说明。

当前状态只在 [STATUS.md](STATUS.md) 维护；完整设计与验收见 [v0.5.0 规划](v0.5.0-planning.md)。

---

## 参考链接汇总

- OpenCloud 身份与认证：
  - <https://docs.opencloud.eu/docs/next/admin/configuration/authentication-and-user-management/>
  - <https://docs.opencloud.eu/docs/next/admin/configuration/authentication-and-user-management/external-idp/>
- Nextcloud OIDC：
  - <https://docs.nextcloud.com/server/stable/admin_manual/configuration_user/user_auth_oidc.html>
  - <https://github.com/nextcloud/user_oidc/blob/main/README.md>
- S3 分片与校验：
  - <https://docs.aws.amazon.com/AmazonS3/latest/userguide/mpuoverview.html>
  - <https://docs.aws.amazon.com/AmazonS3/latest/userguide/qfacts.html>
  - <https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity.html>
- RustFS：
  - <https://docs.rustfs.com/en/administration/protocols/s3>
  - <https://docs.rustfs.com/en/developer/integration/others/tusd>
- tus 与 BLAKE3：
  - <https://tus.io/>
  - <https://github.com/BLAKE3-team/BLAKE3>
- 标识、密码哈希与 API Token：
  - [RFC 9562：UUID v7](https://www.rfc-editor.org/rfc/rfc9562)
  - [RFC 9106：Argon2](https://www.rfc-editor.org/rfc/rfc9106)
  - [GitHub：Managing personal access tokens](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens)
  - [GitLab：Personal access tokens](https://docs.gitlab.com/user/profile/personal_access_tokens/)
- 小对象与缩略图：
  - <https://www.min.io/blog/challenge-big-data-small-files>
  - <https://github.com/nextcloud/server/issues/63513>
- 技术选型参考：
  - [Axum](https://github.com/tokio-rs/axum)
  - [Tokio](https://tokio.rs/)
  - [SQLx](https://github.com/launchbadge/sqlx)
  - [utoipa](https://github.com/juhaku/utoipa)
  - [aws-sdk-rust / aws-sdk-s3](https://github.com/awslabs/aws-sdk-rust)
  - [River](https://github.com/riverqueue/river)
  - [apalis-postgres](https://crates.io/crates/apalis-postgres)
  - [Tauri 2](https://v2.tauri.app/)
  - [React](https://react.dev/)
  - [TanStack Query](https://tanstack.com/query)
