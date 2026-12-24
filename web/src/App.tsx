import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";

import {
  fetchAuthConfig,
  fetchAuthMe,
  loginLocalAdmin,
  logout,
  oidcLoginUrl,
} from "./api/auth";
import { fetchReadiness, fetchSystemInfo } from "./api/system";
import { Workspace } from "./components/Workspace";

const roadmap = [
  { label: "Rust API 骨架与健康检查", state: "done" },
  { label: "OpenAPI 契约与 TS 类型生成", state: "done" },
  { label: "RustFS 兼容性与校验和测试", state: "done" },
  { label: "PostgreSQL 迁移与任务表", state: "done" },
  { label: "OIDC、本地管理员与 API Token", state: "done" },
  { label: "用户投影、空间权限与元数据", state: "done" },
  { label: "上传会话与分片上传（中转）", state: "done" },
  { label: "预签名直传与分片续传", state: "done" },
  { label: "代理/预签名下载", state: "done" },
  { label: "Web SPA 与统一上传管理器", state: "done" },
  { label: "运维加固与生命周期", state: "done" },
  { label: "预览与缩略图（单对象）", state: "done" },
  { label: "生产加固与可观测性", state: "next" },
  { label: "Web 界面全面优化（应用壳/主题）", state: "planned" },
  { label: "变更流与增量同步协议", state: "planned" },
] as const;

const methodLabels: Record<string, string> = {
  local_admin: "本地管理员",
  oidc: "OIDC",
  emergency: "应急模式",
  api_token: "API Token",
};

