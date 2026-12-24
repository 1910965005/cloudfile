import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";

import { fetchPreviewStatus, previewContentUrl, type EntryDto } from "../api/workspace";
import { isPreviewableImage } from "../preview-utils";

interface PreviewDialogProps {
  entry: EntryDto;
  onClose: () => void;
}

export function PreviewDialog({ entry, onClose }: PreviewDialogProps) {
  const previewable = isPreviewableImage(entry.contentType, entry.name);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  const statusQuery = useQuery({
    queryKey: ["preview", entry.id, "md"],
    queryFn: () => fetchPreviewStatus(entry.id, "md"),
    enabled: previewable,
    retry: false,
    refetchInterval: (query) => {
      const status = query.state.data?.status;
      return status === "pending" || status === "generating" ? 1500 : false;
    },
  });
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
          <span>{entry.name}</span>
          <button className="button secondary small" type="button" onClick={onClose}>
            关闭
          </button>
        </div>
        {!previewable || statusQuery.isError || status === "failed" || status === "stale" ? (
          <p className="form-error preview-message" role="alert">
            预览生成失败或暂不可用。
          </p>
        ) : status === "ready" && statusQuery.data ? (
          <img
            className="preview-image"
            src={previewContentUrl(entry.id, "md", statusQuery.data.updatedAt)}
            alt={entry.name}
          />
        ) : (
          <p className="workspace-notice preview-message">正在生成预览图…</p>
        )}
      </div>
    </div>
  );
}
