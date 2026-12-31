# cloudfile-cli 使用指南

> **v0.7.0 F3 状态**：标签、收藏、扁平评论、统一搜索（名称+可见标签+评论+收藏，不做内容全文检索）、统一权限/deny/过期/批量授权与 `include` 聚合已实现；新增迁移 `0021`–`0025`；标签/收藏/评论不进入公共 `sync_change`。详见 [当前状态](../STATUS.md)、[F3 验收](../f3-acceptance.md) 与 [API 契约](../api-contract.md)。


> 状态：独立 CLI **`cloudfile-cli`**（`crates/cloudfile-cli`）已从服务端剥离；`cloudfile cli ...` 会自动查找并转交 `cloudfile-cli`。本页覆盖 CLI-1 ~ CLI-8（含交互式 shell、设备授权登录、语法/错误高亮与体验优化），完整架构/接口/同步状态格式见 [cloudfile-cli 架构与接口规范](../cli-architecture.md)。

`cloudfile-cli` 是 cloudfile 的官方自动化/脚本客户端，也是未来桌面端/移动端同步与传输引擎的前身。它只通过公开 REST API 与 API Token 工作，不直连 PostgreSQL/对象存储。

## 1. 安装与启动

### 1.1 从源码构建

```bash
# 容器内构建（开发环境）
sudo docker compose exec -T api cargo build -p cloudfile-cli
# 产物位于容器内 /workspace/target/debug/cloudfile-cli

# release 构建（Linux/macOS/Android Termux/Windows）
cargo build -p cloudfile-cli --release
```

发布构建脚本：

```bash
scripts/build-cli.sh host             # 主机目标
scripts/build-cli.sh linux-musl       # Linux 静态 musl
scripts/build-cli.sh windows-gnu      # Linux 上交叉编译 Windows GNU（需 mingw 链接器）
scripts/build-cli.sh android-aarch64  # Android NDK 交叉编译（需 ANDROID_NDK_HOME/ROOT）
scripts/build-cli.sh android-termux   # 在 Android/Termux 内原生构建
```
`.github/workflows/release.yml` 在统一 `vX.Y.Z` tag 上同时构建 Linux x86_64、Windows x86_64、Android arm64-v8a CLI 产物、GHCR 镜像（`cloudfile`、`cloudfile-web`，linux/amd64）并创建 GitHub Release（含 `SHA256SUMS`）；`workflow_dispatch` 可做无推送构建验证。

构建后：

- 直接执行 `cloudfile-cli ...`
- 或执行 `cloudfile cli ...`：父二进制按 `CLOUDFILE_CLI_BIN` → 同目录 `cloudfile-cli(.exe)` → `PATH` 顺序自动寻找并转交（参数、stdin/stdout/stderr、退出码原样透传）。

开发栈示例：

```bash
# 查看帮助
sudo docker compose exec -T api cargo run -q -p cloudfile-cli -- --help

# 或构建后直接运行
sudo docker compose exec -T api ./target/debug/cloudfile-cli --help

# 通过服务端入口自动发现
sudo docker compose exec -T api ./target/debug/cloudfile cli --help
```

### 1.2 三平台首发说明

| 平台 | 构建方式 |
| --- | --- |
| Linux x86_64 / aarch64 | GitHub `ubuntu-latest` / 本机 `cargo build -p cloudfile-cli --release`；可用 `x86_64-unknown-linux-musl` 静态构建便于服务器分发 |
| Windows x86_64 | GitHub `windows-latest` 或本机 Rust 工具链执行 `cargo build -p cloudfile-cli --release`（生成 `cloudfile-cli.exe`） |
| Android aarch64 | 方案 A：在 Android/Termux 中安装 Rust 后原生 `cargo build -p cloudfile-cli --release`；方案 B：在 Linux 上用 Android NDK + `cargo-ndk` 交叉编译 `aarch64-linux-android`。CLI 使用纯 Rust 安全代码与 rustls，无 OpenSSL/平台原生库依赖 |

`cloudfile` 服务端二进制与 `cloudfile-cli` 独立构建；生产镜像/安装包建议将两者放在同一目录，或在无法同目录时设置 `CLOUDFILE_CLI_BIN`。

## 2. 配置与 Token

### 2.1 Token 来源与优先级

