# cloudfile 架构设计与工程标准指导（v0.9）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 当前有效设计与工程标准 |
| 日期 | 2026-12-26 |
| 架构版本 | v0.9 |
| 适用范围 | API/领域模块、Worker、协议网关、Web 前端、数据库、部署运维、文档与评审 |
| 相关文档 | [架构设计 v0.9](architecture.md)、[决策记录 v0.9](decisions.md)、[API 契约与接口规范](api-contract.md)、[项目详细规划](project-planning.md)、[共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md)、[Web 指南](web-ui-guide.md) |
| 说明 | 本标准是后续功能设计、代码评审与验收的统一基线；与具体接口字段/表结构冲突时，以提交的 OpenAPI、迁移和已确认决策记录为准，并同步修正文档 |

## 1. 总体架构标准

### 1.1 架构原则

1. **API 优先、契约驱动**：任何客户端能力（Web/CLI/桌面端/WebDAV/公开分享）都必须落到公开 API 与领域逻辑；禁止 UI/网关绕过元数据直接改对象存储。
2. **PostgreSQL 是元数据/权限/任务/配额真相源**：对象存储只保存不可变字节；缓存、内存索引、pack、日志都不是真相源。
3. **逻辑文件与物理 blob 分离**：`file` 指向当前 `blob`；版本/复制/去重通过引用关系管理；对象 key 不可变且由 blob ID 派生（`blobs/{blob_id}`）。
4. **模块化单体 + 隔离 Worker + 独立协议网关**：
   - `cloudfile`（API/领域库/迁移/任务 Worker）；
   - `cloudfile-preview`（隔离预览 Worker，禁止在 API 进程内解码不可信媒体）；
   - `cloudfile-dav`（独立 WebDAV 网关服务，复用 `cloudfile` 领域库，不复用浏览器 Cookie）；
   - 队列隔离：`cleanup`（主 worker）、`preview`（preview-worker）、`copy`（worker-copy）、`scan`（worker-scan），按任务性质路由，避免慢任务饿死主链路；
   - 未来协议网关按同一模式独立进程/容器，不把复杂协议塞入主 API。
5. **同步事件写路径同事务**：业务状态变更与 `sync_change`/`pg_notify` 必须在同一数据库事务中完成；异步任务在业务事务中通过 idempotency key 入队。
6. **删除与恢复语义统一**：HTTP 删除进入回收站（保留配额与对象直到永久删除/过期清理）；审计、同步、配额、预览清理缺一不可。
7. **缓存仅加速**：预览 LRU、HTTP 缓存、对象存储 CDN 均不得作为唯一数据来源；必须可失效/可绕过。
8. **不可信输入隔离**：上传内容、图片/媒体/Office/PDF 解码、公开分享下载、WebDAV 请求均视为不可信输入，必须限制大小/数量/超时/内存/并发并隔离在合适进程。
9. **向后兼容优先**：数据库迁移 expand/contract；API 新增字段可选、删除/重命名需版本化评估；OpenAPI 契约提交并可检查漂移。
10. **不造假**：未实现/未启用的能力在 UI/文档中明确标注；禁止占位假数据、假按钮或虚假指标。

### 1.2 分层与依赖方向

```text
http/、协议网关协议层（WebDAV 等）
        │  只负责协议解析、认证提取、DTO 映射、错误码映射
        ▼
领域模块（metadata/upload/download/preview/sync/trash/share/copy/version/quota/spaces/identity/...）
        │  唯一允许进行事务、权限、审计、同步、配额、任务入队的层
        ▼
存储适配（cloudfile-storage / S3Storage）与 PostgreSQL
```

- 协议层（HTTP、WebDAV、未来的其他网关）不得包含业务规则副本；必须调用领域函数。
- 领域模块之间允许组合，但避免循环依赖；共享 helper（blob 引用/配额/清理）抽取到对应领域模块。
- 前端只通过 `web/src/api/` 封装访问 API；组件不得拼接 URL 或手写未生成类型。

### 1.3 服务/进程边界标准

