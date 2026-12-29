import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { ArrowRight, LockKeyhole, ShieldCheck } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";

import { fetchAuthConfig, fetchAuthMe, loginLocalAdmin, oidcLoginUrl } from "../api/auth";
import { BrandMark } from "../components/BrandMark";
import { fetchReadiness } from "../api/system";

export function LoginPage() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { next?: string };
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");

  const authConfig = useQuery({ queryKey: ["auth-config"], queryFn: fetchAuthConfig, retry: false });
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe, retry: false });
  const readiness = useQuery({ queryKey: ["readiness"], queryFn: fetchReadiness, retry: false });

  const nextPath =
    search.next && search.next.startsWith("/") && !search.next.startsWith("//")
      ? search.next
      : "/files";

  const login = useMutation({
    mutationFn: ({ username, password }: { username: string; password: string }) =>
      loginLocalAdmin(username, password),
    onSuccess: (result) => {
      if ("mfaRequired" in result) {
        void navigate({ to: "/mfa", replace: true });
        return;
      }
      queryClient.setQueryData(["auth-me"], result);
      setPassword("");
      if (nextPath.includes("?")) {
        window.location.assign(nextPath);
      } else {
        void navigate({ to: nextPath, replace: true });
      }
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
  const serverLabel = readiness.data
    ? ready
      ? "控制面就绪"
      : "控制面未就绪"
    : readiness.isError
      ? "控制面不可用"
      : "正在检查服务状态";
  const storageLabel =
    readiness.data?.storage === "ok"
      ? "对象存储就绪"
      : readiness.data?.storage === "unavailable"
        ? "对象存储未就绪"
        : readiness.data
          ? "对象存储未配置"
          : readiness.isError
            ? "对象存储不可用"
            : "正在检查对象存储";

  return (
    <div className="login-page login-centered-page">
      <div className="login-centered-shell">
        <div className="brand login-centered-brand">
          <BrandMark className="brand-mark" />
          <span>cloudfile</span>
        </div>

        <section className="login-card login-centered-card" aria-labelledby="login-title">
          <div className="login-card-head">
            <div className="login-card-icon" aria-hidden="true">
              <LockKeyhole size={20} />
            </div>
            <div>
              <h2 id="login-title">登录</h2>
            </div>
          </div>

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

        <div className="login-compact-status" aria-label="服务状态" role="status" aria-live="polite">
          <span className="status-dot" data-tone={ready ? "online" : "pending"} />
          <span>{serverLabel}</span>
          <span className="status-sep">·</span>
          <span>{storageLabel}</span>
        </div>
      </div>
    </div>
  );
}
