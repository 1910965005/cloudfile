import { useQuery } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, Download, RefreshCw, X } from "lucide-react";
import { useEffect } from "react";

import {
  fetchPreviewStatus,
  fetchTrashPreviewStatus,
  previewContentUrl,
  trashPreviewContentUrl,
  type EntryDto,
} from "../api/workspace";
import { isPreviewableImage } from "../preview-utils";

interface PreviewDialogProps {
  entries: EntryDto[];
  index: number;
  onIndexChange: (index: number) => void;
  onClose: () => void;
  onDownload?: (entry: EntryDto) => void;
  trash?: boolean;
}

export function PreviewDialog({
  entries,
  index,
  onIndexChange,
  onClose,
  onDownload,
  trash = false,
}: PreviewDialogProps) {
  const entry = entries[index];
  const previewable = Boolean(
    entry && isPreviewableImage(entry.contentType, entry.name),
  );

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      } else if (event.key === "ArrowLeft" && index > 0) {
        onIndexChange(index - 1);
      } else if (event.key === "ArrowRight" && index < entries.length - 1) {
        onIndexChange(index + 1);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [entries.length, index, onClose, onIndexChange]);

  const statusQuery = useQuery({
    queryKey: ["preview", trash ? "trash" : "file", entry?.id, "md"],
    queryFn: () =>
      trash
        ? fetchTrashPreviewStatus(entry!.id, "md")
        : fetchPreviewStatus(entry!.id, "md"),
    enabled: previewable,
    retry: false,
    refetchInterval: (query) => {
      const status = query.state.data?.status;
      return status === "pending" || status === "generating" ? 1500 : false;
    },
  });

  async function handleRetry() {
    if (!entry) return;
    try {
      if (trash) {
        await fetchTrashPreviewStatus(entry.id, "md", true);
      } else {
        await fetchPreviewStatus(entry.id, "md", true);
      }
      await statusQuery.refetch();
    } catch {
      // The query error state is rendered below.
    }
  }

  if (!entry) {
    return null;
  }

  const status = statusQuery.data?.status;

  return (
    <div
      className="preview-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={`${entry.name} 预览`}
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="preview-modal">
        <div className="preview-head">
          <div className="preview-title">
            {entries.length > 1 ? (
              <span className="preview-count">
                {index + 1} / {entries.length}
              </span>
            ) : null}
            <span className="preview-name">{entry.name}</span>
          </div>
          <div className="preview-actions">
            {onDownload ? (
              <button
                className="icon-button"
                type="button"
                aria-label={`下载 ${entry.name}`}
                title="下载"
                onClick={() => onDownload(entry)}
              >
                <Download size={17} />
              </button>
            ) : null}
            <button
              className="icon-button"
              type="button"
              aria-label="上一张"
              title="上一张"
              disabled={index <= 0}
              onClick={() => onIndexChange(index - 1)}
            >
              <ChevronLeft size={18} />
            </button>
            <button
              className="icon-button"
              type="button"
              aria-label="下一张"
              title="下一张"
              disabled={index >= entries.length - 1}
              onClick={() => onIndexChange(index + 1)}
            >
              <ChevronRight size={18} />
            </button>
            <button
              className="button secondary compact"
              type="button"
              onClick={onClose}
            >
              <X size={16} />
              关闭
            </button>
          </div>
        </div>
        {!previewable || status === "failed" || status === "stale" || statusQuery.isError ? (
          <div className="preview-message">
            <p className="form-error" role="alert">
              预览生成失败或暂不可用。
            </p>
            <button className="button secondary compact" type="button" onClick={() => void handleRetry()}>
              <RefreshCw size={15} />
              重试生成
            </button>
          </div>
        ) : status === "ready" && statusQuery.data ? (
          <img
            className="preview-image"
            src={
              trash
                ? trashPreviewContentUrl(entry.id, "md", statusQuery.data.updatedAt)
                : previewContentUrl(entry.id, "md", statusQuery.data.updatedAt)
            }
            alt={entry.name}
          />
        ) : (
          <p className="workspace-notice preview-message">正在生成预览图…</p>
        )}
      </div>
    </div>
  );
}