| 组件 | 必须 | 禁止 |
| --- | --- | --- |
| API | 短请求、认证/权限/审计、SSE、指标；启动迁移 | 在请求线程内进行长时间批量清理/递归大复制/媒体解码 |
| 生命周期 Worker | 任务租约消费、重试/死信、sweep 发现与分批入队、配额/同步/回收站/版本清理 | 长事务持有行锁跨网络 I/O；在 sweep 中同步删除海量数据 |
| 预览 Worker | 隔离解码/缩放/转换、pack 封口/GC、输入限制、非 root/资源限制 | 处理用户会话/权限决策；把对象存储当真相源 |
| WebDAV 网关 | 协议方法、WebDAV 锁、流式转发、Token 认证、独立限流；调用领域库 | 复用浏览器 Cookie；绕过领域权限/配额/同步/审计；直接暴露对象存储 |
| Web 静态服务 | SPA fallback、`/api` 反代、安全头、缓存、gzip、关闭流式缓冲 | 暴露 `/metrics` 到公网（默认 404）；把 `/dav/*` 回退到 SPA（代理到 DAV 服务或 404） |

## 2. URL 与路由标准

### 2.1 页面路由（Web SPA）

| 路由 | 约定 |
| --- | --- |
| `/login` | 匿名登录；`?next=` 安全回跳 |
| `/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}` | 唯一内容浏览 canonical 路径（内部共享也复用） |
| `/trash` | 回收站（登录用户） |
| `/shares` | 内部共享与公开链接管理总览；`?tab=received|outgoing|public` |
| `/s/{token}` | 公开只读分享页（匿名、独立页面、无应用壳）；`?download=1` 兼容重定向到下载接口 |
| `/s/{token}/download` | 公开下载/归档入口（由 Web 边缘代理到 API；支持 `path`/`entry`/`format`） |
| `/settings`、`/settings/webdav` | 个人设置；WebDAV 连接引导页（展示客户端配置说明与实际能力状态） |
| `/admin/overview`、`/admin/quota`、`/admin/emergency` 等 | 平台管理员后台；未实现模块不出现在导航/不渲染假数据 |
| `/home` | 保留给未来工作台/概览，不用于文件主界面 |
| `/dav/...` | 独立 WebDAV 协议命名空间，由 `cloudfile-dav` 处理；绝不回退 SPA |
| `/share`（单数）、`/public/share` | 不采用，避免与 `/shares`/公开 token 语义混淆 |

规则：
- 资源 canonical 路径使用稳定 ID（spaceId/folderId/fileId/versionId/token），不以名称作为主键；名称只用于展示/面包屑。
- 列表视图状态放查询参数（`view`、`sort`、`order`、`q`），不作为资源身份。
- 公开分享 token 只出现在 `/s/{token}` 能力路径；页面响应禁止搜索引擎索引，Referer 设为 no-referrer；日志脱敏。
- 路由约定变更必须同步更新 `docs/web-ui-guide.md`、`docs/architecture.md` 与 Web 路由实现/测试。

### 2.2 API 路径标准

```text
/api/v1/{resource}[/{id}][/{sub-resource}]
```

- 资源名用复数名词（`spaces`、`files`、`folders`、`shares`、`versions`、`trash`、`uploads`、`copy-jobs`）。
- 动作型端点仅在无法自然表达时使用，如 `POST /files/{file_id}/move`、`/copy`、`/versions/{version_id}/restore`、`/trash/{node_id}/restore`。
- 公开能力 API 使用独立前缀：`/api/v1/public/shares/{token}/...`；认证前/匿名接口必须显式声明并限流。
- 管理接口使用 `/api/v1/admin/...` 并统一平台管理员校验 + 审计。
- 规范路径不带尾随斜杠；使用 camelCase JSON 字段（Rust DTO `#[serde(rename_all = "camelCase")]`）。
- 新 API 必须写入 utoipa `#[utoipa::path]` 并注册到 `openapi.rs`；错误响应使用 `ErrorResponse`。

### 2.3 协议网关命名空间

| 协议 | 路径 | 认证 |
| --- | --- | --- |
| WebDAV | `/dav/spaces/{spaceId}/...`、`/dav/me/...` | API Token/应用专用密码（Basic 或 Bearer），禁止浏览器 Cookie |
| 未来其他网关 | 另行审批（当前只做 WebDAV；不做通用 S3 网关） | 独立 Token/凭据；不共享浏览器会话 |

