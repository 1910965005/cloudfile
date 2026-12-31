# cloudfile-cli 架构、接口与开发规范（v0.1）

| 项目 | 内容 |
| --- | --- |
| 文档状态 | 当前有效设计（CLI-1 ~ CLI-5 首期实施基线） |
| 日期 | 2026-12-26 |
| 关联文档 | [架构设计](architecture.md)、[API 契约与接口规范](api-contract.md)、[设计与工程标准](design-standards.md)、[CLI 使用指南](wiki/CLI-Guide.md)、[项目详细规划](project-planning.md) |
| 定位 | `cloudfile-cli` 是独立发布的官方自动化/脚本客户端，也是未来桌面端/移动端同步与传输引擎的前身 |

## 1. 目标与非目标

### 1.1 目标

1. **独立 CLI**：`crates/cloudfile-cli` 生成独立二进制 `cloudfile-cli`，不依赖服务端 crate/数据库/对象存储 SDK，只通过公开 REST API 与 API Token 工作。
2. **自动发现**：`cloudfile cli ...` 自动寻找并执行 `cloudfile-cli`，兼容已有服务端二进制入口。
3. **rclone 式工程体验**：提供配置文件/profile、临时 Token 覆盖、`--dry-run`、`--json`/`--quiet`、脚本友好输出与退出码、批量/递归传输、本地同步。
4. **稳定性优先**：所有命令都有明确退出码/错误信息；网络请求支持超时与重试；传输支持断点续传、并发分片与校验；集成测试覆盖真实 API 路径。
5. **同步引擎前身**：本地状态 + 快照/增量游标 + 文件传输核心可被未来桌面端/移动端复用。
6. **三平台首发**：Android（Termux 原生构建或 NDK 交叉编译）、Windows（MSVC/GNU）、Linux（GNU/musl）；不依赖平台特定库。

### 1.2 非目标（当前阶段）

- 不做后台常驻系统服务/文件系统挂载（`mount`/FUSE/WinFsp 为后续桌面端评估项）。
- 不做 OIDC 浏览器登录/设备授权流（后端当前无设备授权接口；CLI 使用 API Token，临时参数或配置文件）。
- 不直连 PostgreSQL/S3；所有操作经 API 并按后端权限/配额/审计/回收站/版本规则执行。
- 不把未实现能力伪装成已支持（如删除远端递归目录、实时双向冲突合并、Android GUI 等会明确标注）。

## 2. 拆分与自动发现设计

### 2.1 Crate 边界

```text
crates/cloudfile/       服务端（api/worker/WebDAV 令牌等）——不再包含 cli 实现源码
crates/cloudfile-cli/   独立 CLI：lib + bin cloudfile-cli
  src/main.rs           参数解析、错误→退出码、顶层调度
  src/config.rs         配置文件/profile/token 解析；0600 权限；原子写
  src/client.rs         HTTP 客户端：超时、重试、TLS、JSON、流式下载、预签名直传
  src/error.rs          统一错误与退出码映射
  src/output.rs         输出格式（TSV/JSON/quiet）与进度/stderr
  src/commands/         命令实现（文件/传输/回收站/版本/分享/搜索/活动/文件请求/同步/诊断）
  src/transfer.rs       单次/分片、代理/直传、CRC64NVME、并发、断点续传
  src/sync.rs           本地同步状态机：pull/push/status/watch
  tests/                集成测试（真实 API/契约/CLI 行为）
```

`cloudfile-cli` **不依赖 `cloudfile` 服务端 crate**；`cloudfile` 也不依赖 `cloudfile-cli` 编译期依赖（只在运行时按名称查找可执行文件）。

### 2.2 `cloudfile cli` 自动发现

执行 `cloudfile cli ...` 时，父二进制按以下顺序寻找 `cloudfile-cli`：

1. 环境变量 `CLOUDFILE_CLI_BIN` 指定的路径；
2. 当前 `cloudfile` 可执行文件同目录下的 `cloudfile-cli`（Windows 为 `cloudfile-cli.exe`）；
3. 当前进程 `PATH` 中第一个可执行 `cloudfile-cli`（Windows 兼容 `.exe`/PATHEXT 基本形式）。

找到后透传 `cli` 之后的全部原始参数与标准输入/输出/错误，并原样返回子进程退出码。不存在时输出明确错误并返回非 0：

```text
cloudfile-cli executable not found; build it with `cargo build -p cloudfile-cli` or set CLOUDFILE_CLI_BIN
```

该机制同时支持开发环境（`target/debug/` 同目录）与生产镜像/安装包（同目录打包）。

## 3. 配置、Token 与优先级

### 3.1 配置文件位置

解析顺序：

1. `--config <path>`；
2. 环境变量 `CLOUDFILE_CONFIG`；
3. 平台默认路径：
   - Linux / Android(Termux)：`$XDG_CONFIG_HOME/cloudfile/config.json`，否则 `~/.config/cloudfile/config.json`；
   - Windows：`%APPDATA%\cloudfile\config.json`，否则 `%USERPROFILE%\.config\cloudfile\config.json`。

配置文件为 JSON（v1），Unix 创建时设置 `0600` 权限（目录 0700），写入使用临时文件 + 原子 rename：

```json
{
  "version": 1,
  "default_profile": "default",
  "profiles": {
    "default": {
      "api_url": "https://drive.example.com",
      "token": "cfat_xxx",
      "default_space": "019b...",
      "timeout_seconds": 300,
      "retries": 3
    },
    "work": { "api_url": "https://work.example.com", "token": "..." }
  }
}
```

