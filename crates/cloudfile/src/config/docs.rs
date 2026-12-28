//! Generated configuration reference and environment templates.
//!
//! Everything in this module is derived from [`super::schema::ENV_SPECS`] and
//! the explicit profile overrides/matrix below. CI regenerates the committed
//! files and fails on drift.

use std::collections::BTreeMap;

use super::schema::{ConfigScope, ConfigSection, ENV_SPECS, EnvSpec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExampleProfile {
    Dev,
    Prod,
    Test,
}

impl ExampleProfile {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dev" | "development" => Ok(Self::Dev),
            "prod" | "production" => Ok(Self::Prod),
            "test" | "testing" => Ok(Self::Test),
            other => Err(format!(
                "unknown example profile '{other}'; expected dev, prod or test"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Prod => "prod",
            Self::Test => "test",
        }
    }
}

fn section_title(section: ConfigSection) -> &'static str {
    match section {
        ConfigSection::Server => "Server",
        ConfigSection::Web => "Web / sessions",
        ConfigSection::Database => "Database",
        ConfigSection::Storage => "Object storage",
        ConfigSection::Auth => "Authentication / bootstrap",
        ConfigSection::Totp => "TOTP",
        ConfigSection::Oidc => "OIDC",
        ConfigSection::RateLimit => "API rate limiting",
        ConfigSection::Redis => "Redis / multi-instance",
        ConfigSection::Upload => "Upload",
        ConfigSection::Download => "Download",
        ConfigSection::Version => "File versions",
        ConfigSection::Trash => "Recycle bin",
        ConfigSection::Sync => "Sync",
        ConfigSection::Preview => "Preview",
        ConfigSection::Dav => "WebDAV",
        ConfigSection::Webhook => "Webhook",
        ConfigSection::Worker => "Lifecycle worker",
        ConfigSection::PreviewWorker => "Preview worker",
        ConfigSection::Edge => "Nginx edge limits",
        ConfigSection::Compose => "Compose / deployment",
        ConfigSection::Script => "Backup / restore scripts",
        ConfigSection::Test => "Tests",
        ConfigSection::Client => "cloudfile-cli client",
    }
}

fn scope_title(scope: ConfigScope) -> &'static str {
    match scope {
        ConfigScope::Server => "server",
        ConfigScope::Edge => "edge",
        ConfigScope::Compose => "compose",
        ConfigScope::Script => "script",
        ConfigScope::Test => "test",
        ConfigScope::Client => "client",
    }
}

fn kind_title(kind: super::schema::ValueKind) -> &'static str {
    use super::schema::ValueKind;
    match kind {
        ValueKind::Bool => "boolean",
        ValueKind::Int => "integer",
        ValueKind::Url => "url",
        ValueKind::SocketAddr => "socket address",
        ValueKind::Slug => "slug",
        ValueKind::String => "string",
        ValueKind::Secret => "secret",
        ValueKind::Checksum => "checksum enum",
        ValueKind::LogFormat => "text or json",
        ValueKind::DatabaseUrl => "PostgreSQL URL",
        ValueKind::RedisUrl => "Redis URL",
        ValueKind::TotpKey => "TOTP key",
    }
}

fn roles_title(spec: &EnvSpec) -> String {
    if spec.roles.is_empty() {
        format!("{}", scope_title(spec.scope))
    } else {
        let roles = spec.roles.role_names().join(", ");
        format!("{} ({roles})", scope_title(spec.scope))
    }
}

fn constraints(spec: &EnvSpec) -> String {
    match (spec.min, spec.max) {
        (Some(min), Some(max)) => format!("{min}..={max}"),
        (Some(min), None) => format!(">={min}"),
        (None, Some(max)) => format!("<={max}"),
        (None, None) => kind_title(spec.kind).to_owned(),
    }
}

fn default_display(spec: &EnvSpec) -> &'static str {
    if spec.secret {
        return "***";
    }
    spec.default.unwrap_or("—")
}

