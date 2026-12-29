# F4 Web / CLI 体验与质量优化规范（v0.8.0）

| 项目 | 内容 |
| --- | --- |
| 状态 | 已完成验收并随 `v0.8.0` 发布（PR #49–#54；Release workflow run `52493020672` 第 2 次尝试成功） |
| 目标版本 | `v0.8.0`（仅最终发布；中间批次不单独打 tag，保留分支/PR/merge commit 供复核） |
| 基线 | `v0.7.0`（F3 标签、收藏、评论、统一搜索、统一权限增强） |
| 范围 | 全部 Web 页面统一重做 + Web 交互/可访问性/响应式/测试 + CLI 输出与命令质量；不新增业务功能、不修改 API/数据库契约 |
| 关联文档 | [STATUS.md](STATUS.md)、[web-ui-guide.md](web-ui-guide.md)、[design-standards.md](design-standards.md)、[cli-architecture.md](cli-architecture.md)、[wiki/CLI-Guide.md](wiki/CLI-Guide.md)、[PROGRESS.md](../PROGRESS.md) |

## 1. 决策摘要

1. **单一设计语言**：彻底移除现有视觉风格与多主题包（Fluent/Material/Apple 三套主题切换废弃），统一为 **WinUI 3 + OneDrive Web** 参考的一套设计系统。
2. **两套颜色主题**：只有一套语义设计 Token，提供 `light` / `dark` 两套颜色；保留 `system`（跟随系统）模式，默认跟随系统，手动选择持久化。
3. **全站重做**：文件、搜索、收藏、详情抽屉、共享、回收站、设置/安全、WebDAV、活动、管理后台、登录/MFA/设备授权、公开分享、文件请求、错误/加载/空状态全部采用新设计系统；允许重构布局、导航、组件与样式。
4. **品牌**：品牌名保持 `cloudfile`；重做简洁云文件标记（内联 SVG 组件 + favicon + PWA 图标），PWA `manifest.webmanifest` 的 `theme_color` / `background_color` 和运行时 `<meta name="theme-color">` 同步调整。
5. **Web 体验**：
   - 所有 F3 功能区块具备独立的加载/空/错误/重试状态，禁止静默降级；
   - 收藏/标签/评论统一乐观更新、按条目 pending、失败回滚与 toast；
   - 评论硬删除增加确认弹窗；
   - 收藏、评论与搜索结果统一分页档位 **20 / 50 / 100 / 200**，默认 **50**；
   - 搜索筛选同步到 URL（关键词、类型、scope、favorite、hasComments、tagId）；URL 只记录筛选条件，不记录分页；
   - 收藏页分页采用共享分页组件；搜索/评论使用同一档位与组件（抽屉内使用紧凑分页）；
   - 详情抽屉拆分为基础详情、标签、评论、收藏等子区块；
   - 抽屉按无障碍 dialog 语义实现焦点管理、`aria-modal`、Escape 关闭与焦点恢复；
   - 移动端验收视口至少覆盖 **360px / 390px / 768px / 桌面宽屏**。
6. **CLI**：
   - 默认人类可读表格列保持稳定，不破坏脚本；
   - 新增信息仅在 `--detail` 输出（搜索：命中字段/标签/收藏/评论数/评论片段；列表详情等）；
   - `--json` 始终输出 API 完整原始响应；
   - 统一空结果、多行/长文本、错误上下文、参数校验与 help 文案；补充 CLI 格式化/参数测试。
7. **测试与发布**：
   - 本阶段初期以组件、交互、无障碍、URL/分页/乐观更新测试为主；新增独立测试文件并小范围复用 mock 工具，不重写 `App.test.tsx`；
   - 视觉截图/视觉回归测试在最终发版前（F4-F）统一引入；
   - 每批 PR 全量 CI 绿灯后合并；全站重做完成后统一发布 `v0.8.0` 并通过 Release workflow 验证。

## 2. WinUI / OneDrive 设计系统

### 2.1 设计方向