### 3.2 Token 来源与优先级

> 凭据解析顺序（高 → 低）：`--token` / `--token-stdin` > 环境变量 `CLOUDFILE_API_TOKEN` > 当前 profile 的 `token`。

- 临时指定：`--token <TOKEN>`、`--token-stdin`（从 stdin 读取，适合 CI/脚本避免命令行历史泄露）、`CLOUDFILE_API_TOKEN`。
- 配置文件：`cloudfile-cli config set --api-url ... --token ...`（或交互式/标准输入）；后续 `cloudfile-cli ...` 自动读取。
- `--profile <name>` / `CLOUDFILE_PROFILE` 选择 profile；`--api-url` / `CLOUDFILE_API_URL` 覆盖 API 地址。
- 所有命令禁止打印完整 Token/密码：`config get` 只输出 `tokenSet`/前后缀或掩码；请求日志不得包含 Authorization/密码。

### 3.3 配置命令

| 命令 | 说明 |
| --- | --- |
| `config path` | 输出当前生效配置文件路径 |
| `config list` | 列出 profile（不含明文 Token） |
| `config get [--profile]` | 查看 profile（Token 掩码） |
| `config set [--profile] [--api-url] [--token] [--token-stdin] [--default-space] [--timeout] [--retries] [--make-default]` | 创建/更新 profile；`--token` 也可由环境变量提供 |
| `config use <profile>` | 设置默认 profile |
| `config remove <profile>` | 删除 profile（不允许删除最后一个/默认需先切换） |

## 4. 目标（Space/Path）模型

CLI 命令支持稳定 ID 与 rclone 风格路径两种引用：

- **空间引用** `<space>`：space UUID 或唯一空间名称（先按 UUID 解析，失败时列 `/api/v1/spaces` 按名称精确匹配；重名报错要求使用 UUID）。
- **目标引用 `<target>`**：
  - UUID：直接作为文件或目录 ID；
  - `<space>:<path>`：在指定空间中解析路径（如 `work:docs/2026/report.pdf`）；
  - `default:path` / `personal:path` 保留别名：解析到 profile `default_space`、个人空间或唯一空间；
  - `/path` 或默认空间下的相对路径：使用 `--space`、profile `default_space`、当前用户个人空间（`kind=personal`）或唯一匹配空间；无法确定时返回用法错误；
  - 路径解析走 `GET /api/v1/spaces/{space_id}/folders/resolve?path=`；文件路径回退到父目录条目精确匹配，不复制后端权限/越界规则。
- **目录路径**：空路径/`/` 表示空间根目录；`mkdir` 自动创建缺失父目录，`-p/--parents` 保留兼容，旧父目录 ID 参数为 `--parent-id`。
- **通配/递归**：递归上传/下载/同步由 CLI 本地遍历实现；服务端仍逐个节点执行权限/配额/审计。

## 5. 全局选项与脚本契约

### 5.1 全局选项

```text
--api-url <URL>        API 基地址（env CLOUDFILE_API_URL）
--token <TOKEN>        API Token（env CLOUDFILE_API_TOKEN）
--token-stdin          从标准输入读取 API Token
--profile <NAME>       配置 profile（env CLOUDFILE_PROFILE；默认 default）
--config <PATH>        配置文件路径（env CLOUDFILE_CONFIG）
--json                 输出完整 JSON / NDJSON（错误仍写 stderr）
--detail, -l           输出详细表格/字段（默认简洁人类可读）
--quiet, -q            减少非必要输出
--verbose, -v          输出请求/传输诊断到 stderr
--no-progress          禁用进度输出（非 TTY 默认禁用）
--dry-run              只打印将执行的操作，不产生远端/本地写副作用
--timeout <SECONDS>    HTTP 请求超时/流帧超时（默认 300）
--retries <N>          临时错误最大重试次数（默认 3）
```

全局选项可放在子命令前或后（Clap `global = true`）。

### 5.2 输出约定

- **v0.3.0 起默认输出简洁人类可读**：如 `ls` 只输出名称（目录带 `/` 且排在前面）、`spaces` 输出 `name (kind)`；具体命令遵循“默认信息足够、`--detail` 展开、`--json` 给脚本”的原则。
- `--detail`/`-l`：输出详细表格或字段（如 `ls` 的 TYPE/SIZE/UPDATED/ID/NAME、`stat` 追加 tenantId/blobId 等）。
- `--json`：单对象输出格式化 JSON；列表输出 JSON 数组（或按命令 NDJSON 流式行）；字段使用 API camelCase，不重命名。
- 进度/诊断信息只写 **stderr**；stdout 永远只包含结果，便于管道。
- `--quiet` 抑制成功提示（TSV/JSON 结果仍输出）；`--verbose` 可输出 HTTP 方法/路径/状态（脱敏，不输出 Token）。

### 5.3 退出码

| 退出码 | 含义 |
| --- | --- |
| `0` | 成功 |
| `1` | 一般错误 / 未分类 |
| `2` | 参数/用法/配置格式错误（Clap 与本地校验） |
| `3` | 认证或授权失败（HTTP 401/403） |
| `4` | 资源不存在（HTTP 404） |
| `5` | 冲突/状态不满足（HTTP 409/410/412/416/413） |
| `6` | 网络/连接/超时错误 |
| `7` | 本地文件 I/O 错误 |
| `8` | 服务端错误（HTTP 5xx 或意外状态） |
| `9` | 校验/完整性失败（checksum、大小、同步冲突等） |