1. 临时指定：`--token <TOKEN>`、`--token-stdin`（从 stdin 读取，适合 CI/脚本避免命令行历史泄露）；
2. 环境变量：`CLOUDFILE_API_TOKEN`；
3. 配置文件当前 profile 的 `token`。

API 地址同理：`--api-url` / `CLOUDFILE_API_URL` > profile `apiUrl` > 默认 `http://127.0.0.1:8080`。

在 Web 中登录 → 设置 → API Token 创建 Token（至少 `spaces:read`，写入需 `spaces:write`）；明文只显示一次。不要使用登录密码。

### 2.2 配置文件

默认路径：

- Linux / Android(Termux)：`$XDG_CONFIG_HOME/cloudfile/config.json` 或 `~/.config/cloudfile/config.json`
- Windows：`%APPDATA%\cloudfile\config.json`

可用 `--config <path>` 或 `CLOUDFILE_CONFIG` 覆盖。Unix 下新建文件权限为 `0600`，目录 `0700`，写入使用原子替换。

```bash
# 临时 Token（不落盘）
export CLOUDFILE_API_URL="https://drive.example.com"
export CLOUDFILE_API_TOKEN="<TOKEN>"
cloudfile-cli whoami

# 写入配置文件（profile: default），并设为默认空间
cloudfile-cli config set \
  --api-url https://drive.example.com \
  --token "$CLOUDFILE_API_TOKEN" \
  --default-space "<spaceId>" \
  --make-default

# 多环境 profile（从 stdin 读取 Token）
echo "$WORK_TOKEN" | cloudfile-cli --profile work --token-stdin config set \
  --api-url https://work.example.com
cloudfile-cli config use work
cloudfile-cli config list      # token 不显示明文
cloudfile-cli config get       # token 掩码、tokenSet、defaultSpace
cloudfile-cli config path
cloudfile-cli config remove work
```

> Token 安全：`config get/list` 不返回明文 Token；`--json` 输出同样脱敏；`--verbose` 不打印 Authorization。

### 2.3 浏览器授权登录（Device Flow，CLI-8）

推荐使用浏览器设备授权登录，不需要手工复制 API Token：

```bash
cloudfile-cli login --api-url https://cloudfile.example.com
```

流程：

1. CLI 调用 `POST /api/v1/auth/device/authorize`，得到 `userCode`（如 `ABCD-EFGH`）和 `verificationUriComplete`；
2. CLI 自动打开浏览器（失败或 `--no-browser` 时打印链接与授权码）；
3. 浏览器登录后进入 `/device` 页面，核对设备名与权限（默认 `spaces:read`、`spaces:write`），点击批准或拒绝；
4. CLI 轮询 `POST /api/v1/auth/device/token`，批准后一次性获取 API Token；
5. CLI 调用 `/api/v1/auth/me` 验证后写入当前 profile（配置权限 `0600`）。

设备 Token 默认有效期 **30 天**，名称默认为 `cloudfile-cli (<hostname>)`；可用 `--client-name` 覆盖显示名。浏览器登录不可用时仍可使用：

```bash
# 直接使用 Token（不在 stdout 输出 token）
cloudfile-cli login --api-url https://cloudfile.example.com --token "$TOKEN"

# 从 stdin 读取 Token（推荐用于 CI）
printf '%s' "$TOKEN" | cloudfile-cli login --api-url https://cloudfile.example.com --token-stdin

# 指定 profile；--make-default 将其设为默认
cloudfile-cli login --api-url https://cloudfile.example.com --profile work --make-default
```

`login` 失败不会覆盖已有 profile；配置文件仍为 `0600` JSON；keyring 暂不在本期实现。退出登录：

```bash
cloudfile-cli logout
cloudfile-cli --profile work logout
```

只清除 profile 的 token，保留 `apiUrl` 等配置。`doctor --json` 的 `checks` 与 `warnings` 会显示 API Token 过期信息（7 天内或已过期提醒）。

## 3. 全局选项与脚本约定

