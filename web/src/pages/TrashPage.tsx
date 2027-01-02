import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import {
  CheckSquare,
  Eye,
  FolderOpen,
  RefreshCw,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";

import {
  clearTrash,
  fetchTrash,
  fetchTrashBatch,
  purgeTrashBatch,
  purgeTrashEntry,
  restoreTrashBatch,
  restoreTrashEntry,
  type EntryDto,
  type TrashBatchDto,
  type TrashEntryDto,
  type TrashEntryRef,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FileThumbnail } from "../components/FileThumbnail";
import { FolderIcon } from "../components/FolderIcon";
import { PreviewDialog } from "../components/PreviewDialog";
import { TrashItemDetailDrawer } from "../components/TrashItemDetailDrawer";
import { formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";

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

function toPreviewEntry(entry: TrashEntryDto): EntryDto {
  return {
    id: entry.nodeId,
    kind: entry.kind as "file" | "folder",
    spaceId: entry.spaceId,
    parentId: entry.parentId ?? null,
    name: entry.name,
    sizeBytes: entry.sizeBytes ?? null,
    contentType: entry.contentType ?? null,
    createdBy: null,
    createdAt: entry.deletedAt,
    updatedAt: entry.deletedAt,
  };
}

export function TrashPage() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const toast = useToast();
  const [purgeTarget, setPurgeTarget] = useState<TrashEntryDto | null>(null);
  const [detailTarget, setDetailTarget] = useState<TrashEntryDto | null>(null);
  const [previewId, setPreviewId] = useState<string | null>(null);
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
      if (detailTarget?.nodeId === entry.nodeId) setDetailTarget(null);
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
      if (detailTarget?.nodeId === entry.nodeId) setDetailTarget(null);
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
  const previewableEntries = useMemo(
    () =>
      entries.filter(
        (entry) =>
          entry.kind === "file" &&
          isPreviewableImage(entry.contentType ?? null, entry.name),
      ),
    [entries],
  );
  const previewIndex = previewId
    ? previewableEntries.findIndex((entry) => entry.nodeId === previewId)
    : -1;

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

  function openFolder(entry: TrashEntryDto) {
    void navigate({
      to: "/trash/folder/$nodeId",
      params: { nodeId: entry.nodeId },
    });
  }

  function openFile(entry: TrashEntryDto) {
    if (isPreviewableImage(entry.contentType ?? null, entry.name)) {
      setPreviewId(entry.nodeId);
    } else {
      setDetailTarget(entry);
    }
  }

  function openEntry(entry: TrashEntryDto) {
    if (entry.kind === "folder") openFolder(entry);
    else openFile(entry);
  }

  function selectEntry(entry: TrashEntryDto, multi: boolean) {
    const key = entryKey(entry);
    setSelected((current) => {
      if (multi) {
        const next = new Set(current);
        if (next.has(key)) next.delete(key);
        else next.add(key);
        return next;
      }
      if (current.size === 1 && current.has(key)) {
        return new Set();
      }
      return new Set([key]);
    });
  }

  return (
    <section
      className={`page-stack trash-page${selectedEntries.length > 0 ? " selecting" : ""}`}
      aria-labelledby="trash-title"
    >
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
          <div
            className={`files-commandbar trash-commandbar${selectedEntries.length > 0 ? " selection-mode" : ""}`}
          >
            {selectedEntries.length > 0 ? (
              <>
                <div className="commandbar-left selection-summary">
                  <span aria-live="polite">已选 {selectedEntries.length} 项</span>
                </div>
                <div className="commandbar-right batch-actions" role="region" aria-label="批量操作">
                  <button
                    className="button secondary compact"
                    type="button"
                    disabled={restoreBatchMutation.isPending || batchRunning}
                    onClick={() => restoreBatchMutation.mutate(selectedEntries)}
                  >
                    <RotateCcw size={14} />
                    恢复所选
                  </button>
                  <button
                    className="button danger compact"
                    type="button"
                    disabled={batchMutation.isPending || batchRunning}
                    onClick={() =>
                      setConfirmBatch({ kind: "purge", entries: selectedEntries })
                    }
                  >
                    <Trash2 size={14} />
                    永久删除所选
                  </button>
                  <button
                    className="button ghost compact"
                    type="button"
                    onClick={() => setSelected(new Set())}
                  >
                    取消选择
                  </button>
                </div>
              </>
            ) : (
              <>
                <span className="cell-muted">共 {entries.length} 个回收站条目（单击选中，双击打开）</span>
                <button
                  className="button secondary compact"
                  type="button"
                  onClick={toggleAll}
                  disabled={batchRunning}
                >
                  <CheckSquare size={14} />
                  全选
                </button>
              </>
            )}
          </div>
          <div className="trash-table-wrap">
            <table className="simple-table trash-table">
              <thead>
                <tr>
                  <th className="file-select-cell">
                    <input
                      type="checkbox"
                      aria-label={allSelected ? "取消全选" : "全选"}
                      checked={allSelected}
                      disabled={batchRunning}
                      onChange={toggleAll}
                    />
                  </th>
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
                {entries.map((entry) => {
                  const key = entryKey(entry);
                  const isSelected = selected.has(key);
                  return (
                    <tr
                      key={key}
                      className={isSelected ? "selected" : undefined}
                      tabIndex={0}
                      aria-selected={isSelected}
                      onClick={(event) => {
                        if (
                          event.target instanceof Element &&
                          event.target.closest("button, input, a, label")
                        ) {
                          return;
                        }
                        selectEntry(entry, event.ctrlKey || event.metaKey);
                      }}
                      onDoubleClick={(event) => {
                        if (
                          event.target instanceof Element &&
                          event.target.closest("button, input, a, label")
                        ) {
                          return;
                        }
                        openEntry(entry);
                      }}
                      onKeyDown={(event) => {
                        if (event.target !== event.currentTarget) return;
                        if (event.key === "Enter") {
                          event.preventDefault();
                          openEntry(entry);
                        } else if (event.key === " ") {
                          event.preventDefault();
                          toggleSelected(entry);
                        }
                      }}
                    >
                      <td className="file-select-cell">
                        <input
                          type="checkbox"
                          aria-label={`选择 ${entry.name}`}
                          checked={isSelected}
                          disabled={batchRunning}
                          onChange={() => toggleSelected(entry)}
                        />
                      </td>
                    <td>
                      <div className="file-name-cell">
                        {entry.kind === "folder" ? (
                          <FolderIcon size={20} />
                        ) : (
                          <FileThumbnail
                            fileId={entry.nodeId}
                            name={entry.name}
                            contentType={entry.contentType}
                            trash
                          />
                        )}
                        {entry.kind === "folder" ? (
                          <Link
                            className="file-name folder-link file-name-button"
                            to="/trash/folder/$nodeId"
                            params={{ nodeId: entry.nodeId }}
                          >
                            {entry.name}
                          </Link>
                        ) : (
                          <button
                            className="file-name folder-link file-name-button"
                            type="button"
                            onClick={() => openFile(entry)}
                          >
                            {entry.name}
                          </button>
                        )}
                      </div>
                    </td>
                    <td>{entry.kind === "folder" ? "文件夹" : "文件"}</td>
                    <td>{entry.spaceName}</td>
                    <td>{entry.sizeBytes == null ? "—" : formatBytes(entry.sizeBytes)}</td>
                    <td>{formatDate(entry.deletedAt)}</td>
                    <td>{formatDate(entry.purgeAfter)}</td>
                    <td>
                      <div className="trash-actions">
                        {entry.kind === "folder" ? (
                          <Link
                            className="button secondary compact"
                            to="/trash/folder/$nodeId"
                            params={{ nodeId: entry.nodeId }}
                            aria-label={`打开 ${entry.name}`}
                          >
                            <FolderOpen size={14} />
                            打开
                          </Link>
                        ) : null}
                        <button
                          className="button secondary compact"
                          type="button"
                          aria-label={`详情 ${entry.name}`}
                          onClick={() => setDetailTarget(entry)}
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
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <TrashItemDetailDrawer
        entry={detailTarget}
        root
        restoring={restoreMutation.isPending || batchRunning}
        onClose={() => setDetailTarget(null)}
        onRestore={(entry) => restoreMutation.mutate(entry)}
        onPurge={(entry) => {
          purgeMutation.reset();
          setDetailTarget(null);
          setPurgeTarget(entry);
        }}
      />

      {previewIndex >= 0 ? (
        <PreviewDialog
          entries={previewableEntries.map(toPreviewEntry)}
          index={previewIndex}
          onIndexChange={(index) => {
            const next = previewableEntries[index];
            if (next) setPreviewId(next.nodeId);
          }}
          onClose={() => setPreviewId(null)}
          trash
        />
      ) : null}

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