错误消息格式：`error: <message> (http <status>[, code <code>])` 写入 stderr；`--json` 不改变退出码规则。

## 6. 命令与 API 接口映射

所有接口以 [OpenAPI](../openapi/openapi.json) 与 [API 契约](api-contract.md) 为准；CLI 维护静态契约覆盖测试，确保使用的路径都在 OpenAPI 中。

### 6.1 身份、空间、诊断与配置

| 命令 | API |
| --- | --- |
| `whoami` | `GET /api/v1/auth/me` |
| `doctor` | `GET /healthz`、`/api/v1/system/info`、`/api/v1/auth/me`、`/api/v1/system/capabilities`、`/api/v1/spaces` |
| `spaces` | `GET /api/v1/spaces` |
| `config *` | 本地文件操作（可选校验 `GET /api/v1/auth/me`） |
| `completion <shell>` | 本地生成 bash/zsh/fish/powershell 补全 |

### 6.2 元数据与目录

| 命令 | API |
| --- | --- |
| `ls [target] [path] [--folder <id>]` | `GET /api/v1/spaces/{id}/entries` 或 `GET /api/v1/folders/{id}/entries`；无参数时默认空间根；兼容 `ls <space> <path>` |
| `stat <target>` | `GET /api/v1/folders/{id}`、`GET /api/v1/files/{id}`、`GET /api/v1/folders/{id}/path`；支持 `default:path` |
| `mkdir [-p] <path...> [--parent-id <id>] [--space <space>]` | `POST /api/v1/spaces/{id}/folders`；自动创建缺失父目录 |
| `rename <target> <newName>` | `PATCH /api/v1/files/{id}` 或 `PATCH /api/v1/folders/{id}` |
| `move <target> <dest>` | `POST /api/v1/files/{id}/move` 或 `POST /api/v1/folders/{id}/move`（同空间；目标为目录 `<space>:<path>` 或 ID） |
| `copy <target> <dest> [--name] [--conflict fail\|rename] [--wait]` | 文件：`POST /api/v1/files/{id}/copy`；文件夹：`POST /api/v1/folders/{id}/copy`（202 job）；`GET /api/v1/copy-jobs/{id}`、`POST /api/v1/copy-jobs/{id}/cancel` |
| `copy-job <jobId>`、`copy-cancel <jobId>` | `GET /api/v1/copy-jobs/{id}`、`POST /api/v1/copy-jobs/{id}/cancel` |
| `search <query> [filters]` | `GET /api/v1/search` |
| `activity [filters]` | `GET /api/v1/activity` |

### 6.3 上传与下载

| 命令 | API |
| --- | --- |
| `upload <local...> [<remote-dir>] [--to <space>:<path>] [--space <space> --dest <path>] [--parent] [--name] [--target-file] [--resume <uploadId>] [--mode auto\|proxy\|direct] [--transfers N]` | `POST /api/v1/spaces/{id}/uploads`；代理 `PUT /uploads/{id}/content`、`PUT /uploads/{id}/parts/{n}`；直传 `POST .../content/presign`、`POST .../parts/{n}/presign` + S3 预签名 PUT；`GET /uploads/{id}`、`GET /uploads/{id}/parts`、`POST /uploads/{id}/complete` |
| `download <target> [output-dir] [--output-file <path>] [--resume] [--transfers N]`（默认目录语义并自动创建；同名末段按精确路径） | 文件：`GET /api/v1/files/{id}/content`（Range）；文件夹递归：`GET /api/v1/folders/{id}/entries` + 逐文件下载；`stat` 解析目标 |
| `download-version <target> <versionId> <output> [--resume]` | `GET /api/v1/files/{id}/versions/{version_id}/download` |

传输引擎细节见 §7。

### 6.4 回收站与版本

| 命令 | API |
| --- | --- |
| `trash`（无子命令） | `GET /api/v1/trash` |
| `trash purge <file\|folder> <id>... [--wait]` | `POST /api/v1/trash/purge`（202）+ `GET /api/v1/trash/batches/{id}` |
| `trash restore <file\|folder> <id>... [--wait]` | `POST /api/v1/trash/restore`（202）+ batch 查询 |
| `trash clear [--wait]` | `DELETE /api/v1/trash`（202）+ batch 查询 |
| `trash batch <batchId>` | `GET /api/v1/trash/batches/{id}` |
| `remove <file\|folder> <target>...` | `DELETE /api/v1/files/{id}` 或 `DELETE /api/v1/folders/{id}`（移入回收站） |
| `restore <file\|folder> <id>` | `POST /api/v1/trash/{type}/{id}/restore` |
| `versions <target>` | `GET /api/v1/files/{id}/versions` |
| `restore-version <target> <versionId>` | `POST /api/v1/files/{id}/versions/{version_id}/restore` |
| `delete-version <target> <versionId>` | `DELETE /api/v1/files/{id}/versions/{version_id}` |
| `download-version` | `GET /api/v1/files/{id}/versions/{version_id}/download` |

### 6.5 公开分享

| 命令 | API |
| --- | --- |
| `share create <file\|folder> <target> [--expires] [--password] [--max-views] [--max-downloads] [--pinned-version]` | `POST /api/v1/nodes/{type}/{id}/share-links`（201，明文 token 仅一次） |
| `share list <file\|folder> <target>` | `GET /api/v1/nodes/{type}/{id}/share-links` |
| `share revoke <linkId>` | `DELETE /api/v1/share-links/{id}` |
| `share stats [--limit] [--offset]` | `GET /api/v1/shares/public-links` |
| `share unlock <token> --password` | `POST /api/v1/public/shares/{token}/unlock`（输出短期访问 token/过期时间，不打印密码） |

