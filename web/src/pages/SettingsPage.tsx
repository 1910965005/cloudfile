import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  HardDrive,
  KeyRound,
  Monitor,
  Moon,
  Palette,
  Server,
  ShieldCheck,
  Sun,
  UploadCloud,
  UserRound,
  Users,
} from "lucide-react";

import { fetchAuthMe } from "../api/auth";
import { SettingsNav } from "../components/SettingsNav";
import { StorageUsage } from "../components/StorageUsage";
import { UserAvatar, UserStatus } from "../components/UserAvatar";
import { modeLabels, useTheme, type ThemeMode } from "../theme/ThemeProvider";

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
  const { mode, resolvedMode, setMode } = useTheme();
  const user = authMe.data?.user;

  return (
    <section className="page-stack" aria-labelledby="settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Settings</p>
          <h1 id="settings-title">设置</h1>
          <p className="page-desc">管理账户、安全、会话、API Token、上传偏好与界面外观。</p>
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
              <p>管理头像、显示名称与当前状态</p>
            </div>
          </div>
          <div className="settings-account-summary">
            <UserAvatar
              user={{
                id: user?.id,
                displayName: user?.displayName,
                avatarUrl: user?.avatarUrl,
              }}
              size="lg"
            />
            <div className="cell-stack">
              <strong>{user?.displayName ?? "—"}</strong>
              <UserStatus emoji={user?.statusEmoji} text={user?.statusText} />
              <span className="cell-muted">{user?.email ?? "未绑定邮箱"}</span>
            </div>
          </div>
          <dl className="detail-list">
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
          <div className="settings-card-footer">
            <Link className="button secondary" to="/settings/account">
              编辑个人资料
            </Link>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <HardDrive size={20} />
            </div>
            <div>
              <h2>个人空间用量</h2>
              <p>仅统计你的个人空间配额、用量与文件数量</p>
            </div>
          </div>
          <StorageUsage />
          <div className="settings-card-footer">
            <span className="cell-muted">团队/共享空间不计入此统计</span>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Palette size={20} />
            </div>
            <div>
              <h2>外观</h2>
              <p>
                当前：{modeLabels[mode]}（实际显示 {modeLabels[resolvedMode]}）
              </p>
            </div>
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
            cloudfile 使用单一设计系统：浅色与深色两套语义 Token，跟随系统时自动切换。
          </p>
          <div className="settings-card-footer">
            <span className="cell-muted">外观偏好自动保存</span>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <ShieldCheck size={20} />
            </div>
            <div>
              <h2>账号安全</h2>
              <p>启用两步验证（TOTP），查看恢复码剩余数量</p>
            </div>
          </div>
          <p className="settings-note">
            使用身份验证器应用或恢复码保护本地密码及 OIDC 登录后的二次验证。
          </p>
          <div className="settings-card-footer">
            <Link className="button secondary" to="/settings/security">
              <ShieldCheck size={16} />
              打开账号安全
            </Link>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Users size={20} />
            </div>
            <div>
              <h2>活跃会话</h2>
              <p>查看登录设备并撤销其他浏览器会话</p>
            </div>
          </div>
          <p className="settings-note">
            会话列表会根据当前账户动态增长；撤销后对应设备需要重新登录。
          </p>
          <div className="settings-card-footer">
            <Link className="button secondary" to="/settings/sessions">
              <Monitor size={16} />
              管理活跃会话
            </Link>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <KeyRound size={20} />
            </div>
            <div>
              <h2>API Token</h2>
              <p>用于 CLI、脚本与第三方客户端</p>
            </div>
          </div>
          <p className="settings-note">
            明文仅在创建后显示一次；可创建、查看状态并撤销 API Token。
          </p>
          <div className="settings-card-footer">
            <Link className="button secondary" to="/settings/tokens">
              <KeyRound size={16} />
              管理 API Token
            </Link>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Server size={20} />
            </div>
            <div>
              <h2>WebDAV 连接</h2>
              <p>使用 API Token 在 Windows、macOS、rclone 等客户端挂载空间</p>
            </div>
          </div>
          <p className="settings-note">
            查看当前部署是否启用 WebDAV 网关、复制真实端点、创建专用 Token 并检查连接。
          </p>
          <div className="settings-card-footer">
            <Link className="button secondary" to="/settings/webdav">
              <Server size={16} />
              打开 WebDAV 配置引导
            </Link>
          </div>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <UploadCloud size={20} />
            </div>
            <div>
              <h2>上传偏好</h2>
              <p>保存在当前浏览器，作为上传队列的默认设置</p>
            </div>
          </div>
          <p className="settings-note">
            配置默认上传方式和分片并发数，调整后可在上传队列中立即生效。
          </p>
          <div className="settings-card-footer">
            <Link className="button secondary" to="/settings/uploads">
              <UploadCloud size={16} />
              配置上传偏好
            </Link>
          </div>
        </article>
      </div>
    </section>
  );
}