- **布局**：OneDrive Web 式结构——左侧 NavigationView 导航（空间/功能/设置/管理入口），顶部命令栏与上下文标题，主内容区，右侧详情面板；移动端切换为顶栏 + 滑出导航 + 全屏/底部详情面板。
- **材质**：WinUI 式平面分层表面、细边框、克制的阴影/遮罩；移除旧版玻璃拟态、发光渐变、重色装饰。
- **交互**：清晰的 hover/pressed/focus 状态、统一 4/8/12px 圆角、紧凑但可读的工具密度、统一按钮/输入/菜单/对话框/Toast 反馈。
- **字体**：`"Segoe UI Variable", "Segoe UI", system-ui, -apple-system, BlinkMacSystemFont, "PingFang SC", "Microsoft YaHei", sans-serif`；等宽 `"Cascadia Code", "Consolas", monospace`。
- **动效**：120–200ms 过渡，尊重 `prefers-reduced-motion`；不依赖动画表达关键信息。

### 2.2 语义 Token（唯一一套，两套颜色）

Token 定义于 `web/src/theme/tokens.css`，组件只消费语义变量，不硬编码颜色：

- 画布/表面：`--color-canvas`、`--color-surface`、`--color-surface-secondary`、`--color-surface-tertiary`、`--color-surface-hover`、`--color-surface-pressed`、`--color-overlay`
- 文本：`--color-text`、`--color-text-secondary`、`--color-text-tertiary`、`--color-text-on-accent`
- 边框：`--color-border`、`--color-border-strong`、`--color-divider`
- 强调/状态：`--color-accent`、`--color-accent-hover`、`--color-accent-pressed`、`--color-accent-soft`、`--color-danger`、`--color-danger-soft`、`--color-success`、`--color-success-soft`、`--color-warning`、`--color-warning-soft`、`--color-focus`
- 尺寸与形状：`--radius-sm: 4px`、`--radius-md: 8px`、`--radius-lg: 12px`、`--radius-pill: 999px`
- 间距/高度：`--space-*`、`--control-height`、`--row-height`、`--sidebar-width`、`--topbar-height`、`--details-width`
- 阴影/层级：`--shadow-sm`、`--shadow-md`、`--shadow-lg`、`--z-*`

颜色基准（实现以 tokens.css 为准，需满足 WCAG AA 对比度）：

- Light：canvas `#F3F3F3`、surface `#FFFFFF`、surface-secondary `#F7F7F7`、border `#E0E0E0`、text `#1B1B1B`、text-secondary `#5C5C5C`、accent `#0F6CBD`、accent-hover `#115EA3`、danger `#C42B1C`、success `#0F7B0F`、warning `#9D5D00`。
- Dark：canvas `#1F1F1F`、surface `#292929`、surface-secondary `#333333`、border `#424242`、text `#FFFFFF`、text-secondary `#C8C8C8`、accent `#479EF5`、accent-hover `#62ABF5`、text-on-accent `#00243D`、danger `#FF99A4`、success `#6CCB5F`、warning `#FCE100`。
- 主题实现：`html[data-mode="light"|"dark"]`；`color-scheme` 同步；移除 `data-theme` 多主题切换。`localStorage` 使用新键（如 `cloudfile.appearance`），避免继承旧多主题值。

### 2.3 品牌与 PWA

- 新 Logo：圆角方形/圆角云形内嵌文件页折线标记，使用 accent 与中性色；组件 `BrandMark` 支持尺寸与单色变体。
- `web/public/favicon.svg`、`icon-192.png`、`icon-512.png` 与 manifest 引用一致；`index.html` 加 favicon 与动态 `theme-color` 更新。
- `manifest.webmanifest` 更新 `background_color` / `theme_color`、名称描述与图标；PWA 离线页（若存在）样式同步新设计系统。

## 3. 页面与组件范围