```text
--api-url <URL>        API 地址（env CLOUDFILE_API_URL）
--token <TOKEN>        临时 Token（env CLOUDFILE_API_TOKEN）
--token-stdin          从标准输入读取 Token
--profile <NAME>       profile（env CLOUDFILE_PROFILE；默认 default）
--config <PATH>        配置文件路径（env CLOUDFILE_CONFIG）
--json                 stdout 输出完整 JSON / JSON 数组（脚本/自动化）
--detail, -l           显示详细表格/字段（默认输出为简洁人类可读格式）
--quiet, -q            减少非必要输出
--verbose, -v          输出请求/传输诊断到 stderr
--no-progress          关闭进度（非 TTY 默认关闭）
--dry-run              预演写操作，不发写请求
--timeout <SECONDS>    超时（默认 300）
--retries <N>          临时错误/429/5xx 重试次数（默认 3）
```

- **stdout 只放结果**；进度/错误/诊断写 stderr；
- **默认输出简洁人类可读**（如 `ls` 只输出名称，目录带 `/` 且排在前面；`spaces` 输出名称与类型）；
- `--detail`/`-l` 输出详细表格或字段；`--json` 输出完整机器可读 JSON（v0.3.0 起默认不再是旧 TSV）；
- shell 与非 shell 使用同一套默认/`--detail`/`--json` 输出规则；
- 幂等请求（GET/HEAD/PUT/DELETE、预签名 PUT）自动重试（指数退避，429 尊重 `Retry-After`）；POST 不自动重试；
- `--dry-run` 对 upload/download/copy/move/rename/mkdir/remove/trash/versions/share create/file-requests/members/sync pull/push 等返回计划或预演，不产生远端/本地写副作用。

### 退出码

| 退出码 | 含义 |
| --- | --- |
| 0 | 成功 |
| 1 | 一般错误 |
| 2 | 参数/用法/配置格式错误 |
| 3 | 认证或授权失败（HTTP 401/403） |
| 4 | 资源不存在（HTTP 404） |
| 5 | 冲突/状态不满足（HTTP 409/410/412/413/416） |
| 6 | 网络/连接/超时错误 |
| 7 | 本地文件 I/O 错误 |
| 8 | 服务端错误（HTTP 5xx/429） |
| 9 | 校验/完整性失败（大小/校验/不安全的远端路径） |

错误消息写 stderr：`error: <message> (http <status>, code <code>)`。

## 4. 目标引用（Space / Path）

- `<space>` 可以是空间 UUID、唯一空间名称，或保留别名 `default` / `personal`（解析到 profile 默认空间或个人空间）；
- `<target>` 可以是节点 UUID、`<space>:<path>`（如 `work:docs/2026/report.pdf` 或 `default:a.png`），或直接写路径；
- 未显式指定空间时的优先级：`--space` / `space:` 前缀 > profile 的 `default_space` > 当前用户个人空间 > 唯一可见空间；无法确定时给出用法错误；
- 目录路径由后端 `GET /api/v1/spaces/{id}/folders/resolve?path=` 解析；文件路径回退到父目录条目精确匹配；`.`, `..`, 反斜杠/空段被拒绝；
- `space:` 或 `/` 表示空间根目录。

## 5. 常用命令

### 5.1 诊断与空间

```bash
cloudfile-cli whoami
cloudfile-cli doctor                  # 检查 system info/auth/capabilities/spaces/healthz
cloudfile-cli spaces
cloudfile-cli completion bash         # 输出 shell 补全（bash|zsh|fish|powershell|elvish）
```

### 5.2 目录与元数据

```bash
cloudfile-cli ls                               # 默认空间根目录
cloudfile-cli ls docs/demo                    # 默认空间下路径（也支持 default:docs/demo）
cloudfile-cli ls <space> [path]               # 兼容旧语法：显式空间 + 路径
cloudfile-cli ls --detail <space> [path]
cloudfile-cli stat a.png                      # 默认空间下路径
cloudfile-cli stat default:a.png              # default 别名
cloudfile-cli stat --detail <target>
cloudfile-cli mkdir t2/cq2/yy/2               # 默认空间；自动创建缺失父目录
cloudfile-cli mkdir -p docs/demo              # -p/--parents 仍接受
cloudfile-cli mkdir work:docs/demo            # 显式空间
cloudfile-cli mkdir docs/demo --parent-id <folderId>
cloudfile-cli rename <target> new-name
cloudfile-cli move <target> <dest-folder>
```

