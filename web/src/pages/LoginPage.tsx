import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { ArrowRight, Database, HardDrive, LockKeyhole, ShieldCheck } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";

import {
  fetchAuthConfig,
  fetchAuthMe,
  loginLocalAdmin,
  oidcLoginUrl,
} from "../api/auth";
import { fetchReadiness, fetchSystemInfo } from "../api/system";

export function LoginPage() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { next?: string };
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");

  const authConfig = useQuery({ queryKey: ["auth-config"], queryFn: fetchAuthConfig, retry: false });
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe, retry: false });
  const systemInfo = useQuery({ queryKey: ["system-info"], queryFn: fetchSystemInfo, retry: false });
  const readiness = useQuery({ queryKey: ["readiness"], queryFn: fetchReadiness, retry: false });

  const nextPath =
    search.next && search.next.startsWith("/") && !search.next.startsWith("//")
      ? search.next
      : "/files";

  const login = useMutation({
    mutationFn: ({ username, password }: { username: string; password: string }) =>
      loginLocalAdmin(username, password),
    onSuccess: (me) => {
      queryClient.setQueryData(["auth-me"], me);
      setPassword("");
      void navigate({ to: nextPath, replace: true });
    },
  });

  useEffect(() => {
    if (authMe.data) {
      void navigate({ to: nextPath, replace: true });
    }
  }, [authMe.data, navigate, nextPath]);

  function handleLogin(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    login.mutate({ username: username.trim(), password });
  }

  const providers = authConfig.data?.oidcProviders ?? [];
  const ready = readiness.data?.status === "ready";
  const databaseLabel =
    readiness.data?.database === "ok"
      ? "就绪"
      : readiness.data?.database === "unavailable"
        ? "数据库未就绪"
        : readiness.data?.database ?? "检查中";
  const storageLabel =
    readiness.data?.storage === "ok"
      ? "就绪"
      : readiness.data?.storage === "unavailable"
        ? "对象存储未就绪"
        : readiness.data?.storage ?? "检查中";

  return (
    <div className="login-page">
      <div className="login-shell">
        <section className="login-aside">
          <div className="brand login-brand">
            <span className="brand-mark" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
            <span>cloudfile</span>
          </div>
          <div className="login-aside-copy">
            <p className="eyebrow">API-first cloud drive</p>
            <h1>你的文件，统一在一个空间里。</h1>
            <p className="login-lede">
              基于 PostgreSQL 与 S3 兼容对象存储的自托管云盘。文件浏览、上传、预览与下载都通过同一套 API
              提供，客户端与协议层保持一致。
            </p>
          </div>
          <div className="login-status-list" aria-label="服务状态">
            <div className="login-status-row">
              <span className="status-dot" data-tone={ready ? "online" : "pending"} />
              <div>
                <strong>
                  {readiness.data
                    ? ready
                      ? "控制面就绪"
                      : "控制面未就绪"
                    : "正在检查服务状态"}
                </strong>
                <span>
                  {systemInfo.data?.name ?? "cloudfile"} · {systemInfo.data?.version ?? "0.1.0"}
                </span>
              </div>
            </div>
            <div className="login-status-row">
              <Database size={16} />
              <div>
                <strong>PostgreSQL</strong>
                <span>{databaseLabel}</span>
              </div>
            </div>
            <div className="login-status-row">
              <HardDrive size={16} />
              <div>
                <strong>对象存储</strong>
                <span>{storageLabel}</span>
              </div>
            </div>
          </div>
          <p className="login-footnote">v0.7 架构 · 0.1.0 实现</p>
        </section>

        <section className="login-card" aria-labelledby="login-title">
          <div className="login-card-head">
            <div className="login-card-icon" aria-hidden="true">
              <LockKeyhole size={20} />
            </div>
            <div>
              <p className="eyebrow">Authentication</p>
              <h2 id="login-title">登录 cloudfile</h2>
            </div>
          </div>
          <p className="login-card-desc">
            使用 OIDC 身份提供方登录，或使用仅用于运维的本地管理员账号。
          </p>

          {authConfig.data?.emergencyModeActive ? (
            <p className="notice danger">
              <ShieldCheck size={16} />
              应急模式当前处于激活状态。
            </p>
          ) : null}

          {authConfig.isPending || authMe.isPending ? (
            <div className="route-loading">
              <span className="spinner" aria-hidden="true" />
              正在读取登录方式…
            </div>
          ) : (
            <>
              {providers.length > 0 ? (
                <div className="oidc-list">
                  <p className="field-label">单点登录</p>
                  {providers.map((provider) => (
                    <a
                      key={provider.slug}
                      className="button secondary oidc-button"
                      href={oidcLoginUrl(provider.slug)}
                    >
                      使用 {provider.slug} 登录
                      <ArrowRight size={16} />
                    </a>
                  ))}
                </div>
              ) : null}

              {authConfig.data?.localAdminEnabled !== false ? (
                <form className="login-form" onSubmit={handleLogin}>
                  <p className="field-label">本地管理员</p>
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
                  <button className="button primary wide" type="submit" disabled={login.isPending}>
                    {login.isPending ? "正在登录…" : "登录"}
                    <ArrowRight size={16} />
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
        </section>
      </div>
    </div>
  );
}