## 3. API 与契约标准

1. **DTO/错误**
   - 输入校验失败返回 400 `invalid_request`（明确 message）；权限 403；资源不存在/隐藏越权 404；冲突/配额不足 409（配额错误码 `quota_exceeded`）；范围/状态错误 416；限流 429（`Retry-After`）；并发/服务不可用 503；过期/换代同步游标 410 `sync_reset_required`。
   - 不在错误中泄露跨租户资源存在性或内部堆栈/密钥/SQL 细节。
2. **认证与 scope**
   - Cookie 会话用于浏览器；API Token 用于 CLI/脚本/网关；管理敏感操作（API Token 管理/应急模式）仅浏览器会话。
   - 新写接口必须校验 scope（`spaces:read`/`spaces:write` 或新增专用 scope 并在文档说明）；公开分享/WebDAV 使用独立能力校验。
3. **幂等与并发**
   - 创建/变更接口对重试友好：任务型/批量型操作使用 idempotency key 或操作 job id；分页使用游标/offset 规则与上限，禁止无上限查询（`limit` 必须有默认值与最大值）。
   - 并发写通过行锁/唯一约束/事务保证：名称冲突由数据库唯一索引兜底；配额写入使用行锁或原子更新。
4. **分页标准**
   - 同步变更流继续禁止 offset，使用 opaque cursor；一般管理列表允许 `limit/offset` 但必须有上限与稳定排序；大目录/大清单优先游标分页。
5. **响应与请求体**
   - JSON 请求限制大小；流式内容（上传/下载/公开下载/WebDAV PUT/GET）不得整文件读入内存。
   - 内容响应设置正确 `Content-Type`、`Content-Length`（未知归档用 chunked）、`Content-Disposition`（UTF-8）、`X-Content-Type-Options: nosniff`、合适 `Cache-Control`/`ETag`。
6. **契约流程与统一约定**
   - 修改 Rust DTO/utoipa → 生成 `openapi/openapi.json` → `web/src/api/schema.d.ts` 生成更新 → 契约漂移检查；禁止手改 `schema.d.ts`。
   - API 变更需带数据库/单元/集成测试；跨模块新能力需文档/决策同步。统一细节见 [API 契约与接口规范](api-contract.md)：异步 job/batch 返回 202 + 持久化状态；能力 Token 无效/过期/撤销/次数耗尽统一 404；密码解锁错误用 401 `invalid_share_password`；列表必须有稳定排序与 limit 上限；SSE 只做唤醒提示。
   - 新增路由/DTO 必须注册到 `crates/cloudfile/src/openapi.rs` 并加入契约测试；公开/授权端点必须有审计、限流、权限与越界回归测试。

## 4. 数据库与迁移标准

1. 使用 SQLx 静态 SQL（0.9 不支持动态 `format!` SQL）；查询显式列出字段，不使用 `SELECT *` 进入长期代码。
2. 迁移文件 `crates/cloudfile/migrations/000N_*.sql` 只追加不修改历史；命名清晰；破坏性变更采用 expand/contract。
3. 多租户表必须包含 `tenant_id` 与同租户复合 FK/约束；查询必须带租户/空间/权限边界。
4. 外键/唯一约束/CHECK 表达关键不变量（如名称唯一部分索引、状态检查、配额非负、分享状态）；应用校验 + DB 约束双保险。
5. 索引原则：
   - 为高频查询/过滤/排序/租约扫描建立索引（如 `task(queue, priority, available_at, id) WHERE available`、回收站/分享/版本外键）；
   - 部分索引用于软删除活跃记录与未撤销/未过期记录；
   - 不建冗余/低选择性索引；大表索引变更评估锁表时间与生产迁移窗口。
6. 时间统一 `TIMESTAMPTZ`/UTC；ID 统一 UUIDv7；JSONB 仅用于灵活 payload/审计/事件，不替代关系字段。
7. 配额变更必须写 `quota_ledger`（reserve/settle/release 及后续扩展类型），并在 `space_quota` 更新 used/reserved；对账任务能修复漂移并写审计。
8. 状态机/生命周期只用明确允许的状态值；任务 payload 带版本/必要字段，兼容旧 payload。