- `ls` 默认只输出名称：目录在前并带 `/` 后缀，文件在后（按名称排序）；`ls --detail` 输出类型、大小、更新时间、ID、名称表格；无参数时列出默认空间根目录；
- `mkdir` 自动创建缺失的各级父目录（无需先手工加 `--parents`，`-p/--parents` 保留兼容）；旧父目录 ID 参数为 `--parent-id <FOLDER_ID>`，避免与 `--parents` 混淆；
- `stat` 默认输出对齐的 key/value：kind、name、id、spaceId、parentId、大小、contentType、创建者、创建/更新时间；文件包含 `versionCount`，文件夹包含 `childCount`；`stat --detail` 追加 tenantId/blobId 等底层字段；`--json` 保留完整 API 字段；
- `spaces` 默认输出 `name (kind)`，`--detail` 输出 ID/KIND/ROLE/NAME 表格；
- `move` 仅同空间（API 限制）；跨空间请使用 `copy` + `remove`。

### 5.3 上传与下载

> 推荐语法仍为 **本地路径在前、远程目标用 `--to`**；同时支持末尾位置参数作为远程目标的便捷写法（末尾参数在本地不存在且前面本地路径存在时识别，例如 `upload ./a.png docs/2026/`）。`--to` 缺省时使用默认空间/当前 shell 目录。

```bash
# 单文件上传到指定空间目录（目录会自动创建）
cloudfile-cli upload ./report.pdf --to default:docs/2026
cloudfile-cli upload ./report.pdf docs/2026/       # 便捷位置目标
cloudfile-cli upload D:\Tmp\dmit1.png t2/cq1/2/  # Windows 路径与 shell 均可解析

# 也可以使用 --space + --dest
cloudfile-cli upload ./report.pdf --space default --dest docs/2026

# 更新已有文件版本
cloudfile-cli upload ./report-v2.pdf --to work:docs/2026 --target-file work:docs/2026/report.pdf

# 直传模式（预签名 CRC64NVME 校验；服务端未启用时自动回退中转）
cloudfile-cli upload ./big.bin --to default:docs --mode direct --transfers 4

# 中断后按会话续传（分片跳过已完成分片）
cloudfile-cli upload ./big.bin --to default:docs --resume <uploadId>

# 目录递归上传（保留目录结构）
cloudfile-cli upload ./project --to default:docs

# 文件下载：本地目标默认按目录处理并自动创建；源文件名保持不变
cloudfile-cli download a.png d:/tmp/1          # -> d:/tmp/1/a.png（自动创建目录并提示）
cloudfile-cli download b.png d:/tmp/2/.        # 末尾 / 或 /. 同样按目录处理
cloudfile-cli download a.png d:/tmp/t2/a.png   # 末段与源文件名相同：按精确文件路径处理
cloudfile-cli download a.png d:/tmp/a.png --resume
cloudfile-cli download a.png docs/renamed.pdf --output-file docs/renamed.pdf  # 显式改名

# 文件夹递归下载：默认创建 <output>/<文件夹名>/，内容保留层级
cloudfile-cli download <space>:docs/2026 ./local-docs --transfers 4
# 结果：./local-docs/2026/...
# 若目标末段与文件夹同名（如 .../c2/2026），直接作为目标目录根，不重复嵌套
cloudfile-cli download <space>:docs/2026 d:/tmp/c2/2026

# 历史版本下载
cloudfile-cli download-version <target> 1 ./report-v1.pdf
```

