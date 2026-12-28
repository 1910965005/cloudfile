import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { KeyRound, ShieldCheck } from "lucide-react";
import { type FormEvent, useState } from "react";

import { verifyMfa } from "../api/auth";

export function MfaPage() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [code, setCode] = useState("");

  const verify = useMutation({
    mutationFn: verifyMfa,
    onSuccess: (me) => {
      queryClient.setQueryData(["auth-me"], me);
      void queryClient.invalidateQueries({ queryKey: ["spaces"] });
      void navigate({ to: "/files", replace: true });
    },
  });

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmed = code.trim();
    if (!trimmed) return;
    verify.mutate(trimmed);
  }

  return (
    <div className="login-page login-centered-page">
      <div className="login-centered-shell">
        <div className="brand login-centered-brand">
          <span className="brand-mark" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
          <span>cloudfile</span>
        </div>

        <section className="login-card login-centered-card" aria-labelledby="mfa-title">
          <div className="login-card-head">
            <div className="login-card-icon" aria-hidden="true">
              <KeyRound size={20} />
            </div>
            <div>
              <h2 id="mfa-title">二次验证</h2>
              <p className="settings-note">输入身份验证器中的 6 位验证码，或使用一次性恢复码。</p>
            </div>
          </div>

          <form className="dialog-form" onSubmit={handleSubmit}>
            <label>
              <span>验证码或恢复码</span>
              <input
                aria-label="验证码或恢复码"
                autoComplete="one-time-code"
                autoFocus
                inputMode="text"
                value={code}
                onChange={(event) => setCode(event.target.value)}
                disabled={verify.isPending}
              />
            </label>
            {verify.isError ? (
              <p className="form-error" role="alert">
                {verify.error.message}
              </p>
            ) : null}
            <div className="dialog-actions">
              <Link className="button secondary" to="/login">
                返回登录
              </Link>
              <button
                className="button primary"
                type="submit"
                disabled={verify.isPending || !code.trim()}
              >
                <ShieldCheck size={16} />
                {verify.isPending ? "验证中…" : "完成验证"}
              </button>
            </div>
          </form>
        </section>
      </div>
    </div>
  );
}