## 5. 文件存储与引用完整性标准

1. 对象 key 不可变：`blobs/{blob_id}`、`previews/{blob_id}/{variant}.{ext}`、`previews/packs/{tenant_id}/{pack_id}.pack`；不使用用户文件名/路径作 key。
2. 删除/清理对象前必须检查所有引用（`file`、`file_version`、未来 copy/job/staging 临时引用），无引用才标记 blob `deleted` 并入队清理；对象不存在按幂等成功处理。
3. 复制/版本/去重/回滚等新写路径必须明确：是否新建 blob、引用计数/引用查询、配额扣减/释放、预览重新生成/清理、同步事件和审计。
4. 大对象操作不得在数据库事务内进行网络传输；采用“短事务预占/标记 → 网络流式处理 → 短事务确认/回滚”的编排，失败清理中间对象。
5. 所有上传提交/复制/恢复/版本切换必须在一个数据库事务中完成元数据、配额、同步和任务入队；对象上传完成后若事务失败要清理新对象或使孤儿可被对账发现。
6. 生产对象存储默认不暴露公网（模式 A 同源中转）；如启用受控直传模式 B，必须限制签名路径、TTL、CORS，禁止暴露 bucket 管理面。

## 6. 异步任务与 Worker 标准

1. 任务入队必须在业务事务中完成并设置唯一 `idempotency_key`；任务执行必须幂等（重复执行/重试安全）。
2. 队列职责隔离：`cleanup`、`preview`、以及后续 `copy`/`scan` 等队列使用独立 Worker 配置与并发限制，避免慢任务饿死关键任务。
3. **短任务原则**：单任务在秒~分钟级完成；大工作拆成批次/子任务（按节点数/字节数/时间预算），使用租约/心跳/重试；禁止在 sweep 中同步处理海量数据（只发现并入队）。
4. **短事务原则**：不在持有数据库事务/行锁期间进行对象存储/外部网络 I/O（先标记/预占、提交，再 I/O，再短事务落账）；批量 SQL 使用 `ANY($1)`/`UNNEST`/keyset 分页。
5. 失败语义：指数退避 + 抖动重试至 `max_attempts`，耗尽转死信并记录结构化 error 日志（带 `task_id/kind/attempts/error`）；死信需可在运维摘要与 `/metrics` 观测。
6. 可观测性：任务队列按 queue/status gauge、最老任务年龄、处理耗时、死信数、被拒绝/限流数、批量删除对象数等指标；Worker 日志带 task/reference 关联。
7. 任务表要归档/清理已完成的旧任务（保留窗口可配置），防止无限增长；保留死信直到处理。
8. 任务/Worker 变更必须评估优雅停机（租约释放/完成当前任务）、并发上限、数据库连接池与对象存储请求压力。

## 7. 安全、认证、审计标准

1. 密码/令牌：用户密码与分享密码均使用 Argon2id 哈希；API Token/分享 token 高熵随机、数据库仅存哈希；分享密码解锁会话 token 仅存哈希并短期有效（Cookie HttpOnly 或 `X-Share-Access`），随撤销/密码变更失效；响应/日志/URL 不泄露明文（分享链接创建响应仅一次性展示）。
2. 会话：HttpOnly + SameSite Cookie；生产 `Secure`；OIDC 在 API 后端 PKCE 换 token；不把 OIDC token 存浏览器存储。
3. 授权：所有领域接口统一权限 helper（空间角色/节点 grant/平台管理员/Token scope）；跨租户访问统一表现为 404 或 403；不向无权主体泄露元数据。
4. 公开/网关：公开分享与 WebDAV 独立限流/审计，不走浏览器 Cookie；公开页面设置 no-store/referrer/noindex 防泄漏；WebDAV 必须 HTTPS 下使用应用密码/Basic。
5. 审计：配额调整、回收站/永久删除、分享创建/撤销/访问、版本恢复/删除、复制/批量任务、应急模式、Token 生命周期等写 `audit_log`（actor/tenant/action/target/metadata/time）。
6. 媒体/文档转换、内容扫描、WebDAV 等不可信输入处理必须隔离与设限（输入大小/像素/页数/时长/并发/超时/内存/无外网/非 root）。
7. 请求上下文：保留 `x-request-id` 校验/生成与 tracing span；日志可按 request/task id 检索；生产 JSON 日志。
8. 密钥与配置：不提交真实密钥；`.env.example`/`deploy/compose/.env.example` 只保留占位/示例；生产不沿用开发默认密码/存储密钥。

