import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import * as Dialog from "@radix-ui/react-dialog";
import {
  Check,
  Copy,
  KeyRound,
  Monitor,
  Moon,
  Palette,
  Save,
  Server,
  ShieldCheck,
  Sun,
  Trash2,
  UploadCloud,
  UserRound,
  X,
} from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createApiToken,
  fetchApiTokens,
  fetchAuthMe,
  fetchSessions,
  revokeApiToken,
  revokeOtherSessions,
  revokeSession,
  type ApiTokenDto,
  type SessionDto,
} from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import {
  readUploadPreferences,
  saveUploadPreferences,
  type PreferredUploadMode,
} from "../features/uploads/preferences";
import { formatDate } from "../format";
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

const availableScopes = [
  { id: "spaces:read", label: "读取空间与文件" },
  { id: "spaces:write", label: "写入空间与文件" },
];

function tokenStatus(token: ApiTokenDto): { label: string; tone: "active" | "revoked" | "expired" } {
  if (token.revokedAt) return { label: "已撤销", tone: "revoked" };
  if (token.expiresAt && new Date(token.expiresAt).getTime() <= Date.now()) {
    return { label: "已过期", tone: "expired" };
  }
  return { label: "有效", tone: "active" };
}

export function SettingsPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const tokensQuery = useQuery({
    queryKey: ["api-tokens"],
    queryFn: fetchApiTokens,
    enabled: Boolean(authMe.data),
    retry: false,
  });
  const { theme, mode, resolvedMode, setTheme, setMode } = useTheme();
  const user = authMe.data?.user;

  const [tokenName, setTokenName] = useState("");
  const [tokenScopes, setTokenScopes] = useState<string[]>(["spaces:read"]);
  const [tokenExpires, setTokenExpires] = useState("");
  const [createdToken, setCreatedToken] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<ApiTokenDto | null>(null);
  const [sessionTarget, setSessionTarget] = useState<SessionDto | null>(null);
  const [confirmRevokeOthers, setConfirmRevokeOthers] = useState(false);
  const [uploadPrefs, setUploadPrefs] = useState(() => readUploadPreferences());
  const sessionsQuery = useQuery({
    queryKey: ["auth-sessions"],
    queryFn: fetchSessions,
    enabled: Boolean(authMe.data),
    retry: false,
  });
  const revokeSessionMutation = useMutation({
    mutationFn: (sessionId: string) => revokeSession(sessionId),
    onSuccess: async () => {
      setSessionTarget(null);
      toast.notify("会话已撤销", "success");
      await queryClient.invalidateQueries({ queryKey: ["auth-sessions"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const revokeOthersMutation = useMutation({
    mutationFn: () => revokeOtherSessions(),
    onSuccess: async (count) => {
      setConfirmRevokeOthers(false);
      toast.notify(`已撤销 ${count} 个其他会话`, "success");
      await queryClient.invalidateQueries({ queryKey: ["auth-sessions"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const createTokenMutation = useMutation({
    mutationFn: () => {
      let expiresAt: string | null = null;
      if (tokenExpires) {
        const parsed = new Date(tokenExpires);
        if (Number.isNaN(parsed.getTime())) {
          throw new Error("有效期时间格式无效");
        }
        expiresAt = parsed.toISOString();
      }
      return createApiToken({
        name: tokenName.trim(),
        scopes: tokenScopes,
        expiresAt,
      });
    },
    onSuccess: async (created) => {
      setCreatedToken(created.token);
      setTokenName("");
      setTokenExpires("");
      toast.notify("API Token 已创建", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
  });

  const revokeTokenMutation = useMutation({
    mutationFn: (tokenId: string) => revokeApiToken(tokenId),
    onSuccess: async () => {
      setRevokeTarget(null);
      toast.notify("API Token 已撤销", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  function toggleScope(scope: string) {
    setTokenScopes((previous) =>
      previous.includes(scope)
        ? previous.filter((item) => item !== scope)
        : [...previous, scope],
    );
  }

  function handleCreateToken(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (createTokenMutation.isPending) return;
    if (!tokenName.trim()) {
      toast.notify("请输入 Token 名称", "error");
      return;
    }
    if (tokenScopes.length === 0) {
      toast.notify("至少选择一个 scope", "error");
      return;
    }
    createTokenMutation.mutate();
  }

  async function copyCreatedToken() {
    if (!createdToken) return;
    try {
      await navigator.clipboard.writeText(createdToken);
      toast.notify("已复制 Token", "success");
    } catch {
      toast.notify("复制失败，请手动选择复制", "error");
    }
  }

  function handleSaveUploadPrefs(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const normalized = saveUploadPreferences(uploadPrefs);
    setUploadPrefs(normalized);
    toast.notify("上传偏好已保存", "success");
  }

  return (
    <section className="page-stack" aria-labelledby="settings-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Settings</p>
          <h1 id="settings-title">设置</h1>
          <p className="page-desc">管理账户、API Token、上传偏好与界面外观。</p>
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
            会话保存在 HttpOnly Cookie 中；浏览器不保存 OIDC token 或 API Token 明文。
          </p>
        </article>

        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Monitor size={20} />
            </div>
            <div>
              <h2>活跃会话</h2>
              <p>查看并撤销其他浏览器会话（不会影响 API Token）</p>
            </div>
          </div>
          {sessionsQuery.isPending ? (
            <p className="settings-note">正在加载会话…</p>
          ) : sessionsQuery.isError ? (
            <p className="form-error">{sessionsQuery.error.message}</p>
          ) : (
            <div className="session-list">
              {(sessionsQuery.data ?? []).map((session) => (
                <div className="session-row" key={session.id}>
                  <div>
                    <strong>{methodLabels[session.authMethod] ?? session.authMethod}</strong>
                    {session.current ? <span className="side-badge">当前</span> : null}
                    <div className="cell-muted">
                      登录于 {formatDate(session.createdAt)} · 最近活动{" "}
                      {formatDate(session.lastSeenAt)}
                    </div>
                  </div>
                  {!session.current ? (
                    <button
                      className="button ghost compact"
                      type="button"
                      onClick={() => setSessionTarget(session)}
                    >
                      撤销
                    </button>
                  ) : null}
                </div>
              ))}
            </div>
          )}
          <button
            className="button secondary compact"
            type="button"
            disabled={(sessionsQuery.data ?? []).filter((item) => !item.current).length === 0}
            onClick={() => setConfirmRevokeOthers(true)}
          >
            撤销其他会话
          </button>
          <ConfirmDialog
            open={Boolean(sessionTarget)}
            title="撤销会话"
            description={`确定撤销 ${sessionTarget?.authMethod ?? ""} 会话吗？该设备需要重新登录。`}
            confirmLabel="撤销会话"
            tone="danger"
            pending={revokeSessionMutation.isPending}
            error={revokeSessionMutation.error?.message ?? null}
            onConfirm={() => {
              if (sessionTarget) revokeSessionMutation.mutate(sessionTarget.id);
            }}
            onClose={() => setSessionTarget(null)}
          />
          <ConfirmDialog
            open={confirmRevokeOthers}
            title="撤销其他会话"
            description="将撤销除当前设备外的全部浏览器会话，确定继续吗？"
            confirmLabel="全部撤销"
            tone="danger"
            pending={revokeOthersMutation.isPending}
            error={revokeOthersMutation.error?.message ?? null}
            onConfirm={() => revokeOthersMutation.mutate()}
            onClose={() => setConfirmRevokeOthers(false)}
          />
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

        <article className="settings-card wide">
          <div className="settings-card-head">
            <div className="settings-icon">
              <KeyRound size={20} />
            </div>
            <div>
              <h2>API Token</h2>
              <p>用于 CLI、脚本与第三方客户端；明文仅在创建后显示一次</p>
            </div>
          </div>

          <form className="token-create-form" onSubmit={handleCreateToken}>
            <label>
              <span>Token 名称</span>
              <input
                aria-label="Token 名称"
                value={tokenName}
                maxLength={100}
                placeholder="例如：backup-cli"
                onChange={(event) => setTokenName(event.target.value)}
              />
            </label>
            <label>
              <span>有效期（可选）</span>
              <input
                aria-label="Token 有效期"
                type="datetime-local"
                value={tokenExpires}
                onChange={(event) => setTokenExpires(event.target.value)}
              />
            </label>
            <div className="token-scopes" role="group" aria-label="Token 权限范围">
              {availableScopes.map((scope) => {
                const checked = tokenScopes.includes(scope.id);
                return (
                  <label className="checkbox-row" key={scope.id}>
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() => toggleScope(scope.id)}
                    />
                    <span>
                      <code>{scope.id}</code> {scope.label}
                    </span>
                  </label>
                );
              })}
            </div>
            <button
              className="button primary"
              type="submit"
              disabled={createTokenMutation.isPending}
            >
              {createTokenMutation.isPending ? "创建中…" : "创建 Token"}
            </button>
          </form>
          {createTokenMutation.isError ? (
            <p className="form-error" role="alert">
              {createTokenMutation.error.message}
            </p>
          ) : null}

          {tokensQuery.isPending ? (
            <p className="settings-note">正在加载 API Token…</p>
          ) : tokensQuery.isError ? (
            <p className="form-error" role="alert">
              {tokensQuery.error.message}
            </p>
          ) : (tokensQuery.data ?? []).length === 0 ? (
            <p className="workspace-notice">尚未创建 API Token。</p>
          ) : (
            <div className="simple-table-wrap">
              <table className="simple-table token-table">
                <thead>
                  <tr>
                    <th>名称</th>
                    <th>前缀</th>
                    <th>Scopes</th>
                    <th>状态</th>
                    <th>创建 / 最后使用</th>
                    <th>过期时间</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {(tokensQuery.data ?? []).map((token) => {
                    const status = tokenStatus(token);
                    return (
                      <tr key={token.id}>
                        <td>{token.name}</td>
                        <td>
                          <code>{token.tokenPrefix}…</code>
                        </td>
                        <td>
                          <div className="scope-list">
                            {token.scopes.map((scope) => (
                              <span className="scope-chip" key={scope}>
                                {scope}
                              </span>
                            ))}
                          </div>
                        </td>
                        <td>
                          <span className={`status-pill status-${status.tone}`}>
                            {status.label}
                          </span>
                        </td>
                        <td>
                          <div className="cell-stack">
                            <span>{formatDate(token.createdAt)}</span>
                            <span className="cell-muted">
                              {token.lastUsedAt ? formatDate(token.lastUsedAt) : "从未使用"}
                            </span>
                          </div>
                        </td>
                        <td>
                          {token.expiresAt ? formatDate(token.expiresAt) : "不过期"}
                        </td>
                        <td>
                          {status.tone === "active" ? (
                            <button
                              className="text-button danger-text"
                              type="button"
                              onClick={() => setRevokeTarget(token)}
                            >
                              <Trash2 size={14} />
                              撤销
                            </button>
                          ) : null}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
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
          <div className="dialog-actions">
            <Link className="button primary" to="/settings/security">
              <ShieldCheck size={16} />
              打开账号安全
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
          <div className="dialog-actions">
            <Link className="button primary" to="/settings/webdav">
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
          <form className="dialog-form" onSubmit={handleSaveUploadPrefs}>
            <label>
              <span>默认上传方式</span>
              <select
                aria-label="默认上传方式"
                value={uploadPrefs.mode}
                onChange={(event) =>
                  setUploadPrefs((current) => ({
                    ...current,
                    mode: event.target.value as PreferredUploadMode,
                  }))
                }
              >
                <option value="auto">自动（服务端策略）</option>
                <option value="proxy">服务端中转</option>
                <option value="direct">客户端直传</option>
              </select>
            </label>
            <label>
              <span>分片并发数（1-8）</span>
              <input
                aria-label="分片并发数"
                type="number"
                min={1}
                max={8}
                value={uploadPrefs.concurrency}
                onChange={(event) =>
                  setUploadPrefs((current) => ({
                    ...current,
                    concurrency: Number(event.target.value),
                  }))
                }
              />
            </label>
            <div className="dialog-actions">
              <button className="button primary" type="submit">
                <Save size={16} />
                保存偏好
              </button>
            </div>
          </form>
        </article>
      </div>

      <Dialog.Root
        open={Boolean(createdToken)}
        onOpenChange={(next) => {
          if (!next) setCreatedToken(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>API Token 已创建</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <p className="dialog-description">
              请立即复制并妥善保存。关闭后服务端不会再返回明文 Token。
            </p>
            <div className="token-reveal-wrap">
              <code className="token-reveal">{createdToken}</code>
              <button className="button secondary" type="button" onClick={() => void copyCreatedToken()}>
                <Copy size={16} />
                复制
              </button>
            </div>
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <button className="button primary" type="button">
                  我已保存
                </button>
              </Dialog.Close>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        title="撤销 API Token"
        description={
          revokeTarget ? (
            <p>
              确定撤销 <strong>{revokeTarget.name}</strong>（{revokeTarget.tokenPrefix}…）吗？使用该
              Token 的客户端将立即无法访问 API。
            </p>
          ) : null
        }
        confirmLabel="确认撤销"
        tone="danger"
        pending={revokeTokenMutation.isPending}
        error={revokeTokenMutation.isError ? revokeTokenMutation.error.message : null}
        onConfirm={() => {
          if (revokeTarget) revokeTokenMutation.mutate(revokeTarget.id);
        }}
        onClose={() => {
          if (!revokeTokenMutation.isPending) setRevokeTarget(null);
        }}
      />
    </section>
  );
}
