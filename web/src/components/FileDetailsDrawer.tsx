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
import { type KeyboardEvent as ReactKeyboardEvent, useEffect, useRef, useState } from "react";

import type { EntryWithMeta } from "../api/f3";
import type { FolderDto } from "../api/workspace";
import { describeEntryType, formatBytes, formatDate } from "../format";
import { getPreviewKind, isPreviewableFile } from "../preview-utils";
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

type DetailsTab = "overview" | "tags" | "comments" | "versions";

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
  const [activeTab, setActiveTab] = useState<DetailsTab>("overview");
  const [mountedTabs, setMountedTabs] = useState<Set<DetailsTab>>(
    () => new Set(["overview"]),
  );
  const isFolder = entry.kind === "folder";

  useEffect(() => {
    setActiveTab("overview");
    setMountedTabs(new Set(["overview"]));
  }, [entry.id]);

  const tabs: Array<{ id: DetailsTab; label: string }> = [
    { id: "overview", label: "概览" },
    { id: "tags", label: "标签" },
    { id: "comments", label: "评论" },
    ...(!isFolder ? [{ id: "versions" as const, label: "版本历史" }] : []),
  ];

  function selectTab(tab: DetailsTab) {
    setActiveTab(tab);
    setMountedTabs((previous) => {
      if (previous.has(tab)) return previous;
      const next = new Set(previous);
      next.add(tab);
      return next;
    });
  }

  function handleTabKeyDown(
    event: ReactKeyboardEvent<HTMLButtonElement>,
    current: DetailsTab,
  ) {
    const index = tabs.findIndex((tab) => tab.id === current);
    if (index < 0) return;
    let nextIndex = index;
    if (event.key === "ArrowRight") nextIndex = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft") nextIndex = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === "Home") nextIndex = 0;
    else if (event.key === "End") nextIndex = tabs.length - 1;
    else return;
    event.preventDefault();
    const nextTab = tabs[nextIndex]!;
    selectTab(nextTab.id);
    drawerRef.current
      ?.querySelector<HTMLButtonElement>(`[data-details-tab="${nextTab.id}"]`)
      ?.focus();
  }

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

  const previewKind = isFolder ? "none" : getPreviewKind(entry.contentType, entry.name);
  const previewable = !isFolder && isPreviewableFile(entry.contentType, entry.name);
  const badgeLabel = isFolder
    ? "DIR"
    : previewKind === "image"
      ? "IMG"
      : previewKind === "video"
        ? "VID"
        : previewKind === "audio"
          ? "AUD"
          : previewKind === "pdf"
            ? "PDF"
            : previewKind === "markdown"
              ? "MD"
              : previewKind === "code"
                ? "CODE"
                : previewKind === "text"
                  ? "TXT"
                  : "FILE";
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
            {badgeLabel}
          </div>
          <div className="details-title">
            <strong>{entry.name}</strong>
            <span>
              {entryTypeLabel}
              {entry.contentType ? ` · ${entry.contentType}` : ""}
            </span>
          </div>
        </div>

        <div className="details-tabs" role="tablist" aria-label="详情分类">
          {tabs.map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="tab"
              id={`details-tab-${tab.id}`}
              data-details-tab={tab.id}
              aria-selected={activeTab === tab.id}
              aria-controls={`details-panel-${tab.id}`}
              tabIndex={activeTab === tab.id ? 0 : -1}
              className={`details-tab${activeTab === tab.id ? " active" : ""}`}
              onClick={() => selectTab(tab.id)}
              onKeyDown={(event) => handleTabKeyDown(event, tab.id)}
            >
              {tab.label}
            </button>
          ))}
        </div>

        <div
          className="details-panels"
          id="details-panel-overview"
          role="tabpanel"
          aria-labelledby="details-tab-overview"
          hidden={activeTab !== "overview"}
        >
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
                  <button
                    className="button secondary"
                    type="button"
                    onClick={onUploadVersion}
                  >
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
                  <button
                    className="button secondary"
                    type="button"
                    onClick={onFileRequest}
                  >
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
        </div>

        <div
          className="details-panels"
          id="details-panel-tags"
          role="tabpanel"
          aria-labelledby="details-tab-tags"
          hidden={activeTab !== "tags"}
        >
          {mountedTabs.has("tags") ? (
            <NodeTagsSection nodeId={entry.id} spaceId={entry.spaceId} canEdit={canEdit} />
          ) : null}
        </div>

        <div
          className="details-panels"
          id="details-panel-comments"
          role="tabpanel"
          aria-labelledby="details-tab-comments"
          hidden={activeTab !== "comments"}
        >
          {mountedTabs.has("comments") ? (
            <NodeCommentsSection
              nodeId={entry.id}
              canManageComments={canManageComments}
            />
          ) : null}
        </div>

        {!isFolder ? (
          <div
            className="details-panels"
            id="details-panel-versions"
            role="tabpanel"
            aria-labelledby="details-tab-versions"
            hidden={activeTab !== "versions"}
          >
            {mountedTabs.has("versions") ? (
              <FileVersionsList fileId={entry.id} canEdit={canEdit} />
            ) : null}
          </div>
        ) : null}

      </aside>
    </>
  );
}
