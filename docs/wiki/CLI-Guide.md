# Rust CLI 使用指南

> 状态：首期已实现。CLI 作为 `cloudfile cli` 子命令发布，复用公开 REST API、API Token 与 OpenAPI 契约，不直连数据库/对象存储、不使用浏览器 Cookie。当前支持目录浏览与创建、单次/分片/续传上传、续传下载、回收站、版本、分享和同步快照/增量；直传 presigned 模式与完整自动化集成测试待后续完善。

## 1. 准备 API Token

登录 Web → 设置 → API Token → 创建 Token，至少选择：
- 读取：`spaces:read`
- 写入：`spaces:write`

明文 Token 仅显示一次；不要使用登录密码。

## 2. 基础用法

```bash
export CLOUDFILE_API_URL="https://drive.example.com"
export CLOUDFILE_API_TOKEN="<API_TOKEN>"

# 查看子命令
cloudfile cli --help

# 当前身份与空间
cloudfile cli whoami
cloudfile cli spaces
```

也可通过 `--api-url`、`--token` 显式传入（避免在 shell 历史中留下 Token，优先使用环境变量或受限权限配置文件）。

## 3. 目录与上传下载

```bash
# 列出空间根目录 / 指定文件夹
cloudfile cli ls <spaceId>
cloudfile cli ls <spaceId> --folder <folderId>

# 创建文件夹（可选 --parent）
cloudfile cli mkdir <spaceId> "资料"

# 上传（服务端中转会话；单次或自动分片）
cloudfile cli upload <spaceId> ./report.pdf --parent <folderId> --name report.pdf

# 上传为已有文件的新版本
cloudfile cli upload <spaceId> ./report-v2.pdf --target-file <fileId>

# 上传中断后按会话续传（multipart 会跳过已上传分片）
cloudfile cli upload <spaceId> ./report.pdf --resume <uploadId>

# 下载；本地已有部分文件时用 --resume 发送 Range 继续
cloudfile cli download <fileId> ./report.pdf --resume
```

- 上传默认以 `preferredMode=proxy` 创建会话；单次会话走 `/uploads/{id}/content`，分片会话按 `partSizeBytes` 逐片 PUT 后 `complete`。
- 上传失败时错误信息会附带可用的 `--resume <uploadId>` 提示。
- 下载流式写入本地文件；`--resume` 在服务端返回 `206` 时追加写入，返回 `200` 时覆盖重下。

## 4. 回收站、版本、分享与同步

```bash
# 回收站列表
cloudfile cli trash
# 移入回收站 / 恢复
cloudfile cli remove file <fileId>
cloudfile cli restore file <fileId>
# folder 同理：remove folder <folderId> / restore folder <folderId>

# 版本历史与恢复旧版本（生成新当前版本）
cloudfile cli versions <fileId>
cloudfile cli restore-version <fileId> <versionId>

# 创建公开只读分享链接（可选 --expires ISO8601）
cloudfile cli share file <fileId> --expires 2027-01-01T00:00:00Z

# 同步快照 / 游标增量（输出 JSON，包含 nextCursor/hasMore）
cloudfile cli sync <spaceId>
cloudfile cli sync <spaceId> --cursor "<cursor>" --limit 100
```

公开分享 CLI/aria2 下载可直接使用返回的 `/api/v1/public/shares/{token}/download` 或 Web 边缘 `/s/{token}/download`（见 [共享操作指南](Sharing-Guide.md)）。

## 5. 退出码与脚本

- 成功退出码 `0`；HTTP/网络/校验错误退出码非 `0`，错误信息输出到 stderr（含 HTTP 状态与服务端 `error.message`）。
- 列表命令输出制表符分隔字段，便于 `awk`/脚本处理；复杂对象输出 pretty JSON。
- 演示/开发栈：`sudo docker compose exec -T api cargo run -p cloudfile -- cli ...`。
