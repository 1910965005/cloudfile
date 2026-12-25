# WebDAV 连接指南

> 状态说明：WebDAV 网关（独立 `cloudfile-dav` 服务）与 Web 端 `/settings/webdav` 配置引导页面**首期已实现**（见 [共享与 WebDAV 网关架构](../sharing-webdav-architecture.md) 第 6 节）；REST API 自动化客户端另见 [Rust CLI 使用指南](CLI-Guide.md)。实际部署是否可用以管理员启用的能力为准：页面读取 `GET /api/v1/system/capabilities` 的真实探测结果，未启用时不显示假连接信息。页面 Token 创建、端点复制与 PROPFIND 连接检查均可用；Windows/macOS/rclone 等桌面客户端手工验收仍建议由部署方执行。

## 1. 连接前准备

1. 确认管理员已在部署中启用 WebDAV 网关（独立 `cloudfile-dav` 容器/服务，经 HTTPS 反向代理挂载 `/dav/`）。
2. 登录 cloudfile Web → 设置 → **WebDAV 连接**（`/settings/webdav`）或直接使用浏览器访问该页面：
   - 页面显示真实端点（基于当前站点域名 `window.location.origin`）；
   - 若显示“当前部署未启用 WebDAV 网关”，请联系管理员启用/查看运维文档。
3. **创建 API Token 作为密码**：
   - `/settings/webdav` 内可直接创建专用 Token（建议命名 `webdav-<设备名>`、设定有效期，scope 选择 `spaces:read` 与 `spaces:write`），也可在设置页 API Token 列表创建/撤销；
   - 明文 Token 仅显示一次，请立即复制保存；
   - 撤销该 Token 即使对应客户端立即失效；不要把登录密码或主密码用于 WebDAV。

## 2. 连接端点与认证

| 项目 | 值 |
| --- | --- |
| 个人空间端点 | `https://<你的 cloudfile 域名>/dav/me` |
| 指定空间端点 | `https://<你的 cloudfile 域名>/dav/spaces/{spaceId}`（spaceId 可在文件页 URL 中看到） |
| 用户名 | Basic 认证填写显示名称、邮箱或本地用户名（校验大小写不敏感）；Bearer 模式无需用户名 |
| 密码 | API Token / 应用专用密码（不是登录密码） |
| 传输安全 | 必须 HTTPS；不建议在不可信网络或公共电脑保存凭据 |
| 协议能力 | WebDAV（`DAV: 1,2`）：OPTIONS/PROPFIND/GET/HEAD/PUT/DELETE/MKCOL/MOVE/COPY/LOCK/UNLOCK；`PROPPATCH` 暂未支持（405） |

- WebDAV **不接受浏览器 Cookie 会话**；只接受 API Token/应用密码（Basic 或 Bearer，按实际服务端支持）。
- 权限：只读 Token/viewer 只能浏览/下载；写入/新建/移动/删除需 `spaces:write` 与 editor+ 角色；配额不足返回 507；删除的文件进入回收站（按回收站策略保留配额/可恢复）；限流触发返回 429。
- 路径与限制：按 URL 解码后的路径逐级精确匹配名称；拒绝 `.`/`..`、编码斜杠与反斜杠；`PUT` 首期要求 `Content-Length`，单次上限由 `CLOUDFILE_DAV_MAX_UPLOAD_BYTES` 控制（默认 5 GiB，超出返回 413）；超过 5 GiB 的分片 WebDAV PUT 与跨空间 MOVE/COPY 待后续实现。文件 `COPY`/`MOVE` 同空间；文件夹 `COPY` 为同步递归，默认最多 500 节点（`CLOUDFILE_DAV_COPY_MAX_RESOURCES`），超出返回 507。覆盖文件按版本策略生成新版本。

## 3. 客户端配置示例

### Windows 文件资源管理器
1. 此电脑 → 映射网络驱动器（或添加网络位置）；
2. 文件夹地址：`https://<域名>/dav/me`；
3. 勾选“使用其他凭据连接”，输入用户名 + API Token（作为密码）；
4. 完成映射后可在资源管理器中浏览/读写（Office 临时锁文件支持 LOCK/UNLOCK）。

