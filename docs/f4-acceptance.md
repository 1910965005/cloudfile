# F4 Web / CLI 体验与质量优化验收（v0.8.0）

| 项目 | 内容 |
| --- | --- |
| 状态 | 已完成并随 `v0.8.0` 发布（PR #49–#54；Release workflow run `52493020672` 第 2 次尝试成功） |
| 版本 | `v0.8.0`（非破坏性增量：无 API/数据库迁移变更；Web 全站统一重做 + CLI 质量） |
| 基线 | `v0.7.0`；无新增数据库迁移（保持 `0001`–`0025`） |
| 规范 | [F4 Web/CLI 体验与质量优化规范](f4-web-cli-optimization.md) |
| 验收记录 | [PROGRESS.md](../PROGRESS.md)、[STATUS.md](STATUS.md) |
| 发布验证 | `v0.8.0` tag（最终 `main` merge `bb65119`）Release workflow run `52493020672`（第 2 次尝试）成功：CLI 三平台归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 镜像、GitHub Release 4 assets（3 平台归档 + `SHA256SUMS`）与 HTTP/HTTPS Compose 冒烟全部通过；首次 Compose smoke 的 HTTPS 因 runner 宿主 443 端口占用失败，仅重跑失败 job 后通过 |

## 1. 范围与决策

1. 彻底移除旧多主题包（Fluent/Material/Apple）与旧视觉样式，统一为 **WinUI 3 + OneDrive Web** 参考的单一设计系统；仅一套 design token，提供 **light / dark** 两套颜色与 **system 跟随系统**。
2. 全部 Web 页面统一重做：文件、搜索、收藏、详情抽屉、共享、回收站、设置/安全、WebDAV、活动、管理后台、登录/MFA/设备授权、公开分享、文件请求；新 Logo/`BrandMark`、favicon、PWA 图标/manifest 主题色与动态 `theme-color`。
3. Web 交互质量：共享 HTTP 请求层；区块级加载/空/错误/重试；收藏/标签/评论乐观更新、按条目 pending、失败回滚；评论硬删除确认；评论失败保留草稿；详情抽屉 dialog 语义、焦点陷阱/恢复、Escape、滚动锁。
4. 分页：收藏、评论与搜索结果统一 `20/50/100/200` 档位、默认 `50`；搜索 URL 只记录筛选条件（`q/kind/scope/favorite/hasComments/tagId`），不记录分页。
5. CLI：默认人类可读表格列保持稳定；新增字段放 `--detail`；`--json` 始终完整原始响应；多行/长文本单行化、统一空结果提示、`tags set-node` 参数校验、`tags update` 清空颜色说明与测试。
6. 测试：新增独立 Web 测试文件与共享 mock 工具（分页、收藏按钮、主题、搜索 URL/错误重试、收藏分页/乐观回滚、详情抽屉标签/评论/确认/焦点）；CLI 新命令输出/校验/help mock 测试；最终发版前引入 Playwright 截图/视觉回归测试（桌面 light/dark、平板 768、手机 390、搜索/详情/收藏页）。
7. 移动端验收视口：360/390/768/桌面宽屏；可访问性：dialog 焦点管理、键盘、ARIA 状态、对比度 AA、`prefers-reduced-motion`。

**明确不做**：业务功能/API/数据库契约变更；原有同步 v2 与“不做文件内容全文检索/标签收藏评论不进公共同步流”边界不变。

## 2. 批次验收矩阵

| 批次 | 交付物 | 自动化验证 |
| --- | --- | --- |
| F4-A | 单一 token light/dark/system；新 CSS 设计系统；BrandMark/favicon/PWA 图标/manifest；Settings 外观；F4 文档/PROGRESS | PR #49 全量 CI（Rust/OpenAPI+Web/边缘/供应链/Compose） |
| F4-B | 共享 `http.ts`/AsyncState/Pagination/FavoriteToggle；FilesPage 乐观收藏；FileDetailsDrawer 拆分 NodeTagsSection/NodeCommentsSection；评论确认；dialog 焦点/ARIA | PR #50 全量 CI；独立 F4 测试（F4-F） |
| F4-C | SearchPage URL 筛选/清空/标签错误/摘要/分页；FavoritesPage 分页/乐观取消；Shares/Trash/Activity 错误/重试/响应式 | PR #51 全量 CI |
| F4-D | PublicTopbar/公开页面统一；登录/MFA/设备/设置/安全/WebDAV/管理页面无障碍/错误/加载状态 | PR #52 全量 CI |
| F4-E | CLI 默认表格稳定、`--detail` 新字段、`--json` 完整、文本规范化、空结果、参数校验、help 与 mock 测试 | PR #53 全量 CI（Rust 含 CLI mock 测试） |
| F4-F | 独立 Web mock/测试（9 个测试文件/72 项）、CLI 测试、Playwright 视觉回归 6 张基线（files light/dark/tablet、search light、favorites mobile、details light）、文档、版本 `0.8.0`、Release 验证 | PR #54 全量 CI（含视觉回归对比）+ Release workflow run `52493020672` |

## 3. 验收清单

- [x] 旧多主题/旧视觉移除；仅 light/dark token + system 模式
- [x] 全站页面统一 WinUI/OneDrive 设计与 360/390/768/宽屏响应式样式
- [x] 收藏/评论/搜索分页 20/50/100/200 默认 50；搜索 URL 仅保存筛选条件
- [x] 详情抽屉区块化/错误重试/乐观更新/评论确认/焦点管理与 ARIA
- [x] CLI 表格稳定/`--detail`/`--json`/校验/测试
- [x] 独立 Web/CLI 测试与共享 mock 工具
- [x] 最终发版前截图/视觉回归测试接入并通过（F4-F）
- [x] 全量 CI 与 `v0.8.0` Release workflow 验证并回填（F4-F）

## 4. 升级与发布

- `v0.8.0` 无数据库迁移、无 API 变更；从 `v0.7.0` 正常升级即可，支持回滚镜像至 `v0.7.0`。
- 已创建并推送 `v0.8.0` tag（最终 `main` merge commit `bb65119`）；Release workflow run `52493020672`（第 2 次尝试）成功：CLI Linux/Windows/Android 归档与 `SHA256SUMS`、`cloudfile`/`cloudfile-web` 正式镜像、GitHub Release 4 assets 与单实例 HTTP/HTTPS Compose 冒烟全部通过。首次 Compose smoke 的 HTTPS 因 runner 宿主 443 端口占用失败，仅重跑失败 job 后通过。
- 批次 PR：#49（`1b9e8eb`）、#50（`9adbacf`）、#51（`8ef6c9c`）、#52（`629e737`）、#53（`043d901`）、#54（`bb65119`）均全量 CI 通过并保留分支/merge commit；已回填本页、STATUS、Release Notes 与 PROGRESS。
