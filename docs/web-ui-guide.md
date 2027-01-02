# Web 界面需求与开发指南（v0.9）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | Web 需求与实现指导基线（M6-M11、F3、F4、v0.9.0、v0.10 PlatformProvider 已实现） |
| 日期 | 2026-12-30 |
| 对应架构 | [架构设计](architecture.md)、[设计与工程标准](design-standards.md)、[API 契约与接口规范](api-contract.md) |
| 对应决策 | [决策记录](decisions.md)（W1-W8、S1-S6、SH/RV/GW/AJ/R、C1-C7、KD1-KD14） |
| 任务规划 | [当前状态与任务规划](roadmap.md)、[项目详细规划](project-planning.md) |
| 同步协议 | [变更流与增量同步协议](sync-protocol.md) |
| 专项设计 | [共享与 WebDAV 架构](sharing-webdav-architecture.md)、[文件版本架构](file-versions-architecture.md)、[异步复制与清理架构](async-copy-cleanup-architecture.md) |
| 当前实现基线 | Phase 1-3 与 v0.9 Web 收敛已完成：应用壳/Fluent 主题、文件页单一位置栏、版本/分享/搜索/活动/回收站批量/复制进度/文件请求/WebDAV 引导、居中登录页、移动端安全区侧边栏；M11 在分享对话框与 `/shares` 增加密码/次数/固定版本/统计、节点授权与团队空间成员管理 |
| 说明 | 本文档记录 Web 端总体信息架构、路由、文件主界面、设置/管理后台、主题系统与实施顺序；具体接口字段以 OpenAPI 契约和代码为准 |

> **F4 状态（已完成，随 v0.8.0 发布）**：Web 已切换为 WinUI 3 + OneDrive 单设计系统，唯一一套设计 token 仅提供 light/dark 并保留 system 跟随系统；旧 Fluent/Material/Apple 多主题与旧视觉样式已移除。全站页面统一重做，规范见 [F4 Web/CLI 体验优化规范](f4-web-cli-optimization.md)。

> **v0.10.1 状态（2026-12-31）**：Web 当前生产基线为 `v0.10.1`（P0-1 上传控制面/数据面修复；仅 `upload-core` 识别 `preparing`/`committing` 状态，页面/样式/文案/交互与 13 张视觉基线无变化；发布验证见 [P0-1 验收](p0-1-acceptance.md)）。既有 `v0.10.0` 方向 1 / F2/F3/F4/v0.9.0 能力保持；M21 组织/多组织/角色后台与 M22 OIDC 映射页面**冻结未开始**。详见 [STATUS.md](STATUS.md)。

## 1. 目标与设计原则

### 1.1 产品目标

Web 端从当前的「单页功能展示 + 工作区卡片」升级为 Nextcloud 式一站式 Web 管理体验：

- 未登录状态有独立的登录页。
- 登录后默认进入文件主界面 `/files`。
- 主界面采用统一应用壳（左侧全局导航 + 顶部上下文栏 + 主工作区 + 浮层）。
- 文件、设置、管理后台通过路由分区，而不是堆叠在一个长页面。
- 日常操作符合网盘直觉：浏览、搜索、上传、下载、预览、重命名、移动、删除。
- 管理员可在独立管理面板查看任务队列、死信、上传会话、应急模式，并预留配额/用户/审计扩展位。
- 视觉主题模块化：必须支持浅色/深色/自动；默认主题为 **Windows Fluent**，并预留 Google Material 3、Apple HIG 主题包扩展能力。

### 1.2 参考产品

- **整体应用壳**：Nextcloud / ownCloud（应用导航 + 文件应用 + 独立设置/管理后台）。
- **视觉与空间感**：Proton Drive（简洁、克制、留白、详情面板与预览层次）。
- **文件管理交互**：Microsoft OneDrive（顶部命令栏、列表/网格、详细信息、操作菜单、响应式）。
- **可扩展信息密度与目录体验**：Synology File Station、File Browser、Immich（媒体网格/灯箱）。

外部参考链接：

