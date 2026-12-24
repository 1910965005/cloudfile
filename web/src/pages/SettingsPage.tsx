import { useQuery } from "@tanstack/react-query";
import { Check, Monitor, Moon, Palette, ShieldCheck, Sun, UserRound } from "lucide-react";

import { fetchAuthMe } from "../api/auth";
import {
  modeLabels,
  themeLabels,
  useTheme,
  type ThemeMode,
  type ThemeName,
} from "../theme/ThemeProvider";

const themes: Array<{ id: ThemeName; description: string; swatches: string[] }> = [
  {
    id: "fluent",
    description: "Mica/Acrylic 灵感表面、精细层级与生产力密度，默认主题。",
    swatches: ["#0b6e69", "#eef2f5", "#13202b"],
  },
  {
    id: "material",
    description: "Material 3 语义色与更大圆角、留白，预留主题包。",
    swatches: ["#1a73e8", "#f8f8fb", "#1b1b21"],
  },
  {
    id: "apple",
    description: "Apple HIG / Liquid Glass 层次与克制视觉，预留主题包。",
    swatches: ["#007aff", "#f5f5f7", "#1d1d1f"],
  },
];

const modes: Array<{ id: ThemeMode; icon: typeof Sun }> = [
  { id: "light", icon: Sun },
  { id: "dark", icon: Moon },
  { id: "system", icon: Monitor },
];

const methodLabels: Record<string, string> = {
  local_admin: "本地管理员",
  oidc: "OIDC",
  emergency: "应急模式",
  api_token: "API Token",
};

export function SettingsPage() {
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const { theme, mode, resolvedMode, setTheme, setMode } = useTheme();
  const user = authMe.data?.user;

  return (
    <section className="page-stack" aria-labelledby="settings-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Settings</p>
          <h1 id="settings-title">设置</h1>
          <p className="page-desc">管理账户信息与界面外观。更多设置将在后续阶段接入。</p>
        </div>
      </header>

      <div className="settings-grid">
        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <UserRound size={20} />
            </div>
            <div>
              <h2>账户</h2>
              <p>当前登录身份与会话信息</p>
            </div>
          </div>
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
          <p className="settings-note">
            会话保存在 HttpOnly Cookie 中；浏览器不保存 OIDC token。API Token 管理界面将在 Phase 3 接入。
          </p>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Palette size={20} />
            </div>
            <div>
              <h2>外观主题</h2>
              <p>
                当前：{themeLabels[theme]} · {modeLabels[mode]}（实际 {modeLabels[resolvedMode]}）
              </p>
            </div>
          </div>

          <div className="theme-grid" role="radiogroup" aria-label="主题风格">
            {themes.map((item) => {
              const active = theme === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  className={`theme-card${active ? " active" : ""}`}
                  onClick={() => setTheme(item.id)}
                >
                  <span className="theme-swatches" aria-hidden="true">
                    {item.swatches.map((color) => (
                      <i key={color} style={{ background: color }} />
                    ))}
                  </span>
                  <span className="theme-card-title">
                    {themeLabels[item.id]}
                    {active ? <Check size={16} /> : null}
                  </span>
                  <span className="theme-card-desc">{item.description}</span>
                </button>
              );
            })}
          </div>

          <div className="mode-row">
            <span className="field-label">显示模式</span>
            <div className="segmented" role="radiogroup" aria-label="显示模式">
              {modes.map((item) => {
                const Icon = item.icon;
                const active = mode === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    className={active ? "active" : ""}
                    onClick={() => setMode(item.id)}
                  >
                    <Icon size={16} />
                    {modeLabels[item.id]}
                  </button>
                );
              })}
            </div>
          </div>

          <p className="settings-note">
            <ShieldCheck size={15} />
            主题使用语义 Token 模块化实现；后续主题包只扩展 Token，不改变业务组件逻辑。
          </p>
        </article>
      </div>
    </section>
  );
}