### 6.6 文件请求、目录/成员（按需）

| 命令 | API |
| --- | --- |
| `file-requests list <space>` | `GET /api/v1/spaces/{id}/file-requests` |
| `file-requests create <space> --folder <id> --title <text> [--description] [--expires] [--max-files] [--max-total-bytes] [--max-file-bytes] [--allowed-content-types a,b]` | `POST /api/v1/spaces/{id}/file-requests`（201，返回一次 token 与 `/r/{token}`） |
| `file-requests get <id>`、`file-requests revoke <id>` | `GET /api/v1/file-requests/{id}`、`DELETE /api/v1/file-requests/{id}` |
| `directory users [q]`、`directory teams [q]` | `GET /api/v1/directory/users|teams` |
| `members list <space>`、`members set <space> <user> <role>`、`members remove <space> <user>` | `GET /api/v1/spaces/{id}/members`、`PUT/DELETE /api/v1/spaces/{id}/members/{user_id}` |

### 6.7 同步接口（原始与本地同步）

| 命令 | API / 行为 |
| --- | --- |
| `sync snapshot <space> [--limit] [--page-token]` | `GET /api/v1/spaces/{id}/sync/snapshot`，输出 JSON |
| `sync changes <space> [--cursor] [--limit]` | `GET /api/v1/spaces/{id}/changes`，输出 JSON |
| `sync pull <space> <localDir> [--state <path>] [--delete] [--dry-run]` | snapshot/changes → 本地状态文件名 `.cloudfile-sync.json`（或 `--state`），下载增量/变更文件 |
| `sync push <space> <localDir> [--dest <path>] [--state <path>] [--conflict skip\|overwrite\|rename] [--delete] [--transfers N] [--dry-run]` | 本地遍历 + 远端 snapshot 对照 → 创建目录/上传新文件/上传新版本；`--delete` 将远端多余文件/文件夹移入回收站 |
| `sync status <space> <localDir> [--state]` | 读取本地状态文件并输出空间、游标、节点数、上次同步时间 |
| `sync watch <space> <localDir> [--state] [--interval <sec>] [--once] [--delete]` | 轮询增量并拉取；`--once` 执行一轮；Ctrl-C 优雅退出 |

本地同步状态 JSON 结构见 §8。

## 7. 传输引擎设计

### 7.1 上传

1. 大小/类型推断；`--mode auto` 默认使用服务端策略：`auto` 不指定 preferredMode → 服务端默认 proxy；`direct` 明确请求直传并 `allowFallback=true`（服务端允许时直传，不可用回退 proxy）；`proxy` 强制中转。
2. 上传会话创建：`sizeBytes`、`parentId`、`name`、`contentType`、`targetFileId`；`--resume` 时先 `GET /uploads/{id}` 校验大小与状态，不重复创建。
3. 策略：
   - `single`：代理 PUT `/uploads/{id}/content`；直传先 `POST .../content/presign`（带 CRC64NVME Base64 大端校验和），再按返回 method/url/headers 发起无 Authorization 的预签名 PUT。
   - `multipart`：先 `GET /uploads/{id}/parts` 获取已完成分片（续传跳过）；按 `--transfers` 并发（默认 1，最大 8）上传缺失分片；代理 PUT `/uploads/{id}/parts/{n}`；直传逐分片 `POST .../parts/{n}/presign`（带 CRC64NVME Base64）后预签名 PUT；每片补齐后 `POST .../complete`。
4. 校验：直传单次/分片均计算 CRC64NVME Base64 大端校验和并绑定到预签名 URL；代理上传由服务端独立校验，CLI 验证返回文件大小；下载完成校验远端大小。
5. 重试：GET/PUT/HEAD 等幂等请求与直传 PUT 按 `--retries` 指数退避（429 尊重 Retry-After）；POST 创建会话不自动重试；失败消息附带 uploadId 以便 `--resume`。
6. 并发/递归：多文件/目录上传使用 `--transfers` 并发调度（默认 1，--transfers 可调），目录保留相对路径并自动创建远端父目录；`--dry-run` 只列出将上传/跳过的文件。
7. 进度：非 TTY 默认关闭；stderr 输出分片/文件进度，不污染 stdout。

### 7.2 下载

- 文件下载流式写盘；`--resume` 读取本地已有字节数发送 `Range: bytes=N-`，206 追加、200 覆盖；416 提示本地可能已完成；校验最终大小。
- 文件夹递归：`stat` 解析类型 → 递归列举目录 → 创建本地目录 → 逐文件下载（`--transfers` 可并发）；`--dry-run` 只显示计划。
- 下载历史版本使用同一流式实现（版本下载接口）。

## 8. 本地同步引擎设计

### 8.1 状态文件

默认位于本地目录 `.cloudfile-sync.json`（`--state` 可覆盖）：

```json
{
  "version": 1,
  "spaces": {
    "<spaceId>": {
      "remote_root": "/optional/subpath",
      "generation": 3,
      "cursor": "<opaque base64url cursor for v2:3:42>",
      "last_sync_at": "2026-12-26T00:00:00Z",
      "local_files": {
        "docs/report.pdf": { "size_bytes": 123, "modified_secs": 1798243200, "modified_nanos": 0 }
      },
      "nodes": {
        "<nodeId>": {
          "kind": "file",
          "name": "report.pdf",
          "parent_id": "<folderId>",
          "size_bytes": 123,
          "content_type": "application/pdf",
          "blob_id": "<blobId>",
          "updated_at": "2026-12-26T00:00:00Z"
        }
      }
    }
  }
}
```

