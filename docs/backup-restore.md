# 备份、恢复与恢复演练（F0）

| 项目 | 内容 |
| --- | --- |
| 状态 | 当前有效（F0-C） |
| 备份脚本 | `scripts/backup-prod.sh` |
| 恢复脚本 | `scripts/restore-prod.sh` |
| CI 演练 | `scripts/test-backup-restore.sh`（`Current-source Compose + overlays` 任务） |

## 1. 适用范围

脚本面向默认生产 Compose 栈中的内置 `postgres` 服务：

```bash
cd deploy/compose
# .env 已由 scripts/init-prod-env.sh 生成
../../scripts/backup-prod.sh
```

使用外部 PostgreSQL overlay 时，数据库备份/恢复应使用数据库服务商或外部实例的原生工具；脚本会检测不到本地 `postgres` 容器并明确失败。

脚本环境变量：

| 变量 | 默认 | 说明 |
| --- | --- | --- |
| `CLOUDFILE_COMPOSE_PROJECT` | `cloudfile-prod` | Compose project 名称 |
| `CLOUDFILE_COMPOSE_DIR` | `deploy/compose` | 含 `compose.yaml` 的目录 |
| `CLOUDFILE_ENV_FILE` | `<compose dir>/.env` | 栈使用的 env 文件 |
| `CLOUDFILE_BACKUP_DIR` | `<compose dir>/backups` | 备份输出目录 |

## 2. 备份产物

每次备份在输出目录生成三份文件，默认权限 `0600`：

```text
cloudfile-db-YYYYMMDDTHHMMSSZ.dump         PostgreSQL custom-format dump
cloudfile-db-YYYYMMDDTHHMMSSZ.dump.sha256  SHA256 校验文件
cloudfile-db-YYYYMMDDTHHMMSSZ.json         manifest
```

manifest 包含：

- `format`：`pg_dump_custom`
- `dump` / `sha256`
- `migrationVersion`：备份时 `_sqlx_migrations` 最新成功版本
- `cloudfileVersion`：`CLOUDFILE_VERSION`
- `createdAt`

manifest 不包含密码、Token、TOTP 密钥等敏感值。

## 3. 恢复

```bash
# 恢复到全新的内置 PostgreSQL 数据库（默认拒绝覆盖非空库）
../../scripts/restore-prod.sh backups/cloudfile-db-YYYYMMDDTHHMMSSZ.dump

# 明确允许覆盖现有库（会 DROP SCHEMA public CASCADE 后恢复）
../../scripts/restore-prod.sh backups/cloudfile-db-YYYYMMDDTHHMMSSZ.dump --force
```

恢复脚本会：

1. 校验 dump 与 `.sha256`
2. 检查目标库是否为空；非空且未指定 `--force` 时拒绝
3. 使用 `pg_restore --no-owner --no-privileges` 恢复
4. 提示重启 API 以执行待应用迁移，并运行 `cloudfile db check`

## 4. 完整恢复边界

PostgreSQL 备份不等于完整灾难恢复，必须同时考虑：

- **对象存储**：RustFS data volume 或外部 S3 bucket 的对象快照/复制；数据库和对象存储尽量保持同一时间窗口
- **TOTP 密钥**：`CLOUDFILE_TOTP_ENCRYPTION_KEY` 不在数据库中，必须单独保管；丢失后数据库中的 TOTP secret 无法解密
- **OIDC client secret / S3 / 数据库凭据**：与 `.env`/密钥管理分开保管
- **外部 PostgreSQL / S3**：使用对应服务商备份工具，不依赖本地 Compose volume
- **恢复顺序**：先恢复数据库与对象存储，再启动 API（自动执行迁移），最后运行 `cloudfile db check` 并抽样验证登录、文件下载和分享链接

## 5. CI 恢复演练

`scripts/test-backup-restore.sh` 在 CI 中执行真实流程：

1. 使用当前源码镜像启动完整栈
2. 通过 API 创建 API Token、上传文件、创建公开分享
3. 调用 `backup-prod.sh` 生成带 checksum 的 dump
4. 删除 PostgreSQL 数据卷，创建全新数据库
5. 调用 `restore-prod.sh` 恢复到新数据库
6. 重新启动完整栈，验证登录、原 API Token、文件内容、分享下载
7. 在恢复后的栈上执行 `cloudfile db check --json` 验证不变量

该演练保留 RustFS 数据卷以验证“数据库回滚/恢复后对象存储引用仍然可用”；对象存储自身备份/恢复仍按上面第 4 节独立演练。
