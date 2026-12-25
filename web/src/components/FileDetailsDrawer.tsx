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
import { useEffect } from "react";

import type { EntryDto, FolderDto } from "../api/workspace";
import { describeEntryType, formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";
import { FileVersionsList } from "./FileVersionsList";

interface FileDetailsDrawerProps {
  entry: EntryDto;
  spaceName: string;
  path: FolderDto[];
  canEdit: boolean;
  downloading: boolean;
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

export function FileDetailsDrawer({
  entry,
  spaceName,
  path,
  canEdit,
  downloading,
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
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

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
      <aside className="details-drawer" aria-label="文件详情">
        <div className="details-head">
          <div>
            <p className="card-label">Details</p>
            <h2>详情</h2>
          </div>
          <button className="icon-button" type="button" aria-label="关闭文件详情" onClick={onClose}>
            <X size={18} />
          </button>
        </div>

        <div className="details-summary">
          <div className="details-icon" aria-hidden="true">
            {isFolder ? "DIR" : previewable ? "IMG" : "FILE"}
          </div>
          <div className="details-title">
            <strong>{entry.name}</strong>
            <span>{entryTypeLabel}{entry.contentType ? ` · ${entry.contentType}` : ""}</span>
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
        </dl>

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
