import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { ChevronRight, Eye, FolderOpen } from "lucide-react";
import { useMemo, useState } from "react";

import {
  fetchTrashChildren,
  fetchTrashDetail,
  type TrashEntryDto,
} from "../api/workspace";
import { FileThumbnail } from "../components/FileThumbnail";
import { FileViewToggle } from "../components/FileViewToggle";
import { FolderIcon } from "../components/FolderIcon";
import { PreviewDialog } from "../components/PreviewDialog";
import { TrashItemDetailDrawer } from "../components/TrashItemDetailDrawer";
import { useFileViewMode } from "../features/files/view-mode";
import { formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";
import type { EntryDto } from "../api/workspace";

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

export function TrashFolderPage() {
  const navigate = useNavigate();
  const params = useParams({ strict: false }) as { nodeId?: string };
  const folderId = params.nodeId ?? "";
  const [view, setView] = useFileViewMode();
  const [detailTarget, setDetailTarget] = useState<TrashEntryDto | null>(null);
  const [previewId, setPreviewId] = useState<string | null>(null);

  const detailQuery = useQuery({
    queryKey: ["trash-detail", folderId],
    queryFn: () => fetchTrashDetail(folderId),
    enabled: Boolean(folderId),
    retry: false,
  });
  const entriesQuery = useQuery({
    queryKey: ["trash-children", folderId],
    queryFn: () => fetchTrashChildren(folderId),
    enabled: Boolean(folderId),
    retry: false,
  });

  const entries = entriesQuery.data ?? [];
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

  function handleEntryOpen(entry: TrashEntryDto) {
    if (entry.kind === "folder") openFolder(entry);
    else openFile(entry);
  }

  const ancestors = detailQuery.data?.ancestors ?? [];
  const currentName = detailQuery.data?.name ?? "回收站目录";

  return (
    <section className="page-stack trash-folder-page" aria-labelledby="trash-folder-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Trash</p>
          <h1 id="trash-folder-title">{currentName}</h1>
          <p className="page-desc">
            回收站中的目录为只读浏览；恢复或永久删除仍请返回回收站根条目操作。
          </p>
        </div>
        <div className="page-header-actions">
          <FileViewToggle value={view} onChange={setView} />
          <Link className="button secondary" to="/trash">
            返回回收站
          </Link>
        </div>
      </header>

      <div className="location-bar trash-folder-location">
        <nav className="breadcrumbs" aria-label="回收站目录路径">
          <Link className="crumb" to="/trash">
            回收站
          </Link>
          {ancestors.map((item) => (
            <span className="crumb-wrap" key={item.nodeId}>
              <ChevronRight size={14} aria-hidden="true" />
              {item.nodeId === folderId ? (
                <span className="crumb" aria-current="page">
                  {item.name}
                </span>
              ) : (
                <Link
                  className="crumb"
                  to="/trash/folder/$nodeId"
                  params={{ nodeId: item.nodeId }}
                >
                  {item.name}
                </Link>
              )}
            </span>
          ))}
        </nav>
        <span className="role-pill">只读</span>
      </div>

      {detailQuery.isError ? (
        <p className="form-error" role="alert">{detailQuery.error.message}</p>
      ) : null}

      {entriesQuery.isPending ? (
        <div className="route-loading" aria-live="polite">
          <span className="spinner" aria-hidden="true" />
          正在加载目录…
        </div>
      ) : entriesQuery.isError ? (
        <div className="empty-state" role="alert">
          <h2>无法读取回收站目录</h2>
          <p className="form-error">{entriesQuery.error.message}</p>
          <button className="button secondary" type="button" onClick={() => entriesQuery.refetch()}>
            重试
          </button>
        </div>
      ) : entries.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <FolderOpen size={30} />
          </div>
          <h2>此文件夹为空</h2>
          <p>回收站中的该目录没有子项。</p>
        </div>
      ) : view === "list" ? (
        <div className="file-table" role="table" aria-label="回收站目录内容">
          <div className="file-row trash-folder-row file-row-head" role="row">
            <span>名称</span>
            <span>类型</span>
            <span>大小</span>
            <span>删除时间</span>
            <span>保留至</span>
            <span className="actions-col">操作</span>
          </div>
          {entries.map((entry) => (
            <div
              className={`file-row trash-folder-row${detailTarget?.nodeId === entry.nodeId ? " selected" : ""}`}
              role="row"
              aria-selected={detailTarget?.nodeId === entry.nodeId}
              key={`${entry.kind}-${entry.nodeId}`}
              tabIndex={0}
              onClick={(event) => {
                if (event.target instanceof Element && event.target.closest("button, a")) return;
                setDetailTarget(entry);
              }}
              onDoubleClick={(event) => {
                if (event.target instanceof Element && event.target.closest("button, a")) return;
                handleEntryOpen(entry);
              }}
              onKeyDown={(event) => {
                if (event.target !== event.currentTarget) return;
                if (event.key === "Enter") {
                  event.preventDefault();
                  handleEntryOpen(entry);
                }
              }}
            >
              <div className="file-name-cell">
                {entry.kind === "folder" ? (
                  <FolderIcon size={21} />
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
                    title={entry.name}
                  >
                    {entry.name}
                  </Link>
                ) : (
                  <button
                    className="file-name folder-link file-name-button"
                    type="button"
                    title={entry.name}
                    onClick={() => openFile(entry)}
                  >
                    {entry.name}
                  </button>
                )}
              </div>
              <span className="file-meta">
                {entry.kind === "folder" ? "文件夹" : "文件"}
              </span>
              <span className="file-meta">
                {entry.sizeBytes == null ? "—" : formatBytes(entry.sizeBytes)}
              </span>
              <span className="file-meta">{formatDate(entry.deletedAt)}</span>
              <span className="file-meta">{formatDate(entry.purgeAfter)}</span>
              <div className="row-actions actions-col">
                <button
                  className="button secondary compact"
                  type="button"
                  aria-label={
                    entry.kind === "folder"
                      ? `进入目录 ${entry.name}`
                      : `查看详情 ${entry.name}`
                  }
                  onClick={() => (entry.kind === "folder" ? openFolder(entry) : openFile(entry))}
                >
                  {entry.kind === "folder" ? (
                    <>
                      <FolderOpen size={14} aria-hidden="true" />
                      进入
                    </>
                  ) : (
                    <>
                      <Eye size={14} aria-hidden="true" />
                      详情
                    </>
                  )}
                </button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div className="file-grid trash-folder-grid" aria-label="回收站目录内容">
          {entries.map((entry) => (
            <article
              className={`file-card trash-folder-card${detailTarget?.nodeId === entry.nodeId ? " selected" : ""}`}
              key={`${entry.kind}-${entry.nodeId}`}
              tabIndex={0}
              onDoubleClick={(event) => {
                if (event.target instanceof Element && event.target.closest("button, a")) return;
                handleEntryOpen(entry);
              }}
              onKeyDown={(event) => {
                if (event.target !== event.currentTarget) return;
                if (event.key === "Enter") {
                  event.preventDefault();
                  handleEntryOpen(entry);
                }
              }}
            >
              <div className="file-card-preview">
                {entry.kind === "folder" ? (
                  <FolderIcon size={76} className="file-card-folder-icon" />
                ) : (
                  <FileThumbnail
                    fileId={entry.nodeId}
                    name={entry.name}
                    contentType={entry.contentType}
                    variant="md"
                    trash
                  />
                )}
              </div>
              <div className="file-card-name">
                {entry.kind === "folder" ? (
                  <Link
                    className="folder-link file-name-button"
                    to="/trash/folder/$nodeId"
                    params={{ nodeId: entry.nodeId }}
                    title={entry.name}
                  >
                    {entry.name}
                  </Link>
                ) : (
                  <button
                    className="folder-link file-name-button"
                    type="button"
                    title={entry.name}
                    onClick={() => openFile(entry)}
                  >
                    {entry.name}
                  </button>
                )}
              </div>
              <div className="file-card-meta">
                {entry.kind === "folder"
                  ? "文件夹"
                  : formatBytes(entry.sizeBytes ?? 0)}
              </div>
              <div className="file-card-meta">
                删除于 {formatDate(entry.deletedAt)}
              </div>
              <div className="file-card-actions">
                <button
                  className="button secondary compact"
                  type="button"
                  aria-label={
                    entry.kind === "folder"
                      ? `进入目录 ${entry.name}`
                      : `查看详情 ${entry.name}`
                  }
                  onClick={() => (entry.kind === "folder" ? openFolder(entry) : openFile(entry))}
                >
                  {entry.kind === "folder" ? "进入" : "详情"}
                </button>
              </div>
            </article>
          ))}
        </div>
      )}

      <TrashItemDetailDrawer
        entry={detailTarget}
        onClose={() => setDetailTarget(null)}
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
    </section>
  );
}
