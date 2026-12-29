import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, RefreshCw, ShieldAlert, ShieldCheck } from "lucide-react";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import {
  activateEmergencyMode,
  deactivateEmergencyMode,
  fetchEmergencyMode,
} from "../api/admin";
import { fetchAuthMe } from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { AdminNav } from "../components/AdminNav";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatDate } from "../format";

export function AdminEmergencyPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const isAdmin = Boolean(authMe.data?.user.isPlatformAdmin);
  const [reason, setReason] = useState("");
  const [ttl, setTtl] = useState("60");
  const [formError, setFormError] = useState<string | null>(null);
  const [confirmAction, setConfirmAction] = useState<"activate" | "deactivate" | null>(null);

  const statusQuery = useQuery({
    queryKey: ["admin-emergency"],
    queryFn: fetchEmergencyMode,
    enabled: isAdmin,
    retry: false,
  });

  const activateMutation = useMutation({
    mutationFn: ({ reason, ttlMinutes }: { reason: string; ttlMinutes: number }) =>
      activateEmergencyMode(reason, ttlMinutes),
    onSuccess: async () => {
      toast.notify("应急模式已激活", "success");
      setConfirmAction(null);
      setReason("");
      await queryClient.invalidateQueries({ queryKey: ["admin-emergency"] });
      await queryClient.invalidateQueries({ queryKey: ["auth-config"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const deactivateMutation = useMutation({
    mutationFn: deactivateEmergencyMode,
    onSuccess: async () => {
      toast.notify("应急模式已解除", "success");
      setConfirmAction(null);
      await queryClient.invalidateQueries({ queryKey: ["admin-emergency"] });
      await queryClient.invalidateQueries({ queryKey: ["auth-config"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  if (!isAdmin) {
    return (
      <div className="empty-state">
        <div className="empty-icon" aria-hidden="true">
          <ShieldAlert size={30} />
        </div>
        <h2>需要平台管理员权限</h2>
        <p>当前账户无权访问管理后台。</p>
        <Link className="button primary" to="/files">
          返回文件
        </Link>
      </div>
    );
  }

  const status = statusQuery.data;
  const mode = status?.mode;
  const activating = confirmAction === "activate";
  const pending = activateMutation.isPending || deactivateMutation.isPending;

  function validateAndOpenConfirm() {
    const trimmed = reason.trim();
    const ttlNumber = Number(ttl);
    if (!trimmed) {
      setFormError("请填写激活原因");
      return;
    }
    if (!Number.isInteger(ttlNumber) || ttlNumber < 5 || ttlNumber > 1440) {
      setFormError("有效期必须是 5 到 1440 之间的整数分钟");
      return;
    }
    setFormError(null);
    activateMutation.reset();
    setConfirmAction("activate");
  }

  return (
    <section className="page-stack" aria-labelledby="admin-emergency-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Admin</p>
          <h1 id="admin-emergency-title">应急模式</h1>
          <p className="page-desc">
            临时启用本地管理员应急访问窗口，用于 OIDC/外部身份提供方不可用时的受控运维；操作会审计并自动过期。
          </p>
        </div>
        <button
          className="button secondary"
          type="button"
          onClick={() => void statusQuery.refetch()}
          disabled={statusQuery.isFetching}
        >
          <RefreshCw size={16} className={statusQuery.isFetching ? "spin" : ""} />
          刷新
        </button>
      </header>

      <AdminNav />

      {statusQuery.isPending ? (
        <div className="route-loading" aria-live="polite">
          <span className="spinner" aria-hidden="true" />
          正在读取应急模式状态…
        </div>
      ) : statusQuery.isError ? (
        <div className="empty-state" role="alert">
          <h2>无法读取应急模式状态</h2>
          <p className="form-error">{statusQuery.error.message}</p>
          <button className="button secondary" type="button" onClick={() => statusQuery.refetch()}>
            重试
          </button>
        </div>
      ) : status?.active && mode ? (
        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon emergency-active">
              <AlertTriangle size={20} />
            </div>
            <div>
              <h2>应急模式当前已激活</h2>
              <p>激活期间允许本地管理员应急访问；到期后自动失效。</p>
            </div>
          </div>
          <dl className="detail-list">
            <div>
              <dt>原因</dt>
              <dd>{mode.reason}</dd>
            </div>
            <div>
              <dt>激活时间</dt>
              <dd>{formatDate(mode.activatedAt)}</dd>
            </div>
            <div>
              <dt>过期时间</dt>
              <dd>{formatDate(mode.expiresAt)}</dd>
            </div>
            <div>
              <dt>激活用户</dt>
              <dd className="detail-id">{mode.activatedBy}</dd>
            </div>
          </dl>
          <div className="dialog-actions">
            <button
              className="button danger"
              type="button"
              onClick={() => {
                deactivateMutation.reset();
                setConfirmAction("deactivate");
              }}
            >
              解除应急模式
            </button>
          </div>
        </article>
      ) : (
        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <ShieldCheck size={20} />
            </div>
            <div>
              <h2>应急模式未激活</h2>
              <p>仅在受控运维场景下短期启用，并填写清晰原因。</p>
            </div>
          </div>
          <div className="dialog-form">
            <label>
              <span>激活原因</span>
              <input
                aria-label="激活原因"
                value={reason}
                maxLength={500}
                placeholder="例如：OIDC 提供方故障，临时恢复管理员运维"
                onChange={(event) => setReason(event.target.value)}
              />
            </label>
            <label>
              <span>有效期（分钟，5-1440）</span>
              <input
                aria-label="有效期（分钟）"
                type="number"
                min={5}
                max={1440}
                value={ttl}
                onChange={(event) => setTtl(event.target.value)}
              />
            </label>
            {formError ? (
              <p className="form-error" role="alert">
                {formError}
              </p>
            ) : null}
            <div className="dialog-actions">
              <button className="button danger" type="button" onClick={validateAndOpenConfirm}>
                激活应急模式
              </button>
            </div>
          </div>
        </article>
      )}

      <ConfirmDialog
        open={confirmAction !== null}
        title={activating ? "激活应急模式" : "解除应急模式"}
        description={
          activating ? (
            <>
              <p>将在限定时间内启用应急访问窗口，操作会被记录审计。</p>
              <p>
                有效期：<strong>{ttl} 分钟</strong>
              </p>
              <p>
                原因：<strong>{reason.trim()}</strong>
              </p>
            </>
          ) : (
            <p>解除应急模式会撤销其关联会话，并恢复常规登录方式。</p>
          )
        }
        confirmLabel={activating ? "确认激活" : "确认解除"}
        tone="danger"
        pending={pending}
        error={
          activating
            ? activateMutation.isError
              ? activateMutation.error.message
              : null
            : deactivateMutation.isError
              ? deactivateMutation.error.message
              : null
        }
        onConfirm={() => {
          if (activating) {
            const ttlNumber = Number(ttl);
            activateMutation.mutate({ reason: reason.trim(), ttlMinutes: ttlNumber });
          } else {
            deactivateMutation.mutate();
          }
        }}
        onClose={() => {
          if (!pending) setConfirmAction(null);
        }}
      />
    </section>
  );
}
