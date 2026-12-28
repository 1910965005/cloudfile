# 供应链与镜像安全门禁（F0-D）

| 项目 | 内容 |
| --- | --- |
| 状态 | 当前有效（F0-D，随 v0.5.9 发布） |
| 依赖策略 | `deny.toml` |
| CI 任务 | `Supply chain gates`、`Current-source Compose + overlays` |
| 扫描报告 | CI artifact：`trivy-image-reports` |

## 1. `cargo deny` 依赖策略

CI 任务 `Supply chain gates` 在每次 PR/push main 上执行 `cargo deny check`，策略定义在仓库根目录 `deny.toml`：

| 维度 | 当前策略 | 说明 |
| --- | --- | --- |
| Advisories | 阻断未豁免公告；`yanked = "warn"` | 当前基线唯一豁免：`RUSTSEC-2026-0543`（`chrono` 跨 API/DB/CLI/DAV 使用，迁移到 `jiff`/`time` 需独立变更；迁移完成前临时豁免，变更依赖时需复核） |
| Licenses | 允许 MIT、Apache-2.0、BSD、ISC、MPL-2.0、Unicode、Zlib、CC0、BSL-1.0、OpenSSL 等常用宽松/弱 Copyleft 许可证；未知许可证阻断 | 新增许可证需显式评审后加入 allow 列表，禁止无记录放宽 |
| Bans | 通配符版本 `deny`（工作区 path 依赖除外），重复版本 `warn` | 重复版本不直接失败，但新增重复依赖需在 PR 中说明 |
| Sources | 仅允许 crates.io registry；禁止 unknown registry 与 git 依赖 | 引入 git/私有源依赖需单独评审并更新策略 |

## 2. 当前源码镜像扫描

CI 在 `Current-source Compose + overlays` 任务中先构建当前源码的两个生产镜像，再执行 Trivy 扫描（`aquasecurity/trivy-action@v0.36.0`）：

| 镜像 | Runtime 基础镜像 | 扫描对象 |
| --- | --- | --- |
| `cloudfile:ci` | `debian:bookworm-slim`（构建时安装 `ca-certificates`、`curl` 最新安全更新） | `docker/prod/rust.Dockerfile` 构建产物 |
| `cloudfile-web:ci` | `nginx:1.30.9-alpine` + 构建时 `apk upgrade --no-cache` | `docker/prod/web.Dockerfile` 构建产物 |

阈值与行为：

- 扫描范围：镜像操作系统包与语言依赖；严重级别 `HIGH,CRITICAL`
- `ignore-unfixed: true`：只阻断已有修复版本的漏洞；未修复项仍会出现在报告表格中但不失败
- 存在可修复的 HIGH/CRITICAL 漏洞时任务失败，PR 不得合并
- 即使扫描失败，`trivy-cloudfile.txt` 与 `trivy-cloudfile-web.txt` 也会作为 artifact `trivy-image-reports` 上传，供定位基础镜像或系统包问题

当前基线：`cloudfile` 与 `cloudfile-web` 两个当前源码镜像扫描通过。修复方式优先为升级固定基础镜像/系统包（例如将 Web runtime 从旧 Alpine/nginx 基线升级到 `nginx:1.30.9-alpine` 并启用构建时安全更新），而不是无限期忽略 CVE。

## 3. 豁免与复核规则

1. 新增 advisory/许可证/来源豁免必须修改 `deny.toml` 并在 PR 中说明原因、影响范围与后续迁移计划。
2. 不允许在 CI 中把扫描阈值降级为“仅报告不失败”；临时豁免需在后续版本复核并在依赖升级时移除。
3. 依赖升级或基础镜像升级后，同时复核 `Cargo.lock`、许可证 allow 列表与镜像扫描报告。
4. CI 中的 `Cargo.lock --locked` 构建与 `cargo deny` 共同保证依赖可复现；不要手工修改锁文件版本来绕过门禁。

## 4. 与 F0 其他门禁的关系

- `Rust workspace + integration`：执行 `scripts/check-migrations.sh`、fmt/clippy/全量测试、迁移升级安全测试与 RustFS 兼容测试。
- `Supply chain gates`：执行 `cargo deny check`。
- `Current-source Compose + overlays`：构建并扫描当前源码镜像，运行 `cloudfile db check`、源码栈/边缘/外部 overlay 冒烟与备份恢复演练。
- `Edge limits config + container regression`：使用与生产一致的 `nginx:1.30.9-alpine` 执行边缘配置与真实容器回归。

## 5. 尚未纳入

SBOM 生成/发布、cosign 签名与签名验证、GitHub Dependency Review、外部 DAST/渗透测试、ClamAV 内容扫描与端到端加密不在 F0 范围；SBOM/cosign 按 V5-11 决定后置。镜像扫描仅覆盖 CI 构建的当前源码镜像，不替代生产主机/集群运行时扫描与基础镜像订阅更新。

## 6. 轻量检查

本地低内存主机不运行 `cargo`/`docker build`；可通过 CI 与以下非编译检查定位问题：

```bash
git diff --check
bash scripts/check-migrations.sh
```

完整策略见仓库根目录 `deny.toml`、`.github/workflows/ci.yml` 与 [安全测试与基线](security-testing.md)。
