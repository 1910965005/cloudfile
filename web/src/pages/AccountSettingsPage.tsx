import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Camera,
  Save,
  ShieldCheck,
  Smile,
  Trash2,
  UserRound,
} from "lucide-react";
import { type ChangeEvent, type FormEvent, useEffect, useRef, useState } from "react";

import {
  deleteAvatar,
  fetchAuthMe,
  updateProfile,
  uploadAvatar,
} from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { AvatarCropDialog } from "../components/AvatarCropDialog";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { SettingsNav } from "../components/SettingsNav";
import { UserAvatar, UserStatus } from "../components/UserAvatar";

const methodLabels: Record<string, string> = {
  local_admin: "本地管理员",
  oidc: "OIDC",
  emergency: "应急模式",
  api_token: "API Token",
};

const statusTemplates = [
  { emoji: "💼", text: "忙碌中" },
  { emoji: "📅", text: "会议中" },
  { emoji: "🔕", text: "请勿打扰" },
  { emoji: "🌴", text: "休假中" },
  { emoji: "🎯", text: "专注中" },
  { emoji: "☕", text: "离开中" },
];

const allowedAvatarTypes = ["image/png", "image/jpeg", "image/webp"];

export function AccountSettingsPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const user = authMe.data?.user;
  const fileInputRef = useRef<HTMLInputElement>(null);

  const [displayName, setDisplayName] = useState("");
  const [statusEmoji, setStatusEmoji] = useState("");
  const [statusText, setStatusText] = useState("");
  const [cropFile, setCropFile] = useState<File | null>(null);
  const [confirmRemoveAvatar, setConfirmRemoveAvatar] = useState(false);

  useEffect(() => {
    if (!user) return;
    setDisplayName(user.displayName ?? "");
    setStatusEmoji(user.statusEmoji ?? "");
    setStatusText(user.statusText ?? "");
  }, [user]);

  function applyAuthMe(data: Awaited<ReturnType<typeof updateProfile>>) {
    queryClient.setQueryData(["auth-me"], data);
    void queryClient.invalidateQueries({ queryKey: ["comments"] });
    void queryClient.invalidateQueries({ queryKey: ["space-members"] });
    void queryClient.invalidateQueries({ queryKey: ["directory-users"] });
  }

  const profileMutation = useMutation({
    mutationFn: () =>
      updateProfile({
        displayName: displayName.trim(),
        statusEmoji: statusEmoji.trim() || null,
        statusText: statusText.trim() || null,
      }),
    onSuccess: (data) => {
      queryClient.setQueryData(["auth-me"], data);
      toast.notify("个人资料已保存", "success");
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const avatarMutation = useMutation({
    mutationFn: uploadAvatar,
    onSuccess: (data) => {
      setCropFile(null);
      applyAuthMe(data);
      toast.notify("头像已更新", "success");
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const removeAvatarMutation = useMutation({
    mutationFn: deleteAvatar,
    onSuccess: (data) => {
      setConfirmRemoveAvatar(false);
      applyAuthMe(data);
      toast.notify("已移除头像，使用内置头像", "success");
    },
    onError: (error) => {
      setConfirmRemoveAvatar(false);
      toast.notify(error.message, "error");
    },
  });

  function handleSaveProfile(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (profileMutation.isPending) return;
    if (!displayName.trim()) {
      toast.notify("显示名称不能为空", "error");
      return;
    }
    profileMutation.mutate();
  }

  function handleAvatarFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0] ?? null;
    event.target.value = "";
    if (!file) return;
    if (!allowedAvatarTypes.includes(file.type)) {
      toast.notify("头像仅支持 PNG、JPEG 或 WebP 图片", "error");
      return;
    }
    if (file.size > 5 * 1024 * 1024) {
      toast.notify("原始图片不能超过 5 MiB", "error");
      return;
    }
    avatarMutation.reset();
    setCropFile(file);
  }

  return (
    <section className="page-stack" aria-labelledby="account-settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Account</p>
          <h1 id="account-settings-title">账户</h1>
          <p className="page-desc">管理头像、显示名称与当前状态。</p>
        </div>
      </header>

      <article className="settings-card account-profile-card">
        <div className="profile-hero">
          <UserAvatar
            user={{
              id: user?.id,
              displayName: displayName || user?.displayName,
              avatarUrl: user?.avatarUrl,
            }}
            size="xl"
          />
          <div className="profile-hero-info">
            <strong>{user?.displayName ?? "未登录"}</strong>
            <UserStatus emoji={user?.statusEmoji} text={user?.statusText} />
            <span className="cell-muted">
              {authMe.data ? methodLabels[authMe.data.method] ?? authMe.data.method : "—"} ·{" "}
              {user?.email ?? "未绑定邮箱"}
            </span>
          </div>
          <div className="profile-avatar-actions">
            <button
              className="button secondary"
              type="button"
              onClick={() => fileInputRef.current?.click()}
              disabled={avatarMutation.isPending}
            >
              <Camera size={16} />
              {user?.avatarUrl ? "更换头像" : "上传头像"}
            </button>
            {user?.avatarUrl ? (
              <button
                className="button ghost danger-text"
                type="button"
                onClick={() => setConfirmRemoveAvatar(true)}
                disabled={removeAvatarMutation.isPending}
              >
                <Trash2 size={16} />
                移除头像
              </button>
            ) : null}
            <input
              ref={fileInputRef}
              className="sr-only"
              type="file"
              accept="image/png,image/jpeg,image/webp"
              aria-label="选择头像图片"
              onChange={handleAvatarFile}
            />
          </div>
        </div>
        <p className="settings-note">
          上传图片后会打开裁剪窗口，可拖动并缩放为圆形头像；未配置头像时使用内置颜色头像。
        </p>
      </article>

      <form className="settings-card" onSubmit={handleSaveProfile}>
        <div className="settings-card-head">
          <div className="settings-icon">
            <UserRound size={20} />
          </div>
          <div>
            <h2>个人资料</h2>
            <p>显示名称与当前状态会对其他成员可见</p>
          </div>
        </div>

        <label>
          <span>显示名称</span>
          <input
            aria-label="显示名称"
            value={displayName}
            maxLength={80}
            onChange={(event) => setDisplayName(event.target.value)}
            disabled={profileMutation.isPending}
          />
        </label>

        <div className="profile-status-editor">
          <div className="field-label">
            <Smile size={15} aria-hidden="true" /> 当前状态
          </div>
          <div className="status-template-grid" aria-label="状态模板">
            {statusTemplates.map((template) => (
              <button
                key={template.text}
                className="button ghost compact status-template"
                type="button"
                onClick={() => {
                  setStatusEmoji(template.emoji);
                  setStatusText(template.text);
                }}
              >
                <span aria-hidden="true">{template.emoji}</span>
                {template.text}
              </button>
            ))}
          </div>
          <div className="profile-status-inputs">
            <label>
              <span>状态 emoji</span>
              <input
                aria-label="状态 emoji"
                value={statusEmoji}
                maxLength={16}
                placeholder="例如 💼"
                onChange={(event) => setStatusEmoji(event.target.value)}
                disabled={profileMutation.isPending}
              />
            </label>
            <label>
              <span>状态文字</span>
              <input
                aria-label="状态文字"
                value={statusText}
                maxLength={100}
                placeholder="例如：忙碌中"
                onChange={(event) => setStatusText(event.target.value)}
                disabled={profileMutation.isPending}
              />
            </label>
          </div>
          <div className="profile-status-preview">
            <span className="cell-muted">预览：</span>
            <UserStatus emoji={statusEmoji} text={statusText} />
          </div>
        </div>

        {profileMutation.isError ? (
          <p className="form-error" role="alert">
            {profileMutation.error.message}
          </p>
        ) : null}

        <div className="settings-card-footer">
          <button
            className="button ghost"
            type="button"
            onClick={() => {
              setStatusEmoji("");
              setStatusText("");
            }}
            disabled={profileMutation.isPending}
          >
            清除状态
          </button>
          <button
            className="button primary"
            type="submit"
            disabled={profileMutation.isPending}
          >
            <Save size={16} />
            {profileMutation.isPending ? "保存中…" : "保存资料"}
          </button>
        </div>
      </form>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <ShieldCheck size={20} />
          </div>
          <div>
            <h2>账户信息</h2>
            <p>邮箱由 OIDC 或本地管理员身份来源维护，不可在此修改</p>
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

      <AvatarCropDialog
        file={cropFile}
        pending={avatarMutation.isPending}
        error={avatarMutation.isError ? avatarMutation.error.message : null}
        onClose={() => {
          if (!avatarMutation.isPending) setCropFile(null);
        }}
        onConfirm={(input) => avatarMutation.mutate(input)}
      />

      <ConfirmDialog
        open={confirmRemoveAvatar}
        title="移除头像"
        description="移除后将恢复使用内置颜色头像，确定继续吗？"
        confirmLabel="确认移除"
        tone="danger"
        pending={removeAvatarMutation.isPending}
        error={removeAvatarMutation.isError ? removeAvatarMutation.error.message : null}
        onConfirm={() => removeAvatarMutation.mutate()}
        onClose={() => setConfirmRemoveAvatar(false)}
      />
    </section>
  );
}