- `--to <space>:<dir>` 或 `--space <space> --dest <dir>`；`--to` 缺省时使用 profile 的 `default_space` / 个人空间；末尾位置目标需不存在于本地（含 `space:path`、相对路径、尾随 `/` 等）；本地路径（包括 Windows 盘符与反斜杠）保持原样传递；
- 下载本地目标默认目录语义：末尾 `/`、`\`、`/.`、`\.` 或已存在目录均按目录容器；目标末段与源文件/文件夹同名时按精确路径处理；其他情况自动创建目录并把源条目放入其中；`--output-file <PATH>` 仅用于单文件精确路径/改名；创建目录时输出提示并包含在 JSON `createdDirectories` / dry-run `createDirectories`；
- `--mode auto|proxy|direct`：`auto` 使用服务端默认（当前为 proxy）；`direct` 请求预签名直传并允许服务端回退；`proxy` 强制中转；
- 直传单次/分片自动计算 CRC64NVME Base64 大端校验和；`--transfers` 同时控制分片并发（单文件）或多文件/下载并发（1–16）；
- 上传前先校验本地路径存在；本地路径错误不会先去请求远端空间；默认输出 `uploaded <文件名>`，`--detail` 输出文件 ID/大小/mode/strategy 表格，`--json` 输出完整数组；
- 下载文件默认输出 `downloaded <文件名> -> <本地路径>`；文件夹下载到 `output/<文件夹名>/`，空文件夹输出明确提示并创建目录；`--detail` 输出下载明细/字节数，`--json` 输出 `folderId/folderName/output/downloaded/downloadedCount/empty` 等字段。

### 5.4 复制与异步任务

```bash
# 文件复制
cloudfile-cli copy <target> <dest-folder> [--name new-name]

# 文件夹复制（异步 job；--conflict fail|rename；--wait 等待完成）
cloudfile-cli copy <folder-target> <dest-folder> --name copy-name --conflict rename --wait
cloudfile-cli copy-job <jobId>
cloudfile-cli copy-cancel <jobId>
```

### 5.5 回收站与版本

```bash
cloudfile-cli trash                         # 列表
cloudfile-cli remove file <target>...       # 移入回收站（支持路径或 ID）
cloudfile-cli remove folder <target>...
cloudfile-cli restore file <id>             # 单条恢复
cloudfile-cli restore folder <id>
cloudfile-cli trash purge file <id>... --wait   # 异步批量永久删除
cloudfile-cli trash restore folder <id>... --wait
cloudfile-cli trash clear --wait
cloudfile-cli trash batch <batchId>

cloudfile-cli versions <target>
cloudfile-cli restore-version <target> <versionId|versionNo>
cloudfile-cli delete-version <target> <versionId|versionNo>
cloudfile-cli download-version <target> <versionId|versionNo> <output>
```

### 5.6 公开分享（M11）

```bash
cloudfile-cli share create file <target> \
  [--expires 2027-01-01T00:00:00Z] \
  [--password <password>] [--max-views N] [--max-downloads N] \
  [--pinned-version <versionId|versionNo>]

cloudfile-cli share list file|folder <target>
cloudfile-cli share stats [--limit N] [--offset N]
cloudfile-cli share revoke <linkId>
cloudfile-cli share unlock <token> --password <password>   # 输出短期 accessToken/expiresAt
```

- 创建响应只显示一次明文 token；输出包含 `/s/{token}` 与 CLI/aria2 下载链接；
- `--password` 会出现在本机 shell 历史中，敏感环境建议交互式输入或使用临时环境（后续可扩展 `--password-stdin`）；
- `share stats` 显示密码保护、访问/下载计数与上限、固定版本、最近访问。

### 5.7 搜索、活动、文件请求、目录与成员

```bash
cloudfile-cli search "report" [--space <space>] [--kind file|folder] [--owner <uuid>] \
  [--updated-after RFC3339] [--updated-before RFC3339] [--min-size N] [--max-size N] \
  [--limit N] [--offset N]

cloudfile-cli activity [--limit N] [--offset N] [--action file.created] [--space <space>]

cloudfile-cli file-requests list <space>
cloudfile-cli file-requests create <space> --folder <folderId> --title "Collect reports" \
  [--description ...] [--expires RFC3339] [--max-files N] [--max-total-bytes N] \
  [--max-file-bytes N] [--allowed-content-types text/plain,application/pdf]
cloudfile-cli file-requests get <requestId>
cloudfile-cli file-requests revoke <requestId>

cloudfile-cli directory users [q] [--limit N]
cloudfile-cli directory teams [q] [--limit N]
cloudfile-cli members list <space>
cloudfile-cli members set <space> <userId> <viewer|editor|admin|owner>
cloudfile-cli members remove <space> <userId>
```

### 5.8 本地同步（CLI-4）

```bash
# 初始/增量拉取（默认状态文件 <localDir>/.cloudfile-sync.json）
cloudfile-cli sync pull <space> ./sync-dir [--delete]