const MATRIX_ROWS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "运行入口",
        "根 `compose.yaml` app profile / 容器内单进程",
        "`deploy/compose/` Compose 组（生产镜像，内部网络）",
        "CI 临时服务 + 当前源码 Compose 冒烟",
        "所有入口读取同一配置 schema；API/Worker/DAV/Preview 按角色校验",
    ),
    (
        "数据库",
        "`DATABASE_URL=postgres://cloudfile:cloudfile@postgres:5432/cloudfile?sslmode=disable`",
        "内置 postgres 服务（`POSTGRES_*`）或 `compose.external-db.yaml` 外部 PostgreSQL",
        "GitHub Actions PostgreSQL 服务 / 测试数据库 URL",
        "`CLOUDFILE_DATABASE_URL` 优先，兼容 `DATABASE_URL` 别名",
    ),
    (
        "对象存储",
        "RustFS 容器 `http://rustfs:9000`，浏览器端 `CLOUDFILE_S3_PUBLIC_ENDPOINT=http://127.0.0.1:9000`",
        "内置 RustFS（路径风格）或 `compose.external-s3.yaml` 外部 S3",
        "RustFS 1.1.0 服务 `http://127.0.0.1:9000`",
        "S3 endpoint/access/secret 对 API/Worker/DAV/Preview 必需；S3 secret 不输出日志",
    ),
    (
        "站点 URL / Cookie",
        "`CLOUDFILE_WEB_BASE_URL=http://127.0.0.1:5173`，`CLOUDFILE_COOKIE_SECURE=false`",
        "HTTP `http://localhost` 默认；HTTPS/Caddy 改为 `https://<domain>` 且 `CLOUDFILE_COOKIE_SECURE=true`",
        "`http://127.0.0.1:<port>`，`CLOUDFILE_COOKIE_SECURE=false`",
        "Web 基础 URL 必须是绝对 http(s) URL；HTTPS + cookie_secure=false 会产生配置 warning",
    ),
    (
        "TOTP",
        "`CLOUDFILE_TOTP_ENABLED=true` + 固定开发密钥（仅本地）",
        "API 容器必须注入 `CLOUDFILE_TOTP_ENCRYPTION_KEY`（`init-prod-env.sh` 生成）；默认启用",
        "CI 使用开发测试密钥；配置/失败用例可显式 `CLOUDFILE_TOTP_ENABLED=false`",
        "仅 API 角色强制校验密钥；Worker/DAV/Preview 不要求 TOTP 密钥；缺少/错误密钥启动失败",
    ),
    (
        "OIDC",
        "本地 Dex：issuer `http://127.0.0.1:5556/dex`，内部 base `http://dex:5556/dex`，客户端 `cloudfile-web`",
        "默认不启用；需要时配置完整 `CLOUDFILE_OIDC_*` 组",
        "测试默认不启用；OIDC 集成测试使用 mock/隔离 provider",
        "启用 OIDC 必须同时提供 issuer、client_id、redirect_uri，scopes 必须含 `openid`",
    ),
    (
        "限流 / Redis",
        "内存限流默认启用；可选 Redis overlay；`CLOUDFILE_MULTI_INSTANCE=false`",
        "默认内存限流；多实例或共享限流时启用 `compose.redis.yaml` 并设置 `CLOUDFILE_REDIS_URL`",
        "限流默认启用；Redis 集成测试使用 `CLOUDFILE_TEST_REDIS_URL`",
        "`CLOUDFILE_MULTI_INSTANCE=true` 必须配置有效 Redis URL，启动时校验连接与 PING",
    ),
    (
        "WebDAV",
        "根 Compose API 设置 `CLOUDFILE_DAV_ENABLED=true` 与内部探测 URL；默认监听 `0.0.0.0:8081`",
        "默认启用（Compose 设置 `true`）；仅内部网络暴露，由 Web 反代 `/dav/`",
        "当前源码栈冒烟覆盖启用与 `/dav/` 流程；默认配置关闭（直接运行 API 二进制）",
        "API capabilities 的 WebDAV 配置/上限来自同一配置，enabled 仍结合内部 `/readyz` 探测",
    ),
    (
        "上传 / 下载直连",
        "schema 默认允许；根 `.env.example` 说明可在需要时开启，生产示例显式关闭",
        "`CLOUDFILE_UPLOAD_DIRECT_ENABLED=false`（同源代理模式）；直连模式需公网 S3 endpoint/CORS",
        "集成测试按需显式设置 upload/download 策略",
        "直连需要 `CLOUDFILE_S3_PUBLIC_ENDPOINT` 浏览器可达",
    ),
    (
        "Webhook 私网",
        "默认 `false`；本地测试可显式 `true`",
        "必须保持 `false`（SSRF 防护）",
        "仅 Webhook 测试显式允许回环/私网接收器",
        "生产开启私网 webhook 属于高风险配置，文档与示例均保持关闭",
    ),
    (
        "边缘限速",
        "根 Compose 不走 Nginx 边缘配置；默认全部关闭",
        "`web` 镜像启动时由 `edge-config.sh` 按环境变量生成 Nginx 配置；默认全部关闭",
        "边缘配置/容器回归测试显式开启分类阈值与受信代理矩阵",
        "变量名/默认值纳入 schema 文档并在 CI 做漂移/回归检查；Nginx 容器保留 shell 解析",
    ),
    (
        "未知变量 / 严格模式",
        "未知 `CLOUDFILE_*` 输出 warning；`config check --strict` 失败",
        "未知 `CLOUDFILE_*` 输出 warning，不阻断滚动升级",
        "配置单测覆盖 warning/`--strict` 与 secret 脱敏",
        "已声明变量的非法值在启动阶段聚合报错并退出非 0",
    ),
];