function App() {
  const queryClient = useQueryClient();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");

  const systemInfo = useQuery({
    queryKey: ["system-info"],
    queryFn: fetchSystemInfo,
    retry: false,
    refetchInterval: 15_000,
  });

  const readiness = useQuery({
    queryKey: ["readiness"],
    queryFn: fetchReadiness,
    retry: false,
    refetchInterval: 15_000,
  });

  const authConfig = useQuery({
    queryKey: ["auth-config"],
    queryFn: fetchAuthConfig,
    retry: false,
  });

  const authMe = useQuery({
    queryKey: ["auth-me"],
    queryFn: fetchAuthMe,
    retry: false,
  });

  const login = useMutation({
    mutationFn: ({ username, password }: { username: string; password: string }) =>
      loginLocalAdmin(username, password),
    onSuccess: (me) => {
      queryClient.setQueryData(["auth-me"], me);
      setPassword("");
    },
  });

  const signOut = useMutation({
    mutationFn: logout,
    onSuccess: () => {
      queryClient.setQueryData(["auth-me"], null);
      queryClient.invalidateQueries({ queryKey: ["auth-config"] });
    },
  });

  const online = systemInfo.isSuccess;
  const ready = readiness.data?.status === "ready";
  const database = readiness.data?.database ?? "unknown";
  const storage = readiness.data?.storage ?? "unknown";
  const statusTitle = systemInfo.isPending
    ? "正在连接…"
    : !online
      ? "未连接到 API"
      : readiness.isPending
        ? "正在检查依赖…"
        : ready
          ? "控制面就绪"
          : database !== "ok"
            ? "数据库未就绪"
            : "对象存储未就绪";
  const statusTone = ready
    ? "online"
    : systemInfo.isPending || readiness.isPending
      ? "pending"
      : "offline";
  const currentUser = authMe.data?.user;
  const providers = authConfig.data?.oidcProviders ?? [];

  function handleLogin(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    login.mutate({ username: username.trim(), password });
  }

  return (
    <div className="shell">
      <header className="topbar">
        <a className="brand" href="/" aria-label="cloudfile 首页">
          <span className="brand-mark" aria-hidden="true">
            <span />
            <span />
            <span />
          </span>
          <span className="brand-name">cloudfile</span>
        </a>
        <div className="topbar-meta">
          {currentUser ? <span className="user-chip">{currentUser.displayName}</span> : null}
          <span className="stage-tag">Stage 7 · Preview &amp; Thumbnails</span>
        </div>
      </header>

      <main>
        <section className="hero">
          <div className="hero-copy">
            <p className="eyebrow">API-first cloud drive</p>
            <h1>
              文件属于对象存储，
              <br />
              状态由控制面掌握。
            </h1>
            <p className="lede">
              基于 PostgreSQL 与 S3 兼容对象存储构建的云盘体系。Web、桌面端、移动端与 CLI
              共用同一套 API，上传流程在服务端中转与客户端直传之间按策略切换。
            </p>
            <div className="hero-actions">
              <a className="button primary" href="#status">
                查看服务状态
              </a>
              <a className="button secondary" href="#auth">
                {currentUser ? "账户与登录" : "登录云盘"}
              </a>
              <span className="version-chip">v0.7 架构 · 0.1.0 实现</span>
            </div>
          </div>

          <aside className="status-card" id="status" aria-live="polite">
            <div className="status-head">
              <div>
                <p className="card-label">API 状态</p>
                <p className="status-title">{statusTitle}</p>
              </div>
              <span
                className={`status-dot ${statusTone}`}
                aria-label={ready ? "就绪" : statusTone === "pending" ? "连接中" : "未就绪"}
              />
            </div>

            <dl className="status-grid">
              <div>
                <dt>服务</dt>
                <dd>{systemInfo.data?.name ?? "—"}</dd>
              </div>
              <div>
                <dt>版本</dt>
                <dd>{systemInfo.data?.version ?? "—"}</dd>
              </div>
              <div>
                <dt>API 版本</dt>
                <dd>{systemInfo.data?.apiVersion ?? "—"}</dd>
              </div>
              <div>
                <dt>实例 ID</dt>
                <dd className="mono" title={systemInfo.data?.instanceId}>
                  {systemInfo.data?.instanceId
                    ? `${systemInfo.data.instanceId.slice(0, 13)}…`
                    : "—"}
                </dd>
              </div>
              <div>
                <dt>PostgreSQL</dt>
                <dd>{readiness.data ? database : "—"}</dd>
              </div>
              <div>
                <dt>对象存储</dt>
                <dd>{readiness.data ? storage : "—"}</dd>
              </div>
              <div>
                <dt>就绪状态</dt>
                <dd>{readiness.data?.status ?? "—"}</dd>
              </div>
            </dl>

            {systemInfo.isError || readiness.isError ? (
              <p className="status-message error">
                控制面未响应：<code>docker compose --profile app up</code>
              </p>
            ) : (
              <p className="status-message">
                {ready
                  ? "API、PostgreSQL 与对象存储均正常。前端每 15 秒通过 /readyz 复核一次。"
                  : online
                    ? "API 在线，正在等待 PostgreSQL 与对象存储就绪检查通过。"
                    : "正在等待 API 服务响应。"}
              </p>
            )}
          </aside>
        </section>

        <section className="auth-panel" id="auth" aria-labelledby="auth-title">
          <div className="auth-copy">
            <p className="eyebrow">Authentication</p>
            <h2 id="auth-title">{currentUser ? "当前登录状态" : "登录 cloudfile"}</h2>
            <p>
              {currentUser
                ? "会话保存在 HttpOnly Cookie 中。退出登录会同时在服务端撤销当前会话。"
                : "使用 OIDC 身份提供方登录，或使用仅用于运维的本地管理员账号。"}
            </p>
            {authConfig.data?.emergencyModeActive ? (
              <p className="auth-notice">应急模式当前处于激活状态。</p>
            ) : null}
          </div>

          {currentUser && authMe.data ? (
            <div className="auth-card account-card">
              <div>
                <p className="card-label">{methodLabels[authMe.data.method] ?? authMe.data.method}</p>
                <p className="account-name">{currentUser.displayName}</p>
                <p className="account-meta">
                  {currentUser.email ?? "未绑定邮箱"}
                  {currentUser.isPlatformAdmin ? " · 平台管理员" : ""}
                </p>
              </div>
              <div className="account-actions">
                {authMe.data.emergencyModeId ? (
                  <span className="status-pill">应急模式会话</span>
                ) : null}
                <button
                  className="button secondary"
                  type="button"
                  onClick={() => signOut.mutate()}
                  disabled={signOut.isPending}
                >
                  {signOut.isPending ? "正在退出…" : "退出登录"}
                </button>
                {signOut.isError ? (
                  <p className="form-error" role="alert">
                    {signOut.error.message}
                  </p>
                ) : null}
              </div>
            </div>
          ) : (
            <div className="auth-card">
              {authConfig.isPending || authMe.isPending ? (
                <p className="auth-loading">正在读取登录方式…</p>
              ) : (
                <>
                  {providers.length > 0 ? (
                    <div className="oidc-list">
                      <p className="card-label">单点登录</p>
                      {providers.map((provider) => (
                        <a
                          key={provider.slug}
                          className="button primary oidc-button"
                          href={oidcLoginUrl(provider.slug)}
                        >
                          使用 {provider.slug} 登录
                        </a>
                      ))}
                    </div>
                  ) : null}

                  {authConfig.data?.localAdminEnabled !== false ? (
                    <form className="login-form" onSubmit={handleLogin}>
                      <p className="card-label">本地管理员</p>
                      <label>
                        <span>用户名</span>
                        <input
                          name="username"
                          autoComplete="username"
                          value={username}
                          onChange={(event) => setUsername(event.target.value)}
                          required
                        />
                      </label>
                      <label>
                        <span>密码</span>
                        <input
                          name="password"
                          type="password"
                          autoComplete="current-password"
                          value={password}
                          onChange={(event) => setPassword(event.target.value)}
                          required
                        />
                      </label>
                      {login.isError ? (
                        <p className="form-error" role="alert">
                          {login.error.message === "invalid username or password"
                            ? "用户名或密码错误。"
                            : login.error.message}
                        </p>
                      ) : null}
                      <button className="button primary" type="submit" disabled={login.isPending}>
                        {login.isPending ? "正在登录…" : "登录"}
                      </button>
                    </form>
                  ) : null}

                  {authConfig.isError || authMe.isError ? (
                    <p className="form-error" role="alert">
                      无法读取认证配置：{authConfig.error?.message ?? authMe.error?.message}
                    </p>
                  ) : null}
                </>
              )}
            </div>
          )}
        </section>

        {currentUser ? <Workspace /> : null}

        <section className="principles" aria-label="架构原则">
          <article>
            <span className="index">01</span>
            <h2>控制面与数据面分离</h2>
            <p>身份、权限、配额和元数据由 PostgreSQL 与 API 管理，文件字节只存在于不可变对象中。</p>
          </article>
          <article>
            <span className="index">02</span>
            <h2>逻辑文件与物理对象解耦</h2>
            <p>UUIDv7 标识内部实体；对象 key 由 blob ID 派生，重命名和移动只修改元数据。</p>
          </article>
          <article>
            <span className="index">03</span>
            <h2>可验证的完整性</h2>
            <p>优先使用 S3 原生 CRC64NVME 校验和，RustFS 等兼容后端通过适配层与测试矩阵接入。</p>
          </article>
        </section>

        <section className="roadmap" aria-label="阶段进度">
          <div className="section-head">
            <p className="eyebrow">Now building</p>
            <h2>阶段 7：预览与缩略图（单对象）</h2>
          </div>
          <ol className="roadmap-list">
            {roadmap.map((item) => (
              <li key={item.label} data-state={item.state}>
                <span className="roadmap-marker" aria-hidden="true" />
                <span>{item.label}</span>
                <span className="roadmap-state">
                  {item.state === "done" ? "已完成" : item.state === "next" ? "下一步" : "计划中"}
                </span>
              </li>
            ))}
          </ol>
        </section>
      </main>

      <footer>
        <span>cloudfile</span>
        <span>Rust · Axum · SQLx · React · OpenAPI</span>
      </footer>
    </div>
  );
}

export default App;