# 推送本地新增/修改到远端（默认覆盖更新为新版本；目录默认根空间或 --dest）
cloudfile-cli sync push <space> ./sync-dir [--dest docs] \
  [--conflict skip|overwrite|rename] [--delete] [--transfers 4]

# 查看本地状态
cloudfile-cli sync status <space> ./sync-dir

# 轮询增量并拉取（--once 执行一轮；Ctrl-C 退出）
cloudfile-cli sync watch <space> ./sync-dir [--interval 5] [--once] [--delete]

# 原始快照/增量 JSON
cloudfile-cli sync snapshot <space> [--limit N] [--page-token TOKEN]
cloudfile-cli sync changes <space> --cursor "<cursor>" [--limit N]
```

同步语义：

- 状态文件记录远端 opaque 游标（`v2:<generation>:<seq>` 的 base64url 编码）、节点表、远端根目录与本地文件 size/mtime 戳；
- `pull`：无游标/`410 sync_reset_required` 时自动重建 snapshot，之后使用增量 changes；只下载新增/变化的文件；`--delete` 仅删除本地状态中已跟踪且远端已删除的路径；下载先写 `.cloudfile-part` 再原子替换；
- `push`：先 fetch snapshot 建立远端路径表，创建缺失目录；新文件上传、已有文件上传新版本；远端/本地均变化时按 `--conflict`：
  - `overwrite`（默认）：以本地内容创建新版本（保留历史）；
  - `skip`：跳过冲突文件；
  - `rename`：以 `name (sync conflict N).ext` 创建新文件；
  远端已变化但本地未变时默认跳过（不覆盖远端新版本）；`--delete` 仅将已跟踪且本地缺失的远端文件/目录移入回收站；
- `--dry-run` 输出将执行的创建目录/上传/跳过/冲突/删除计划，不修改本地状态或远端；
- 状态文件写回为原子替换，不保存 Token/密码/文件内容。

## 5.9 交互式 Shell（CLI-6 / CLI-7）

```bash
cloudfile-cli shell
cloudfile-cli --profile work shell
cloudfile-cli shell --no-color --no-highlight --no-history
```

启动前提：

- 必须在 TTY 中运行；非 TTY 会报用法错误，脚本请继续使用普通子命令；
- 需要已有可用 profile/token（先执行 `login` 或 `config set`）。

提示符：

```text
<displayName>@<space>:<path> $
<displayName>@<profile>/<space>:<path> $   # 非默认 profile
```

内置命令：

| 命令 | 说明 |
| --- | --- |
| `cd [path|-]` | 切换当前空间内的远程目录；支持 `..`、`/`、`-` 与 `space:/path` |
| `pwd` | 打印当前 `space:/path` |
| `use <space>` | 切换当前空间并回到根目录 |
| `profile [name]` | 显示/切换 profile（重新加载用户与空间） |
| `ll [--json] [path]` | 显式表格列目录（默认 `ls` 仍与非 shell 输出一致） |
| `history [clear]` | 查看或清空历史 |
| `clear` | 清屏 |
| `help [command]` | 内置/子命令帮助 |
| `exit` / `quit` / Ctrl-D | 退出 |

普通 cloudfile 命令全部可用，远程路径相对当前目录解析：

```text
cd docs
ls
mkdir demo
upload ./local.txt --to demo
download demo/readme.md ./readme.md
rename demo/readme.md new.md
move demo/new.md ../
share create file demo/new.md --password secret
```

显式跨空间仍可写 `other:/path` 或 `space:/path`。`upload` 的本地路径保持本地文件系统语义，`download` 的本地输出路径不变。

体验特性：

- **输出一致**：默认/`--detail`/`--json` 输出与非 shell 完全一致；v0.3.0 起默认是简洁人类可读输出，`--detail` 输出详细表格，`--json` 输出完整 JSON；`ll` 等价于 `ls --detail` 表格；结果 stdout 不加颜色；
- **语法高亮**：shell 输入行命令/子命令、参数、字符串、路径、数字/UUID 与未闭合引号实时着色；`--no-highlight`/`--no-color`/`NO_COLOR` 生效；
- **错误高亮**：TTY 下 stderr 输出 `error[CODE]: ...` + `help:` 提示（401→login、scope→重新登录、404→目标、409→冲突、网络→doctor）；非 TTY 保持纯文本；
- **补全**：命令/子命令、flag、枚举值、profile 名、space 名；**不做**远程/本地文件与目录路径补全、不做 Tab 网络请求；
- **历史**：配置目录 `history`（`0600`），去重、忽略前导空格、最多 2000 条、Ctrl-R 搜索；包含 `--token`、`--token-stdin`、`--password` 等敏感参数的命令不落盘；
- **中断**：输入态 Ctrl-C 清空当前行；执行态 Ctrl-C 取消当前命令并返回提示符；Ctrl-D 空行退出；
- 第一版不支持管道 `|`、重定向 `>`、本地命令执行 `!cmd`；也不支持 shell 启动配置/alias；
- `upload` 在 shell 内支持 `upload <本地路径...> [--to <远程目录>]` 或末尾位置目标（相对目标基于当前远程目录），未指定目标时使用当前目录；`download` 支持省略本地输出目录（默认 `./`）且未加引号的 Windows 反斜杠路径不会被 shell 当作转义吃掉；`mkdir` 相对路径基于当前目录并自动创建父目录；`ll` 等价于 `ls --detail`。

## 6. 脚本示例

```bash
#!/usr/bin/env bash
set -euo pipefail
export CLOUDFILE_API_URL="https://drive.example.com"
export CLOUDFILE_API_TOKEN="<TOKEN>"