状态文件不保存 Token/密码/文件内容；同步引擎按 `parent_id` 从远端目录树计算相对路径，忽略未知父节点（根或共享边界安全跳过）。

### 8.2 Pull 算法

1. 无状态/显式重置：分页拉取 snapshot（`limit=1000`，跟随 `nextPageToken`）重建节点表与游标；否则从保存 cursor 拉取 changes（`hasMore` 循环）；`410 sync_reset_required` 自动降级全量 snapshot 重建。
2. 应用 upsert/delete 到内存节点表；计算相对路径；对文件节点：本地文件不存在/大小不同/远端 `blob_id`/`updated_at` 与状态不同（或 `--force` 未实现则至少 mismatch）→ 流式下载到临时文件后原子 rename，避免半截文件。
3. `--delete`：仅删除状态中已跟踪且远端已不存在的本地文件/空目录；绝不删除状态外的用户文件。
4. 写回新状态（原子写），输出摘要（下载/删除/跳过数量）。

### 8.3 Push 算法

1. 读取本地目录（忽略 `.cloudfile-sync.json` 及隐藏状态文件），计算相对路径与文件大小/mtime。
2. 获取远端 snapshot 建立路径 → 节点映射（包含目录）；如无 snapshot 可先 pull。
3. 逐文件决策：
   - 远端不存在：创建缺失父目录后上传新文件；
   - 远端存在且大小/状态未变化（状态记录匹配）：跳过；
   - 远端存在且本地变化：`--conflict overwrite`（默认）创建新版本（`targetFileId`）；`skip` 跳过；`rename` 以新名称创建；
   - 远端已变化但本地未变：默认跳过或按 conflict 策略处理；
   - 本地目录在远端缺失：创建目录。
4. `--delete`：远端存在但本地不存在的已跟踪文件/目录移入回收站（谨慎操作，dry-run 可预演）。
5. 完成后重新拉取 snapshot 更新状态游标与节点表；输出摘要（上传/更新/跳过/删除/失败）。

### 8.4 Watch / Status

- `status`：读取状态文件，显示空间、远端根、generation/cursor、跟踪节点数、上次同步时间；文件损坏/不存在给出明确错误。
- `watch`：启动时执行一次 pull；随后按 `--interval` 轮询 `changes` 应用增量（`--once` 执行一轮退出）；遇到网络错误指数退避并继续；Ctrl-C 退出并保留状态文件。当前为轮询模式（不依赖 SSE 长连接，跨平台简单稳定）；后续可增加 SSE 唤醒优化。

## 9. 错误处理、重试与安全

- HTTP 错误解析 `{error:{code,message}}`；退出码按 §5.3 映射；`410 sync_reset_required` 在同步中自动恢复，在原始 `sync changes` 命令中作为冲突错误返回。
- 重试仅用于幂等/安全请求：GET/HEAD/PUT/DELETE 与预签名 PUT；POST 不自动重试（避免重复创建资源/分享链接）；429 读取 `Retry-After`（秒）；最大重试次数 `--retries`。
- `--token-stdin` 读取后立即使用；不写入日志/输出；配置文件权限 0600；`--json`/`--verbose` 输出脱敏。
- 不访问未授权空间/节点；路径解析依赖后端权限边界；分享密码只通过 `--password`/`--password-stdin`？首期 `--password`（避免输出）；`config get` 不返回明文。
- `--dry-run` 对本地同步/上传/下载/删除/回收站清理只读预演，不发送写请求。

## 10. 三平台构建与发布

| 平台 | 目标 triple（建议） | 构建方式 |
| --- | --- | --- |
| Linux x86_64 | `x86_64-unknown-linux-gnu` / `x86_64-unknown-linux-musl` | GitHub `ubuntu-latest` 原生构建；musl 静态便于服务器分发 |
| Linux aarch64 | `aarch64-unknown-linux-gnu` / `aarch64-unknown-linux-musl` | 交叉工具链/cross 或 CI matrix |
| Windows x86_64 | `x86_64-pc-windows-msvc` / `x86_64-pc-windows-gnu` | GitHub `windows-latest` 原生构建 |
| Android aarch64 | `aarch64-linux-android`（Termux 原生可用 `cargo build --release`） | 方案 A：Android/Termux 内安装 Rust 后原生编译；方案 B：Linux 上使用 Android NDK + `cargo-ndk`/linker 交叉编译 |

- CLI 仅使用 Rust 纯安全代码（`#![forbid(unsafe_code)]`）与纯 Rust TLS（rustls），不依赖 OpenSSL/平台原生库，降低 Android/Windows 交叉构建复杂度。
- `rustls` 根证书使用 `webpki-roots` 或 `rustls-native-certs`？当前服务端依赖 `hyper-rustls` 默认；CLI 使用 `HttpsConnectorBuilder::with_native_roots()`；在 Android Termux/Windows 原生有系统根证书；后续可切 `webpki-roots` 提高静态可移植性（需评估）。
- 发布产物：压缩包+校验和（`SHA256SUMS`）；GitHub Release 由 tag 触发；文档提供 Termux 上直接 `cargo build -p cloudfile-cli --release` 与 NDK 交叉编译步骤。
- 配置文件路径在三平台遵循各自约定；Windows 路径分隔符由 `PathBuf` 处理。

## 11. 测试与质量门禁