## 8. Web 前端标准

1. **工程**：React + TS strict + Vite + pnpm + TanStack Router/Query + Radix + Tailwind（当前实际使用语义 CSS Token，不强制全部 Tailwind 类）+ lucide；`@cloudfile/upload-core` 为独立 workspace 包。
2. **状态**：服务端状态用 TanStack Query，query key 以资源为中心；mutation 成功后精确 invalidation（目录/路径/空间/回收站/分享等）；SSE 仅做缓存失效提示。
3. **路由/权限**：路由稳定 ID；未登录重定向 `/login?next=`；管理员路由双重守卫（前端 + API）；空间角色能力集中在 `features/files/permissions.ts` 等 helper，不在组件散落字符串比较。
4. **UI 反馈**：所有异步页面具备 loading/skeleton、empty、error/retry、forbidden/not-found 状态；破坏性操作必须确认；Toast 通知成功/失败但不替代错误态；无假功能/假数据。
5. **主题/可访问性**：单一 WinUI 3 + OneDrive 设计系统语义 Token（`theme/tokens.css`），仅 light/dark 两套颜色 + system 跟随系统，首屏无闪烁，移除多主题包；键盘可达、焦点可见、Esc/方向键/焦点管理；`prefers-reduced-motion` 降级；360/390/768/桌面宽屏响应式验收。
6. **安全**：渲染用户内容转义（React 默认）；不把 token/分享明文写 localStorage/日志；`/s/*` 独立布局不展示当前登录用户信息；API 错误 message 可读但不暴露内部堆栈。
7. **WebDAV/连接引导**：设置页提供 `/settings/webdav` 配置引导，必须从实际 capability API 读取网关是否启用/挂载路径；未启用时明确说明，不显示假连接成功；展示端点、认证方式、客户端示例、Token 创建/撤销入口与安全提示。
8. **测试**：核心交互组件测试覆盖成功/失败/权限/确认弹窗/键盘；类型检查/构建/测试通过；新增 API 变更先同步生成类型。
9. **布局健壮性（v0.9）**：长文件名/路径必须有省略或换行约束，不得撑破列表/网格/详情/位置栏/共享与搜索表格；移动端侧边栏/抽屉使用 `100dvh`/安全区 padding 且底部账户区可滚动可见；公开只读页与 `/r/{token}` 不展示登录用户信息。
10. **不重复实现后端语义**：路径解析、权限、配额、分享计数/密码校验均以后端为准，前端只做展示与错误映射。

## 9. 可观测性与部署运维标准

1. 所有新进程提供 `/healthz`、`/readyz`（依赖检查）、`/metrics`（Prometheus 文本，默认仅内网）；生产不暴露指标/数据库/对象存储管理面到公网。
2. 关键指标：请求计数/耗时/状态、限流拒绝、任务队列状态/最老年龄/死信、上传会话、预览资产/pack、同步日志、配额用量、副本/复制/版本清理进度与失败。
3. 日志 JSON 可开关、分级合理、request/task id 关联；避免记录 token/密码/密钥/分享明文/大请求体。
4. 生产镜像：多阶段构建、非 root 运行、固定版本基础镜像、健康检查、最小运行时依赖；容器通过环境变量/secrets 配置。
5. 数据库/对象存储备份纳入变更影响评估；迁移可回滚/向后兼容；发布前备份/健康检查/回滚路径文档化。
6. 配置项必须在 `crates/cloudfile/src/config/schema.rs` 声明（类型/默认值/范围/角色/是否 secret），由 schema 生成/检查 `.env.example`、`deploy/compose/.env.example`、`docs/configuration.md` 与差异矩阵；启动严格校验并失败退出，capabilities 从同一配置派生，业务代码不得直接读取 `CLOUDFILE_*`。
7. 反向代理/Web 静态配置需明确 SPA fallback、`/api`、`/dav` 独立路由、`/metrics` 不公网、流式上传下载/SSE 无缓冲与超时、安全头、缓存策略。
8. **观测性边界**：M17 可观测性 A 已取消，不引入 OTel/OTLP、Grafana、Prometheus 告警模板或其他复杂观测性组件；保留 `/healthz`、`/readyz`、轻量 `/metrics`、请求 ID 与结构化日志。新功能不得依赖外部观测平台。

