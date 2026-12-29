import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Activity, AlertTriangle, ListChecks, RefreshCw, ShieldAlert, UploadCloud } from "lucide-react";
import { Link } from "@tanstack/react-router";

import { fetchAuthMe } from "../api/auth";
import { fetchOpsSummary } from "../api/workspace";
import { AdminNav } from "../components/AdminNav";

const taskLabels: Array<{ key: "available" | "leased" | "completed" | "dead" | "cancelled"; label: string }> = [
  { key: "available", label: "待处理" },
  { key: "leased", label: "处理中" },
  { key: "completed", label: "已完成" },
  { key: "dead", label: "死信" },
  { key: "cancelled", label: "已取消" },
];

export function AdminPage() {
  const queryClient = useQueryClient();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const isAdmin = Boolean(authMe.data?.user.isPlatformAdmin);
  const summary = useQuery({
    queryKey: ["admin-ops"],
    queryFn: fetchOpsSummary,
    enabled: isAdmin,
    refetchInterval: 15_000,
    retry: false,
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

  return (
    <section className="page-stack" aria-labelledby="admin-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Admin</p>
          <h1 id="admin-title">运维总览</h1>
          <p className="page-desc">查看任务队列、死信与上传会话生命周期。</p>
        </div>
        <button
          className="button secondary"
          type="button"
          onClick={() => void queryClient.invalidateQueries({ queryKey: ["admin-ops"] })}
          disabled={summary.isFetching}
        >
          <RefreshCw size={16} className={summary.isFetching ? "spin" : ""} />
          刷新
        </button>
      </header>

      <AdminNav />

      {summary.isPending ? (
        <div className="route-loading" aria-live="polite">
          <span className="spinner" aria-hidden="true" />
          正在读取运维摘要…
        </div>
      ) : summary.isError ? (
        <div className="empty-state" role="alert">
          <h2>无法读取运维摘要</h2>
          <p className="form-error">{summary.error.message}</p>
          <button className="button secondary" type="button" onClick={() => summary.refetch()}>
            重试
          </button>
        </div>
      ) : (
        <>
          <div className="stat-grid">
            {taskLabels.map((item) => (
              <article className="stat-card" key={item.key} data-tone={item.key === "dead" ? "danger" : undefined}>
                <span className="stat-label">
                  {item.key === "leased" ? <Activity size={15} /> : <ListChecks size={15} />}
                  任务 · {item.label}
                </span>
                <strong>{summary.data.tasks[item.key]}</strong>
              </article>
            ))}
            <article className="stat-card">
              <span className="stat-label">
                <UploadCloud size={15} />
                活跃上传会话
              </span>
              <strong>{summary.data.activeUploadSessions}</strong>
            </article>
            <article className="stat-card" data-tone={summary.data.staleUploadSessions > 0 ? "warning" : undefined}>
              <span className="stat-label">
                <AlertTriangle size={15} />
                过期未清理上传
              </span>
              <strong>{summary.data.staleUploadSessions}</strong>
            </article>
          </div>

          <article className="settings-card">
            <div className="settings-card-head">
              <div className="settings-icon">
                <AlertTriangle size={20} />
              </div>
              <div>
                <h2>死信任务</h2>
                <p>超过最大重试次数、需要人工处理的持久化任务</p>
              </div>
            </div>
            {summary.data.deadTasks.length === 0 ? (
              <p className="workspace-notice">当前没有死信任务。</p>
            ) : (
              <div className="simple-table-wrap">
                <table className="simple-table">
                  <thead>
                    <tr>
                      <th>类型</th>
                      <th>队列</th>
                      <th>尝试次数</th>
                      <th>最后错误</th>
                      <th>完成时间</th>
                    </tr>
                  </thead>
                  <tbody>
                    {summary.data.deadTasks.map((task) => (
                      <tr key={task.id}>
                        <td><code>{task.kind}</code></td>
                        <td>{task.queue}</td>
                        <td>{task.attempts}/{task.maxAttempts}</td>
                        <td>{task.lastError ?? "—"}</td>
                        <td>{task.completedAt ? new Date(task.completedAt).toLocaleString("zh-CN") : "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </article>
          <p className="settings-note">
            摘要生成时间：{new Date(summary.data.generatedAt).toLocaleString("zh-CN")} · 每 15 秒自动刷新
          </p>
        </>
      )}
    </section>
  );
}
