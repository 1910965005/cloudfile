import { useQuery } from "@tanstack/react-query";
import { File, RotateCcw, Trash2, X } from "lucide-react";
import { useEffect } from "react";

import { fetchTrashDetail, type TrashEntryDto } from "../api/workspace";
import { formatBytes, formatDate } from "../format";
import { FolderIcon } from "./FolderIcon";

interface TrashItemDetailDrawerProps {
  entry: TrashEntryDto | null;
  root?: boolean;
  restoring?: boolean;
  onClose: () => void;
  onRestore?: (entry: TrashEntryDto) => void;
  onPurge?: (entry: TrashEntryDto) => void;
}

export function TrashItemDetailDrawer({
  entry,
  root = false,
  restoring = false,
  onClose,
  onRestore,
  onPurge,
}: TrashItemDetailDrawerProps) {
  const detailQuery = useQuery({
    queryKey: ["trash-detail", entry?.nodeId],
    queryFn: () => fetchTrashDetail(entry!.nodeId),
    enabled: Boolean(entry),
    retry: false,
  });

  useEffect(() => {
    if (!entry) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [entry, onClose]);

  if (!entry) return null;
  const detail = detailQuery.data;
  const active = detail ?? entry;

  return (
    <>
      <button
        className="details-backdrop"
        type="button"
        aria-label="关闭回收站详情"
        onClick={onClose}
      />
      <aside
        className="details-drawer trash-item-detail-drawer"
        role="dialog"
        aria-modal="true"
        aria-label="回收站条目详情"
      >
        <div className="details-head">
          <div>
            <p className="card-label">Trash details</p>
            <h2>回收站详情</h2>
          </div>
          <button
            className="icon-button"
            type="button"
            aria-label="关闭回收站详情"
            onClick={onClose}
          >
            <X size={18} />
          </button>
        </div>

        <div className="details-summary">
          <div className="details-icon" aria-hidden="true">
            {active.kind === "folder" ? (
              <FolderIcon size={26} />
            ) : (
              <File size={22} />
            )}
          </div>
          <div className="details-title">
            <strong>{entry.name}</strong>
            <span>{entry.kind === "folder" ? "文件夹" : "文件"}</span>
          </div>
        </div>

        {detailQuery.isPending ? (
          <p className="settings-note">正在加载详情…</p>
        ) : detailQuery.isError ? (
          <p className="form-error" role="alert">{detailQuery.error.message}</p>
        ) : (
          <dl className="detail-list">
            <div>
              <dt>类型</dt>
              <dd>{active.kind === "folder" ? "文件夹" : "文件"}</dd>
            </div>
            {active.sizeBytes != null ? (
              <div>
                <dt>大小</dt>
                <dd>{formatBytes(active.sizeBytes)}</dd>
              </div>
            ) : null}
            <div>
              <dt>原空间</dt>
              <dd>{active.spaceName}</dd>
            </div>
            <div>
              <dt>原路径</dt>
              <dd>
                <code>{detail?.originalPath ?? entry.name}</code>
              </dd>
            </div>
            <div>
              <dt>删除时间</dt>
              <dd>{formatDate(active.deletedAt)}</dd>
            </div>
            <div>
              <dt>保留至</dt>
              <dd>{formatDate(active.purgeAfter)}</dd>
            </div>
            {detail?.deletedByName ? (
              <div>
                <dt>删除者</dt>
                <dd>{detail.deletedByName}</dd>
              </div>
            ) : null}
            {active.contentType ? (
              <div>
                <dt>内容类型</dt>
                <dd>{active.contentType}</dd>
              </div>
            ) : null}
            <div>
              <dt>{active.kind === "folder" ? "目录 ID" : "文件 ID"}</dt>
              <dd className="detail-id">{entry.nodeId}</dd>
            </div>
          </dl>
        )}

        {!root ? (
          <p className="settings-note">
            只读浏览：子项不支持单独恢复或永久删除，请对回收站根条目执行操作。
          </p>
        ) : null}

        <div className="details-actions">
          {root && onRestore ? (
            <button
              className="button secondary"
              type="button"
              disabled={restoring}
              onClick={() => onRestore(entry)}
            >
              <RotateCcw size={15} />
              恢复
            </button>
          ) : null}
          {root && onPurge ? (
            <button
              className="button danger"
              type="button"
              onClick={() => onPurge(entry)}
            >
              <Trash2 size={15} />
              永久删除
            </button>
          ) : null}
          <button className="button secondary" type="button" onClick={onClose}>
            关闭
          </button>
        </div>
      </aside>
    </>
  );
}
