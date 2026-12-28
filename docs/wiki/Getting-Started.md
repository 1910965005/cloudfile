# 快速开始

本页帮助你在本地容器环境启动 cloudfile，并完成首次登录与功能验证。

> **当前主机为 2 核 2 GiB + 2 GiB Swap**：本地禁止 `cargo`/`pnpm`/镜像构建，所有编译与测试由 GitHub Actions 完成。完整说明见 [低内存开发环境与 Actions 构建流程](../development-environment.md)。

## 1. 前置条件

- 已安装 Docker Engine、Docker Compose 与 GitHub CLI (`gh`)；当前用户可执行 `docker`（`fedora-user` 已加入 docker 组）。
- 宿主机不安装 Rust、Node、pnpm、PostgreSQL 客户端；源码可编辑，编译/测试只在 Actions 容器构建中执行。
- 已按 [开发指南](Development-Guide.md) 完成 `gh auth login`，仓库 `origin` 指向 `https://github.com/1910965005/cloudfile.git`。
- 仓库路径示例：`/home/fedora-user/cloudfile`。

## 2. 启动依赖（不编译）

```bash
cd /home/fedora-user/cloudfile

# 只检查配置
docker compose -f compose.yaml -f compose.lowmem.yaml config -q

# 按需启动 PostgreSQL、RustFS、Dex；带内存上限，不构建源码
docker compose -f compose.yaml -f compose.lowmem.yaml up -d postgres rustfs dex
docker stats --no-stream
```

| 服务 | 地址 | 说明 |
| --- | --- | --- |
| PostgreSQL | 127.0.0.1:5432 | 仅本机访问，开发默认 `cloudfile/cloudfile/cloudfile` |
| RustFS | http://100.99.10.20:9000（控制台 :9001） | 对象存储开发兼容实现（CORS 同时保留 localhost/127.0.0.1 旧值） |
| Dex | http://100.99.10.20:5556/dex | 开发用 OIDC，测试账号 `admin@cloudfile.local` / `password` |

API、Worker、Preview Worker、WebDAV、Web 开发服务不在本地编译启动。需要完整应用时，使用 GitHub Actions 构建的镜像（`Build Dev Images` 工作流，标签 `sha-<short>`）并只在容器中运行；不要执行 `make api`、`make tools`、`docker compose --profile app up`、`cargo` 或 `pnpm`。

## 3. 健康检查

依赖启动后检查：

```bash
docker compose -f compose.yaml -f compose.lowmem.yaml ps
docker stats --no-stream
```

使用 Actions 构建的完整应用镜像启动后，再执行：

```bash
curl -fsS http://100.99.10.20:8080/healthz
curl -fsS http://100.99.10.20:8080/readyz
curl -fsS http://100.99.10.20:8080/metrics | head
curl -sS -o /dev/null -w '%{http_code}\n' http://100.99.10.20:5173/files/space/demo
```

`/readyz` 返回 `status: ready` 表示 PostgreSQL 与对象存储均可用。

## 4. 首次登录

1. 打开 http://100.99.10.20:5173（使用 Actions 构建的 Web 镜像启动后），会自动跳转到 `/login`。OIDC 的回调地址为 `http://100.99.10.20:5173/api/v1/auth/oidc/dex/callback`，Dex 同时保留旧 `127.0.0.1`/`localhost` 回调作为兼容项。
2. 使用本地管理员登录：
   - 用户名：`admin`
   - 密码：`cloudfile-dev-admin-password`
3. 或点击 OIDC 登录（Dex）：`admin@cloudfile.local` / `password`（需 Dex 服务运行）。
4. 登录后进入默认个人空间，地址形如 `/files/space/{spaceId}`。

> 登录页为居中单卡片，仅保留登录方式；下方一行紧凑显示“控制面/对象存储”可用性状态，未就绪时显示对应提示。

## 5. 五分钟验收清单（应用镜像启动后）

- [ ] 在文件页新建文件夹
- [ ] 点击“上传”或拖拽文件到页面，观察上传队列/进度并完成后刷新列表
- [ ] 上传一张 PNG/JPEG/WebP/GIF 图片，等待缩略图生成并点击预览，使用左右方向键/Esc
- [ ] 在文件详情抽屉中重命名、移动到子文件夹、复制文件、查看详情
- [ ] 点击“删除/移入回收站”，到左侧“回收站”恢复，再测试永久删除（确认对话框，含文件夹）
- [ ] 在文件详情中“分享链接”（可设密码/访问次数/固定版本），复制 `/s/{token}` 链接并在无登录浏览器窗口打开验证解锁与只读页/下载
- [ ] 在共享页查看 received/outgoing/public，试用节点授权或空间成员管理
- [ ] 在全局搜索 `/search` 搜索文件并点击“详情”直达所在目录；在 `/activity` 查看时间线
- [ ] 在设置页创建 API Token（记录一次性明文），再撤销它
- [ ] 管理后台（平台管理员）查看运维总览、配额调整、应急模式页面
- [ ] 刷新 `/files/space/{spaceId}/folder/{folderId}`、`/settings`、`/admin/overview` 均能正确加载

## 6. 常见操作

```bash
# 查看依赖状态/日志（仅依赖容器）
docker compose -f compose.yaml -f compose.lowmem.yaml ps
docker compose -f compose.yaml -f compose.lowmem.yaml logs --tail=100 postgres rustfs dex

# 停止依赖（不会删除数据卷）
docker compose -f compose.yaml -f compose.lowmem.yaml down

# 本地轻量检查
git diff --check
docker compose -f compose.yaml -f compose.lowmem.yaml config -q

# Actions 质量门禁
gh pr checks --watch
gh run view <run-id> --log-failed

# 按需构建开发镜像
gh workflow run build-dev-images.yml --ref <branch>
gh run watch
```

`make web-typecheck`、`make web-test`、`make web-build`、`make rust-test`、`make api` 等会触发编译的命令不得在本地执行；由 PR 的 GitHub Actions 验证。`make clean` 会删除数据卷，非必要不要运行。

## 7. 下一步

- 使用说明：[用户操作手册](User-Guide.md)
- 管理功能：[管理员手册](Admin-Guide.md)
- 部署上线：[部署指南](Deployment-Guide.md)
- 遇到问题：[故障排查与 FAQ](Troubleshooting-FAQ.md)