1. **单元测试**：配置优先级/掩码、退出码映射、路径/URI 解析、Content-Type、CRC64NVME 向量、重试/退避、同步状态计算。
2. **集成测试**：
   - `crates/cloudfile-cli/tests/`：本地 Mock HTTP 服务（axum/hyper）验证参数、重试、并发、流式下载、直传预签名请求、退出码与 stdout/stderr 约定；
   - 真实 API 集成：利用 `cloudfile` 路由 + 临时 PostgreSQL/RustFS（SQLx test）启动本地 HTTP 服务，运行 **真实 `cloudfile-cli` 二进制** 验证 whoami/config/spaces/ls/mkdir/upload（单次/分片/直传/续传）/download（含 Range）/stat/rename/move/copy/trash/versions/share/search/activity/file-requests/sync pull+push+status/changes/410 reset；
   - `cloudfile cli` 自动发现：测试 `cloudfile` 二进制通过同目录/环境变量找到 `cloudfile-cli` 并透传退出码。
3. **契约测试**：CLI 使用的 API 路径必须全部出现在 `openapi/openapi.json`；新增路径需同步 OpenAPI 契约。
4. CI 门禁：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、全量 `cargo test --workspace --all-targets`（含 CLI 集成测试）、现有 RustFS 兼容与 Web 测试/构建、OpenAPI/Web schema 漂移检查。
5. 发布前：三平台（或 Linux/Windows CI）构建 `cloudfile-cli` release 二进制，检查 `--help`/`--version`/`doctor`/`completion`。

## 12. 阶段交付与验收（CLI-1 ~ CLI-5）

| 阶段 | 范围 | 验收 |
| --- | --- | --- |
| CLI-1 工程稳定与脚本友好 | 独立 crate/binary；`cloudfile cli` 自动发现；配置文件/profile；Token 优先级（临时/配置）；`--json/--quiet/--verbose/--no-progress/--dry-run/--timeout/--retries`；退出码；doctor/config/completion；基础集成测试 | 独立编译；`cloudfile cli --help` 转交；配置读写 0600；脚本可解析输出/退出码；CI 通过 |
| CLI-2 API 对齐文件操作 | 路径/空间解析；stat/rename/move/copy/copy-job/copy-cancel；trash 批量/清空；版本下载/删除；share M11 完整；search/activity/file-requests/directory/members | 所有命令有集成测试覆盖成功/失败/权限/404/409；契约覆盖测试通过 |
| CLI-3 传输引擎 | 上传 auto/proxy/direct、CRC64NVME 直传、分片并发、重试/续传、递归上传/下载、dry-run、下载 Range 续传、`--transfers` | 代理/直传单次/分片/续传/并发/失败重试集成测试；校验连接/大小；中断后 `--resume` 成功 |
| CLI-4 本地同步引擎 | sync pull/push/status/watch；状态文件；快照分页+增量游标；410 重同步；`--delete`/`--conflict`；`--dry-run` | 真实 API 集成：pull 初始/增量/删除、push 新文件/更新版本/目录/冲突、watch --once、状态持久化与损坏处理 |
| CLI-5 契约驱动与生态 | OpenAPI 路径覆盖测试；doctor 兼容检查；三平台构建文档/脚本/CI；completion；release 说明 | 契约测试防止路径漂移；Linux/Windows（及 Android 文档/Termux）构建说明可复现；发布记录 |

## 13. 当前已知限制（首期明确标注）

- 不做后台守护进程/挂载；`sync watch` 为轮询模式，无文件系统事件监听/SSE 长连接。
- Push 不执行本地删除同步以外的冲突合并（不做三方文本合并）；`--delete` 会将远端多余节点移入回收站，需显式开启。
- 不做 OIDC 设备登录；Token 由 Web API Token 页面创建。
- 同步状态文件为 JSON，单文件状态；超大目录一次性载入内存（后续可评估 SQLite/分片状态）。
- Android 交付以 Termux 原生编译与 NDK 交叉说明为主，不提供 GUI/Play 安装包。

## 14. 文档与契约维护

- 新 API 使用：先登记到 [API 契约与接口规范](api-contract.md)/OpenAPI，再在 CLI 中实现并补集成测试。
- CLI 行为/选项/退出码/配置格式变化同步更新本文件与 [Wiki CLI 指南](wiki/CLI-Guide.md) 与 [发布说明](wiki/Release-Notes.md)。
- 每次版本发布记录三平台构建产物与验证结果；不得把待实现命令写入“已实现”列表。
## 15. 交互式 Shell、登录与视觉体验（CLI-6 ~ CLI-8 实现基线）

### 15.1 `shell` 交互式 Shell（CLI-6）