# 创建目录并批量上传
cloudfile-cli mkdir default:incoming/2026-12
cloudfile-cli upload ./reports --to default:incoming/2026-12 --transfers 4

# JSON 输出 + jq 脚本
file_id=$(cloudfile-cli --json stat default:incoming/2026-12/report.pdf | jq -r .id)
cloudfile-cli --json download "$file_id" ./report.pdf | jq -r .totalBytes

# 非交互式 Token（CI）
echo "$CI_CLOUDFILE_TOKEN" | cloudfile-cli --token-stdin --json whoami
```

## 7. 当前边界（未实现/后续）

- v0.3.0 默认输出由旧 TSV 改为简洁人类可读；需要旧明细数据请使用 `--detail`/`--json`；
- shell 第一版不支持管道 `|`、重定向 `>`、`!cmd` 本地命令、shell rc/alias、主题系统；
- 不做 loopback PKCE 浏览器回调登录（当前只做 Device Flow）；token 暂存 `0600` 配置文件，keyring 后续；
- 补全不做远程/本地文件与目录路径补全，不做 Tab 网络请求/目录缓存；
- 默认结果输出保持与普通 CLI 一致，shell `ll` 才是显式表格；
- 不做后台守护进程/文件系统挂载（FUSE/WinFsp）；`sync watch` 为轮询模式（无 inotify/SSE 长连接）；
- 不做双向冲突文本合并；`sync --delete` 仅处理状态文件跟踪的路径，需显式开启；
- Android 首发以 Termux 原生构建与 NDK 交叉编译说明为主，不提供 GUI/Play 商店应用。

更多架构/接口/同步状态格式/测试策略见 [cloudfile-cli 架构与接口规范](../cli-architecture.md)。


## F3 命令（v0.7.0）

```bash
# 标签
cloudfile-cli tags list-space <space>
cloudfile-cli tags create-space <space> <name> [--color '#aabbcc']
cloudfile-cli tags list-personal
cloudfile-cli tags create-personal <name> [--color '#aabbcc']
cloudfile-cli tags update <tag-id> [--name <name>] [--color '#aabbcc']
cloudfile-cli tags delete <tag-id>
cloudfile-cli tags get-node <target>
cloudfile-cli tags set-node <target> [--space-tags id1,id2] [--personal-tags id1,id2]

# 收藏
cloudfile-cli favorites list [--limit 100] [--offset 0]
cloudfile-cli favorites add <target>
cloudfile-cli favorites remove <target>

# 评论
cloudfile-cli comments list <target>
cloudfile-cli comments create <target> "<text>"
cloudfile-cli comments edit <comment-id> "<text>"
cloudfile-cli comments delete <comment-id>

# 搜索扩展
cloudfile-cli search report --scope tag --tag-ids <uuid,uuid> --favorite true --has-comments true
```

标签/收藏/评论不写入公共同步变更流；CLI `sync` 命令也不下发这些对象，需通过上述命令或搜索刷新。
