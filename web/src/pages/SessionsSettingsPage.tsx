import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Monitor } from "lucide-react";
import { useState } from "react";

import { fetchAuthMe, fetchSessions, revokeOtherSessions, revokeSession, type SessionDto } from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { SettingsNav } from "../components/SettingsNav";
import { formatDate } from "../format";

const methodLabels: Record<string, string> = {
  local_admin: "本地管理员",
  oidc: "OIDC",
  emergency: "应急模式",
  api_token: "API Token",
};

export function SessionsSettingsPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const [sessionTarget, setSessionTarget] = useState<SessionDto | null>(null);
  const [confirmRevokeOthers, setConfirmRevokeOthers] = useState(false);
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

  return (
    <section className="page-stack" aria-labelledby="sessions-settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Sessions</p>
          <h1 id="sessions-settings-title">活跃会话</h1>
          <p className="page-desc">查看并撤销其他浏览器会话（不会影响 API Token）。</p>
        </div>
      </header>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <Monitor size={20} />
          </div>
          <div>
            <h2>浏览器会话</h2>
            <p>撤销后该设备需要重新登录</p>
          </div>
        </div>
        {sessionsQuery.isPending ? (
          <p className="settings-note">正在加载会话…</p>
        ) : sessionsQuery.isError ? (
          <p className="form-error" role="alert">
            {sessionsQuery.error.message}
          </p>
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
        <div className="settings-card-footer">
          <button
            className="button secondary"
            type="button"
            disabled={(sessionsQuery.data ?? []).filter((item) => !item.current).length === 0}
            onClick={() => setConfirmRevokeOthers(true)}
          >
            撤销其他会话
          </button>
        </div>
      </article>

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
    </section>
  );
}