## 10. 测试与质量门禁标准

### 10.1 分层测试

| 层级 | 要求 |
| --- | --- |
| Rust 单元测试 | 纯函数/策略/解析/缓存/限流/状态机边界 |
| Rust SQLx 集成测试 | 每个领域/API 关键路径：权限拒绝、跨租户、冲突、配额、清理/幂等、审计、同步事件；使用 `#[sqlx::test]` 临时库 |
| 契约测试 | OpenAPI 生成一致、Web schema 生成一致 |
| Web 组件测试 | Vitest + Testing Library：路由/权限/文件操作/上传/预览/回收站/分享/设置/管理页；mock fetch 覆盖成功/错误 |
| 容器冒烟 | 开发/生产 Compose 健康检查、关键 API/Web 冒烟、生产 SPA fallback/headers |
| E2E | 按用户决定**暂不纳入**；现有容器冒烟与组件测试维持质量基线，后续另行恢复排期 |

### 10.2 质量门禁（提交/阶段）

- 提交/相关变更：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、受影响 Rust 测试、OpenAPI/Web schema 漂移检查、Web `pnpm typecheck && pnpm build && pnpm test`。
- 阶段/发布前：全量 `cargo test --workspace --all-targets`（在 `api` 容器内运行需覆盖 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://rustfs:9000`，或使用 `make rust-test`）、RustFS 兼容套件（涉及存储变更时）、生产 Compose 配置校验、生产 Web 镜像构建/冒烟（涉及部署变更时）。
- 资源约束：低资源环境避免并行 Cargo；全量测试可后台执行；定向测试先行。
- 测试失败/契约漂移阻断提交；若需修改既有测试，必须确认为行为演进而非降低断言质量，并在提交说明与发布说明记录行为变更。

## 11. 文档与决策标准

### 11.1 文档分层

| 文档 | 职责 | 更新时机 |
| --- | --- | --- |
| `docs/architecture.md` | 总体架构、模块/协议边界、版本记录 | 策略性架构变更（打 `arch-vX.Y` 标签） |
| `docs/decisions.md` | 决策编号、结论、理由、备选 | 新决策/推翻旧决策时 |
| `docs/design-standards.md` | 统一设计与工程标准（本文档） | 标准变化时 |
| `docs/api-contract.md` | 跨模块接口约定、错误码、分页、异步契约与端点目录 | API 约定/端点变化时 |
| 专项架构文档（共享/WebDAV、版本、异步复制清理、同步、Web 指南、部署优化） | 某领域详细设计/API/数据/验收 | 对应功能实施前/中 |
| `docs/STATUS.md` | **唯一当前状态源**：生产基线、冻结范围、里程碑实际状态与未验收缺口 | 每个里程碑开始/结束或状态变化时 |
| `docs/project-planning.md`、`docs/roadmap.md` | 历史交付、路线图、任务拆分/里程碑/风险（不重复维护当前状态与 CI 摘要） | 阶段结束/优先级变化 |
| `docs/operations.md`、`docs/deployment.md`、`docs/wiki/*` | 运维/部署/用户与管理操作手册 | 功能/配置/部署变更同步 |
| `docs/pricing-and-cost.md` | 成本与价格模型 | 部署规格/报价/商业模式变化 |

### 11.2 文档规则

