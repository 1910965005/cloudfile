import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Folder, RefreshCw, RotateCcw, Trash2 } from "lucide-react";
import { useState } from "react";

import {
  fetchTrash,
  purgeTrashEntry,
  restoreTrashEntry,
  type TrashEntryDto,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatBytes, formatDate } from "../format";

export function TrashPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [purgeTarget, setPurgeTarget] = useState<TrashEntryDto | null>(null);

  const trashQuery = useQuery({
    queryKey: ["trash"],
    queryFn: fetchTrash,
    retry: false,
  });

  const restoreMutation = useMutation({
    mutationFn: (entry: TrashEntryDto) => restoreTrashEntry(entry),
    onSuccess: async (_data, entry) => {
      toast.notify(`已恢复 ${entry.name}`, "success");
      await queryClient.invalidateQueries({ queryKey: ["trash"] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["folder-path"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const purgeMutation = useMutation({
    mutationFn: (entry: TrashEntryDto) => purgeTrashEntry(entry),
    onSuccess: async (_data, entry) => {
      toast.notify(`已永久删除 ${entry.name}`, "success");
      setPurgeTarget(null);
      await queryClient.invalidateQueries({ queryKey: ["trash"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
      await queryClient.invalidateQueries({ queryKey: ["admin-spaces"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const entries = trashQuery.data ?? [];

  return (
    <section className="page-stack" aria-labelledby="trash-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Trash</p>
          <h1 id="trash-title">回收站</h1>
          <p className="page-desc">
            移入回收站的条目在保留期内可恢复；保留期间仍占用空间配额，过期或永久删除后才会释放配额并清理内容。
          </p>
        </div>
        <button
          className="button secondary"
          type="button"
          onClick={() => void trashQuery.refetch()}
          disabled={trashQuery.isFetching}
        >
          <RefreshCw size={16} className={trashQuery.isFetching ? "spin" : ""} />
          刷新
        </button>
      </header>

      {trashQuery.isPending ? (
        <div className="route-loading">
          <span className="spinner" aria-hidden="true" />
          正在加载回收站…
        </div>
      ) : trashQuery.isError ? (
        <div className="empty-state">
          <h2>无法读取回收站</h2>
          <p className="form-error">{trashQuery.error.message}</p>
          <button className="button secondary" type="button" onClick={() => trashQuery.refetch()}>
            重试
          </button>
        </div>
      ) : entries.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <Trash2 size={30} />
          </div>
          <h2>回收站为空</h2>
          <p>删除的文件或文件夹会出现在这里。</p>
        </div>
      ) : (
        <div className="file-table">
          <div className="trash-table-wrap">
            <table className="simple-table trash-table">
              <thead>
                <tr>
                  <th>名称</th>
                  <th>类型</th>
                  <th>原空间</th>
                  <th>大小</th>
                  <th>删除时间</th>
                  <th>保留至</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((entry) => (
                  <tr key={`${entry.nodeType}-${entry.nodeId}`}>
                    <td>
                      <div className="file-name-cell">
                        <span
                          className={`entry-icon ${entry.nodeType === "folder" ? "folder" : "file"}`}
                          aria-hidden="true"
                        >
                          {entry.nodeType === "folder" ? <Folder size={18} /> : "FILE"}
                        </span>
                        <span className="file-name">{entry.name}</span>
                      </div>
                    </td>
                    <td>{entry.nodeType === "folder" ? "文件夹" : "文件"}</td>
                    <td>{entry.spaceName}</td>
                    <td>{entry.sizeBytes == null ? "—" : formatBytes(entry.sizeBytes)}</td>
                    <td>{formatDate(entry.deletedAt)}</td>
                    <td>{formatDate(entry.purgeAfter)}</td>
                    <td>
                      <div className="trash-actions">
                        <button
                          className="button secondary compact"
                          type="button"
                          aria-label={`恢复 ${entry.name}`}
                          disabled={restoreMutation.isPending}
                          onClick={() => restoreMutation.mutate(entry)}
                        >
                          <RotateCcw size={14} />
                          恢复
                        </button>
                        <button
                          className="button danger compact"
                          type="button"
                          aria-label={`永久删除 ${entry.name}`}
                          onClick={() => {
                            purgeMutation.reset();
                            setPurgeTarget(entry);
                          }}
                        >
                          <Trash2 size={14} />
                          永久删除
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={Boolean(purgeTarget)}
        title="永久删除"
        description={
          purgeTarget ? (
            <>
              <p>
                确定永久删除 <strong>{purgeTarget.name}</strong> 吗？此操作不可恢复。
              </p>
              <p className="dialog-hint">
                删除后将释放空间配额，并清理无引用的文件内容与预览缓存。
              </p>
            </>
          ) : null
        }
        confirmLabel="永久删除"
        tone="danger"
        pending={purgeMutation.isPending}
        error={purgeMutation.isError ? purgeMutation.error.message : null}
        onConfirm={() => {
          if (purgeTarget) purgeMutation.mutate(purgeTarget);
        }}
        onClose={() => {
          if (!purgeMutation.isPending) setPurgeTarget(null);
        }}
      />
    </section>
  );
}
