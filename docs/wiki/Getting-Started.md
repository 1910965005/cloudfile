# 快速开始

本页帮助你在本地容器环境启动 cloudfile，并完成首次登录与功能验证。

## 1. 前置条件

- 已安装 Docker Engine 与 Docker Compose v2；当前用户能执行 `docker` 或使用 `sudo docker`。
- 建议至少 2 核 / 4 GB 内存；Rust 首次编译较慢，资源有限时避免并行执行多个 Cargo 构建。
- 仓库路径示例：`/home/ubuntu-user/cloudfile`。

## 2. 启动开发栈

```bash
cd /home/ubuntu-user/cloudfile

# 启动基础依赖（PostgreSQL、RustFS、Dex）
make up
# 若当前用户无 Docker 权限：
# make up COMPOSE="sudo docker compose"

# 启动完整开发栈（API、Worker、预览 Worker、复制 Worker、扫描 Worker、Web 开发服务）
make api
# 或：sudo docker compose --profile app up --build api worker preview-worker worker-copy worker-scan web-dev
```

首次启动会构建镜像并编译 Rust，取决于机器性能可能需要较长时间。启动后：

| 服务 | 地址 | 说明 |
| --- | --- | --- |
| Web | http://127.0.0.1:5173 | Vite 开发服务；代理 `/api`、`/healthz`、`/readyz`、`/metrics` 到 API |
| API | http://127.0.0.1:8080 | Rust API；健康检查 `/healthz`、就绪 `/readyz`、指标 `/metrics` |
| PostgreSQL | 127.0.0.1:5432 | 开发默认 `cloudfile/cloudfile/cloudfile` |
| RustFS | http://127.0.0.1:9000（控制台 :9001） | 对象存储开发兼容实现 |
| Dex | http://127.0.0.1:5556/dex | 开发用 OIDC，测试账号 `admin@cloudfile.local` / `password` |

## 3. 健康检查

```bash
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/readyz
curl -fsS http://127.0.0.1:8080/metrics | head
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:5173/files/space/demo
```

`/readyz` 返回 `status: ready` 表示 PostgreSQL 与对象存储均可用。

## 4. 首次登录

1. 打开 http://127.0.0.1:5173，会自动跳转到 `/login`。
2. 使用本地管理员登录：
   - 用户名：`admin`
   - 密码：`cloudfile-dev-admin-password`
3. 或点击 OIDC 登录（Dex）：`admin@cloudfile.local` / `password`（需 Dex 服务运行）。
4. 登录后进入默认个人空间，地址形如 `/files/space/{spaceId}`。

> 登录页为居中单卡片，仅保留登录方式；下方一行紧凑显示“控制面/对象存储”可用性状态，未就绪时显示对应提示。

## 5. 五分钟验收清单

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
# 查看服务状态
sudo docker compose ps
sudo docker compose logs -f api
sudo docker compose logs -f worker preview-worker web-dev

# 运行 Web 检查
make web-typecheck
make web-test
make web-build

# Rust 门禁（容器内）
sudo docker compose exec -T api cargo fmt --all -- --check
sudo docker compose exec -T api cargo clippy --workspace --all-targets -- -D warnings
sudo docker compose exec -T api cargo test --workspace --all-targets

# 停止；clean 会删除数据卷（谨慎）
make down
make clean
```

## 7. 下一步

- 使用说明：[用户操作手册](User-Guide.md)
- 管理功能：[管理员手册](Admin-Guide.md)
- 部署上线：[部署指南](Deployment-Guide.md)
- 遇到问题：[故障排查与 FAQ](Troubleshooting-FAQ.md)