const DEV_ACTIVE: &[(&str, &str)] = &[
    ("CLOUDFILE_BIND_ADDR", "0.0.0.0:8080"),
    ("CLOUDFILE_LOG_FORMAT", "json"),
    (
        "DATABASE_URL",
        "postgres://cloudfile:cloudfile@postgres:5432/cloudfile?sslmode=disable",
    ),
    ("CLOUDFILE_S3_ENDPOINT", "http://rustfs:9000"),
    ("CLOUDFILE_S3_REGION", "us-east-1"),
    ("CLOUDFILE_S3_BUCKET", "cloudfile-test"),
    ("CLOUDFILE_S3_ACCESS_KEY_ID", "cloudfile-dev"),
    (
        "CLOUDFILE_S3_SECRET_ACCESS_KEY",
        "cloudfile-dev-secret-0123456789",
    ),
    ("CLOUDFILE_S3_FORCE_PATH_STYLE", "true"),
    ("CLOUDFILE_S3_PUBLIC_ENDPOINT", "http://127.0.0.1:9000"),
    ("CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME", "admin"),
    (
        "CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD",
        "cloudfile-dev-admin-password",
    ),
    ("CLOUDFILE_BOOTSTRAP_TENANT_SLUG", "default"),
    ("CLOUDFILE_BOOTSTRAP_TENANT_NAME", "Default tenant"),
    ("CLOUDFILE_OIDC_ISSUER", "http://127.0.0.1:5556/dex"),
    ("CLOUDFILE_OIDC_INTERNAL_BASE", "http://dex:5556/dex"),
    ("CLOUDFILE_OIDC_CLIENT_ID", "cloudfile-web"),
    ("CLOUDFILE_OIDC_CLIENT_SECRET", "cloudfile-web-dev-secret"),
    (
        "CLOUDFILE_OIDC_REDIRECT_URI",
        "http://127.0.0.1:5173/api/v1/auth/oidc/dex/callback",
    ),
    ("CLOUDFILE_WEB_BASE_URL", "http://127.0.0.1:5173"),
    ("CLOUDFILE_TOTP_ENABLED", "true"),
    (
        "CLOUDFILE_TOTP_ENCRYPTION_KEY",
        "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=",
    ),
    ("CLOUDFILE_SESSION_HOURS", "12"),
    ("CLOUDFILE_COOKIE_SECURE", "false"),
];