- 入口：`cloudfile-cli shell [--profile NAME] [--no-color] [--no-highlight] [--no-history]`。
- 仅允许在 TTY 中启动；非 TTY 返回用法错误并提示使用普通子命令。启动需要已有可用 profile/token（先 `login` 或 `config set`）。
- 使用 `reedline` 提供行编辑、历史、补全菜单、语法高亮、hint 与 validator；若某平台依赖不可用则回退 `rustyline`。
- 提示符：`<displayName>@<space>:<path> $`；非默认 profile 显示 `<displayName>@<profile>/<space>:<path> $`；`displayName` 为空回退本地用户名。
- 会话状态：`profile`、`api_url`、`displayName`、`current_space`、`current_path`、`previous_path`。
- 初始空间：profile `default_space` → 个人空间 → 第一个可用空间。启动时调用 `/auth/me` 与 `/spaces`。
- 内置命令：`cd`（支持 `..`、`/`、`-`）、`pwd`、`use`、`spaces`、`clear`、`history`、`help`、`exit`/`quit`、`whoami`、`doctor`、`profile <name>`。
- 远程路径解析：相对路径基于 `current_space + current_path`；`/path` 为当前空间根；`space:path` 或 UUID 显式跨空间；`upload` 本地路径保持本地文件系统语义。
- 输出契约：**shell 默认/`--detail`/`--json` 输出与非 shell 完全一致**，不给 stdout 结果注入 ANSI 颜色。v0.3.0 起默认输出简洁人类可读（`ls` 只输出名称，目录带 `/` 且置前），`--detail` 输出详细表格，`--json` 输出完整 JSON；`ll` 等价于 `ls --detail`。
- 历史：配置目录旁 `history`，权限 `0600`，默认 2000 条、去重、忽略前导空格、Ctrl-R 搜索；包含 `--token`、`--token-stdin`、`--password` 等敏感参数的命令不落盘；`--no-history` 禁用。
- 补全：仅命令/子命令、选项/flag、枚举值、profile 名、space 名（shell 启动/`spaces`/`use` 后刷新内存列表）；**不做远程/本地文件与目录路径补全**，不做 Tab 网络请求或目录缓存。
- 命令失败不退出 shell；Ctrl-C 输入态清空当前行，执行态取消当前命令并返回提示符；Ctrl-D 空行退出。
- 第一版明确不支持：管道 `|`、重定向 `>`、`!cmd` 本地命令执行、shell rc/alias。

### 15.2 语法高亮、错误高亮与输出（CLI-7）

- 新增全局 `--color auto|always|never` 与 `--no-color`；`auto` 仅在 TTY、未设置 `NO_COLOR`、`TERM != dumb` 时启用。`--json` 永不输出 ANSI；非 TTY 的 TSV 保持纯文本。
- 语法高亮只作用于 shell 输入行：已知命令/子命令绿色，未知命令红色，选项黄色，字符串青色，数字/UUID 黄色，未闭合引号/括号红色并进入 validator 不完整状态；hinter 显示灰色提示。
- `CliError` 扩展可选 `code` 与 `hint`。非 TTY 保持现有纯文本错误格式和退出码；TTY/stderr 使用 `error[CODE]: ...` 着色并显示 `help: ...` 提示（401→login、403 scope→重新登录/doctor、404→检查目标、409→冲突选项、429→稍后重试、网络→doctor）。
- 明确不做主题系统、结果 stdout 语法着色、shell 自动表格化；这些后续评估。

### 15.3 `login` / `logout` 与设备授权（CLI-8）

- 命令：
  - `cloudfile-cli login --api-url URL [--profile NAME] [--no-browser]`：Device Authorization Grant。
  - `cloudfile-cli login --api-url URL --token TOKEN [--profile NAME]`。
  - `cloudfile-cli login --api-url URL --token-stdin [--profile NAME]`。
  - `cloudfile-cli logout [--profile NAME]`：清除 profile token，保留 URL 等字段。
- 浏览器流程：`POST /api/v1/auth/device/authorize` → 打开/打印 `verificationUriComplete` → Web 登录后在 `/device` 页面批准/拒绝 → CLI 轮询 `POST /api/v1/auth/device/token` → 成功后调用 `/api/v1/auth/me` 校验并保存 profile。
- Token 默认：scopes `spaces:read`、`spaces:write`，有效期 30 天，名称 `cloudfile-cli (<hostname>)`；明文只在 exchange 响应返回一次；CLI 保存在 `0600` 配置文件（keyring 后续）。登录失败不覆盖已有 profile；token 不打印、不写入历史。
- 浏览器打开失败时始终打印完整 URL 与 user code；非 TTY 使用 Device Flow 时打印 URL 并等待或提示 `--token`。仅实现 Device Flow，不做 loopback PKCE。
- `doctor --json`、`whoami`、`spaces`、`login/logout` 均遵循现有 stdout/stderr/退出码约定。

### 15.4 验收与测试（CLI-6 ~ CLI-8）

- shell：tokenizer/引号、`cd`/`use`/`pwd`/`cd -`、profile 切换、prompt、历史脱敏与权限、补全候选（命令/flag/枚举/profile/space）、非 TTY 拒绝、Ctrl-C/退出。
- 颜色/错误：非 TTY 与 `--json`/TSV 无 ANSI 回归；`NO_COLOR`/`--color never`；高亮 snapshot；错误 hint 映射。
- 登录：Device Flow pending/approved/denied/expired/consumed/slow_down；scope 校验；限流；token 30 天过期；Web `/device` 登录跳转、Approve/Deny、Origin/CSRF 保护；OpenAPI/schema 同步；三平台交叉编译。

## 16. 输出精简与参数统一（CLI-9 / v0.3.0）

