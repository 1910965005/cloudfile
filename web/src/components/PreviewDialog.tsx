import { ChevronLeft, ChevronRight, Download, X } from "lucide-react";
import { useEffect } from "react";

import {
  MediaPreviewStage,
  type PreviewItem,
  type PreviewStageMode,
} from "./MediaPreviewStage";

interface PreviewDialogProps<T extends PreviewItem = PreviewItem> {
  entries: T[];
  index: number;
  onIndexChange: (index: number) => void;
  onClose: () => void;
  onDownload?: (entry: T) => void;
  trash?: boolean;
  publicShareToken?: string;
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    tag === "VIDEO" ||
    tag === "AUDIO" ||
    target.isContentEditable
  );
}

export function PreviewDialog<T extends PreviewItem>({
  entries,
  index,
  onIndexChange,
  onClose,
  onDownload,
  trash = false,
  publicShareToken,
}: PreviewDialogProps<T>) {
  const entry = entries[index];

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
        return;
      }
      if (isInteractiveTarget(event.target)) {
        return;
      }
      if (event.key === "ArrowLeft" && index > 0) {
        onIndexChange(index - 1);
      } else if (event.key === "ArrowRight" && index < entries.length - 1) {
        onIndexChange(index + 1);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [entries.length, index, onClose, onIndexChange]);

  if (!entry) {
    return null;
  }

  const mode: PreviewStageMode = trash
    ? "trash"
    : publicShareToken
      ? "public-folder-file"
      : "authenticated";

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
        <MediaPreviewStage
          item={entry}
          mode={mode}
          publicToken={publicShareToken}
          onDownload={onDownload ? () => onDownload(entry) : undefined}
        />
      </div>
    </div>
  );
}