const PROD_ACTIVE: &[(&str, &str)] = &[
    ("CLOUDFILE_VERSION", ""),
    ("CLOUDFILE_WEB_BASE_URL", "http://localhost"),
    ("CLOUDFILE_COOKIE_SECURE", "false"),
    ("POSTGRES_USER", "cloudfile"),
    ("POSTGRES_PASSWORD", "CHANGE_ME_STRONG_DB_PASSWORD"),
    ("POSTGRES_DB", "cloudfile"),
    ("RUSTFS_ACCESS_KEY", "cloudfile-prod"),
    ("RUSTFS_SECRET_KEY", "CHANGE_ME_STRONG_STORAGE_SECRET"),
    ("REDIS_PASSWORD", "CHANGE_ME_STRONG_REDIS_PASSWORD"),
    (
        "CLOUDFILE_TOTP_ENCRYPTION_KEY",
        "CHANGE_ME_TOTP_ENCRYPTION_KEY_BASE64",
    ),
    ("CLOUDFILE_TOTP_ENABLED", "true"),
    ("CLOUDFILE_BOOTSTRAP_ADMIN_USERNAME", "admin"),
    (
        "CLOUDFILE_BOOTSTRAP_ADMIN_PASSWORD",
        "CHANGE_ME_STRONG_ADMIN_PASSWORD",
    ),
    ("CLOUDFILE_BOOTSTRAP_TENANT_SLUG", "default"),
    ("CLOUDFILE_BOOTSTRAP_TENANT_NAME", "Default tenant"),
    ("CLOUDFILE_S3_BUCKET", "cloudfile"),
    ("CLOUDFILE_S3_REGION", "us-east-1"),
    ("CLOUDFILE_UPLOAD_DIRECT_ENABLED", "false"),
    ("CLOUDFILE_LOG_FORMAT", "json"),
    ("CLOUDFILE_DAV_ENABLED", "true"),
];

const TEST_ACTIVE: &[(&str, &str)] = &[
    (
        "CLOUDFILE_DATABASE_URL",
        "postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile?sslmode=disable",
    ),
    ("CLOUDFILE_S3_ENDPOINT", "http://127.0.0.1:9000"),
    ("CLOUDFILE_S3_ACCESS_KEY_ID", "cloudfile-dev"),
    (
        "CLOUDFILE_S3_SECRET_ACCESS_KEY",
        "cloudfile-dev-secret-0123456789",
    ),
    ("CLOUDFILE_S3_BUCKET", "cloudfile-test"),
    ("CLOUDFILE_S3_FORCE_PATH_STYLE", "true"),
    ("CLOUDFILE_WEB_BASE_URL", "http://127.0.0.1:5173"),
    ("CLOUDFILE_COOKIE_SECURE", "false"),
    ("CLOUDFILE_TOTP_ENABLED", "true"),
    (
        "CLOUDFILE_TOTP_ENCRYPTION_KEY",
        "Y2xvdWRmaWxlLWRldi10b3RwLWtleS0wMDAwMDAwMDE=",
    ),
    ("CLOUDFILE_LOG_FORMAT", "text"),
    ("CLOUDFILE_MULTI_INSTANCE", "false"),
    ("CLOUDFILE_WEBHOOK_ALLOW_PRIVATE_NETWORKS", "false"),
];

fn active_value(profile: ExampleProfile, spec: &EnvSpec) -> Option<String> {
    let entries = match profile {
        ExampleProfile::Dev => DEV_ACTIVE,
        ExampleProfile::Prod => PROD_ACTIVE,
        ExampleProfile::Test => TEST_ACTIVE,
    };
    let (_, value) = entries.iter().find(|(name, _)| *name == spec.name)?;
    if value.is_empty() {
        spec.default.map(str::to_owned)
    } else {
        Some((*value).to_owned())
    }
}

