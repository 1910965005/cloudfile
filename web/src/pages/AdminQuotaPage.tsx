import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { Pencil, RefreshCw, Search, ShieldAlert, X } from "lucide-react";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import {
  type AdminSpaceQuotaDto,
  fetchAdminSpaces,
  updateSpaceQuota,
} from "../api/admin";
import { fetchAuthMe } from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { AdminNav } from "../components/AdminNav";
import { formatBytes, formatDate } from "../format";

function quotaPercent(used: number, quota: number): number {
  if (quota <= 0) return 0;
  return Math.min(100, Math.round((used / quota) * 1000) / 10);
}

export function AdminQuotaPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const isAdmin = Boolean(authMe.data?.user.isPlatformAdmin);
  const [search, setSearch] = useState("");
  const [editTarget, setEditTarget] = useState<AdminSpaceQuotaDto | null>(null);
  const [quotaInput, setQuotaInput] = useState("");
  const [formError, setFormError] = useState<string | null>(null);

  const spacesQuery = useQuery({
    queryKey: ["admin-spaces", search.trim()],
    queryFn: () => fetchAdminSpaces({ q: search.trim(), limit: 100 }),
    enabled: isAdmin,
    retry: false,
  });

  const updateMutation = useMutation({
    mutationFn: ({ spaceId, quotaBytes }: { spaceId: string; quotaBytes: number }) =>
      updateSpaceQuota(spaceId, quotaBytes),
    onSuccess: async () => {
      toast.notify("空间配额已更新", "success");
      setEditTarget(null);
      await queryClient.invalidateQueries({ queryKey: ["admin-spaces"] });
    },
    onError: (error) => {
      setFormError(error.message);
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

  function openEdit(space: AdminSpaceQuotaDto) {
    updateMutation.reset();
    setFormError(null);
    setQuotaInput(String(space.quotaBytes));
    setEditTarget(space);
  }

  function submitEdit() {
    if (!editTarget || updateMutation.isPending) return;
    const parsed = Number(quotaInput);
    if (!Number.isSafeInteger(parsed) || parsed < 0) {
      setFormError("配额必须是非负安全整数（字节）");
      return;
    }
    setFormError(null);
    updateMutation.mutate({ spaceId: editTarget.spaceId, quotaBytes: parsed });
  }

  const previewQuota = Number(quotaInput);

  return (
    <section className="page-stack" aria-labelledby="admin-quota-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Admin</p>
          <h1 id="admin-quota-title">配额管理</h1>
          <p className="page-desc">查看空间用量/预留并调整配额；所有修改都会写入审计日志。</p>
        </div>
        <button
          className="button secondary"
          type="button"
          onClick={() => void spacesQuery.refetch()}
          disabled={spacesQuery.isFetching}
        >
          <RefreshCw size={16} className={spacesQuery.isFetching ? "spin" : ""} />
          刷新
        </button>
      </header>

      <AdminNav />

      <div className="files-commandbar">
        <div className="commandbar-left">
          <label className="search-field">
            <Search size={16} aria-hidden="true" />
            <input
              aria-label="搜索空间"
              placeholder="按空间名称搜索"
              value={search}
              onChange={(event) => setSearch(event.target.value)}
            />
          </label>
        </div>
      </div>

      {spacesQuery.isPending ? (
        <div className="route-loading">
          <span className="spinner" aria-hidden="true" />
          正在加载空间配额…
        </div>
      ) : spacesQuery.isError ? (
        <div className="empty-state">
          <h2>无法加载空间配额</h2>
          <p className="form-error">{spacesQuery.error.message}</p>
          <button className="button secondary" type="button" onClick={() => spacesQuery.refetch()}>
            重试
          </button>
        </div>
      ) : (spacesQuery.data ?? []).length === 0 ? (
        <div className="empty-state">
          <h2>没有匹配的空间</h2>
          <p>尝试调整搜索关键词。</p>
        </div>
      ) : (
        <div className="file-table">
          <div className="quota-table-wrap">
            <table className="simple-table quota-table">
              <thead>
                <tr>
                  <th>空间</th>
                  <th>类型</th>
                  <th>已用 / 配额</th>
                  <th>预留</th>
                  <th>更新时间</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                {(spacesQuery.data ?? []).map((space) => {
                  const percent = quotaPercent(space.usedBytes, space.quotaBytes);
                  return (
                    <tr key={space.spaceId}>
                      <td>
                        <div className="cell-stack">
                          <span>{space.name}</span>
                          <span className="cell-muted quota-id">{space.spaceId}</span>
                        </div>
                      </td>
                      <td>{space.kind === "personal" ? "个人空间" : "团队空间"}</td>
                      <td>
                        <div className="cell-stack quota-usage">
                          <span>
                            {formatBytes(space.usedBytes)} / {formatBytes(space.quotaBytes)}
                            <span className="cell-muted">（{percent}%）</span>
                          </span>
                          <span className="progress-track">
                            <span style={{ width: `${percent}%` }} />
                          </span>
                        </div>
                      </td>
                      <td>{formatBytes(space.reservedBytes)}</td>
                      <td>{formatDate(space.updatedAt)}</td>
                      <td>
                        <button
                          className="button secondary compact"
                          type="button"
                          aria-label={`调整配额 ${space.name}`}
                          onClick={() => openEdit(space)}
                        >
                          <Pencil size={14} />
                          调整
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <Dialog.Root
        open={Boolean(editTarget)}
        onOpenChange={(next) => {
          if (!next && !updateMutation.isPending) setEditTarget(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>调整空间配额</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <p className="dialog-description">
              空间：<strong>{editTarget?.name}</strong>
              {editTarget ? (
                <span>
                  当前已用 {formatBytes(editTarget.usedBytes)}，预留{" "}
                  {formatBytes(editTarget.reservedBytes)}
                </span>
              ) : null}
            </p>
            <div className="dialog-form">
              <label>
                <span>新配额（字节）</span>
                <input
                  aria-label="新配额（字节）"
                  type="number"
                  min={0}
                  step={1048576}
                  value={quotaInput}
                  onChange={(event) => setQuotaInput(event.target.value)}
                  autoFocus
                />
              </label>
              <p className="dialog-hint">
                {Number.isFinite(previewQuota) && previewQuota >= 0
                  ? `约 ${formatBytes(previewQuota)}；调低后不会中断在途上传结算，但会阻止后续新上传。`
                  : "请输入非负整数配额（字节）。"}
              </p>
              {formError ? (
                <p className="form-error" role="alert">
                  {formError}
                </p>
              ) : null}
              <div className="dialog-actions">
                <Dialog.Close asChild>
                  <button className="button secondary" type="button" disabled={updateMutation.isPending}>
                    取消
                  </button>
                </Dialog.Close>
                <button
                  className="button primary"
                  type="button"
                  onClick={submitEdit}
                  disabled={updateMutation.isPending}
                >
                  {updateMutation.isPending ? "保存中…" : "保存配额"}
                </button>
              </div>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </section>
  );
}