### macOS Finder
1. Finder → 前往 → 连接服务器（⌘K）；
2. 输入 `https://<域名>/dav/me`；
3. 选择注册用户，输入用户名 + API Token；
4. 挂载后在 Finder 中浏览/拖放文件。

### rclone
```bash
rclone config
# n → name: cloudfile
# Storage: webdav
# url: https://<域名>/dav/me
# vendor: other (or Nextcloud if compatible)
# user: <username>
# pass: <API token>  (rclone 会要求混淆存储，可按提示输入)
```
或直接命令行：`rclone ls :webdav: --webdav-url https://<域名>/dav/me --webdav-user <user> --webdav-pass <token>`（请避免在 shell 历史中留下 token，使用环境变量/配置文件权限 600）。

### Cyberduck / 其他 WebDAV 客户端
- 新建 WebDAV (HTTPS) 连接：服务器 `https://<域名>/dav/me`，用户名 + API Token。

### Office / 文档编辑器
- 通过已挂载的 WebDAV 位置打开/保存文档；Office/Finder 会使用临时文件与排他锁，服务端首期支持 LOCK/UNLOCK（`dav_lock` 持久化、超时/刷新/423 冲突）。

### curl 探测
```bash
# 替换用户名与 API Token；PROPFIND 需要 XML body
curl -fsS -u "user:API_TOKEN" -X PROPFIND \
  -H "Depth: 0" \
  --data '<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:displayname/></d:prop></d:propfind>' \
  "https://drive.example.com/dav/me/" | head
```
如站点仅支持 Bearer：`-H "Authorization: Bearer API_TOKEN"`。

## 4. Web 端配置引导页面（`/settings/webdav`）

页面已实现，包含：
- **启用状态**：读取 `GET /api/v1/system/capabilities`；未启用时提示联系管理员，不显示伪装成功的表单。
- **端点与复制**：`${origin}/dav/me`、`/dav/spaces/{spaceId}` 一键复制。
- **Token 快捷入口**：跳转/创建 API Token（一次性明文、可复制、撤销提示）；说明 Token 权限与有效期建议。
- **客户端指引 Tabs**：Windows / macOS / rclone / Cyberduck / Office / curl 示例。
- **连接检查（可选）**：使用当前凭据真实探测 `/dav/me`（PROPFIND Depth 0）或受保护状态接口，失败显示原因（未启用/证书/认证/权限/限流），不伪造成功。
- **安全提示**：HTTPS、不要使用登录主密码、为每台设备单独 Token、泄露立即撤销、公共设备不要保存凭据、了解回收站与配额占用。

## 5. 常见问题

| 现象 | 检查/处理 |
| --- | --- |
| 设置页显示 WebDAV 未启用 | 管理员未启动 `cloudfile-dav` 或反向代理未配置 `/dav/`；联系管理员按部署文档启用 |
| 401/认证失败 | 确认使用 API Token 而非登录密码；Token 未撤销/未过期；Basic 用户名规则正确；强制 HTTPS |
| 403 | Token scope 不足或空间角色为 viewer/无权限 |
| 507 Insufficient Storage | 空间配额不足，清理回收站/旧版本或调整配额 |
| 409/412/423 | 目标已存在/冲突或文件被锁定（等待/解除锁/关闭占用文件的客户端） |
| Windows/macOS 无法写入 | 检查反向代理客户端 body 大小/超时、服务端 `CLOUDFILE_DAV_MAX_UPLOAD_BYTES`（默认 5 GiB）、`Content-Length` 是否发送、权限与配额；`PROPPATCH` 首期不支持，部分客户端可能仅显示属性设置失败 |
| 删除后找不到 | 删除进入回收站，前往 Web“回收站”恢复或永久删除 |
| 大文件上传中断 | 确认 WebDAV 网关/反代无缓冲/长超时配置，检查网络与配额；版本/覆盖规则见 Web 文件详情 |

更多部署与排障见 [共享与 WebDAV 架构](../sharing-webdav-architecture.md)、[部署指南](Deployment-Guide.md)、[运维 Runbook](Operations-Runbook.md)。
