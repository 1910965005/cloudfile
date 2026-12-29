import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import * as Dialog from "@radix-ui/react-dialog";
import { KeyRound, QrCode, ShieldCheck, ShieldOff, X } from "lucide-react";
import { QRCodeSVG } from "qrcode.react";
import { type FormEvent, useState } from "react";

import {
  disableTotp,
  enableTotp,
  fetchAuthMe,
  fetchTotpStatus,
  setupTotp,
} from "../api/auth";
import { fetchCapabilities } from "../api/system";
import { SettingsNav } from "../components/SettingsNav";
import { formatDate } from "../format";

export function SecurityPage() {
  const queryClient = useQueryClient();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const capabilities = useQuery({ queryKey: ["system-capabilities"], queryFn: fetchCapabilities });
  const status = useQuery({
    queryKey: ["totp-status"],
    queryFn: fetchTotpStatus,
    enabled: Boolean(authMe.data),
  });

  const [setup, setSetup] = useState<{
    secret: string;
    otpauthUri: string;
    expiresAt: string;
  } | null>(null);
  const [enableCode, setEnableCode] = useState("");
  const [disableCode, setDisableCode] = useState("");
  const [recoveryCodes, setRecoveryCodes] = useState<string[] | null>(null);

  const setupMutation = useMutation({
    mutationFn: setupTotp,
    onSuccess: (data) => {
      setSetup(data);
      setEnableCode("");
    },
  });
  const enableMutation = useMutation({
    mutationFn: enableTotp,
    onSuccess: (data) => {
      setRecoveryCodes(data.recoveryCodes);
      setSetup(null);
      setEnableCode("");
      void queryClient.invalidateQueries({ queryKey: ["totp-status"] });
    },
  });
  const disableMutation = useMutation({
    mutationFn: disableTotp,
    onSuccess: () => {
      setDisableCode("");
      void queryClient.invalidateQueries({ queryKey: ["totp-status"] });
    },
  });

  function handleEnable(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (enableCode.trim()) enableMutation.mutate(enableCode.trim());
  }

  function handleDisable(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (disableCode.trim()) disableMutation.mutate(disableCode.trim());
  }

  const available = Boolean(capabilities.data?.totpEnabled && capabilities.data?.totpConfigured);
  const enabled = Boolean(status.data?.enabled);

  return (
    <section className="page-stack" aria-labelledby="security-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Security</p>
          <h1 id="security-title">账号安全</h1>
          <p className="page-desc">管理两步验证与一次性恢复码。</p>
        </div>
        <Link className="button secondary" to="/settings">
          返回设置
        </Link>
      </header>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <ShieldCheck size={20} />
          </div>
          <div>
            <h2>两步验证（TOTP）</h2>
            <p>使用身份验证器应用生成 6 位验证码，保护密码登录和设备批准。</p>
          </div>
        </div>

        {capabilities.isPending || status.isPending ? (
          <p className="settings-note">正在读取安全状态…</p>
        ) : capabilities.isError || status.isError ? (
          <div className="async-error" role="alert">
            <span>{(capabilities.error ?? status.error)?.message ?? "读取安全状态失败"}</span>
            <button
              className="button secondary compact"
              type="button"
              onClick={() => {
                if (capabilities.isError) void capabilities.refetch();
                if (status.isError) void status.refetch();
              }}
            >
              重试
            </button>
          </div>
        ) : !available ? (
          <p className="notice warning" role="status">
            <ShieldOff size={16} />
            当前系统已临时停用 TOTP。已有配置会保留，恢复功能后可继续使用。
          </p>
        ) : enabled ? (
          <div className="dialog-form">
            <p className="workspace-notice">
              已启用两步验证
              {status.data?.enabledAt ? `，启用时间：${formatDate(status.data.enabledAt)}` : ""}
              ；剩余恢复码 {status.data?.recoveryCodesRemaining ?? 0} 个。
            </p>
            <form className="dialog-form" onSubmit={handleDisable}>
              <label>
                <span>关闭 TOTP（输入 6 位验证码或恢复码）</span>
                <input
                  aria-label="关闭 TOTP 验证码"
                  autoComplete="one-time-code"
                  value={disableCode}
                  onChange={(event) => setDisableCode(event.target.value)}
                  disabled={disableMutation.isPending}
                />
              </label>
              {disableMutation.isError ? (
                <p className="form-error" role="alert">
                  {disableMutation.error.message}
                </p>
              ) : null}
              <div className="dialog-actions">
                <button
                  className="button danger"
                  type="submit"
                  disabled={disableMutation.isPending || !disableCode.trim()}
                >
                  <ShieldOff size={16} />
                  {disableMutation.isPending ? "关闭中…" : "关闭两步验证"}
                </button>
              </div>
            </form>
          </div>
        ) : (
          <div className="dialog-form">
            {!setup ? (
              <>
                <p className="settings-note">
                  尚未启用。点击开始设置后，使用身份验证器扫描二维码或手动输入密钥，再输入验证码完成绑定。
                </p>
                {setupMutation.isError ? (
                  <p className="form-error" role="alert">
                    {setupMutation.error.message}
                  </p>
                ) : null}
                <div className="dialog-actions">
                  <button
                    className="button primary"
                    type="button"
                    onClick={() => setupMutation.mutate()}
                    disabled={setupMutation.isPending}
                  >
                    <QrCode size={16} />
                    {setupMutation.isPending ? "正在生成…" : "开始设置 TOTP"}
                  </button>
                </div>
              </>
            ) : (
              <>
                <div className="security-qr-panel">
                  <div className="security-qr">
                    <QRCodeSVG value={setup.otpauthUri} size={184} />
                  </div>
                  <div>
                    <p className="settings-note">扫描二维码，或手动输入以下密钥：</p>
                    <p>
                      <code className="security-secret">{setup.secret}</code>
                    </p>
                    <p className="settings-note">此密钥仅在本次设置期间展示，请勿分享。</p>
                  </div>
                </div>
                <form className="dialog-form" onSubmit={handleEnable}>
                  <label>
                    <span>输入验证器中的 6 位验证码</span>
                    <input
                      aria-label="启用 TOTP 验证码"
                      autoComplete="one-time-code"
                      inputMode="numeric"
                      value={enableCode}
                      onChange={(event) => setEnableCode(event.target.value)}
                      disabled={enableMutation.isPending}
                    />
                  </label>
                  {enableMutation.isError ? (
                    <p className="form-error" role="alert">
                      {enableMutation.error.message}
                    </p>
                  ) : null}
                  <div className="dialog-actions">
                    <button
                      className="button secondary"
                      type="button"
                      onClick={() => setSetup(null)}
                      disabled={enableMutation.isPending}
                    >
                      取消设置
                    </button>
                    <button
                      className="button primary"
                      type="submit"
                      disabled={enableMutation.isPending || enableCode.trim().length !== 6}
                    >
                      <KeyRound size={16} />
                      {enableMutation.isPending ? "启用中…" : "验证并启用"}
                    </button>
                  </div>
                </form>
              </>
            )}
          </div>
        )}
      </article>

      <Dialog.Root
        open={Boolean(recoveryCodes)}
        onOpenChange={(next) => {
          if (!next) setRecoveryCodes(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>请保存恢复码</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <div className="dialog-description">
              <p>恢复码只能展示这一次。每张恢复码只能使用一次，请立即妥善保存。</p>
              <ul className="security-recovery-list">
                {(recoveryCodes ?? []).map((code) => (
                  <li key={code}>
                    <code>{code}</code>
                  </li>
                ))}
              </ul>
            </div>
            <div className="dialog-actions">
              <button
                className="button primary"
                type="button"
                onClick={() => setRecoveryCodes(null)}
              >
                我已保存恢复码
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </section>
  );
}
