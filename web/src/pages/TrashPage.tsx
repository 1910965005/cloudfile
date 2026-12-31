import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { CheckSquare, Eye, Folder, RefreshCw, RotateCcw, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";

import {
  clearTrash,
  fetchTrash,
  fetchTrashBatch,
  fetchTrashChildren,
  fetchTrashDetail,
  purgeTrashBatch,
  purgeTrashEntry,
  restoreTrashBatch,
  restoreTrashEntry,
  type TrashBatchDto,
  type TrashEntryDto,
  type TrashEntryRef,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatBytes, formatDate } from "../format";

type PendingBatchConfirm =
  | { kind: "purge"; entries: TrashEntryDto[] }
  | { kind: "clear" }
  | null;

function entryKey(entry: TrashEntryDto) {
  return `${entry.kind}:${entry.nodeId}`;
}

function batchStatusLabel(status: string) {
  switch (status) {
    case "pending":
      return "排队中";
    case "running":
      return "处理中";
    case "succeeded":
      return "已完成";
    case "partial":
      return "部分完成";
    case "failed":
      return "失败";
    case "cancelled":
      return "已取消";
    default:
      return status;
  }
}

interface TrashDetailDialogProps {
  root: TrashEntryDto | null;
  restoring: boolean;
  onClose: () => void;
  onRestore: (entry: TrashEntryDto) => void;
  onPurge: (entry: TrashEntryDto) => void;
}

function TrashDetailDialog({
  root,
  restoring,
  onClose,
  onRestore,
  onPurge,
}: TrashDetailDialogProps) {
  const [trail, setTrail] = useState<TrashEntryDto[]>([]);
  const [selectedChild, setSelectedChild] = useState<TrashEntryDto | null>(null);

  useEffect(() => {
    if (!root) return;
    setTrail(root.kind === "folder" ? [root] : []);
    setSelectedChild(null);
  }, [root]);

  const currentFolder = trail.length > 0 ? trail[trail.length - 1]! : null;
  const rootDetailQuery = useQuery({
    queryKey: ["trash-detail", root?.nodeId],
    queryFn: () => fetchTrashDetail(root!.nodeId),
    enabled: Boolean(root),
    retry: false,
  });
  const childDetailQuery = useQuery({
    queryKey: ["trash-detail", selectedChild?.nodeId],
    queryFn: () => fetchTrashDetail(selectedChild!.nodeId),
    enabled: Boolean(selectedChild),
    retry: false,
  });
  const childrenQuery = useQuery({
    queryKey: ["trash-children", currentFolder?.nodeId],
    queryFn: () => fetchTrashChildren(currentFolder!.nodeId),
    enabled: Boolean(currentFolder),
    retry: false,
  });

  if (!root) return null;
  const rootDetail = rootDetailQuery.data;
  const activeDetail = selectedChild ? childDetailQuery.data ?? selectedChild : rootDetail ?? root;
  const activeOriginalPath = selectedChild
    ? childDetailQuery.data?.originalPath ?? selectedChild.name
    : rootDetail?.originalPath ?? root.name;

  return (
    <Dialog.Root
      open={Boolean(root)}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content dialog-wide trash-detail-dialog" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>回收站详情</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭回收站详情">
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>

          <div className="dialog-description trash-detail-body">
            <section className="trash-detail-summary" aria-label="根条目详情">
              <strong>{root.name}</strong>
              {rootDetailQuery.isPending ? (
                <p className="settings-note">正在加载详情…</p>
              ) : rootDetailQuery.isError ? (
                <p className="form-error" role="alert">{rootDetailQuery.error.message}</p>
              ) : (
                <dl className="detail-list">
                  <div>
                    <dt>类型</dt>
                    <dd>{rootDetail?.kind === "folder" ? "文件夹" : "文件"}</dd>
                  </div>
                  {rootDetail?.sizeBytes != null ? (
                    <div>
                      <dt>大小</dt>
                      <dd>{formatBytes(rootDetail.sizeBytes)}</dd>
                    </div>
                  ) : null}
                  <div>
                    <dt>原空间</dt>
                    <dd>{rootDetail?.spaceName ?? root.spaceName}</dd>
                  </div>
                  <div>
                    <dt>原路径</dt>
                    <dd>
                      <code>{rootDetail?.originalPath ?? root.name}</code>
                    </dd>
                  </div>
                  <div>
                    <dt>删除时间</dt>
                    <dd>{formatDate(rootDetail?.deletedAt ?? root.deletedAt)}</dd>
                  </div>
                  <div>
                    <dt>保留至</dt>
                    <dd>{formatDate(rootDetail?.purgeAfter ?? root.purgeAfter)}</dd>
                  </div>
                  {rootDetail?.deletedByName ? (
                    <div>
                      <dt>删除者</dt>
                      <dd>{rootDetail.deletedByName}</dd>
                    </div>
                  ) : null}
                  {rootDetail?.contentType ? (
                    <div>
                      <dt>内容类型</dt>
                      <dd>{rootDetail.contentType}</dd>
                    </div>
                  ) : null}
                </dl>
              )}
            </section>

            {root.kind === "folder" ? (
              <section className="trash-browser" aria-label="回收站文件夹浏览">
                <nav className="trash-breadcrumb" aria-label="回收站目录路径">
                  {trail.map((item, index) => (
                    <span key={item.nodeId} className="trash-breadcrumb-item">
                      {index > 0 ? <span aria-hidden="true">/</span> : null}
                      <button
                        className="crumb"
                        type="button"
                        onClick={() => {
                          setTrail(trail.slice(0, index + 1));
                          setSelectedChild(null);
                        }}
                      >
                        {item.name}
                      </button>
                    </span>
                  ))}
                </nav>
                {childrenQuery.isPending ? (
                  <p className="settings-note">正在加载目录内容…</p>
                ) : childrenQuery.isError ? (
                  <p className="form-error" role="alert">{childrenQuery.error.message}</p>
                ) : (childrenQuery.data ?? []).length === 0 ? (
                  <p className="workspace-notice">此文件夹为空。</p>
                ) : (
                  <div className="simple-table-wrap">
                    <table className="simple-table trash-children-table">
                      <thead>
                        <tr>
                          <th>名称</th>
                          <th>类型</th>
                          <th>大小</th>
                          <th>删除时间</th>
                          <th>保留至</th>
                          <th>操作</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(childrenQuery.data ?? []).map((child) => {
                          const selected = selectedChild?.nodeId === child.nodeId;
                          return (
                            <tr
                              key={entryKey(child)}
                              className={`trash-child-row${selected ? " selected" : ""}`}
                              tabIndex={0}
                              aria-selected={selected}
                              onClick={() => setSelectedChild(child)}
                              onDoubleClick={(event) => {
                                if (
                                  event.target instanceof Element &&
                                  event.target.closest("button, a, input")
                                ) {
                                  return;
                                }
                                if (child.kind === "folder") {
                                  setTrail([...trail, child]);
                                  setSelectedChild(null);
                                }
                              }}
                              onKeyDown={(event) => {
                                if (event.target !== event.currentTarget) return;
                                if (event.key === "Enter" && child.kind === "folder") {
                                  event.preventDefault();
                                  setTrail([...trail, child]);
                                  setSelectedChild(null);
                                } else if (event.key === " ") {
                                  event.preventDefault();
                                  setSelectedChild(child);
                                }
                              }}
                            >
                              <td>
                                <div className="file-name-cell">
                                  <span className={`entry-icon ${child.kind === "folder" ? "folder" : "file"}`} aria-hidden="true">
                                    {child.kind === "folder" ? <Folder size={16} /> : "FILE"}
                                  </span>
                                  <span className="file-name">{child.name}</span>
                                </div>
                              </td>
                              <td>{child.kind === "folder" ? "文件夹" : "文件"}</td>
                              <td>{child.sizeBytes == null ? "—" : formatBytes(child.sizeBytes)}</td>
                              <td>{formatDate(child.deletedAt)}</td>
                              <td>{formatDate(child.purgeAfter)}</td>
                              <td>
                                {child.kind === "folder" ? (
                                  <button
                                    className="button secondary compact"
                                    type="button"
                                    onClick={(event) => {
                                      event.stopPropagation();
                                      setTrail([...trail, child]);
                                      setSelectedChild(null);
                                    }}
                                  >
                                    进入
                                  </button>
                                ) : (
                                  <button
                                    className="button secondary compact"
                                    type="button"
                                    onClick={(event) => {
                                      event.stopPropagation();
                                      setSelectedChild(child);
                                    }}
                                  >
                                    详情
                                  </button>
                                )}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                )}

                {selectedChild ? (
                  <div className="trash-child-detail" aria-label="已选子项详情">
                    <strong>{activeDetail.name}</strong>
                    {childDetailQuery.isPending ? (
                      <p className="settings-note">正在加载子项详情…</p>
                    ) : childDetailQuery.isError ? (
                      <p className="form-error" role="alert">{childDetailQuery.error.message}</p>
                    ) : (
                      <dl className="detail-list">
                        <div>
                          <dt>类型</dt>
                          <dd>{activeDetail.kind === "folder" ? "文件夹" : "文件"}</dd>
                        </div>
                        {activeDetail.sizeBytes != null ? (
                          <div>
                            <dt>大小</dt>
                            <dd>{formatBytes(activeDetail.sizeBytes)}</dd>
                          </div>
                        ) : null}
                        <div>
                          <dt>原路径</dt>
                          <dd>
                            <code>{activeOriginalPath}</code>
                          </dd>
                        </div>
                        <div>
                          <dt>删除时间</dt>
                          <dd>{formatDate(activeDetail.deletedAt)}</dd>
                        </div>
                        <div>
                          <dt>保留至</dt>
                          <dd>{formatDate(activeDetail.purgeAfter)}</dd>
                        </div>
                      </dl>
                    )}
                    <p className="settings-note">
                      只读浏览：子项不支持单独恢复或永久删除，请对回收站根条目执行操作。
                    </p>
                  </div>
                ) : null}
              </section>
            ) : (
              <p className="settings-note">文件详情为只读；可通过下方按钮恢复或永久删除该回收站条目。</p>
            )}
          </div>

          <div className="dialog-actions">
            <button
              className="button secondary"
              type="button"
              disabled={restoring}
              onClick={() => onRestore(root)}
            >
              <RotateCcw size={14} />
              恢复
            </button>
            <button
              className="button danger"
              type="button"
              onClick={() => onPurge(root)}
            >
              <Trash2 size={14} />
              永久删除
            </button>
            <Dialog.Close asChild>
              <button className="button secondary" type="button">
                关闭
              </button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function TrashPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [purgeTarget, setPurgeTarget] = useState<TrashEntryDto | null>(null);
  const [detailRoot, setDetailRoot] = useState<TrashEntryDto | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [confirmBatch, setConfirmBatch] = useState<PendingBatchConfirm>(null);
  const [batchId, setBatchId] = useState<string | null>(null);
  const [activeBatch, setActiveBatch] = useState<TrashBatchDto | null>(null);

  const trashQuery = useQuery({
    queryKey: ["trash"],
    queryFn: fetchTrash,
    retry: false,
  });
  const batchQuery = useQuery({
    queryKey: ["trash-batch", batchId],
    queryFn: () => fetchTrashBatch(batchId!),
    enabled: batchId !== null,
    refetchInterval: (query) => {
      const status = query.state.data?.status;
      return status && ["succeeded", "partial", "failed", "cancelled"].includes(status)
        ? false
        : 1000;
    },
  });

  async function invalidateTrash() {
    await queryClient.invalidateQueries({ queryKey: ["trash"] });
    await queryClient.invalidateQueries({ queryKey: ["entries"] });
    await queryClient.invalidateQueries({ queryKey: ["folder-path"] });
    await queryClient.invalidateQueries({ queryKey: ["spaces"] });
    await queryClient.invalidateQueries({ queryKey: ["admin-spaces"] });
  }

  const restoreMutation = useMutation({
    mutationFn: (entry: TrashEntryDto) => restoreTrashEntry(entry),
    onSuccess: async (_data, entry) => {
      toast.notify(`已恢复 ${entry.name}`, "success");
      if (detailRoot?.nodeId === entry.nodeId) setDetailRoot(null);
      setSelected((current) => {
        const next = new Set(current);
        next.delete(entryKey(entry));
        return next;
      });
      await invalidateTrash();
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
      if (detailRoot?.nodeId === entry.nodeId) setDetailRoot(null);
      setSelected((current) => {
        const next = new Set(current);
        next.delete(entryKey(entry));
        return next;
      });
      await invalidateTrash();
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const batchMutation = useMutation({
    mutationFn: async (action: NonNullable<PendingBatchConfirm>) => {
      if (action.kind === "clear") {
        return clearTrash();
      }
      const refs: TrashEntryRef[] = action.entries.map((entry) => ({
        kind: entry.kind,
        nodeId: entry.nodeId,
      }));
      return purgeTrashBatch(refs);
    },
    onSuccess: async (batch) => {
      setConfirmBatch(null);
      setSelected(new Set());
      setActiveBatch(batch);
      setBatchId(batch.id);
      if (batch.status === "succeeded") {
        toast.notify("回收站清空完成", "success");
        await invalidateTrash();
        setBatchId(null);
      } else {
        toast.notify("已开始批量永久删除", "success");
      }
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const restoreBatchMutation = useMutation({
    mutationFn: (entries: TrashEntryDto[]) =>
      restoreTrashBatch(
        entries.map((entry) => ({ kind: entry.kind, nodeId: entry.nodeId })),
      ),
    onSuccess: async (batch) => {
      setSelected(new Set());
      setActiveBatch(batch);
      setBatchId(batch.id);
      if (batch.status === "succeeded") {
        toast.notify("批量恢复完成", "success");
        await invalidateTrash();
        setBatchId(null);
      } else {
        toast.notify("已开始批量恢复", "success");
      }
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  useEffect(() => {
    const batch = batchQuery.data;
    if (!batch) return;
    setActiveBatch(batch);
    if (["succeeded", "partial", "failed", "cancelled"].includes(batch.status)) {
      if (batch.status === "succeeded") {
        toast.notify("回收站批量操作完成", "success");
      } else if (batch.status === "partial") {
        toast.notify(
          `批量操作部分完成：成功 ${batch.succeeded}，失败 ${batch.failed}`,
          "info",
        );
      } else {
        toast.notify(batch.error ?? "回收站批量操作失败", "error");
      }
      void invalidateTrash();
      setBatchId(null);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [batchQuery.data]);

  const entries = trashQuery.data ?? [];
  const selectedEntries = useMemo(
    () => entries.filter((entry) => selected.has(entryKey(entry))),
    [entries, selected],
  );
  const allSelected = entries.length > 0 && selectedEntries.length === entries.length;
  const batchRunning = batchId !== null;

  function toggleSelected(entry: TrashEntryDto) {
    const key = entryKey(entry);
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }

  function toggleAll() {
    if (allSelected) {
      setSelected(new Set());
    } else {
      setSelected(new Set(entries.map(entryKey)));
    }
  }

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
        <div className="trash-header-actions">
          {entries.length > 0 ? (
            <button
              className="button danger"
              type="button"
              disabled={batchRunning || batchMutation.isPending}
              onClick={() => setConfirmBatch({ kind: "clear" })}
            >
              <Trash2 size={16} />
              清空回收站
            </button>
          ) : null}
          <button
            className="button secondary"
            type="button"
            onClick={() => void trashQuery.refetch()}
            disabled={trashQuery.isFetching}
          >
            <RefreshCw size={16} className={trashQuery.isFetching ? "spin" : ""} />
            刷新
          </button>
        </div>
      </header>

      {activeBatch && (batchRunning || activeBatch.total > 0) ? (
        <div className="trash-batch-banner" role="status" data-testid="trash-batch-status">
          <div>
            <strong>
              批量{batchStatusLabel(activeBatch.status)}：{activeBatch.kind === "restore" ? "恢复" : activeBatch.kind === "clear" ? "清空" : "永久删除"}
            </strong>
            <span className="cell-muted">
              {activeBatch.processed}/{activeBatch.total} · 成功 {activeBatch.succeeded} · 失败{" "}
              {activeBatch.failed} · 释放 {formatBytes(activeBatch.releasedBytes)}
            </span>
          </div>
          {activeBatch.status === "partial" || activeBatch.status === "failed" ? (
            <span className="form-error">{activeBatch.error ?? "部分条目处理失败"}</span>
          ) : null}
        </div>
      ) : null}

      {trashQuery.isPending ? (
        <div className="route-loading" aria-live="polite">
          <span className="spinner" aria-hidden="true" />
          正在加载回收站…
        </div>
      ) : trashQuery.isError ? (
        <div className="empty-state" role="alert">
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
          <div className="trash-bulk-toolbar">
            <button
              className="button secondary compact"
              type="button"
              onClick={toggleAll}
              disabled={batchRunning}
            >
              <CheckSquare size={14} />
              {allSelected ? "取消全选" : "全选"}
            </button>
            <span className="cell-muted">已选 {selectedEntries.length} 项</span>
            <div className="trash-actions">
              <button
                className="button secondary compact"
                type="button"
                disabled={
                  selectedEntries.length === 0 ||
                  restoreBatchMutation.isPending ||
                  batchRunning
                }
                onClick={() => restoreBatchMutation.mutate(selectedEntries)}
              >
                <RotateCcw size={14} />
                恢复所选
              </button>
              <button
                className="button danger compact"
                type="button"
                disabled={
                  selectedEntries.length === 0 ||
                  batchMutation.isPending ||
                  batchRunning
                }
                onClick={() =>
                  setConfirmBatch({ kind: "purge", entries: selectedEntries })
                }
              >
                <Trash2 size={14} />
                永久删除所选
              </button>
            </div>
          </div>
          <div className="trash-table-wrap">
            <table className="simple-table trash-table">
              <thead>
                <tr>
                  <th aria-label="选择" />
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
                  <tr
                    key={entryKey(entry)}
                    onDoubleClick={(event) => {
                      if (
                        event.target instanceof Element &&
                        event.target.closest("button, input, a, label")
                      ) {
                        return;
                      }
                      setDetailRoot(entry);
                    }}
                  >
                    <td>
                      <input
                        type="checkbox"
                        aria-label={`选择 ${entry.name}`}
                        checked={selected.has(entryKey(entry))}
                        disabled={batchRunning}
                        onChange={() => toggleSelected(entry)}
                      />
                    </td>
                    <td>
                      <div className="file-name-cell">
                        <span
                          className={`entry-icon ${entry.kind === "folder" ? "folder" : "file"}`}
                          aria-hidden="true"
                        >
                          {entry.kind === "folder" ? <Folder size={18} /> : "FILE"}
                        </span>
                        <span className="file-name">{entry.name}</span>
                      </div>
                    </td>
                    <td>{entry.kind === "folder" ? "文件夹" : "文件"}</td>
                    <td>{entry.spaceName}</td>
                    <td>{entry.sizeBytes == null ? "—" : formatBytes(entry.sizeBytes)}</td>
                    <td>{formatDate(entry.deletedAt)}</td>
                    <td>{formatDate(entry.purgeAfter)}</td>
                    <td>
                      <div className="trash-actions">
                        <button
                          className="button secondary compact"
                          type="button"
                          aria-label={`详情 ${entry.name}`}
                          onClick={() => setDetailRoot(entry)}
                        >
                          <Eye size={14} />
                          详情
                        </button>
                        <button
                          className="button secondary compact"
                          type="button"
                          aria-label={`恢复 ${entry.name}`}
                          disabled={restoreMutation.isPending || batchRunning}
                          onClick={() => restoreMutation.mutate(entry)}
                        >
                          <RotateCcw size={14} />
                          恢复
                        </button>
                        <button
                          className="button danger compact"
                          type="button"
                          aria-label={`永久删除 ${entry.name}`}
                          disabled={batchRunning}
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

      <TrashDetailDialog
        root={detailRoot}
        restoring={restoreMutation.isPending || batchRunning}
        onClose={() => setDetailRoot(null)}
        onRestore={(entry) => restoreMutation.mutate(entry)}
        onPurge={(entry) => {
          purgeMutation.reset();
          setDetailRoot(null);
          setPurgeTarget(entry);
        }}
      />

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

      <ConfirmDialog
        open={confirmBatch !== null}
        title={confirmBatch?.kind === "clear" ? "清空回收站" : "批量永久删除"}
        description={
          confirmBatch?.kind === "clear" ? (
            <>
              <p>
                确定清空当前可见的 <strong>{entries.length}</strong> 个回收站条目吗？此操作不可恢复。
              </p>
              <p className="dialog-hint">
                将在后台分批清理元数据与对象存储内容，并释放对应空间配额；处理结果会显示在页面上。
              </p>
            </>
          ) : confirmBatch?.kind === "purge" ? (
            <>
              <p>
                确定永久删除所选 <strong>{confirmBatch.entries.length}</strong> 个条目吗？此操作不可恢复。
              </p>
              <p className="dialog-hint">
                将按条目记录成功/失败结果；失败项不会静默忽略。
              </p>
            </>
          ) : null
        }
        confirmLabel={confirmBatch?.kind === "clear" ? "确认清空" : "确认永久删除"}
        tone="danger"
        pending={batchMutation.isPending}
        error={batchMutation.isError ? batchMutation.error.message : null}
        onConfirm={() => {
          if (confirmBatch) batchMutation.mutate(confirmBatch);
        }}
        onClose={() => {
          if (!batchMutation.isPending) setConfirmBatch(null);
        }}
      />
    </section>
  );
}
