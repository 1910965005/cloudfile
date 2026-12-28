import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { KeyRound, Search, ShieldAlert, ShieldCheck } from "lucide-react";
import { type FormEvent, useState } from "react";

import { fetchAuthMe, resetUserTotp } from "../api/auth";
import { searchDirectoryUsers } from "../api/share";
import { useToast } from "../app/ToastProvider";
import { AdminNav } from "../components/AdminNav";
import { ConfirmDialog } from "../components/ConfirmDialog";

export function AdminSecurityPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const isAdmin = Boolean(authMe.data?.user.isPlatformAdmin);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<{ id: string; displayName: string; email?: string | null } | null>(
    null,
  );
  const [reason, setReason] = useState("");
  const [confirmOpen, setConfirmOpen] = useState(false);

  const users = useQuery({
    queryKey: ["admin-totp-users", query],
    queryFn: () => searchDirectoryUsers(query.trim()),
    enabled: isAdmin && query.trim().length > 0,
    retry: false,
  });

  const reset = useMutation({
    mutationFn: () => {
      if (!selected) throw new Error("请先选择用户");
      return resetUserTotp(selected.id, reason.trim());
    },
    onSuccess: () => {
      setConfirmOpen(false);
      setReason("");
      setSelected(null);
      setQuery("");
      toast.notify("已重置用户的 TOTP", "success");
      void queryClient.invalidateQueries({ queryKey: ["admin-totp-users"] });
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

  function handleSearch(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void users.refetch();
  }

  return (
    <section className="page-stack" aria-labelledby="admin-security-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Admin</p>
          <h1 id="admin-security-title">账号安全</h1>
          <p className="page-desc">为丢失验证器或恢复码的本租户用户重置 TOTP。</p>
        </div>
      </header>
      <AdminNav />

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <ShieldCheck size={20} />
          </div>
          <div>
            <h2>重置用户 TOTP</h2>
            <p>重置会清除用户的 TOTP 密钥、恢复码和未完成的登录挑战，并写入审计日志。</p>
          </div>
        </div>

        <form className="dialog-form" onSubmit={handleSearch}>
          <label>
            <span>搜索本租户用户</span>
            <input
              aria-label="搜索用户"
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setSelected(null);
                setReason("");
              }}
              placeholder="输入显示名或邮箱"
            />
          </label>
          <div className="dialog-actions">
            <button
              className="button secondary"
              type="submit"
              disabled={!query.trim() || users.isFetching}
            >
              <Search size={16} />
              {users.isFetching ? "搜索中…" : "搜索"}
            </button>
          </div>
        </form>

        {users.isError ? (
          <p className="form-error" role="alert">
            {users.error.message}
          </p>
        ) : null}
        {users.data?.length ? (
          <div className="simple-table-wrap">
            <table className="simple-table">
              <thead>
                <tr>
                  <th>用户</th>
                  <th>邮箱</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                {users.data.map((user) => (
                  <tr key={user.id}>
                    <td>{user.displayName}</td>
                    <td>{user.email ?? "—"}</td>
                    <td>
                      <button
                        className="button secondary"
                        type="button"
                        onClick={() => {
                          setSelected(user);
                          setReason("");
                        }}
                      >
                        {selected?.id === user.id ? "已选择" : "选择"}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : query.trim() && !users.isFetching && users.isSuccess ? (
          <p className="workspace-notice">未找到匹配的活跃用户。</p>
        ) : null}

        {selected ? (
          <div className="dialog-form">
            <p className="workspace-notice">
              已选择 <strong>{selected.displayName}</strong>
              {selected.email ? `（${selected.email}）` : ""}
            </p>
            <label>
              <span>重置原因（1–500 字符）</span>
              <textarea
                aria-label="重置原因"
                rows={3}
                maxLength={500}
                value={reason}
                onChange={(event) => setReason(event.target.value)}
              />
            </label>
            {reset.isError ? (
              <p className="form-error" role="alert">
                {reset.error.message}
              </p>
            ) : null}
            <div className="dialog-actions">
              <button
                className="button danger"
                type="button"
                disabled={!reason.trim() || reason.trim().length > 500}
                onClick={() => setConfirmOpen(true)}
              >
                <KeyRound size={16} />
                重置该用户 TOTP
              </button>
            </div>
          </div>
        ) : null}
      </article>

      <ConfirmDialog
        open={confirmOpen}
        title="确认重置用户 TOTP"
        description={
          selected
            ? `将清除 ${selected.displayName} 的 TOTP 配置和恢复码。用户下次登录不再需要二次验证，可重新绑定。`
            : ""
        }
        confirmLabel="确认重置"
        tone="danger"
        pending={reset.isPending}
        error={reset.isError ? reset.error.message : null}
        onConfirm={() => reset.mutate()}
        onClose={() => setConfirmOpen(false)}
      />
    </section>
  );
}
