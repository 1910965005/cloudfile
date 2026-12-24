import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import * as Dialog from "@radix-ui/react-dialog";
import {
  ArrowUpDown,
  ChevronRight,
  Download,
  Eye,
  Folder,
  FolderPlus,
  LayoutGrid,
  List,
  RefreshCw,
  Search,
  Upload,
  X,
} from "lucide-react";
import { type FormEvent, useEffect, useMemo, useState } from "react";

import {
  createFolder,
  type EntryDto,
  fetchFolderPath,
  fetchSpaces,
  listEntries,
  performDownload,
  requestDownload,
} from "../api/workspace";
import { useAppShellActions } from "../app/AppShellContext";
import { FileThumbnail } from "../components/FileThumbnail";
import { PreviewDialog } from "../components/PreviewDialog";
import { formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";

type ViewMode = "list" | "grid";
type SortKey = "name" | "size" | "updatedAt";
type SortOrder = "asc" | "desc";

const editableRoles = new Set(["owner", "admin", "editor"]);
const roleLabels: Record<string, string> = {
  owner: "所有者",
  admin: "管理员",
  editor: "编辑者",
  viewer: "查看者",
};

function readInitialUrlState(): {
  view: ViewMode;
  sort: SortKey;
  order: SortOrder;
  q: string;
} {
  const params = new URLSearchParams(window.location.search);
  const view = params.get("view") === "grid" ? "grid" : "list";
  const sortParam = params.get("sort");
  const sort: SortKey =
    sortParam === "size" || sortParam === "updatedAt" || sortParam === "updated"
      ? sortParam === "updated"
        ? "updatedAt"
        : sortParam
      : "name";
  const order: SortOrder = params.get("order") === "desc" ? "desc" : "asc";
  return { view, sort, order, q: params.get("q") ?? "" };
}

export function FilesPage() {
  const queryClient = useQueryClient();
  const params = useParams({ strict: false }) as { spaceId?: string; folderId?: string };
  const spaceId = params.spaceId ?? "";
  const folderId = params.folderId ?? null;
  const { openUpload } = useAppShellActions();

  const initial = useMemo(readInitialUrlState, []);
  const [view, setView] = useState<ViewMode>(initial.view);
  const [sort, setSort] = useState<SortKey>(initial.sort);
  const [order, setOrder] = useState<SortOrder>(initial.order);
  const [query, setQuery] = useState(initial.q);
  const [newFolderOpen, setNewFolderOpen] = useState(false);
  const [folderName, setFolderName] = useState("");
  const [previewEntry, setPreviewEntry] = useState<EntryDto | null>(null);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);

  useEffect(() => {
    const search = new URLSearchParams();
    if (view !== "list") search.set("view", view);
    if (sort !== "name") search.set("sort", sort);
    if (order !== "asc") search.set("order", order);
    if (query.trim()) search.set("q", query.trim());
    const suffix = search.toString();
    const next = `${window.location.pathname}${suffix ? `?${suffix}` : ""}`;
    window.history.replaceState(window.history.state, "", next);
  }, [view, sort, order, query]);

  const spacesQuery = useQuery({ queryKey: ["spaces"], queryFn: fetchSpaces });
  const entriesQuery = useQuery({
    queryKey: ["entries", spaceId, folderId],
    queryFn: () => listEntries(spaceId, folderId),
    enabled: Boolean(spaceId),
  });
  const pathQuery = useQuery({
    queryKey: ["folder-path", folderId],
    queryFn: () => (folderId ? fetchFolderPath(folderId) : Promise.resolve([])),
    enabled: Boolean(folderId),
  });

  const currentSpace = spacesQuery.data?.find((space) => space.id === spaceId) ?? null;
  const canEdit = currentSpace ? editableRoles.has(currentSpace.role) : false;

  const createFolderMutation = useMutation({
    mutationFn: (name: string) => createFolder(spaceId, folderId, name),
    onSuccess: async () => {
      setFolderName("");
      setNewFolderOpen(false);
      await queryClient.invalidateQueries({ queryKey: ["entries", spaceId, folderId] });
    },
  });

  const entries = entriesQuery.data ?? [];
  const visibleEntries = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const filtered = needle
      ? entries.filter((entry) => entry.name.toLowerCase().includes(needle))
      : entries;
    return [...filtered].sort((left, right) => {
      const leftFolder = left.kind === "folder" ? 0 : 1;
      const rightFolder = right.kind === "folder" ? 0 : 1;
      if (leftFolder !== rightFolder) {
        return leftFolder - rightFolder;
      }
      let comparison = 0;
      if (sort === "name") {
        comparison = left.name.localeCompare(right.name, "zh-CN");
      } else if (sort === "size") {
        comparison = (left.sizeBytes ?? 0) - (right.sizeBytes ?? 0);
      } else {
        comparison = new Date(left.updatedAt).getTime() - new Date(right.updatedAt).getTime();
      }
      return order === "asc" ? comparison : -comparison;
    });
  }, [entries, query, sort, order]);

  function handleCreateFolder(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = folderName.trim();
    if (!name || createFolderMutation.isPending) return;
    createFolderMutation.mutate(name);
  }

  async function handleDownload(entry: EntryDto) {
    setActionError(null);
    setDownloadingId(entry.id);
    try {
      const ticket = await requestDownload(entry.id, "direct", true);
      await performDownload(ticket);
    } catch (error) {
      setActionError(error instanceof Error ? error.message : "下载失败");
    } finally {
      setDownloadingId(null);
    }
  }

  if (spacesQuery.isPending) {
    return (
      <div className="route-loading">
        <span className="spinner" aria-hidden="true" />
        正在加载空间…
      </div>
    );
  }

  if (spacesQuery.isError) {
    return (
      <div className="empty-state">
        <h2>无法加载空间</h2>
        <p className="form-error">{spacesQuery.error.message}</p>
        <button className="button primary" type="button" onClick={() => spacesQuery.refetch()}>
          <RefreshCw size={16} />
          重试
        </button>
      </div>
    );
  }

  if (!currentSpace) {
    return (
      <div className="empty-state">
        <h2>找不到当前空间</h2>
        <p>空间可能不存在，或者当前账户没有访问权限。</p>
        <Link className="button primary" to="/files">
          返回文件
        </Link>
      </div>
    );
  }

  const path = pathQuery.data ?? [];

  return (
    <section className="files-page" aria-labelledby="files-title">
      <div className="files-toolbar">
        <div className="files-toolbar-left">
          <nav className="breadcrumbs" aria-label="目录路径">
            <Link className="crumb" to="/files/space/$spaceId" params={{ spaceId }}>
              {currentSpace.name}
            </Link>
            {path.map((folder) => (
              <span className="crumb-wrap" key={folder.id}>
                <ChevronRight size={14} aria-hidden="true" />
                <Link
                  className="crumb"
                  to="/files/space/$spaceId/folder/$folderId"
                  params={{ spaceId, folderId: folder.id }}
                >
                  {folder.name}
                </Link>
              </span>
            ))}
          </nav>
          <span className="role-pill">{roleLabels[currentSpace.role] ?? currentSpace.role}</span>
        </div>
      </div>

      <div className="files-commandbar">
        <div className="commandbar-left">
          <label className="search-field">
            <Search size={16} aria-hidden="true" />
            <input
              aria-label="搜索当前目录"
              placeholder="搜索当前目录"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          <Dialog.Root open={newFolderOpen} onOpenChange={setNewFolderOpen}>
            <Dialog.Trigger asChild>
              <button className="button secondary" type="button" disabled={!canEdit}>
                <FolderPlus size={16} />
                新建文件夹
              </button>
            </Dialog.Trigger>
            <Dialog.Portal>
              <Dialog.Overlay className="dialog-overlay" />
              <Dialog.Content className="dialog-content" aria-describedby={undefined}>
                <div className="dialog-head">
                  <Dialog.Title>新建文件夹</Dialog.Title>
                  <Dialog.Close asChild>
                    <button className="icon-button" type="button" aria-label="关闭">
                      <X size={18} />
                    </button>
                  </Dialog.Close>
                </div>
                <form className="dialog-form" onSubmit={handleCreateFolder}>
                  <label>
                    <span>文件夹名称</span>
                    <input
                      aria-label="文件夹名称"
                      value={folderName}
                      maxLength={255}
                      onChange={(event) => setFolderName(event.target.value)}
                      autoFocus
                    />
                  </label>
                  {createFolderMutation.isError ? (
                    <p className="form-error" role="alert">
                      {createFolderMutation.error.message}
                    </p>
                  ) : null}
                  <div className="dialog-actions">
                    <Dialog.Close asChild>
                      <button className="button secondary" type="button">
                        取消
                      </button>
                    </Dialog.Close>
                    <button
                      className="button primary"
                      type="submit"
                      disabled={createFolderMutation.isPending || !folderName.trim()}
                    >
                      {createFolderMutation.isPending ? "创建中…" : "创建"}
                    </button>
                  </div>
                </form>
              </Dialog.Content>
            </Dialog.Portal>
          </Dialog.Root>
        </div>

        <div className="commandbar-right">
          <button
            className="icon-button"
            type="button"
            aria-label="刷新目录"
            title="刷新目录"
            onClick={() => {
              void entriesQuery.refetch();
              if (folderId) void pathQuery.refetch();
            }}
            disabled={entriesQuery.isFetching}
          >
            <RefreshCw size={16} className={entriesQuery.isFetching ? "spin" : ""} />
          </button>
          <label className="sort-field">
            <ArrowUpDown size={15} aria-hidden="true" />
            <select
              aria-label="排序方式"
              value={sort}
              onChange={(event) => setSort(event.target.value as SortKey)}
            >
              <option value="name">名称</option>
              <option value="size">大小</option>
              <option value="updatedAt">修改时间</option>
            </select>
          </label>
          <button
            className="button ghost compact"
            type="button"
            onClick={() => setOrder((current) => (current === "asc" ? "desc" : "asc"))}
            title={order === "asc" ? "升序" : "降序"}
          >
            {order === "asc" ? "升序" : "降序"}
          </button>
          <div className="view-switch" role="group" aria-label="视图切换">
            <button
              type="button"
              className={view === "list" ? "active" : ""}
              aria-label="列表视图"
              aria-pressed={view === "list"}
              onClick={() => setView("list")}
            >
              <List size={17} />
            </button>
            <button
              type="button"
              className={view === "grid" ? "active" : ""}
              aria-label="网格视图"
              aria-pressed={view === "grid"}
              onClick={() => setView("grid")}
            >
              <LayoutGrid size={17} />
            </button>
          </div>
        </div>
      </div>

      {actionError ? (
        <p className="form-error page-error" role="alert">
          {actionError}
        </p>
      ) : null}

      {entriesQuery.isPending || (folderId && pathQuery.isPending) ? (
        <div className="files-skeleton" aria-label="正在加载目录">
          {Array.from({ length: 5 }, (_, index) => (
            <div className="skeleton-row" key={index} />
          ))}
        </div>
      ) : entriesQuery.isError || pathQuery.isError ? (
        <div className="empty-state">
          <h2>无法读取目录</h2>
          <p className="form-error">
            {(entriesQuery.error ?? pathQuery.error)?.message ?? "目录不存在或无权访问。"}
          </p>
          <button className="button secondary" type="button" onClick={() => entriesQuery.refetch()}>
            <RefreshCw size={16} />
            重试
          </button>
        </div>
      ) : visibleEntries.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <Folder size={30} />
          </div>
          <h2>{query.trim() ? "没有匹配的文件" : "此目录为空"}</h2>
          <p>{query.trim() ? "尝试换一个关键词。" : "上传文件或新建文件夹开始整理内容。"}</p>
          {!query.trim() && canEdit ? (
            <button className="button primary" type="button" onClick={openUpload}>
              <Upload size={16} />
              上传文件
            </button>
          ) : null}
        </div>
      ) : view === "list" ? (
        <div className="file-table" role="table" aria-label="目录内容">
          <div className="file-row file-row-head" role="row">
            <span>名称</span>
            <span>大小</span>
            <span>修改时间</span>
            <span className="actions-col">操作</span>
          </div>
          {visibleEntries.map((entry) => (
            <div className="file-row" role="row" key={entry.id} data-kind={entry.kind}>
              <div className="file-name-cell">
                {entry.kind === "folder" ? (
                  <span className="entry-icon folder" aria-hidden="true">
                    <Folder size={20} />
                  </span>
                ) : (
                  <FileThumbnail
                    fileId={entry.id}
                    name={entry.name}
                    contentType={entry.contentType}
                  />
                )}
                {entry.kind === "folder" ? (
                  <Link
                    className="file-name folder-link"
                    to="/files/space/$spaceId/folder/$folderId"
                    params={{ spaceId, folderId: entry.id }}
                  >
                    {entry.name}
                  </Link>
                ) : (
                  <span className="file-name" title={entry.name}>
                    {entry.name}
                  </span>
                )}
              </div>
              <span className="file-meta">
                {entry.kind === "folder" ? "—" : formatBytes(entry.sizeBytes ?? 0)}
              </span>
              <span className="file-meta">{formatDate(entry.updatedAt)}</span>
              <div className="row-actions actions-col">
                {entry.kind === "file" && isPreviewableImage(entry.contentType, entry.name) ? (
                  <button
                    className="icon-button"
                    type="button"
                    aria-label={`预览 ${entry.name}`}
                    title="预览"
                    onClick={() => setPreviewEntry(entry)}
                  >
                    <Eye size={17} />
                  </button>
                ) : null}
                {entry.kind === "file" ? (
                  <button
                    className="icon-button"
                    type="button"
                    aria-label={`下载 ${entry.name}`}
                    title="下载"
                    disabled={downloadingId === entry.id}
                    onClick={() => void handleDownload(entry)}
                  >
                    <Download size={17} />
                  </button>
                ) : null}
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div className="file-grid" aria-label="目录内容">
          {visibleEntries.map((entry) => (
            <article className="file-card" key={entry.id} data-kind={entry.kind}>
              <div className="file-card-preview">
                {entry.kind === "folder" ? (
                  <span className="entry-icon folder large" aria-hidden="true">
                    <Folder size={28} />
                  </span>
                ) : (
                  <FileThumbnail
                    fileId={entry.id}
                    name={entry.name}
                    contentType={entry.contentType}
                  />
                )}
              </div>
              <div className="file-card-name">
                {entry.kind === "folder" ? (
                  <Link
                    className="folder-link"
                    to="/files/space/$spaceId/folder/$folderId"
                    params={{ spaceId, folderId: entry.id }}
                  >
                    {entry.name}
                  </Link>
                ) : (
                  <span title={entry.name}>{entry.name}</span>
                )}
              </div>
              <div className="file-card-meta">
                {entry.kind === "folder" ? "文件夹" : formatBytes(entry.sizeBytes ?? 0)}
              </div>
              {entry.kind === "file" ? (
                <div className="file-card-actions">
                  {isPreviewableImage(entry.contentType, entry.name) ? (
                    <button
                      className="icon-button"
                      type="button"
                      aria-label={`预览 ${entry.name}`}
                      onClick={() => setPreviewEntry(entry)}
                    >
                      <Eye size={16} />
                    </button>
                  ) : null}
                  <button
                    className="icon-button"
                    type="button"
                    aria-label={`下载 ${entry.name}`}
                    disabled={downloadingId === entry.id}
                    onClick={() => void handleDownload(entry)}
                  >
                    <Download size={16} />
                  </button>
                </div>
              ) : null}
            </article>
          ))}
        </div>
      )}

      {previewEntry ? (
        <PreviewDialog entry={previewEntry} onClose={() => setPreviewEntry(null)} />
      ) : null}
    </section>
  );
}