| 模块 | 页面/组件 | 要求 |
| --- | --- | --- |
| 应用壳 | `AppShell`、导航、空间列表、顶栏、移动端抽屉 | OneDrive 式左侧导航/命令栏；焦点与键盘可达；移动端导航不遮挡内容 |
| 文件 | `FilesPage`、列表/网格、工具条、位置栏、批量条、上传队列、预览 | 新视觉；收藏按行 pending；标签/评论摘要；命令栏及移动端布局 |
| 详情 | `FileDetailsDrawer` 拆分为外壳 + `NodeTagsSection`、`NodeCommentsSection`、收藏操作等 | 独立加载/错误/重试；分区 pending/乐观更新；dialog 语义/焦点陷阱；评论删除确认 |
| 搜索 | `SearchPage` | 筛选进 URL、清空筛选、标签筛选加载态/错误态、命中摘要/标签/评论片段展示、共享分页 20/50/100/200 默认 50（分页不进 URL） |
| 收藏 | `FavoritesPage` | 共享分页组件 20/50/100/200 默认 50；按行乐观取消；错误/空/加载态 |
| 共享/回收站/活动 | `SharesPage`、`TrashPage`、`ActivityPage` | 新视觉与响应式；表格/列表在窄屏可读；操作反馈统一 |
| 设置/安全/WebDAV | `SettingsPage`、`SecurityPage`、`WebdavSettingsPage` | 仅保留 light/dark/system 外观选择；移除旧主题卡；表单/状态/错误统一样式 |
| 管理后台 | `AdminPage`、`AdminQuotaPage`、`AdminSecurityPage`、`AdminEmergencyPage` | 统一卡片/表格/表单/提示；危险操作确认与反馈 |
| 认证/公开 | `LoginPage`、`MfaPage`、`DeviceAuthorizationPage`、`PublicSharePage`、`PublicFileRequestPage`、公开下载错误态 | 独立/无壳页面使用同一设计系统；移动端优先；无旧玻璃/渐变残留 |
| 通用组件 | Button/Input/Select/Checkbox/Textarea/Dialog/Menu/Toast/Drawer/Empty/Error/Retry/Skeleton/Pagination/Confirm/TagChip | 统一实现与状态，减少每页重复样式与逻辑 |

### 3.1 共享异步与请求层

- 统一 `web/src/api/http.ts`（或等价模块）：`requestJson`/错误解析/204/AbortSignal/`apiUrl`；`extras.ts`、`f3.ts` 等复用，组件不得直接拼 URL。
- 共享状态组件：`AsyncError`（错误消息 + 重试）、`EmptyState`、`SectionSkeleton`、`ConfirmDialog` 等；区块级错误不伪装为空数据。
- Query key 与失效策略集中约定：收藏/标签/评论 mutation 同时更新本地缓存与必要时 invalidate `entries`/`favorites`/`search`。

### 3.2 乐观更新与确认

- 收藏：`FavoriteToggle` 统一组件；按 `nodeId` 记录 pending；乐观切换，失败回滚；列表/收藏页即时更新；所有按钮 `aria-pressed`。
- 标签：按 tag 记录 pending；标签创建/删除失败保留输入或显示错误；`aria-pressed`/`aria-busy`。
- 评论：发表/编辑/删除按 commentId pending；删除前打开确认弹窗（显示作者与正文摘要，明确“永久删除不可恢复”）；提交失败保留草稿。
- 所有成功/失败反馈遵守现有 Toast 机制，错误同时显示在对应区块（无障碍 `role="alert"`/`aria-live`）。

### 3.3 分页与 URL 筛选

- 共享分页组件 `Pagination`：页码、上一页/下一页、总数、每页档位 `20/50/100/200`，默认 `50`。
- 收藏页、搜索结果、详情评论均使用该档位（评论在抽屉中使用紧凑布局）；页码/每页大小不写入搜索 URL。
- 搜索 URL 查询参数仅保存筛选条件：`q`、`kind`、`scope`、`favorite`、`hasComments`、`tagId`（可选 `spaceId` 如当前页支持）；加载时从 URL 初始化，变更同步 URL，支持“清空筛选”。

### 3.4 可访问性与响应式

- 详情抽屉：`role="dialog"`、`aria-modal="true"`、`aria-labelledby`，打开聚焦、Tab 焦点陷阱、Escape 关闭、关闭后焦点回归触发元素；背景滚动锁定。
- 交互控件：`aria-pressed`（收藏/标签切换）、`aria-busy`（区块/按钮 pending）、`aria-expanded`（菜单/导航）、`aria-describedby`（表单错误）。
- 键盘可达：Tab 顺序、Enter/Space 激活、Dialog 焦点管理、表单提交/取消。
- 对比度：正文/按钮/链接/状态文本满足 WCAG AA；焦点环在所有交互元素可见；`prefers-reduced-motion` 关闭非必要动画。
- 断点：360/390（手机）、768（平板）、>=1024 桌面、>=1440 宽屏；无横向滚动，触控目标 ≥ 36–40px，详情/对话框窄屏全屏或底部抽屉。

## 4. CLI 质量规范

1. **默认表格稳定**：现有列顺序/字段保持兼容；新增字段不挤入默认表格，仅在 `--detail` 展示。
2. **`--detail` 扩展**：
   - `search`：追加命中字段、标签、收藏状态、评论数、评论片段（单行截断）；
   - 其他列表命令沿用现有 detail 约定，新增字段不影响默认表格。
