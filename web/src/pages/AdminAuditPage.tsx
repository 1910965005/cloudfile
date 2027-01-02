import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { Download, RefreshCw, ScrollText, ShieldAlert } from "lucide-react";
import { type FormEvent, Fragment, useState } from "react";

import { adminAuditExportUrl, fetchAdminAudit } from "../api/admin";
import { fetchAuthMe } from "../api/auth";
import { COMMON_AUDIT_ACTIONS, describeAuditAction } from "../audit-actions";
import { Pagination } from "../components/Pagination";
import { formatDate } from "../format";

function toIsoOrUndefined(value: string): string | undefined {
  if (!value) return undefined;
  const parsed = new Date(value);
  return Number.isNaN(parsed.getTime()) ? undefined : parsed.toISOString();
}

function formatMetadata(metadata: unknown): string {
  try {
    return JSON.stringify(metadata ?? {}, null, 2);
  } catch {
    return String(metadata);
  }
}

interface AppliedAuditFilters {
  from?: string;
  to?: string;
  action?: string;
}

export function AdminAuditPage() {
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const isAdmin = Boolean(authMe.data?.user.isPlatformAdmin);

  const [fromInput, setFromInput] = useState("");
  const [toInput, setToInput] = useState("");
  const [actionInput, setActionInput] = useState("");
  const [filterError, setFilterError] = useState<string | null>(null);
  const [applied, setApplied] = useState<AppliedAuditFilters>({});
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [expandedId, setExpandedId] = useState<string | null>(null);

  const offset = (page - 1) * pageSize;

  const auditQuery = useQuery({
    queryKey: ["admin-audit", applied.from ?? "", applied.to ?? "", applied.action ?? "", pageSize, offset],
    queryFn: () =>
      fetchAdminAudit({
        from: applied.from,
        to: applied.to,
        action: applied.action,
        limit: pageSize,
        offset,
      }),
    enabled: isAdmin,
    retry: false,
  });

  function handleApplyFilters(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const fromIso = toIsoOrUndefined(fromInput);
    const toIso = toIsoOrUndefined(toInput);
    if (fromInput && !fromIso) {
      setFilterError("开始时间格式无效");
      return;
    }
    if (toInput && !toIso) {
      setFilterError("结束时间格式无效");
      return;
    }
    if (fromIso && toIso && new Date(fromIso).getTime() > new Date(toIso).getTime()) {
      setFilterError("开始时间不能晚于结束时间");
      return;
    }
    setFilterError(null);
    setPage(1);
    setExpandedId(null);
    setApplied({
      from: fromIso,
      to: toIso,
      action: actionInput.trim() || undefined,
    });
  }

  function handleReset() {
    setFromInput("");
    setToInput("");
    setActionInput("");
    setFilterError(null);
    setPage(1);
    setExpandedId(null);
    setApplied({});
  }

  if (authMe.isPending) {
    return (
      <section className="page-stack">
        <p className="settings-note">正在验证权限…</p>
      </section>
    );
  }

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

  const items = auditQuery.data?.items ?? [];
  const total = auditQuery.data?.total ?? 0;
  const jsonExportHref = adminAuditExportUrl({
    format: "json",
    from: applied.from,
    to: applied.to,
    action: applied.action,
  });
  const csvExportHref = adminAuditExportUrl({
    format: "csv",
    from: applied.from,
    to: applied.to,
    action: applied.action,
  });

  return (
    <section className="page-stack" aria-labelledby="admin-audit-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Admin</p>
          <h1 id="admin-audit-title">审计日志</h1>
          <p className="page-desc">
            按时间与操作类型检索本租户审计记录（只读分页查询不会写入 audit.exported）；导出操作会记录审计事件。
          </p>
        </div>
        <div className="activity-actions">
          <button
            className="button secondary"
            type="button"
            disabled={auditQuery.isFetching}
            onClick={() => void auditQuery.refetch()}
          >
            <RefreshCw size={16} className={auditQuery.isFetching ? "spin" : ""} />
            刷新
          </button>
          <a className="button secondary" href={jsonExportHref} download>
            <Download size={16} />
            导出 JSON
          </a>
          <a className="button secondary" href={csvExportHref} download>
            <Download size={16} />
            导出 CSV
          </a>
        </div>
      </header>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <ScrollText size={20} />
          </div>
          <div>
            <h2>筛选与检索</h2>
            <p>支持常用事件预设与精确 Action 匹配，导出将携带当前已应用的筛选条件</p>
          </div>
        </div>

        <form className="dialog-form" onSubmit={handleApplyFilters}>
          <div className="audit-filter-grid">
            <label>
              <span>开始时间</span>
              <input
                aria-label="开始时间"
                type="datetime-local"
                value={fromInput}
                onChange={(event) => {
                  setFilterError(null);
                  setFromInput(event.target.value);
                }}
              />
            </label>
            <label>
              <span>结束时间</span>
              <input
                aria-label="结束时间"
                type="datetime-local"
                value={toInput}
                onChange={(event) => {
                  setFilterError(null);
                  setToInput(event.target.value);
                }}
              />
            </label>
            <label>
              <span>常用事件类型</span>
              <select
                aria-label="常用事件类型"
                value={
                  COMMON_AUDIT_ACTIONS.includes(
                    actionInput as (typeof COMMON_AUDIT_ACTIONS)[number],
                  )
                    ? actionInput
                    : ""
                }
                onChange={(event) => {
                  setFilterError(null);
                  setActionInput(event.target.value);
                }}
              >
                <option value="">全部事件</option>
                {COMMON_AUDIT_ACTIONS.map((action) => (
                  <option key={action} value={action}>
                    {describeAuditAction(action)}（{action}）
                  </option>
                ))}
              </select>
            </label>
            <label>
              <span>操作类型 Action</span>
              <input
                aria-label="操作类型 Action"
                type="text"
                value={actionInput}
                placeholder="输入精确 Action，如 share_link.created"
                onChange={(event) => {
                  setFilterError(null);
                  setActionInput(event.target.value);
                }}
              />
            </label>
          </div>
          {filterError ? (
            <p className="form-error" role="alert">
              {filterError}
            </p>
          ) : null}
          <div className="dialog-actions">
            <button className="button secondary" type="button" onClick={handleReset}>
              重置
            </button>
            <button className="button primary" type="submit" disabled={auditQuery.isFetching}>
              筛选
            </button>
          </div>
        </form>
      </article>

      <article className="settings-card">
        {auditQuery.isPending ? (
          <p className="settings-note">正在加载审计日志…</p>
        ) : auditQuery.isError ? (
          <div className="empty-state compact-empty" role="alert">
            <p className="form-error">{auditQuery.error.message}</p>
            <button
              className="button secondary compact"
              type="button"
              onClick={() => void auditQuery.refetch()}
            >
              重试
            </button>
          </div>
        ) : items.length === 0 ? (
          <p className="workspace-notice">当前筛选条件下没有审计记录。</p>
        ) : (
          <>
            <div className="simple-table-wrap">
              <table className="simple-table audit-table">
                <thead>
                  <tr>
                    <th>时间</th>
                    <th>操作者</th>
                    <th>Action</th>
                    <th>目标</th>
                    <th>元数据</th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((item) => {
                    const expanded = expandedId === item.id;
                    return (
                      <Fragment key={item.id}>
                        <tr>
                          <td>{formatDate(item.createdAt)}</td>
                          <td>{item.actorName ?? item.actorUserId ?? "系统"}</td>
                          <td>
                            <code>{item.action}</code>
                          </td>
                          <td className="audit-target-cell">
                            {item.targetType || item.targetId ? (
                              <span>
                                {item.targetType ?? "—"}
                                {item.targetId ? (
                                  <>
                                    {" "}
                                    {item.targetType === "file" ||
                                    item.targetType === "folder" ? (
                                      <Link
                                        className="audit-target-link"
                                        to="/search"
                                        search={{ q: item.targetId }}
                                        title="在全局搜索中定位此节点"
                                      >
                                        <code title={item.targetId}>{item.targetId}</code>
                                      </Link>
                                    ) : (
                                      <code title={item.targetId}>{item.targetId}</code>
                                    )}
                                  </>
                                ) : null}
                              </span>
                            ) : (
                              "—"
                            )}
                          </td>
                          <td>
                            <button
                              className="button ghost compact"
                              type="button"
                              aria-expanded={expanded}
                              aria-label={`${expanded ? "收起" : "展开"}元数据 ${item.action}`}
                              onClick={() => setExpandedId(expanded ? null : item.id)}
                            >
                              {expanded ? "收起" : "展开"}
                            </button>
                          </td>
                        </tr>
                        {expanded ? (
                          <tr className="audit-metadata-row">
                            <td colSpan={5}>
                              <pre className="audit-metadata-pre">
                                {formatMetadata(item.metadata)}
                              </pre>
                            </td>
                          </tr>
                        ) : null}
                      </Fragment>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <Pagination
              total={total}
              page={page}
              pageSize={pageSize}
              onPageChange={(nextPage) => {
                setExpandedId(null);
                setPage(nextPage);
              }}
              onPageSizeChange={(nextSize) => {
                setExpandedId(null);
                setPageSize(nextSize);
                setPage(1);
              }}
              disabled={auditQuery.isFetching}
            />
          </>
        )}
      </article>
    </section>
  );
}