- [Nextcloud Files](https://nextcloud.com/files/) / [Nextcloud Demo](https://try.nextcloud.com/)
- [Google Drive](https://drive.google.com/) / [Microsoft OneDrive](https://onedrive.live.com/) / [Proton Drive](https://drive.proton.me/)
- [Synology DSM Online Demo](https://demo.synology.com/en-global/dsm)
- [Immich Demo](https://demo.immich.app/)

### 1.3 设计原则

1. **API 优先**：前端不臆造服务端能力；后端未提供的能力明确标记为预留/禁用，不放置无实际作用的假按钮。
2. **稳定身份与可读路径分离**：路由使用空间/文件夹稳定 ID，面包屑展示真实目录名称。
3. **角色感知界面**：按空间角色（viewer/editor/admin/owner）和平台管理员身份显示/禁用操作。
4. **一致的应用壳**：页面切换保持导航、主题、用户菜单稳定，不整页刷新。
5. **模块化主题**：组件只消费语义 Token；主题/模式切换不修改业务组件逻辑。
6. **渐进迁移**：保留已有上传/下载/预览能力，先完成路由与壳，再逐步升级组件和交互，避免一次性重写造成回归。
7. **可访问性与性能**：键盘可达、焦点可见、对比度达标；玻璃/模糊效果仅用于有限层级并提供降级。

## 2. 当前 Web 基线

- 已存在功能（Phase 1 交付）：独立 `/login`、应用壳与移动端抽屉导航、`/files` 稳定 ID 目录路由与面包屑、空间切换、列表/网格、本地搜索过滤/排序、新建文件夹、上传抽屉（单次/分片、中转/直传、重试、取消、续传）、图片缩略图（`sm`）、`md` 预览灯箱（Esc 关闭）、下载、`/settings` 账户与主题设置、`/admin/overview` 管理员运维摘要、SSE Query 缓存失效。
- 当前主题：Windows Fluent 浅色/深色/自动完整 Token 实现，Material 3 / Apple HIG 已预留 Token 主题包与切换入口；`index.html` 首屏前应用已保存主题，避免闪烁。
- 当前技术：React + TypeScript strict + Vite + pnpm + TanStack Router + TanStack Query + openapi-fetch + Radix Dialog + Tailwind CSS + lucide + Vitest；`upload-core` 位于 `web/src/upload-core`，尚无 React 依赖。
- 当前已继续完成 Phase 2/3：重命名/移动/删除确认、文件详情抽屉、灯箱序列导航、拖拽上传覆盖层、Toast、API Token/上传偏好、管理员配额/应急模式页面、回收站页面、分享对话框与 `/s/{token}` 公开只读页、复制对话框；`upload-core` 已抽为 `web/packages/upload-core` workspace 包。后续待补：批量选择、文件版本 UI、TanStack Virtual、Zod/RHF 表单、IndexedDB 续传持久化、管理员任务/审计等依赖后端 API 的模块。

## 3. 路由与 URL 设计（W1）

### 3.1 路由表

| 路由 | 页面 | 权限 | 说明 |
| --- | --- | --- | --- |
| `/login` | 登录页 | 匿名 | 本地管理员/OIDC；支持 `?next=` 回跳 |
| `/` | 重定向 | 任意 | 未登录 → `/login`；已登录 → `/files` |
| `/files` | 文件入口重定向 | 登录用户 | 重定向到默认/最近空间根目录 `/files/space/{spaceId}` |
| `/files/space/{spaceId}` | 空间根目录 | 空间 viewer+ | 显示空间根目录条目、面包屑与操作栏 |
| `/files/space/{spaceId}/folder/{folderId}` | 文件夹内容 | 节点 viewer+ | 显示子目录内容与面包屑 |
| `/trash` | 回收站 | 登录用户 | 已有：文件/文件夹子树恢复、永久删除 |
| `/shares` | 共享总览（内部共享与公开链接管理） | 登录用户 | 已实现：`?tab=received|outgoing|public`，授权根列表/权限调整/撤销、添加节点授权、团队空间成员管理、公开链接统计；内容仍走 `/files/...` |
| `/s/{token}` | 公开只读分享页 | 匿名（能力链接） | 已实现：默认 Web 只读浏览、可选密码解锁、访问/下载次数耗尽提示、清单链接；独立页面、无应用壳、不读登录 Cookie；`?download=1` 兼容重定向到下载路径 |
| `/s/{token}/download` | 公开下载/归档入口 | 匿名（能力链接） | 已实现：文件字节/文件夹 zip（支持 tar.gz）；`entry`/`path` 选择内部条目，`format`；不落 SPA |
| `/r/{token}` | 文件请求/投递页 | 匿名（能力链接） | 已实现：向指定目录受限上传（只写/不可浏览），过期/限额/类型/配额/审计 |
| `/settings` | 个人设置 | 登录用户 | 账户、API Token、上传偏好、外观主题、WebDAV 引导入口 |
| `/settings/webdav` | WebDAV 配置引导 | 登录用户 | 已实现：读取 capabilities 真实状态；端点/Token/客户端示例/连接检查/安全提示；未启用不造假 |
| `/admin` | 管理后台入口 | 平台管理员 | 重定向到 `/admin/overview` |
| `/admin/overview` | 运维总览 | 平台管理员 | 任务/上传/死信摘要 |
| `/admin/tasks` | 任务与死信 | 平台管理员 | 依赖扩展任务查询/重放 API |
| `/admin/uploads` | 上传会话监控 | 平台管理员 | 活跃/过期上传会话 |
| `/admin/quota` | 配额管理 | 平台管理员 | 依赖配额管理 API |
| `/admin/users` | 用户/团队管理 | 平台管理员 | 依赖管理 API |
| `/admin/audit` | 审计日志 | 平台管理员 | 依赖审计查询 API |
| `/admin/emergency` | 应急模式 | 平台管理员/本地管理员 | 复用现有应急模式 API |

说明：

- `/home` 不用于文件主界面，预留给未来工作台/概览页。
- `/dav/...` 保留给未来 WebDAV 协议入口，不与 SPA 路由混用。
- 生产部署（非 Vite 开发服务器）需配置 SPA fallback：`/files/*`、`/settings/*`、`/admin/*` 返回 `index.html`。

### 3.2 规范 URL 规则

- 规范路径**不带尾随斜杠**：`/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}`。
- 规范定位使用稳定 ID（`spaceId`、`folderId`），不使用目录名称作为主路由：
  - 目录重命名/移动不会导致旧链接不可解析；
  - 不需要后端做 URL 路径解析；
  - 未来共享视图、回收站等虚拟集合也能沿用 ID 模型。
- 目录名称通过面包屑展示。面包屑由当前 folder 的 `parent_id` 逐级获取（可缓存），或后续增加祖先路径 API。
- 视图状态放入查询参数，不作为资源标识：
  - `view=grid|list`
  - `sort=name|size|updatedAt`
  - `order=asc|desc`
  - `q=...`（当前客户端过滤，后续接搜索 API）
- 不使用 `?dir=/a/b` 作为规范路径；可读路径最多作为未来兼容别名或“复制路径”展示，不维护双份 canonical URL。
- 失效处理：
  - `spaceId`/`folderId` 不存在或无权限 → 展示清晰 404/无权限状态，提供返回 `/files` 操作；
  - 文件夹被删除/移动后刷新旧 URL 时回到错误态，不静默跳到错误目录。

### 3.3 WebDAV 边界

未来 WebDAV 是独立协议入口，例如：

```text
/dav/spaces/{spaceId}/...
/dav/files/{username}/...
```

- 不复用浏览器 `/files/...` 路由。
- 使用独立认证（API Token / 应用专用密码），不复用浏览器 Cookie。
- WebDAV 路径由协议层按目录名解析到真实 `folder_id`/`file_id`，再复用现有元数据、权限、上传、下载、审计领域逻辑。
- 浏览器端采用稳定 ID 路由不会限制或阻碍 WebDAV。

## 4. 应用壳与导航

### 4.1 布局结构

```text
┌──────────────────────────────────────────────────────────────┐
│ 顶部栏：移动端菜单 | 面包屑/标题 | 搜索 | 上传/新建 | 视图 | 用户 │
├──────────────┬───────────────────────────────────────────────┤
│ 左侧导航      │                                               │
│              │                                               │
│ 文件          │             主工作区                          │
│ 共享（预留）   │     文件列表/网格 / 设置 / 管理后台             │
│ 回收站（预留） │                                               │
│              │                                               │
│ 空间列表      │                                               │
│  个人空间     │                                               │
│  团队空间     │                                               │
│              │                                               │
│ 设置          │                                               │
│ 管理后台      │                                               │
│              │                                               │
│ 用户菜单底部栏 │  浮层：上传队列抽屉 / 文件详情抽屉 / 预览灯箱     │
└──────────────┴───────────────────────────────────────────────┘
```

### 4.2 左侧导航

- 品牌区 + 主导航（文件、共享、回收站）。
- 空间列表：个人空间、团队空间；显示空间角色标签（owner/admin/editor/viewer）。
- 当前空间/当前路由高亮。
- 底部：设置、管理后台（仅平台管理员可见）、用户信息菜单。
- 预留项（共享/回收站等）根据后端 API 完成度隐藏或显示“暂未开放”，避免假入口。
- 移动端收起为抽屉，平板可折叠，桌面固定显示。

### 4.3 顶部栏

- 文件页：面包屑 + 搜索框 + 刷新 + 上传/新建文件夹 + 列表/网格切换。
- 设置/管理页：页面标题 + 返回/面包屑 + 用户菜单。
- 显示上传队列入口与实时进行中数量。
- 用户菜单：当前身份/登录方式、设置、管理后台（管理员）、退出登录。

### 4.4 权限与路由守卫

- 未登录访问受保护页面 → `/login?next=<encoded>`，登录成功后安全跳回。
- 平台管理员页面校验平台管理员身份；普通用户访问 `/admin/*` 显示 403/重定向 `/files`。
- 空间/文件操作根据角色控制：
  - viewer：只读，隐藏/禁用上传、新建文件夹、重命名、移动、删除；
  - editor/admin/owner：可写；
  - admin/owner：空间管理入口（后端能力具备时开放）。
- API 返回 401/403/404 时给出统一错误态与重新登录/返回入口。

## 5. 文件主界面需求（W3）

设计基准：**Proton Drive 的视觉克制与空间感 + OneDrive 的文件管理操作结构**。

### 5.1 页面组成

1. 左侧空间/导航。
2. 主区域顶部工具条：
   - 面包屑（根目录 / 子目录）
   - 搜索输入（本地过滤，后续接后端搜索）
   - 新建文件夹
   - 上传按钮
   - 刷新
   - 列表/网格视图切换
   - 排序菜单
3. 文件内容区域：列表视图或网格视图。
4. 文件详情抽屉（右侧，可展开/保存偏好）。
5. 上传队列抽屉（可折叠，右下或右侧浮动）。
6. 预览灯箱（图片 `sm` 缩略图列表 + 点击后 `md` 全屏预览）。
7. 确认对话框（删除等破坏性操作）、Toast 通知。

### 5.2 列表视图

每行展示：

- 选择框（为批量操作预留）
- 缩略图或文件类型图标
- 名称（文件夹可点击进入）
- 类型/大小
- 修改时间
- 操作菜单（预览/下载/重命名/移动到/删除；按能力与权限显示）

交互：

- 单击行/名称进入文件夹或选中；
- 双击/回车打开预览或文件夹；
- 右键/更多按钮打开上下文菜单；
- 键盘上下移动与 Enter 打开（可访问性要求）。

### 5.3 网格视图

- 图片显示 `sm` 缩略图（等待状态显示骨架/占位），失败回退类型图标；
- 文件夹显示文件夹卡片；
- 卡片显示名称、大小/时间摘要；
- 点击图片/预览按钮打开灯箱（`md` 按需生成）；
- 响应式列数：桌面多列、平板减少、移动端 2 列或列表优先。

### 5.4 上传体验

- 拖拽文件/目录到主区域触发上传；页面显示拖拽覆盖提示。
- 上传队列使用现有 `upload-core`：
  - 单次/分片、中转/直传；
  - 并发、重试、取消、进度；
  - 刷新后续传（`ListParts` + 本地会话存储）；
  - 完成后自动刷新当前目录。
- 队列抽屉展示总进度、单文件状态/错误/重试/取消/移除，支持收起不阻塞浏览。
- 选择上传目标为当前空间与当前文件夹；切换目录不会改变已入队任务的目标路径。

### 5.5 预览与文件详情

- 图片预览：
  - 列表缩略图使用 `sm`；
  - 点击「预览」打开灯箱并请求 `md`；
  - 状态轮询：pending/generating 显示生成中，ready 显示图片，failed/stale 显示失败与重试（`status?retry=true`）；
  - 支持上一张/下一张、下载、关闭（Esc）。
- 文件详情抽屉：
  - 名称、类型、大小、所属空间、父目录、创建/修改时间、blob/预览状态摘要；
  - 快捷操作：下载、预览（图片）、重命名、移动、删除（按权限）。
- 下载：复用现有 `POST /api/v1/files/{file_id}/download` 的直连/代理回退策略与票证响应。

### 5.6 现有能力与后续能力矩阵

| 能力 | 当前后端 | Web 首版计划 |
| --- | --- | --- |
| 空间/目录浏览、面包屑 | 已支持 | Phase 1 |
| 新建文件夹 | 已支持 | Phase 1 |
| 上传（中转/直传/分片/续传） | 已支持 | Phase 1（抽屉化） |
| 下载（代理/预签名） | 已支持 | Phase 1/2 |
| 图片缩略图/预览 | 已支持 | Phase 1/2 |
| 重命名/移动/删除 | 已支持 | Phase 2 |
| 搜索（后端级） | 未支持 | 后续：先前端过滤，后接 API |
| 批量操作 | 部分 API 可顺序执行 | Phase 2 预留选择，批量 API 后续 |
| 收藏/最近/共享/回收站 | 未支持 | 预留导航，后端能力完成后接入 |
| 复制/版本/分享链接 | 未支持 | 后续阶段 |

### 5.7 状态与反馈

- 加载骨架屏（首次加载列表、切换空间/目录）。
- 空目录提示与“上传/新建文件夹”行动入口。
- 请求失败展示错误原因与重试按钮。
- 操作成功/失败使用 Toast；删除使用确认对话框并显示影响。
- 无权限/资源不存在展示明确说明，不显示空白页。

## 6. 设置页与管理后台

### 6.1 `/settings` 个人设置

- **账户**：显示名称、邮箱、登录方式（local_admin/OIDC/api_token/emergency）、平台管理员标记。
- **API Token**（现有 API 已支持）：
  - 列表：名称、前缀、scopes、创建/过期/最后使用/撤销状态；
  - 创建：名称、scopes、有效期；生成后仅展示一次 token；
  - 撤销：二次确认。
- **外观**：
  - 主题：Windows Fluent（默认）/ Google Material / Apple HIG（后续主题包）；
  - 模式：浅色 / 深色 / 自动；
  - 即时预览与持久化。
- **上传偏好**：默认上传模式（自动/中转/直传）、并发数；浏览器本地偏好优先，后续可接用户配置 API。
- **会话**：退出登录；展示应急模式会话提示。

### 6.2 `/admin` 管理后台

仅平台管理员可见；使用独立管理布局（侧边导航 + 内容区）。

首版利用现有 API：

- **运维总览**：`GET /api/v1/admin/ops/summary`
  - 任务状态计数（available/leased/completed/dead/cancelled）
  - 死信任务列表（kind/queue/reference/attempts/lastError/completedAt）
  - 活跃上传会话数、过期未清理上传会话数
  - 手动刷新与自动刷新间隔
- **应急模式**：`GET/POST/DELETE /api/v1/admin/emergency-mode`（本地管理员操作按现有 API 规则）。
- **活跃上传会话**：可从 ops summary 展示，后续扩展按空间/用户明细 API。

依赖后续后端 API 的模块：

| 模块 | 依赖 API/能力 |
| --- | --- |
| `/admin/tasks` 全量任务列表/重放 | 任务查询、`dead task replay` 管理 API |
| `/admin/uploads` 明细分页 | 上传会话管理查询 API |
| `/admin/quota` 配额查看/调整 | 空间配额读写 API + 审计 |
| `/admin/users` 用户/团队/空间管理 | 管理员用户/团队 API |
| `/admin/audit` 审计检索 | 审计日志查询/过滤 API |
| `/admin/metrics` 监控图表 | 指标持久化或 Prometheus 查询接入 |

首版管理后台只渲染已有可靠数据；未完成模块显示“规划中/未启用”或不出现在导航中，禁止伪造数据。

## 7. 视觉与主题架构（W4）

### 7.1 强制要求

- 支持 **light / dark / system（自动）** 三种模式。
- **默认主题：Windows Fluent**。
- 主题模块化，支持未来加入 Google Material 3、Apple HIG / Liquid Glass 主题包。
- 主题切换不影响业务组件逻辑，不刷新页面，不丢失当前路由/选中状态。

### 7.2 主题方向

#### Windows Fluent（首期默认，完整实现）

- 类似 Mica 的侧栏/顶栏层次与轻量表面
- 菜单/弹窗/浮层可适度使用 Acrylic 模糊
- 8–12px 圆角、精细边框、清晰层级
- 生产力工具的高信息密度与舒适行高
- 浅色/深色分别设计，避免简单反色；文件列表保持高对比、不透明或低透明度
- 主强调色建议保留 cloudfile 青绿品牌色作为可替换 accent token（也可配置为系统蓝）

#### Google Material 3 / Material You（后续主题包）

- 语义化 tonal surface 分层
- 大圆角、胶囊按钮、清晰留白
- 适配深色/浅色的 tonal 色板
- 表单、菜单、对话框遵循统一交互反馈

#### Apple HIG / Liquid Glass（后续主题包）

- 克制的半透明层次、深度与高光
- 大圆角卡片与简洁排版
- 仅用于浮层/工具栏/灯箱等局部，不覆盖数据表格与长文本区域
- 支持 `prefers-reduced-transparency` 等降级

### 7.3 语义 Token 架构

禁止业务组件硬编码颜色/圆角/阴影；统一使用语义 Token：

```text
--color-bg
--color-surface
--color-surface-raised
--color-surface-overlay
--color-border
--color-border-strong
--color-text
--color-text-muted
--color-text-disabled
--color-accent
--color-accent-hover
--color-accent-soft
--color-danger / --color-warning / --color-success
--radius-sm / --radius-md / --radius-lg / --radius-xl
--shadow-sm / --shadow-md / --shadow-lg
--blur-surface
--font-sans
--density-row
--motion-fast / --motion-normal
```

建议目录：

```text
web/src/theme/
  tokens.css
  themes/fluent.css
  themes/material.css
  themes/apple.css
  ThemeProvider.tsx
  registry.ts
```

切换约定：

```html
<html data-theme="fluent" data-mode="light">
```

- `system` 模式通过 `matchMedia("(prefers-color-scheme: dark)")` 解析，监听系统变化。
- 用户偏好持久化（localStorage；后续可同步服务端设置）。
- 首次渲染前应用主题，避免闪烁；CSS 设置 `color-scheme`。
- 提供主题/模式预览卡片；建议设置页与顶部用户菜单均可快速切换。

### 7.4 可访问性与性能约束

- WCAG 对比度：正文/按钮/状态色在浅色、深色均满足可读性要求。
- 焦点环不可移除且可见；菜单/抽屉/对话框支持 Esc、焦点管理、键盘导航。
- `prefers-reduced-motion` 时减少/移除非必要动画。
- `prefers-reduced-transparency` 或 `backdrop-filter` 不可用时回退不透明表面。
- 不使用大面积持续模糊/动画影响低性能设备；虚拟滚动列表避免重度装饰。
- 主题包需要包含浅色与深色两套 token，并在加入时通过视觉/对比度检查。

### 7.5 主题落地顺序

1. 建立 Token 基础与 `ThemeProvider` / 切换机制。
2. 完整实现 **Windows Fluent** 浅色/深色/自动模式，作为默认主题。
3. 在 Token 稳定后补齐 Material / Apple 主题包 Token 与少量 surface recipe。
4. 新主题加入只新增 `themes/<name>.css` 与 registry 项，不修改业务组件。

## 8. 前端工程指导（W5/W6）

### 8.1 技术栈

- React + TypeScript strict + Vite + pnpm。
- TanStack Query（服务端状态）、TanStack Router（路由/嵌套布局/URL 搜索参数）。
- TanStack Virtual（大目录虚拟列表）。
- Tailwind CSS + shadcn/ui 风格组件 + Radix 基础能力；lucide 图标。
- React Hook Form + Zod 处理表单校验。
- OpenAPI 生成 TypeScript 类型 + `openapi-fetch` 业务 API 函数。
- 保留 `upload-core` 独立模块边界（无 React 依赖），后续阶段 9 抽离 workspace 包并升级 IndexedDB。

### 8.2 目标目录建议

```text
web/src/
  app/
    router.tsx
    ThemeProvider.tsx
    layout/
      AppShell.tsx
      Sidebar.tsx
      Topbar.tsx
  pages/
    LoginPage.tsx
    FilesPage.tsx
    SettingsPage.tsx
    admin/
      AdminOverviewPage.tsx
      AdminTasksPage.tsx
      ...
  features/
    files/
    uploads/
    previews/
    spaces/
    settings/
    admin/
  components/ui/
  api/
  upload-core/
  theme/
```

### 8.3 编码约定

- API 请求封装在 `src/api`，页面/feature 不直接拼接 URL；由 OpenAPI 契约生成类型，`schema.d.ts` 不手改。
- Query Key 以资源为中心，例如 `["spaces"]`、`["entries", spaceId, folderId]`、`["preview", fileId, variant]`、`["admin", "ops-summary"]`。
- 所有异步页面具备 loading/error/empty/forbidden 状态。
- 权限判断集中在 helper/hook，页面不散落字符串比较。
- 上传/预览轮询等使用可清理的 effect/Query 配置，避免组件卸载后更新状态。
- 使用语义化主题类/Token，不写死颜色。
- 破坏性操作必须确认；Token 明文只展示一次；不在浏览器存储 OIDC token。
- 容器内执行开发/测试，不修改宿主机工具链。

### 8.4 前端质量门禁

- `pnpm validate:api`（生成类型漂移检查，具体脚本在实现时补齐）
- `pnpm typecheck`
- `pnpm build`
- `pnpm test`（Vitest + Testing Library）
- 后续增加 Playwright E2E：登录、浏览目录、上传、预览、重命名/移动/删除、管理员运维面板。
- 涉及 API 契约变更时运行 `make COMPOSE="sudo docker compose" contract-check`。

## 9. 实施阶段与验收标准

> 以下为 Web 界面专项实施顺序；整体后端/运维阶段仍按 `docs/roadmap.md` 的 Stage 8-12 规划推进。下一步由项目负责人决定先启动 Web Phase 1 还是 Stage 8。

### Phase 1：应用壳、路由、主题基础与文件基线（已完成）

范围：

- 引入 TanStack Router（或等价路由）和 `AppShell` 布局。
- `/login`、`/files`、`/settings`、`/admin` 基础路由与守卫。
- 方案 B 路由：`/files/space/{spaceId}`、`/files/space/{spaceId}/folder/{folderId}`；面包屑与刷新恢复。
- Windows Fluent 主题 Token 架构 + 浅色/深色/自动模式（默认 Fluent）。
- 空间切换、目录列表（列表/网格切换）、搜索过滤、排序。
- 新建文件夹、上传（上传队列抽屉）、下载、预览灯箱、缩略图。
- 移动端/平板响应式导航。

验收：

- 刷新任意 `/files/...` URL 仍处于正确空间与目录。
- 浅色/深色/自动切换即时生效且持久化，无首屏闪烁。
- 已有上传/直传/续传、下载、预览功能无回归。
- 所有 API 调用使用生成类型；TypeScript、构建、Vitest 通过。
- 页面具备 loading/empty/error/forbidden 状态与基本键盘可访问性。

### Phase 2：文件管理交互完善（已完成首期）

范围：

- 重命名、移动、删除（确认对话框）、文件详情抽屉。
- 拖拽上传与上传队列完整状态（重试/取消/移除）。
- 预览灯箱上一张/下一张、下载、关闭与键盘操作。
- 列表/网格偏好记忆、排序、选择框与单文件操作菜单。
- 面包屑、目录切换、权限禁用态、Toast 通知与错误反馈。
- 移动端底部/抽屉操作与触控优化。

验收：

- 文件操作与后端权限/冲突错误一致呈现。
- viewer 不显示写操作，editor 可执行；删除有确认。
- 大目录切换不阻塞，列表性能可接受（后续接入虚拟滚动）。
- 关键交互有组件测试覆盖。

### Phase 3：设置页与管理后台（已完成首期）

范围：

- `/settings`：账户信息、API Token 列表/创建/撤销、外观主题/模式切换、上传偏好、退出登录。
- `/admin`：运维总览（ops summary）、任务/死信展示、活跃/过期上传、应急模式；管理员路由守卫。
- 管理导航与占位模块边界（未具备 API 的功能不显示假数据）。

验收：

- 管理员能查看队列/死信/上传摘要并手动刷新；非管理员访问被拒绝。
- API Token 明文仅展示一次，可撤销；主题/模式设置生效。
- 管理页面在移动端/桌面均可用，错误态明确。

### Phase 4：依赖后端能力的增量功能

后续顺序由 roadmap 决定：

- `/admin/tasks` 全量查询/死信重放、配额管理 API/UI、用户/团队/授权管理 UI、审计日志检索。
- 共享视图/回收站/版本/分享链接（配合 Stage 11）；Web 实时刷新/Query 缓存失效可接入阶段 10 SSE/同步协议。
- 后端级搜索、批量操作、收藏/最近访问。
- 主题包 Material 3 / Apple HIG 完整实现与主题 QA。
- `upload-core` 独立包化 + IndexedDB 持久化。

## 9.1 v0.8 规划界面与交互要求（共享、版本、WebDAV 引导、文件请求、搜索、活动）

### 9.1.1 共享总览 `/shares` 与公开下载

- `/shares` 在应用壳内、需登录；tabs 使用查询参数 `?tab=received|outgoing|public`（默认 received），刷新/分享可恢复；每 tab 具备 loading/empty/error 状态。
- **received**：展示授权根（节点/空间/团队来源、权限、所有者/空间、更新时间）；进入复用 `/files/...`，面包屑在授权边界截断并显示“共享自…”与返回 `/shares`；不展示无权祖先名称。
- **outgoing**：展示我管理的授权项/成员（权限、被授权对象、继承状态），支持调整/撤销（确认/Toast/错误态）；无 API 的模块不造假。
- **public**：展示我的未撤销公开链接（名称、类型、前缀、创建/过期/最近访问、状态），支持撤销/跳转所属文件；明文 token 不持久化展示。
- **公开链接对话框**：显示“复制链接（/s/{token}）”“复制下载链接（/s/{token}/download）”；网页默认打开只读视图；下载按钮指向 `/s/{token}/download` 并在查看子目录/文件时带 `entry` 参数；支持复制兼容下载地址 `/s/{token}?download=1`（可选提示）；创建/撤销/过期时间与错误态保持；增强项（密码、次数限制、固定版本、水印、管理页/二维码）按 7.1 分期上线，不提前显示未实现控件。
- 公开只读页 `/s/{token}`：文件显示元数据+下载；文件夹显示只读目录浏览/面包屑/子目录进入/文件下载/整目录下载；无效/过期/撤销显示统一不可用状态；响应头 no-store/no-referrer/noindex，页面不加载第三方追踪/不展示登录用户信息。

### 9.1.2 文件版本 UI（详情抽屉）

- 文件详情抽屉增加“版本历史”区块/标签页：按版本号倒序，显示当前标记（当前版本高亮）、大小、类型、创建时间、创建者/来源（上传/恢复）、可选固定/标签（后续）。
- 操作：下载任意版本、预览旧图片版本（若预览 ready；否则不显示/禁用）、恢复此版本（二次确认，文案说明“生成新的当前版本 vN，保留现有历史”）、删除历史版本（二次确认，说明释放空间/不可恢复；当前版本不显示删除）。
- 上传新版本入口（详情抽屉/菜单/上传抽屉）：任务标注“新版本 · 文件名”；完成 Toast 显示新版本号；失败不改变当前版本；支持现有直传/中转/分片/续传。
- 文件列表/网格保持简洁，可显示小 `vN` 徽标（版本数 >1）或仅详情展示；viewer 只读仅可见下载/查看，不显示写操作。
- 回收站/分享/复制：回收站说明保留版本/永久删除清理；分享默认跟随当前版本（固定版本后续）；复制默认复制当前版本；版本占用摘要/配额可见性按 API 支持展示，不伪造数据。

### 9.1.3 WebDAV 配置引导 `/settings/webdav`

- 设置页提供“WebDAV 连接”卡片/入口进入 `/settings/webdav`；读取 `GET /api/v1/system/capabilities`（规划）真实状态：
  - 未启用：提示当前部署未启用 WebDAV 网关，请联系管理员启用 `cloudfile-dav`，不显示假表单/假连接成功；
  - 已启用：显示实际端点 `${origin}/dav/me` 与 `${origin}/dav/spaces/{spaceId}`（可复制）；说明用户名 + API Token/应用专用密码（非登录密码）；提供快捷创建/管理 API Token（一次性明文、复制为密码、撤销提示）；客户端 Tabs/折叠示例：Windows 资源管理器、macOS Finder、rclone、Cyberduck、Office、curl；可选真实连接检查（失败原因可读，不伪造成功）；HTTPS/不要用主密码/撤销/回收站/共享边界安全提示；平台管理员可看到启用/反向代理文档入口。
- 页面不把 Token 明文写入 localStorage/URL；Token 创建复用设置页 API，遵循一次性展示与权限 scopes。

### 9.1.4 文件请求投递页 `/r/{token}`

- 匿名只读展示请求标题/说明/目标说明、有效期、大小/类型/数量限制、上传表单与进度；只允许上传文件到指定目录，不可浏览目标目录/其他文件；创建者/管理员在设置或共享页管理请求链接（列表/撤销/过期/限额/近况可选）。
- 上传复用/封装受限公开上传接口（配额/限流/审计/可选审核）；管理员/创建者可查看提交结果；错误/过期/超限状态清晰。

### 9.1.5 搜索与活动/通知（7.4/7.6）

- **搜索**：全局搜索入口（顶部栏或 `/search`），支持名称/类型/大小/时间/所有者/空间过滤；结果列表/网格复用文件项与权限操作；后端未支持内容/OCR 搜索前不显示“智能语义”等假标签；空态/错误态/加载态完整，URL 查询参数可恢复。
- **活动/通知**：文件活动时间线（版本/重命名/移动/回收站/分享等按权限过滤）、Webhook/通知设置（管理/个人范围按权限）、未读/Toast/通知中心；不暴露无权事件/元数据。

## 10. 风险与注意事项

- **不要同时全量重写**：Phase 1 先搭壳与主题基础，保留已工作的上传/下载/预览组件并逐步迁移。
- **避免玻璃效果影响可用性**：Fluent Acrylic/Apple Liquid Glass 需严格限制使用范围并支持降级。
- **权限与 URL 失效**：ID 路由需要处理无权限/已删除/不存在的空间或目录；不要静默跳错位置。
- **后端能力边界**：共享/回收站/配额/用户管理/审计/搜索/批量等必须等对应 API 完成；UI 先预留结构，不展示假数据。
- **契约漂移**：所有 Web API 变更先更新 Rust DTO/OpenAPI，再生成 TypeScript，运行 `contract-check` 与 Web 测试。
- **部署 SPA fallback**：生产 Web 服务器需要将所有前端路由回退到 `index.html`；API 前缀 `/api`、`/healthz`、`/readyz` 不重写。
- **测试与构建资源**：当前环境 2 核/磁盘有限，避免并行运行多个 Cargo/前端构建；大改动分小提交验证。


## F4 Web 设计系统与交互优化（v0.8.0）

- **设计语言**：WinUI 3 + OneDrive Web 参考的单一设计系统，彻底移除旧 Fluent/Material/Apple 多主题包与旧视觉样式。
- **主题**：唯一一套语义 token（`web/src/theme/tokens.css`），只有 `light` / `dark` 两套颜色，保留 `system` 跟随系统；`data-mode` 驱动，`meta[name=theme-color]` 动态同步；默认跟随系统，持久化键 `cloudfile.appearance`。
- **品牌与 PWA**：`BrandMark` 云文件 SVG 标记、`favicon.svg`、PNG PWA 图标、`manifest.webmanifest` 的 `theme_color=#0f6cbd` / `background_color=#f3f3f3`。
- **布局与页面**：OneDrive 式侧栏/顶栏/命令栏/内容/详情抽屉；所有页面（文件、搜索、收藏、详情、共享、回收站、活动、设置、安全、WebDAV、管理后台、登录/MFA/设备、公开分享/文件请求）使用同一设计系统；移动端 360/390/768/桌面宽屏断点。
- **交互质量**：共享 `api/http.ts` 请求层；区块级加载/错误/重试；收藏/标签/评论乐观更新与回滚；评论硬删除确认；详情抽屉 dialog 语义与焦点陷阱/恢复；分页组件统一 `20/50/100/200` 默认 `50`；搜索筛选仅写入 URL（不记分页）。
- **测试**：独立组件/页面测试 + 共享 mock；最终发版前 Playwright 截图/视觉回归覆盖桌面 light/dark、平板 768、手机 390、搜索/收藏/详情。

## 11. v0.10 平台适配边界 `PlatformProvider`（规划）

> 状态：K6a/K6b 已实施并通过 Web 测试/构建/13 张视觉回归（见 [v0.10.0 验收](v0.10-acceptance.md)）；详细接口/清单见 [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)，决策见 [decisions.md](decisions.md) KD11。浏览器端行为、路由、页面、样式、文案、交互与 13 张视觉基线保持零变化。

- **目录与注入**：新增 `web/src/platform/`，包含 `types.ts`（`PlatformProvider`/`PlatformCapabilities`）、`browser.ts`（浏览器默认实现）、`fake.ts`（测试/预览用）、`index.ts`（`configurePlatform()`/`getPlatform()` 全局 runtime provider + React `PlatformProvider`/`usePlatform()`/`useCapabilities()`）。App 启动安装 browser provider；测试渲染前注入 fake provider，`afterEach` 恢复默认。
- **接口分组**：
  - `transport`：统一请求执行，`api/client.ts`（openapi-fetch 自定义 fetch）与 `api/http.ts`（`requestJson`/`requestVoid`）都经 provider；浏览器实现等价于当前 `globalThis.fetch` 与 credentials/headers/AbortSignal 行为。
  - `auth`：`getAuthConfig`、`getSession/whoami`、`localLogin`、`logout`、`oidcLogin`（浏览器跳转）、`startDeviceAuthorization`/`pollDeviceAuthorization`；浏览器实现复用现有 Cookie/CSRF 与错误处理，页面 UI 不变。
  - `capabilities`：最小集合 `localFileAccess`、`offline`、`nativeSave`、`nativeDragDrop`、`streamingMedia`、`backgroundSync`、`notifications`、`serviceWorker`、`runtime: "web" | "tauri"`；浏览器全部返回 Web 能力，不新增/隐藏任何入口。
  - `files`/`media`/`environment`：文件/保存/下载/外部打开最小入口、媒体/预览/API URL 生成（浏览器同源 URL）、PWA/Service Worker 注册开关、base URL/origin、是否 Tauri 运行时。
- **本批次收口范围**：`api/client.ts`/`api/http.ts` 的 fetch transport；`api/auth.ts` 的会话/登录/登出/OIDC/设备授权调用；`window.location.origin`/base URL；PWA/SW 注册开关；媒体/API URL 生成；外部打开/下载入口；capability 查询。
- **登记后续（不搬迁）**：`upload-core` 的 XHR/fetch、文件选择/拖拽/`webkitGetAsEntry`、Canvas/头像裁剪、`URL.createObjectURL`、剪贴板、拖拽、`localStorage` 偏好、主题 `matchMedia`、其它零散 `window`/`navigator` 调用；K6b 输出未收口清单与后续 Tauri provider 输入。
- **扩展点与约束**：`transport` 支持 `RequestInit`（含 `AbortSignal`）；流式上传/progress、Range 本地媒体端点、IPC transport 仅写入待定决策清单，不塞空方法；不引入 Tauri 依赖、不新增 Web 运行时依赖；不改 `schema.d.ts`/`openapi.json`（除 KD12 明确收益契约修正）；浏览器 provider 行为逐项对照现有实现，Vitest/类型检查/构建/Playwright 13 张视觉基线全部无差异通过。

## 12. v0.12 大 A+B：多格式在线预览、管理闭环与大目录/续传设计规范（规划）

> 状态：**规划中（AB-0 文档已确认，AB-1–AB-5 待实施，尚未上线）**。详见 [v0.12 大 A+B 规划](v0.12-preview-web-closure-plan.md)。

- **新增路由与导航**：
  - `/shares?tab=requests`：文件请求中心（空间选择、状态徽标、进度、允许类型摘要、目标目录跳转、撤销确认与新建入口）；
  - `/admin/webhooks`：管理后台新增 Webhook tab（列表、创建弹窗与一次性 Secret 复制展示、删除确认、投递记录抽屉）；
  - `/admin/audit`：管理后台新增审计日志 tab（时间范围/Action 筛选、`Pagination` 20/50/100/200 默认 50、Metadata JSON 展开、一键导出 JSON/CSV）。
- **多格式 `PreviewDialog` 与公开分享预览**：
  - 文件/搜索/收藏双击任意可预览文件（图片、视频、音频、PDF、Markdown、文本、代码）打开统一灯箱；公开分享单文件支持内嵌预览、文件夹分享行内增加“预览”按钮。
  - 安全要求：`.html`/`.svg` 只进源码文本模式，禁用 `dangerouslySetInnerHTML`，Markdown 禁用 raw HTML；文本/代码限制 1 MiB 并显示截断提示与完整下载入口。
  - 交互与无障碍：保持 `role="dialog"`/`aria-modal="true"`/`Escape` 关闭；`ArrowLeft`/`ArrowRight` 在输入框或音视频控件聚焦时不抢占；视频解码失败给出友好提示与下载按钮；PDF 提供新窗口打开/下载回退适配移动端。
- **二维码与文件请求表单**：
  - `QrCodeDialog` 复用已安装的 `qrcode.react`，固定白底高对比度渲染（适配 `light`/`dark`），支持复制链接与下载 PNG；接入公开链接管理、分享弹窗、文件请求创建结果页。
  - `FileRequestDialog` 增加 `allowedContentTypes` 预设与自定义输入（留空传 `null`，禁止传 `[]`）。
- **大目录虚拟滚动与续传提示**：
  - `FilesPage` 仅在条目数 `>100` 时启用 `@tanstack/react-virtual` 虚拟列表/网格，`<=100` 保持原 DOM 与 14 张现有视觉基线零变化；
  - `UploadManager` 展示 IndexedDB/localStorage 中因刷新中断的可续传上传会话提示与一键清理。
- **视觉基线纪律**：涉及页面布局/导航新增的 PR 按流程使用 `update-visual` 标签从 CI `visual-snapshots` artifact 同步基线并去标签复测；所有新增页面须验证 360/390/768/桌面宽屏无横向溢出。
