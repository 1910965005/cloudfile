import {
  Copy,
  Download,
  Eye,
  FolderInput,
  Pencil,
  Share2,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useRef } from "react";

import type { EntryWithMeta } from "../api/f3";
import type { FolderDto } from "../api/workspace";
import { describeEntryType, formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";
import { FavoriteToggle } from "./FavoriteToggle";
import { FileVersionsList } from "./FileVersionsList";
import { NodeCommentsSection } from "./NodeCommentsSection";
import { NodeTagsSection } from "./NodeTagsSection";

interface FileDetailsDrawerProps {
  entry: EntryWithMeta;
  spaceName: string;
  path: FolderDto[];
  canEdit: boolean;
  canManageComments?: boolean;
  favoritePending: boolean;
  downloading: boolean;
  onToggleFavorite: () => void;
  onClose: () => void;
  onPreview: () => void;
  onDownload: () => void;
  onRename: () => void;
  onMove: () => void;
  onDelete: () => void;
  onShare: () => void;
  onCopy: () => void;
  onUploadVersion: () => void;
  onFileRequest: () => void;
}

const FOCUSABLE_SELECTOR = [
  "button:not([disabled])",
  "a[href]",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

export function FileDetailsDrawer({
  entry,
  spaceName,
  path,
  canEdit,
  canManageComments = false,
  favoritePending,
  downloading,
  onToggleFavorite,
  onClose,
  onPreview,
  onDownload,
  onRename,
  onMove,
  onDelete,
  onShare,
  onCopy,
  onUploadVersion,
  onFileRequest,
}: FileDetailsDrawerProps) {
  const drawerRef = useRef<HTMLElement>(null);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    const previousActive =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    closeButtonRef.current?.focus();

    function handleKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        onCloseRef.current();
        return;
      }
      if (event.key !== "Tab") return;
      const drawer = drawerRef.current;
      if (!drawer) return;
      const focusable = Array.from(
        drawer.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
      ).filter((element) => element.getAttribute("aria-hidden") !== "true");
      if (focusable.length === 0) {
        event.preventDefault();
        drawer.focus();
        return;
      }
      const first = focusable[0]!;
      const last = focusable[focusable.length - 1]!;
      const active = document.activeElement;
      if (event.shiftKey && (active === first || active === drawer)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    }

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
      document.body.style.overflow = previousOverflow;
      previousActive?.focus();
    };
  }, []);

  const isFolder = entry.kind === "folder";
  const previewable = !isFolder && isPreviewableImage(entry.contentType, entry.name);
  const entryTypeLabel = describeEntryType(entry);
  const parentPath = path.length > 0 ? `/${path.map((folder) => folder.name).join("/")}` : "/";

  return (
    <>
      <button
        className="details-backdrop"
        type="button"
        aria-label="关闭文件详情"
        onClick={onClose}
      />
      <aside
        ref={drawerRef}
        className="details-drawer"
        role="dialog"
        aria-modal="true"
        aria-label="文件详情"
        aria-labelledby="file-details-dialog-title"
        tabIndex={-1}
      >
        <span id="file-details-dialog-title" className="sr-only">
          文件详情
        </span>
        <div className="details-head">
          <div>
            <p className="card-label">Details</p>
            <h2>详情</h2>
          </div>
          <button
            ref={closeButtonRef}
            className="icon-button"
            type="button"
            aria-label="关闭文件详情"
            onClick={onClose}
          >
            <X size={18} />
          </button>
        </div>

        <div className="details-summary">
          <div className="details-icon" aria-hidden="true">
            {isFolder ? "DIR" : previewable ? "IMG" : "FILE"}
          </div>
          <div className="details-title">
            <strong>{entry.name}</strong>
            <span>
              {entryTypeLabel}
              {entry.contentType ? ` · ${entry.contentType}` : ""}
            </span>
          </div>
        </div>

        <dl className="detail-list">
          <div>
            <dt>类型</dt>
            <dd>{entryTypeLabel}</dd>
          </div>
          {!isFolder ? (
            <div>
              <dt>大小</dt>
              <dd>{formatBytes(entry.sizeBytes ?? 0)}</dd>
            </div>
          ) : null}
          <div>
            <dt>所属空间</dt>
            <dd>{spaceName}</dd>
          </div>
          <div>
            <dt>父目录</dt>
            <dd>
              <code>{parentPath}</code>
            </dd>
          </div>
          <div>
            <dt>创建时间</dt>
            <dd>{formatDate(entry.createdAt)}</dd>
          </div>
          <div>
            <dt>修改时间</dt>
            <dd>{formatDate(entry.updatedAt)}</dd>
          </div>
          <div>
            <dt>{isFolder ? "目录 ID" : "文件 ID"}</dt>
            <dd className="detail-id">{entry.id}</dd>
          </div>
          <div>
            <dt>收藏</dt>
            <dd>
              <FavoriteToggle
                favorite={Boolean(entry.favorite)}
                pending={favoritePending}
                onToggle={onToggleFavorite}
                label={entry.name}
                showLabel
              />
            </dd>
          </div>
        </dl>

        <NodeTagsSection nodeId={entry.id} spaceId={entry.spaceId} canEdit={canEdit} />
        <NodeCommentsSection
          nodeId={entry.id}
          canManageComments={canManageComments}
        />

        {!isFolder ? (
          <FileVersionsList fileId={entry.id} canEdit={canEdit} />
        ) : null}

        <div className="details-actions">
          {!isFolder && previewable ? (
            <button className="button secondary" type="button" onClick={onPreview}>
              <Eye size={16} />
              预览
            </button>
          ) : null}
          {!isFolder ? (
            <button
              className="button secondary"
              type="button"
              disabled={downloading}
              onClick={onDownload}
            >
              <Download size={16} />
              下载
            </button>
          ) : null}
          {canEdit ? (
            <>
              {!isFolder ? (
                <button className="button secondary" type="button" onClick={onUploadVersion}>
                  <Copy size={16} />
                  上传新版本
                </button>
              ) : null}
              <button className="button secondary" type="button" onClick={onRename}>
                <Pencil size={16} />
                重命名
              </button>
              <button className="button secondary" type="button" onClick={onCopy}>
                <Copy size={16} />
                复制到…
              </button>
              <button className="button secondary" type="button" onClick={onMove}>
                <FolderInput size={16} />
                移动到…
              </button>
              <button className="button secondary" type="button" onClick={onShare}>
                <Share2 size={16} />
                分享链接
              </button>
              {isFolder ? (
                <button className="button secondary" type="button" onClick={onFileRequest}>
                  <Share2 size={16} />
                  文件请求
                </button>
              ) : null}
              <button className="button danger" type="button" onClick={onDelete}>
                <Trash2 size={16} />
                删除
              </button>
            </>
          ) : (
            <p className="settings-note">当前空间角色为只读，无法执行修改操作。</p>
          )}
        </div>
      </aside>
    </>
  );
}