- 所有文档明确“已实现/部分实现（未验收）/规划中/已取消/冻结/待决策”，不得把规划、部分实现或已取消能力写成已上线功能。
- 当前代码基线、CI/验证结论、完成度与未验收缺口只在 `docs/STATUS.md` 维护；其他文档使用相对日期与相对链接，不再复制“最新提交/最近 CI”硬编码信息。
- API/迁移/配置变更必须同步 OpenAPI、配置 schema 及生成的 `.env.example`/配置参考、运维/部署/Wiki 与专项设计文档。
- 每个里程碑结束必须在 `docs/STATUS.md` 与 `docs/wiki/Release-Notes.md` 记录验证命令、结果、未通过项与迁移；只记录实际完成的验证。
- M17 可观测性 A 已取消，任何文档、部署模板或环境变量示例不得重新引入 OTel/Grafana/告警模板要求。
- 决策编号连续、可追溯；被替代或取消的决策注明替代关系与日期，不删除历史记录。

## 12. CLI 与客户端工具标准（v0.1）

1. **独立边界**：`cloudfile-cli` 为独立 crate/二进制，只调用公开 REST API；不得依赖服务端 crate/数据库/对象存储 SDK；服务端 `cloudfile cli` 仅负责自动发现并转交。
2. **配置与凭据**：配置文件支持多 profile、Unix 0600、原子写；Token 优先级显式参数/stdin > 环境变量 > profile；选择/凭据不打印明文、不写日志；`--token-stdin` 适合 CI。
3. **脚本契约**：stdout 仅输出结果（v0.3.0 起默认简洁人类可读，`--detail` 输出详细表格，`--json` 输出完整 JSON），诊断/进度写 stderr；退出码稳定分类（0/2/3/4/5/6/7/8/9）；POST 不自动重试；幂等请求有限重试并尊重 `Retry-After`。
4. **路径与权限**：`<space>:<path>` 解析走后端 `folders/resolve`/条目查询，不在客户端复制权限规则；跨空间移动等 API 限制明确报错；本地同步写入必须防路径穿越、仅删除状态文件跟踪路径。
5. **传输/同步安全**：直传必须绑定 CRC64NVME 校验和；下载校验大小；同步状态不含 Token/密码/内容；`--dry-run` 不产生写副作用；临时文件下载后原子替换。
6. **测试**：单元（配置/错误/校验/路径）+ Mock 服务（重试/退出码/Token 优先级）+ 真实 API 集成测试（覆盖主要命令与同步 pull/push/reset）+ 自动发现测试；纳入全量 CI。
7. **跨平台**：纯 Rust 安全代码与 rustls，不依赖平台原生库；Linux/Windows/Android(Termux/NDK) 构建说明与脚本保持可复现；新增平台需在发布说明记录验证结果。

## 13. 设计与代码评审检查清单

### 12.1 架构/API 评审
- [ ] 是否复用现有领域逻辑？是否新增了重复权限/配额/审计/同步路径？
- [ ] URL/错误码/分页/幂等/scope/租户隔离是否符合标准？
- [ ] OpenAPI/DTO/测试/文档是否同步？
- [ ] 是否遵循“不造假”与功能状态标注？

### 12.2 数据库/存储评审
- [ ] 迁移可执行、可回滚/expand-contract？索引/约束/租户边界完整？
- [ ] blob 引用（file/version/copy 中间态）与清理路径覆盖？配额台账/对账覆盖？
- [ ] 是否避免长事务跨网络 I/O？批量删除/查询是否高效？

### 12.3 Worker/异步评审
- [ ] 任务幂等键/重试/死信/租约/优雅停机？是否有队列隔离与批量上限？
- [ ] 指标/日志/审计/dead-letter 可观测？任务表归档策略评估？

### 12.4 前端评审
- [ ] 路由/守卫/权限集中判断？loading/empty/error/confirm/Toast 完整？
- [ ] 主题 Token/可访问性/响应式/无硬编码颜色？不存敏感明文？
- [ ] 组件测试覆盖关键交互？类型/构建通过？

### 12.5 安全/部署评审
- [ ] 不可信输入限制/隔离？公开分享/WebDAV 独立认证与限流？
- [ ] 反向代理/SPA fallback/`/dav`/`/metrics`/流式无缓冲/安全头/缓存配置？
- [ ] 配置/密钥/备份/迁移/回滚/监控告警文档齐全？