- **统一输出模型**：全局 `--detail`/`-l`，默认简洁人类可读，`--json` 完整机器可读（breaking change，旧 TSV 默认输出移除）；`ls` 目录优先并带 `/`，`spaces` 输出 `name (kind)`，`versions` 输出版本号/current/pinned/大小/时间，`trash` 保留 type/id/name，`search`/`activity`/`file-requests`/`directory`/`members`/`share`/`config`/`doctor` 均支持简洁默认 + `--detail` 表格 + `--json`。
- **stat 详情**：后端 `GET /api/v1/files/{id}` 增加 `versionCount`（`file_version` 计数）；CLI `stat` 默认 key/value 输出含 kind/name/id/spaceId/parentId/size/contentType/createdBy/createdAt/updatedAt/versionCount（文件夹含 childCount），`--detail` 追加 tenantId/blobId；`--json` 保留原字段。
- **上传语法统一（不保留旧写法）**：`upload <local...> --to <space>:<dir>` 或 `upload <local...> --space <space> --dest <dir>`；定位参数不再包含 space；先校验本地路径再解析远端；shell 内 `upload` 自动将相对 `--to` 解析到当前 space/cwd，未指定目标时上传到当前目录；结果默认 `uploaded <name>`，`--detail` 输出文件 ID/大小/mode/strategy/resumed 表格。
- **下载语义**：`download <target> [output-dir]`，默认输出目录 `./`；文件按文件名落盘；文件夹下载创建 `<output-dir>/<folder-name>/` 并保留内部层级；空文件夹创建目标目录并输出明确提示；`--detail` 输出明细表格，`--json` 增加 `folderName/output/empty` 字段。
- **错误/帮助**：上传错误提示正确语法与本地路径检查提示；后续可将 login 404 提示指向 API URL/服务端版本（当前 CLI 仍保留通用 404 hint，后续持续优化）。
- **v0.10.3 目标解析与体验收口**：默认空间优先个人空间，支持 `default:`/`personal:` 别名；`upload` 支持末尾位置目标并保留 `--to`；`download` 采用目录语义（自动创建目录、末尾 `/`/`/.`、同名末段精确路径、`--output-file` 改名）；`mkdir` 自动创建父目录与 `--parent-id`；`ls` 无参数默认空间根；帮助增加示例，shell 反斜杠路径保留。

## 17. v0.10 内核化、v2 同步状态与 SSE watch（规划）

> 状态：K0–K5 已实施并通过全量 CI；详细规范见 [v0.10 内核/CLI/Web 规划](v0.10-kernel-cli-web-plan.md)，验收见 [v0.10.0 验收](v0.10-acceptance.md)，决策见 [decisions.md](decisions.md) KD1–KD14。

- **内核库 + 外壳**：所有业务域编排（auth/account/config profile 模型/spaces/nodes/路径/上传下载/版本/回收站/share/file-requests/search/activity/directory/members/quota/system/admin/webhook/同步）迁入 `cloudfile-sdk`/`cloudfile-transfer`/`cloudfile-store`/`cloudfile-sync`/`cloudfile-client`；CLI 只保留 `args.rs`（clap）、`output.rs`/`color.rs`、`shell.rs`、退出码/错误渲染映射、配置路径与 0600/原子写文件实现、doctor 展示与 CLI 专属拼装。CLI 不再保留第二套 API/传输/同步/状态逻辑。
- **Crate 依赖**：`cloudfile-cli` 只依赖 `cloudfile-client`（聚合四个内核 crate）。内核禁止依赖服务端 crate、`clap`/`reedline`/`nu-ansi-term`、`axum`/`sqlx`/`rusqlite`；CI 边界脚本强制。
- **同步状态 v2（破坏性）**：文件仍为 `.cloudfile-sync.json`（或 `--state`），格式升级为 `version: 2` 新结构：顶层 `version`/`spaces`，空间含 `spaceId`/`remoteRootId`/`remoteRootPath`/`generation`/`cursor`/`lastSyncAt`/`nodes`/`localFiles`；`nodes` 按 `nodeId` 存 `kind`/`name`/`parentId`/`sizeBytes`/`contentType`/`blobId`/`versionNo`/`updatedAt`；`localFiles` 按相对路径存 `nodeId`/`sizeBytes`/`modifiedSecs`/`modifiedNanos`。移除旧 `nodeType` 别名；不读取 v1。检测到 v1 或未知版本时报错并提示 `sync pull --reset` 重新初始化（新增可选 flag），不自动迁移；写入仍临时文件 + 原子 rename，缺失/空文件视为空状态，未知字段忽略，损坏 JSON 不覆盖原文件。
- **SSE `watch`**：不新增 watch 参数；启动建立 `GET /api/v1/sync/events` SSE，收到 `change`/`access_changed` 触发 debounce pull（内部固定 250ms），保留固定周期轮询兜底；`--once` 不建立 SSE；SSE 404/断开/网络失败自动降级纯轮询并在 stderr 告警一次，不使命令失败；重连指数退避 1s→30s + 抖动；Ctrl-C/取消优雅退出；输出 JSON 仍为 `cycles/stopped/lastSummary`，`cycles` 按成功 pull 周期计数，日志写 stderr。
- **CLI 兼容与破坏性边界**：无明确收益时保留命令/help/默认/`--detail`/`--json`/退出码/配置/profile/Token 优先级/0600/自动发现/shell/传输语义；允许有明确收益的破坏性调整，必须在对应 PR 和兼容性对照记录中列出；同步状态 v1→v2 是本批次已确认的破坏性变更。K5 新增 golden fixtures 固化 help/输出/退出码/配置优先级/shell/sync v2/watch 新基线（UUID/时间戳/临时路径归一化），旧 CLI 对照记录随 PR 提交。
- **SQLite/内容缓存**：本批次只定义 trait/DDL/文档，不引入驱动、不实现 SQLite/内容缓存；CLI 使用 JSON v2 状态后端。
- **测试**：保留并运行 `cli_mock.rs`/`login_mock.rs`/`cli_api.rs`，新增内核级真实 API 集成测试、golden 输出/退出码/配置/shell/同步 v2/watch 测试；所有编译测试在 GitHub Actions（本地仅编辑/`rustfmt`/静态检查）。