fn profile_scopes(profile: ExampleProfile) -> &'static [ConfigScope] {
    match profile {
        ExampleProfile::Dev => &[ConfigScope::Server],
        ExampleProfile::Prod => &[
            ConfigScope::Server,
            ConfigScope::Compose,
            ConfigScope::Script,
            ConfigScope::Edge,
        ],
        ExampleProfile::Test => &[ConfigScope::Server, ConfigScope::Test],
    }
}

fn example_fallback(spec: &EnvSpec) -> String {
    if let Some(default) = spec.default {
        default.to_owned()
    } else if spec.secret {
        "CHANGE_ME".to_owned()
    } else {
        String::new()
    }
}

/// Render a deterministic `.env` example for a deployment profile.
pub fn render_example(profile: ExampleProfile) -> String {
    let scopes = profile_scopes(profile);
    let mut out = String::new();
    out.push_str("# Generated from the cloudfile configuration schema.\n");
    out.push_str(&format!(
        "# Regenerate with: cloudfile config example --profile {}\n",
        profile.as_str()
    ));
    out.push_str("# Do not edit manually; CI checks this file for drift.\n");
    out.push_str("# Replace all CHANGE_ME placeholders before production use.\n");

    let mut grouped: BTreeMap<&'static str, Vec<&'static EnvSpec>> = BTreeMap::new();
    let mut order: Vec<&'static str> = Vec::new();
    for spec in ENV_SPECS {
        if !scopes.contains(&spec.scope) {
            continue;
        }
        let title = section_title(spec.section);
        if !grouped.contains_key(title) {
            order.push(title);
        }
        grouped.entry(title).or_default().push(spec);
    }

    for title in order {
        out.push_str(&format!("\n# --- {title} ---\n"));
        for &spec in &grouped[title] {
            out.push_str(&format!("# {}\n", spec.description));
            if let Some(value) = active_value(profile, spec) {
                out.push_str(&format!("{}={}\n", spec.name, value));
            } else {
                out.push_str(&format!("# {}={}\n", spec.name, example_fallback(spec)));
            }
        }
    }
    out
}