3. **`--json` 完整**：始终输出 API 原始/完整 JSON，不夹杂人类可读提示；204/空响应保持既有约定。
4. **输出与错误**：统一表格转义/多行文本单行化；空列表一致的空态提示；错误包含操作上下文但保持退出码语义；`--quiet`/`--verbose` 行为一致。
5. **参数与帮助**：`tags set-node` 至少一个分组参数；`tags update` 支持清空颜色；所有新命令/参数有 clap help 文案与 Wiki CLI 指南示例一致；补参数解析/输出格式化/JSON 一致性测试。

## 5. 批次与验收

| 批次 | 范围 | 验证 |
| --- | --- | --- |
| F4-A | 设计 Token/主题 Provider（light/dark/system）、品牌 Logo/favicon/PWA、基础 CSS 设计系统、文档与 PROGRESS、被破坏旧主题测试更新 | 新视觉基础、主题切换/持久化/跟随系统、PWA 资产、Web 类型检查/测试 |
| F4-B | 应用壳/导航/基础组件、FilesPage、FileDetailsDrawer 拆分、标签/评论/收藏区块、异步/乐观更新/确认/无障碍/移动端、f3 API 请求层统一 | 独立组件/页面测试；收藏/标签/评论错误重试/乐观回滚/确认/键盘/mobile |
| F4-C | SearchPage（URL 筛选/清空/结果摘要/标签筛选/分页）、FavoritesPage（分页/乐观取消）、共享/回收站/活动页面统一重做 | URL/分页/分页档位/错误态测试 |
| F4-D | 登录/MFA/设备授权、公开分享、文件请求、设置/安全/WebDAV、管理后台统一重做 | 公开/认证页回归、响应式/无障碍/表单错误测试 |
| F4-E | CLI 默认表格稳定、`--detail` 扩展、`--json`、长文本/空态/错误/参数校验/help 与测试 | CLI 测试 + `--help`/JSON 一致性验证 |
| F4-F | 全量 Web/CLI 测试补强、共享 mock 工具、可访问性/移动端（360/390/768/宽屏）验收、最终发版前引入截图/视觉回归测试、文档收口、版本 `0.8.0`、tag 与 Release workflow 验证 | 全量 CI、视觉回归门禁、Release workflow、发布文档回填 |

### 验收清单（F4-F 完成时逐项勾选）

- [x] 全站不再引用旧多主题/旧视觉样式；只存在 `light`/`dark` 两套 token 与 `system` 模式
- [x] 所有页面（含公开/认证/管理）完成新设计系统与响应式验收（360/390/768/宽屏）
- [x] 收藏/评论/搜索统一分页 20/50/100/200 默认 50；搜索 URL 仅保存筛选条件
- [x] 详情抽屉拆分与区块级加载/错误/重试；收藏/标签/评论乐观更新/回滚；评论删除确认
- [x] 详情抽屉 dialog 语义/焦点管理/键盘/Escape/aria 状态通过测试
- [x] CLI 默认表格不变、`--detail` 扩展、`--json` 完整、help/参数/格式测试通过
- [x] 新增独立 Web/CLI 测试通过，现有测试回归通过
- [x] 最终发版前截图/视觉回归测试接入并通过
- [x] 文档（STATUS/Web 指南/设计规范/CLI 指南/验收/Release Notes）同步，版本 `0.8.0` 发布验证完成

## 6. 发布记录

- 批次 PR：#49（F4-A，merge `1b9e8eb`）、#50（F4-B，`9adbacf`）、#51（F4-C，`8ef6c9c`）、#52（F4-D，`629e737`）、#53（F4-E，`043d901`）、#54（F4-F，`bb65119`），均全量 CI 通过并保留分支/merge commit。
- `v0.8.0` tag 指向最终 `main` merge commit `bb65119`；Release workflow run `52493020672`（第 2 次尝试）成功：CLI Linux/Windows/Android 归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 镜像、GitHub Release 4 assets 与单实例 HTTP/HTTPS Compose 冒烟全部通过。首次 Compose smoke 的 HTTPS 因 runner 宿主 443 端口占用失败，仅重跑失败 job 后通过。
- 无新增数据库迁移（保持 `0001`–`0025`）、无 API/数据库契约变更；验收详情见 [F4 验收](f4-acceptance.md)。
