import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { fetchAuthMe } from "../api/auth";
import { Activity, RefreshCw } from "lucide-react";
import { useState } from "react";

import { fetchActivity } from "../api/extras";
import { AUDIT_ACTION_LABELS, describeAuditAction } from "../audit-actions";
import { formatDate } from "../format";

export function ActivityPage() {
  const [action, setAction] = useState("");
  const [pageSize, setPageSize] = useState(50);
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe, retry: false });
  const isPlatformAdmin = authMe.data?.user.isPlatformAdmin === true;
  const exportSuffix = action ? `&action=${encodeURIComponent(action)}` : "";
  const activityQuery = useInfiniteQuery({
    queryKey: ["activity", action, pageSize],
    queryFn: ({ pageParam }) =>
      fetchActivity({
        limit: pageSize,
        offset: pageParam,
        action: action || null,
      }),
    initialPageParam: 0,
    getNextPageParam: (lastPage, allPages) => {
      if (lastPage.length < pageSize) return undefined;
      return allPages.reduce((total, page) => total + page.length, 0);
    },
    retry: false,
  });
  const events = activityQuery.data?.pages.flat() ?? [];

  return (
    <section className="page-stack" aria-labelledby="activity-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Activity</p>
          <h1 id="activity-title">活动时间线</h1>
          <p className="page-desc">
            展示你有权查看的文件、共享、版本、配额、回收站等操作记录；平台管理员可查看租户内全部记录。
          </p>
        </div>
        <div className="activity-actions">
          {isPlatformAdmin ? (
            <>
              <a
                className="button secondary"
                href={`/api/v1/admin/audit/export?format=csv${exportSuffix}`}
                download
              >
                导出 CSV
              </a>
              <a
                className="button secondary"
                href={`/api/v1/admin/audit/export?format=json${exportSuffix}`}
                target="_blank"
                rel="noreferrer"
              >
                导出 JSON
              </a>
            </>
          ) : null}
          <button
            className="button secondary"
            type="button"
            onClick={() => void activityQuery.refetch()}
            disabled={activityQuery.isFetching}
          >
            <RefreshCw size={16} className={activityQuery.isFetching ? "spin" : ""} />
            刷新
          </button>
        </div>
      </header>

      <div className="activity-filter-bar">
        <label>
          <span>操作类型（可选）</span>
          <select
            aria-label="操作类型"
            value={action}
            onChange={(event) => setAction(event.target.value)}
          >
            <option value="">全部操作</option>
            {Object.entries(AUDIT_ACTION_LABELS).map(([value, label]) => (
              <option key={value} value={value}>
                {label}（{value}）
              </option>
            ))}
          </select>
        </label>
        <label>
          <span>每页数量</span>
          <select
            aria-label="活动每页数量"
            value={pageSize}
            onChange={(event) => setPageSize(Number(event.target.value))}
          >
            {[20, 50, 100, 200].map((size) => (
              <option key={size} value={size}>
                {size} 条
              </option>
            ))}
          </select>
        </label>
      </div>

      {activityQuery.isPending ? (
        <div className="route-loading">
          <span className="spinner" aria-hidden="true" />
          正在加载活动记录…
        </div>
      ) : activityQuery.isError ? (
        <div className="empty-state" role="alert">
          <h2>无法加载活动记录</h2>
          <p className="form-error">{activityQuery.error.message}</p>
          <button
            className="button secondary"
            type="button"
            onClick={() => void activityQuery.refetch()}
          >
            <RefreshCw size={16} aria-hidden="true" />
            重试
          </button>
        </div>
      ) : events.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <Activity size={28} />
          </div>
          <h2>暂无活动记录</h2>
          <p>执行上传、共享、版本或回收站操作后会出现在这里。</p>
        </div>
      ) : (
        <>
          <ol className="activity-list">
            {events.map((event) => (
              <li className="activity-item" key={event.id}>
                <div className="activity-item-head">
                  <strong>{describeAuditAction(event.action)}</strong>
                  <span className="cell-muted">{formatDate(event.createdAt)}</span>
                </div>
                <div className="activity-item-meta">
                  <span>操作人：{event.actorName ?? "系统/匿名"}</span>
                  {event.targetType ? (
                    <span>
                      对象：{event.targetType}
                      {event.targetId ? (
                        event.targetType === "file" || event.targetType === "folder" ? (
                          <>
                            {" · "}
                            <Link
                              className="audit-target-link"
                              to="/search"
                              search={{ q: event.targetId }}
                              title="在全局搜索中定位此节点"
                            >
                              {event.targetId}
                            </Link>
                          </>
                        ) : (
                          ` · ${event.targetId}`
                        )
                      ) : null}
                    </span>
                  ) : null}
                  <code>{event.action}</code>
                </div>
              </li>
            ))}
          </ol>
          <div className="activity-footer">
            <span className="cell-muted">已显示 {events.length} 条，默认每次加载 {pageSize} 条</span>
            {activityQuery.hasNextPage ? (
              <button
                className="button secondary"
                type="button"
                onClick={() => void activityQuery.fetchNextPage()}
                disabled={activityQuery.isFetchingNextPage}
              >
                {activityQuery.isFetchingNextPage ? "加载中…" : "加载更多"}
              </button>
            ) : (
              <span className="cell-muted">已加载全部记录</span>
            )}
          </div>
        </>
      )}
    </section>
  );
}