/// Render the committed configuration reference / environment matrix.
pub fn render_markdown() -> String {
    let mut out = String::new();
    out.push_str("# 配置参考与生产/开发/测试差异矩阵\n\n");
    out.push_str("> 本文件由配置 schema 生成；请勿手工修改。重新生成：`cloudfile config docs --output docs/configuration.md`。\n\n");
    out.push_str("## 1. 解析与校验规则\n\n");
    out.push_str("- 所有已声明的 `CLOUDFILE_*`、兼容别名与 Compose/edge/脚本变量集中在 `crates/cloudfile/src/config/schema.rs`。\n");
    out.push_str("- API、Worker、DAV、Preview Worker、Migrate、DB check、Admin reset 启动时通过同一 `Config::from_env(role)` 解析并校验；业务代码不再直接读取服务端环境变量。\n");
    out.push_str("- 空字符串按未设置处理；缺失可选项使用 schema 默认值；已声明变量非法（类型/范围/URL/跨字段）聚合报错并在启动前非 0 退出。\n");
    out.push_str(
        "- 未知 `CLOUDFILE_*` 默认输出 warning；`cloudfile config check --strict` 将其视为错误。\n",
    );
    out.push_str("- `CLOUDFILE_DATABASE_URL` 优先于兼容别名 `DATABASE_URL`；同时设置且不同会输出 warning。\n");
    out.push_str("- 密钥/密码/Token 在 Debug、错误与 JSON 报告中脱敏，不打印原值。\n");
    out.push_str("- 配置角色：`api`、`worker`、`dav`、`preview-worker`、`migrate`、`db-check`、`admin-reset-totp`、`all`。\n\n");

    out.push_str("## 2. 生产 / 开发 / 测试差异矩阵\n\n");
    out.push_str("| 主题 | 开发（dev） | 生产（prod） | 测试（test） | 约束/说明 |\n");
    out.push_str("| --- | --- | --- | --- | --- |\n");
    for (topic, dev, prod, test, note) in MATRIX_ROWS {
        out.push_str(&format!("| {topic} | {dev} | {prod} | {test} | {note} |\n"));
    }
    out.push_str("\n生成模板：根 `.env.example` = `dev` profile；`deploy/compose/.env.example` = `prod` profile；测试变量与差异以本节矩阵及 CI 环境为准。\n\n");

    out.push_str("## 3. 环境变量清单\n\n");
    let mut grouped: BTreeMap<&'static str, Vec<&'static EnvSpec>> = BTreeMap::new();
    let mut order: Vec<&'static str> = Vec::new();
    for spec in ENV_SPECS {
        let title = section_title(spec.section);
        if !grouped.contains_key(title) {
            order.push(title);
        }
        grouped.entry(title).or_default().push(spec);
    }
    for title in order {
        out.push_str(&format!("### {title}\n\n"));
        out.push_str("| 变量 | 默认值 | 类型/约束 | 作用域/角色 | Secret | 说明 |\n");
        out.push_str("| --- | --- | --- | --- | --- | --- |\n");
        for &spec in &grouped[title] {
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} | {} | {} |\n",
                spec.name,
                default_display(spec),
                constraints(spec),
                roles_title(spec),
                if spec.secret { "yes" } else { "no" },
                spec.description
            ));
        }
        out.push('\n');
    }

    out.push_str("## 4. 命令与校验入口\n\n");
    out.push_str("```bash\n");
    out.push_str("cloudfile config check --role api --json\n");
    out.push_str("cloudfile config check --role all --strict\n");
    out.push_str("cloudfile config schema --format json\n");
    out.push_str("cloudfile config docs --output docs/configuration.md\n");
    out.push_str("cloudfile config example --profile dev --output .env.example\n");
    out.push_str("cloudfile config example --profile prod --output deploy/compose/.env.example\n");
    out.push_str("```\n\n");
    out.push_str("CI `OpenAPI contract + Web` 任务会重新生成上述文档/示例并执行 `git diff --exit-code` 检查漂移；Rust 测试同时检查源码/Compose/edge 脚本中的 `CLOUDFILE_*` 名称均已登记。\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn generated_docs_include_matrix_and_schema_entries() {
        let markdown = render_markdown();
        assert!(markdown.contains("生产 / 开发 / 测试差异矩阵"));
        assert!(markdown.contains("`CLOUDFILE_SESSION_HOURS`"));
        assert!(markdown.contains("`CLOUDFILE_EDGE_TRUSTED_PROXIES`"));
        assert!(markdown.contains("`CLOUDFILE_TOTP_ENCRYPTION_KEY`"));
    }

    #[test]
    fn generated_examples_are_profile_specific_and_deterministic() {
        let dev = render_example(ExampleProfile::Dev);
        let prod = render_example(ExampleProfile::Prod);
        let test = render_example(ExampleProfile::Test);
        assert!(dev.contains("CLOUDFILE_BIND_ADDR=0.0.0.0:8080"));
        assert!(prod.contains("POSTGRES_PASSWORD=CHANGE_ME_STRONG_DB_PASSWORD"));
        assert!(
            prod.contains("CLOUDFILE_TOTP_ENCRYPTION_KEY=CHANGE_ME_TOTP_ENCRYPTION_KEY_BASE64")
        );
        assert!(prod.contains("# CLOUDFILE_DATABASE_URL="));
        assert!(test.contains("CLOUDFILE_DATABASE_URL=postgres://cloudfile:cloudfile@127.0.0.1:5432/cloudfile?sslmode=disable"));
        assert_eq!(dev, render_example(ExampleProfile::Dev));
        assert_ne!(dev, prod);
    }

    #[test]
    fn every_active_profile_value_is_declared_in_schema() {
        for profile in [
            ExampleProfile::Dev,
            ExampleProfile::Prod,
            ExampleProfile::Test,
        ] {
            let entries = match profile {
                ExampleProfile::Dev => DEV_ACTIVE,
                ExampleProfile::Prod => PROD_ACTIVE,
                ExampleProfile::Test => TEST_ACTIVE,
            };
            for (name, _) in entries {
                assert!(
                    ENV_SPECS.iter().any(|spec| spec.name == *name),
                    "active {name} missing from schema"
                );
            }
        }
    }

    #[test]
    fn runtime_and_deploy_files_only_reference_declared_variables() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        for dir in [
            root.join("crates/cloudfile/src"),
            root.join("crates/cloudfile-dav/src"),
            root.join("crates/cloudfile-preview/src"),
            root.join("scripts"),
        ] {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path
                        .extension()
                        .is_some_and(|ext| ext == "rs" || ext == "sh")
                    {
                        files.push(path);
                    }
                }
            }
        }
        for file in [
            "compose.yaml",
            "compose.lowmem.yaml",
            "deploy/compose/compose.yaml",
            "deploy/compose/compose.http.yaml",
            "deploy/compose/compose.caddy.yaml",
            "deploy/compose/compose.redis.yaml",
            "deploy/compose/compose.external-db.yaml",
            "deploy/compose/compose.external-s3.yaml",
            "docker/prod/edge-config.sh",
            "docker/prod/nginx.conf.template",
        ] {
            files.push(root.join(file));
        }
        let mut missing = Vec::new();
        for path in files {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/")
                .starts_with("crates/cloudfile/src/config/")
            {
                continue;
            }
            let bytes = text.as_bytes();
            let mut index = 0;
            while index < bytes.len() {
                if text[index..].starts_with("CLOUDFILE_") {
                    let rest = &text[index..];
                    let end = rest
                        .find(|ch: char| {
                            !(ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
                        })
                        .unwrap_or(rest.len());
                    let name = &rest[..end];
                    let declared = super::super::schema::find_spec(name).is_some();
                    let dynamic_prefix = ENV_SPECS
                        .iter()
                        .any(|spec| spec.name.starts_with(name) && spec.name != name);
                    if !declared && !dynamic_prefix && !name.ends_with('_') {
                        missing.push(format!("{}: {name}", path.display()));
                    }
                    index += end;
                } else {
                    index += text[index..]
                        .chars()
                        .next()
                        .map(char::len_utf8)
                        .unwrap_or(1);
                }
            }
        }
        assert!(
            missing.is_empty(),
            "undeclared CLOUDFILE_* variables: {missing:?}"
        );
    }

    #[test]
    fn runtime_sources_do_not_read_config_environment_directly() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let allowed = [
            "crates/cloudfile/src/config/mod.rs",
            "crates/cloudfile/src/rate_limit.rs", // test-only CLOUDFILE_TEST_REDIS_URL
        ];
        let mut violations = Vec::new();
        for dir in [
            "crates/cloudfile/src",
            "crates/cloudfile-dav/src",
            "crates/cloudfile-preview/src",
        ] {
            let mut stack = vec![root.join(dir)];
            while let Some(path) = stack.pop() {
                let Ok(entry) = std::fs::read_dir(&path) else {
                    continue;
                };
                for item in entry.flatten() {
                    let child = item.path();
                    if child.is_dir() {
                        stack.push(child);
                        continue;
                    }
                    if child.extension().is_none_or(|ext| ext != "rs") {
                        continue;
                    }
                    let rel = child
                        .strip_prefix(&root)
                        .unwrap_or(&child)
                        .to_string_lossy()
                        .replace('\\', "/");
                    if allowed.contains(&rel.as_str()) {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(&child) else {
                        continue;
                    };
                    if text.contains("std::env::var(\"CLOUDFILE_")
                        || text.contains("env::var(\"CLOUDFILE_")
                        || text.contains("env = \"CLOUDFILE_")
                    {
                        violations.push(rel);
                    }
                }
            }
        }
        assert!(
            violations.is_empty(),
            "direct CLOUDFILE_* env reads outside config module: {violations:?}"
        );
    }
}
