import { useQuery } from "@tanstack/react-query";
import { UserRound } from "lucide-react";

import { fetchAuthMe } from "../api/auth";
import { SettingsNav } from "../components/SettingsNav";

const methodLabels: Record<string, string> = {
  local_admin: "本地管理员",
  oidc: "OIDC",
  emergency: "应急模式",
  api_token: "API Token",
};

export function AccountSettingsPage() {
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const user = authMe.data?.user;

  return (
    <section className="page-stack" aria-labelledby="account-settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Account</p>
          <h1 id="account-settings-title">账户</h1>
          <p className="page-desc">当前登录身份与账户资料。</p>
        </div>
      </header>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <UserRound size={20} />
          </div>
          <div>
            <h2>账户信息</h2>
            <p>当前登录身份与会话信息</p>
          </div>
        </div>
        {authMe.isPending ? (
          <p className="settings-note">正在加载账户…</p>
        ) : authMe.isError ? (
          <p className="form-error" role="alert">
            {authMe.error.message}
          </p>
        ) : (
          <dl className="detail-list">
            <div>
              <dt>显示名称</dt>
              <dd>{user?.displayName ?? "—"}</dd>
            </div>
            <div>
              <dt>邮箱</dt>
              <dd>{user?.email ?? "未绑定邮箱"}</dd>
            </div>
            <div>
              <dt>登录方式</dt>
              <dd>
                {authMe.data ? methodLabels[authMe.data.method] ?? authMe.data.method : "—"}
              </dd>
            </div>
            <div>
              <dt>平台角色</dt>
              <dd>{user?.isPlatformAdmin ? "平台管理员" : "普通用户"}</dd>
            </div>
          </dl>
        )}
        <p className="settings-note">
          会话保存在 HttpOnly Cookie 中；浏览器不保存 OIDC token 或 API Token 明文。
        </p>
      </article>
    </section>
  );
}
