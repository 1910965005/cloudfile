import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Navigate, useNavigate, useSearch } from "@tanstack/react-router";
import { ArrowRight, Check, MonitorSmartphone, ShieldAlert, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import { BrandMark } from "../components/BrandMark";
import {
  type DeviceLookupResponse,
  approveDeviceAuthorization,
  denyDeviceAuthorization,
  fetchAuthMe,
  lookupDeviceAuthorization,
} from "../api/auth";

const SCOPE_LABELS: Record<string, string> = {
  "spaces:read": "读取空间与文件",
  "spaces:write": "创建、上传与修改文件",
};

function normalizeCodeInput(value: string): string {
  const cleaned = value
    .trim()
    .toUpperCase()
    .replace(/[^A-Z0-9]/g, "");
  return cleaned.length === 8 ? `${cleaned.slice(0, 4)}-${cleaned.slice(4)}` : value.trim().toUpperCase();
}

export function DeviceAuthorizationPage() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { user_code?: string };
  const [codeInput, setCodeInput] = useState(search.user_code ?? "");
  const [submittedCode, setSubmittedCode] = useState(search.user_code ?? "");

  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe, retry: false });

  const lookup = useQuery({
    queryKey: ["device-auth", submittedCode],
    queryFn: () => lookupDeviceAuthorization(submittedCode),
    enabled: Boolean(authMe.data && submittedCode),
    retry: false,
  });

  const approve = useMutation({
    mutationFn: () => approveDeviceAuthorization(submittedCode),
    onSuccess: (status) => {
      queryClient.setQueryData<DeviceLookupResponse | undefined>(
        ["device-auth", submittedCode],
        (current) => (current ? { ...current, status } : current),
      );
      void queryClient.invalidateQueries({ queryKey: ["device-auth", submittedCode] });
    },
  });

  const deny = useMutation({
    mutationFn: () => denyDeviceAuthorization(submittedCode),
    onSuccess: (status) => {
      queryClient.setQueryData<DeviceLookupResponse | undefined>(
        ["device-auth", submittedCode],
        (current) => (current ? { ...current, status } : current),
      );
      void queryClient.invalidateQueries({ queryKey: ["device-auth", submittedCode] });
    },
  });

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const normalized = normalizeCodeInput(codeInput);
    if (!normalized) return;
    setCodeInput(normalized);
    setSubmittedCode(normalized);
    void navigate({ to: "/device", search: { user_code: normalized }, replace: true });
  }

  if (authMe.isSuccess && authMe.data === null) {
    const next = submittedCode
      ? `/device?user_code=${encodeURIComponent(submittedCode)}`
      : "/device";
    return <Navigate to="/login" search={{ next }} replace />;
  }

  const status = lookup.data?.status;
  const pending = status === "pending";
  const user = authMe.data?.user;

  return (
    <div className="login-page login-centered-page">
      <div className="login-centered-shell">
        <div className="brand login-centered-brand">
          <BrandMark className="brand-mark" />
          <span>cloudfile</span>
        </div>

        <section className="login-card login-centered-card" aria-labelledby="device-title">
          <div className="login-card-head">
            <div className="login-card-icon" aria-hidden="true">
              <MonitorSmartphone size={20} />
            </div>
            <div>
              <h2 id="device-title">授权 CLI 登录</h2>
            </div>
          </div>

          {authMe.isPending ? (
            <div className="route-loading" aria-live="polite">
              <span className="spinner" aria-hidden="true" />
              正在读取登录状态…
            </div>
          ) : null}

          {user ? (
            <p className="device-account-line">
              当前账号：<strong>{user.displayName || user.email || "未命名用户"}</strong>
              {user.email && user.displayName ? <span>（{user.email}）</span> : null}
            </p>
          ) : null}

          <form className="login-form" onSubmit={handleSubmit}>
            <p className="field-label">设备授权码</p>
            <label>
              <span>输入 CLI 显示的 8 位授权码</span>
              <input
                name="user_code"
                autoComplete="one-time-code"
                autoCapitalize="characters"
                spellCheck={false}
                placeholder="ABCD-EFGH"
                value={codeInput}
                onChange={(event) => setCodeInput(event.target.value)}
                required
              />
            </label>
            <button className="button secondary" type="submit">
              查询授权请求
              <ArrowRight size={16} />
            </button>
          </form>

          {lookup.isFetching ? (
            <div className="route-loading" aria-live="polite">
              <span className="spinner" aria-hidden="true" />
              正在查询授权请求…
            </div>
          ) : null}

          {lookup.isError ? (
            <p className="form-error" role="alert">
              {lookup.error.message}
            </p>
          ) : null}

          {lookup.data ? (
            <div className="device-request-card">
              <dl className="device-request-meta">
                <div>
                  <dt>请求设备</dt>
                  <dd>{lookup.data.clientName}</dd>
                </div>
                <div>
                  <dt>授权码</dt>
                  <dd>{lookup.data.userCode}</dd>
                </div>
                <div>
                  <dt>有效期至</dt>
                  <dd>{new Date(lookup.data.expiresAt).toLocaleString()}</dd>
                </div>
                <div>
                  <dt>请求权限</dt>
                  <dd>
                    <ul className="device-scope-list">
                      {lookup.data.scopes.map((scope) => (
                        <li key={scope}>
                          {SCOPE_LABELS[scope] ?? scope}
                          <code>{scope}</code>
                        </li>
                      ))}
                    </ul>
                  </dd>
                </div>
              </dl>

              {pending ? (
                <div className="device-action-row">
                  <button
                    className="button primary"
                    type="button"
                    disabled={approve.isPending || deny.isPending}
                    onClick={() => approve.mutate()}
                  >
                    <Check size={16} />
                    批准登录
                  </button>
                  <button
                    className="button secondary"
                    type="button"
                    disabled={approve.isPending || deny.isPending}
                    onClick={() => deny.mutate()}
                  >
                    <X size={16} />
                    拒绝
                  </button>
                </div>
              ) : null}

              {status === "approved" ? (
                <p className="notice success" role="status">
                  <Check size={16} />
                  已批准，请返回终端查看登录结果。
                </p>
              ) : null}
              {status === "denied" ? (
                <p className="notice danger" role="status">
                  <ShieldAlert size={16} />
                  已拒绝该设备的登录请求。
                </p>
              ) : null}
              {status === "expired" || status === "consumed" ? (
                <p className="notice danger" role="status">
                  <ShieldAlert size={16} />
                  该授权码已过期或已使用，请在终端重新执行登录。
                </p>
              ) : null}

              {approve.isError ? (
                <p className="form-error" role="alert">
                  {approve.error.message}
                </p>
              ) : null}
              {deny.isError ? (
                <p className="form-error" role="alert">
                  {deny.error.message}
                </p>
              ) : null}
            </div>
          ) : null}
        </section>

        <p className="device-footnote">
          只批准你刚刚在终端中发起的登录请求。不要批准来源不明的授权码。
        </p>
      </div>
    </div>
  );
}
