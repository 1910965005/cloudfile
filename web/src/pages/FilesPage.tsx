import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import * as Dialog from "@radix-ui/react-dialog";
import {
  ArrowUpDown,
  ChevronRight,
  Download,
  Eye,
  FolderPlus,
  RefreshCw,
  Search,
  Upload,
  X,
} from "lucide-react";
import {
  type DragEvent as ReactDragEvent,
  type FormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";

import {
  createFolder,
  deleteEntry,
  type EntryDto,
  fetchFolderPath,
  fetchSpaces,
  performDownload,
  requestDownload,
} from "../api/workspace";
import {
  type EntryWithMeta,
  listEntriesWithMeta,
  removeFavorite,
  setFavorite,
} from "../api/f3";
import { resolveFolderPath } from "../api/extras";
import { useAppShellActions } from "../app/AppShellContext";
import { prepareUploadDataTransfer } from "../features/uploads/directory-upload";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { FavoriteToggle } from "../components/FavoriteToggle";
import { FileActionMenu } from "../components/FileActionMenu";
import { CopyDialog } from "../components/CopyDialog";
import { FileDetailsDrawer } from "../components/FileDetailsDrawer";
import { FileThumbnail } from "../components/FileThumbnail";
import { FolderIcon } from "../components/FolderIcon";
import { FileViewToggle } from "../components/FileViewToggle";
import { BatchMoveDialog } from "../components/BatchMoveDialog";
import { MoveDialog } from "../components/MoveDialog";
import { PreviewDialog } from "../components/PreviewDialog";
import { RenameDialog } from "../components/RenameDialog";
import { ShareDialog } from "../components/ShareDialog";
import { UploadVersionDialog } from "../components/UploadVersionDialog";
import { FileRequestDialog } from "../components/FileRequestDialog";
import {
  VIRTUAL_SCROLL_THRESHOLD,
  VirtualizedFileGrid,
  VirtualizedFileList,
} from "../components/VirtualizedFileEntries";
import { canEditSpace, roleLabel } from "../features/files/permissions";
import { formatBytes, formatDate } from "../format";
import { isPreviewableFile } from "../preview-utils";
import {
  type FileViewMode,
  readFileViewMode,
  writeFileViewMode,
} from "../features/files/view-mode";

type ViewMode = FileViewMode;
type SortKey = "name" | "size" | "updatedAt";
type SortOrder = "asc" | "desc";

function readInitialUrlState(): {
  view: ViewMode;
  sort: SortKey;
  order: SortOrder;
  q: string;
} {
  const params = new URLSearchParams(window.location.search);
  const viewParam = params.get("view");
  const view: ViewMode =
    viewParam === "grid" ? "grid" : viewParam === "list" ? "list" : readFileViewMode();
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
  const toast = useToast();
  const navigate = useNavigate();
  const params = useParams({ strict: false }) as { spaceId?: string; folderId?: string };
  const routeSearch = useSearch({ strict: false }) as { file?: string; from?: string };
  const spaceId = params.spaceId ?? "";
  const folderId = params.folderId ?? null;
  const requestedFileId =
    typeof routeSearch.file === "string"
      ? routeSearch.file
      : new URLSearchParams(window.location.search).get("file");
  const fromShares =
    routeSearch.from === "shares" ||
    new URLSearchParams(window.location.search).get("from") === "shares";
  const { openUpload, enqueueItems } = useAppShellActions();

  const initial = useMemo(readInitialUrlState, []);
  const [view, setView] = useState<ViewMode>(initial.view);
  const [sort, setSort] = useState<SortKey>(initial.sort);
  const [order, setOrder] = useState<SortOrder>(initial.order);
  const [query, setQuery] = useState(initial.q);
  const [newFolderOpen, setNewFolderOpen] = useState(false);
  const [folderName, setFolderName] = useState("");
  const [previewId, setPreviewId] = useState<string | null>(null);
  const [detailsEntry, setDetailsEntry] = useState<EntryWithMeta | null>(null);
  const [renameTarget, setRenameTarget] = useState<EntryDto | null>(null);
  const [moveTarget, setMoveTarget] = useState<EntryDto | null>(null);
  const [shareTarget, setShareTarget] = useState<EntryDto | null>(null);
  const [copyTarget, setCopyTarget] = useState<EntryDto | null>(null);
  const [versionTarget, setVersionTarget] = useState<EntryDto | null>(null);
  const [fileRequestTarget, setFileRequestTarget] = useState<EntryDto | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<EntryDto | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [batchMoveOpen, setBatchMoveOpen] = useState(false);
  const [batchDeleteOpen, setBatchDeleteOpen] = useState(false);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [pendingFavoriteIds, setPendingFavoriteIds] = useState<Set<string>>(() => new Set());
  const [locationDraft, setLocationDraft] = useState("/");
  const [locationError, setLocationError] = useState<string | null>(null);
  const [locationJumping, setLocationJumping] = useState(false);
  const [editingLocation, setEditingLocation] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const dragDepth = useRef(0);

  useEffect(() => {
    const params = new URLSearchParams();
    if (view !== "list") params.set("view", view);
    if (sort !== "name") params.set("sort", sort);
    if (order !== "asc") params.set("order", order);
    if (query.trim()) params.set("q", query.trim());
    if (requestedFileId) params.set("file", requestedFileId);
    if (fromShares) params.set("from", "shares");
    const suffix = params.toString();
    const next = `${window.location.pathname}${suffix ? `?${suffix}` : ""}`;
    window.history.replaceState(window.history.state, "", next);
    writeFileViewMode(view);
  }, [view, sort, order, query, requestedFileId, fromShares]);

  // Reset transient state when switching directories.
  useEffect(() => {
    setDetailsEntry(null);
    setPreviewId(null);
    setDragActive(false);
    setSelectedIds(new Set());
    dragDepth.current = 0;
  }, [spaceId, folderId]);

  const spacesQuery = useQuery({ queryKey: ["spaces"], queryFn: fetchSpaces });
  const entriesQuery = useQuery({
    queryKey: ["entries", spaceId, folderId],
    queryFn: () => listEntriesWithMeta(spaceId, folderId),
    enabled: Boolean(spaceId),
  });
  const pathQuery = useQuery({
    queryKey: ["folder-path", folderId],
    queryFn: () => (folderId ? fetchFolderPath(folderId) : Promise.resolve([])),
    enabled: Boolean(folderId),
  });

  const currentSpace = spacesQuery.data?.find((space) => space.id === spaceId) ?? null;
  const path = pathQuery.data ?? [];
  const currentLocation = path.length > 0 ? `/${path.map((folder) => folder.name).join("/")}` : "/";
  const sharedBoundary = !currentSpace && path.length > 0;
  const canEdit = currentSpace ? canEditSpace(currentSpace.role) : false;

  useEffect(() => {
    setLocationDraft(currentLocation);
    setLocationError(null);
    setEditingLocation(false);
  }, [currentLocation, folderId, spaceId]);

  useEffect(() => {
    if (!requestedFileId) return;
    const target = entriesQuery.data?.find((entry) => entry.id === requestedFileId);
    if (target) {
      setDetailsEntry(target);
    }
  }, [requestedFileId, entriesQuery.data]);

  async function handleLocationSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (locationJumping) return;
    const trimmed = locationDraft.trim();
    const normalized = trimmed === "" ? "/" : trimmed.startsWith("/") ? trimmed : `/${trimmed}`;
    setLocationError(null);
    if (normalized === "/") {
      setEditingLocation(false);
      void navigate({
        to: "/files/space/$spaceId",
        params: { spaceId },
        search: fromShares ? { from: "shares" } : {},
      });
      return;
    }
    if (normalized.split("/").some((segment) => segment === "." || segment === "..")) {
      setLocationError("路径不能包含 . 或 ..");
      return;
    }
    setLocationJumping(true);
    try {
      const folder = await resolveFolderPath(spaceId, normalized);
      setEditingLocation(false);
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId, folderId: folder.id },
        search: fromShares ? { from: "shares" } : {},
      });
    } catch (error) {
      setLocationError(error instanceof Error ? error.message : "目录路径不存在或无权访问");
    } finally {
      setLocationJumping(false);
    }
  }

  const createFolderMutation = useMutation({
    mutationFn: (name: string) => createFolder(spaceId, folderId, name),
    onSuccess: async () => {
      toast.notify("已创建文件夹", "success");
      setFolderName("");
      setNewFolderOpen(false);
      await queryClient.invalidateQueries({ queryKey: ["entries", spaceId, folderId] });
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (entry: EntryDto) => deleteEntry(entry),
    onSuccess: async (_data, entry) => {
      toast.notify(`已将 ${entry.name} 移入回收站`, "success");
      setDeleteTarget(null);
      if (detailsEntry?.id === entry.id) {
        setDetailsEntry(null);
      }
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["folder-path"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const favoriteMutation = useMutation({
    mutationFn: async (entry: EntryWithMeta) => {
      if (entry.favorite) {
        await removeFavorite(entry.id);
      } else {
        await setFavorite(entry.id);
      }
    },
    onMutate: async (entry) => {
      const key = ["entries", spaceId, folderId] as const;
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<EntryWithMeta[]>(key);
      setPendingFavoriteIds((previousSet) => new Set(previousSet).add(entry.id));
      queryClient.setQueryData<EntryWithMeta[]>(key, (current) =>
        current?.map((item) =>
          item.id === entry.id ? { ...item, favorite: !item.favorite } : item,
        ),
      );
      return { previous, key };
    },
    onSuccess: (_data, entry) => {
      toast.notify(entry.favorite ? "已取消收藏" : "已收藏", "success");
    },
    onError: (error, _entry, context) => {
      if (context?.previous) {
        queryClient.setQueryData(context.key, context.previous);
      }
      toast.notify(error.message, "error");
    },
    onSettled: async (_data, _error, entry) => {
      setPendingFavoriteIds((previousSet) => {
        const next = new Set(previousSet);
        next.delete(entry.id);
        return next;
      });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["favorites"] });
    },
  });

  const batchDeleteMutation = useMutation({
    mutationFn: async (targets: EntryDto[]) => {
      for (const entry of targets) {
        await deleteEntry(entry);
      }
    },
    onSuccess: async (_data, targets) => {
      toast.notify(`已将 ${targets.length} 个项目移入回收站`, "success");
      setBatchDeleteOpen(false);
      setSelectedIds(new Set());
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["folder-path"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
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

  const previewableEntries = useMemo(
    () =>
      visibleEntries.filter(
        (entry) => entry.kind === "file" && isPreviewableFile(entry.contentType, entry.name),
      ),
    [visibleEntries],
  );
  const previewIndex = previewId
    ? previewableEntries.findIndex((entry) => entry.id === previewId)
    : -1;

  function handleCreateFolder(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = folderName.trim();
    if (!name || createFolderMutation.isPending) return;
    createFolderMutation.mutate(name);
  }

  async function handleDownload(entry: EntryDto) {
    setDownloadingId(entry.id);
    try {
      const ticket = await requestDownload(entry.id, "direct", true);
      await performDownload(ticket);
    } catch (error) {
      toast.notify(error instanceof Error ? error.message : "下载失败", "error");
    } finally {
      setDownloadingId(null);
    }
  }

  function openPreview(entry: EntryDto) {
    if (previewableEntries.some((item) => item.id === entry.id)) {
      setPreviewId(entry.id);
    }
  }

  function openRename(entry: EntryDto) {
    setDetailsEntry(null);
    setRenameTarget(entry);
  }

  function openMove(entry: EntryDto) {
    setDetailsEntry(null);
    setMoveTarget(entry);
  }

  function openCopy(entry: EntryDto) {
    setDetailsEntry(null);
    setCopyTarget(entry);
  }

  function openUploadVersion(entry: EntryDto) {
    setDetailsEntry(null);
    setVersionTarget(entry);
  }

  function openFileRequest(entry: EntryDto) {
    setDetailsEntry(null);
    setFileRequestTarget(entry);
  }

  function openShare(entry: EntryDto) {
    setDetailsEntry(null);
    setShareTarget(entry);
  }

  function openDelete(entry: EntryDto) {
    setDetailsEntry(null);
    deleteMutation.reset();
    setDeleteTarget(entry);
  }

  function handleDragEnter(event: ReactDragEvent<HTMLElement>) {
    if (!canEdit) return;
    const types = Array.from(event.dataTransfer.types ?? []);
    if (!types.includes("Files")) return;
    event.preventDefault();
    dragDepth.current += 1;
    setDragActive(true);
  }

  function handleDragOver(event: ReactDragEvent<HTMLElement>) {
    if (!canEdit) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
  }

  function handleDragLeave(event: ReactDragEvent<HTMLElement>) {
    if (!canEdit) return;
    event.preventDefault();
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) {
      setDragActive(false);
    }
  }

  async function handleDrop(event: ReactDragEvent<HTMLElement>) {
    if (!canEdit || !spaceId) return;
    event.preventDefault();
    dragDepth.current = 0;
    setDragActive(false);
    const dataTransfer = event.dataTransfer;
    try {
      const result = await prepareUploadDataTransfer(spaceId, folderId, dataTransfer);
      if (result.errors.length > 0) {
        toast.notify(result.errors.slice(0, 3).join("；"), "error");
      }
      if (result.items.length > 0) {
        if (enqueueItems(result.items)) {
          toast.notify(`已添加 ${result.items.length} 个文件到上传队列`, "success");
        } else {
          toast.notify("当前目录不可上传", "error");
        }
      }
      if (result.folderCount > 0) {
        void queryClient.invalidateQueries({ queryKey: ["entries", spaceId, folderId] });
        if (result.items.length === 0 && result.errors.length === 0) {
          toast.notify(`已创建 ${result.folderCount} 个空文件夹`, "success");
        }
      }
      if (
        result.items.length === 0 &&
        result.folderCount === 0 &&
        result.errors.length === 0
      ) {
        toast.notify("未发现可上传的文件或文件夹", "error");
      }
    } catch (error) {
      toast.notify(error instanceof Error ? error.message : "读取拖放内容失败", "error");
    }
  }

  function handleSelectView(next: ViewMode) {
    setView(next);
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

  if (!currentSpace && !sharedBoundary) {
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

  const selectedEntries = entries.filter((entry) => selectedIds.has(entry.id));
  const allVisibleSelected =
    visibleEntries.length > 0 && visibleEntries.every((entry) => selectedIds.has(entry.id));

  function toggleSelected(entryId: string) {
    setSelectedIds((previous) => {
      const next = new Set(previous);
      if (next.has(entryId)) next.delete(entryId);
      else next.add(entryId);
      return next;
    });
  }

  function toggleSelectAllVisible() {
    setSelectedIds((previous) => {
      const next = new Set(previous);
      if (allVisibleSelected) {
        for (const entry of visibleEntries) next.delete(entry.id);
      } else {
        for (const entry of visibleEntries) next.add(entry.id);
      }
      return next;
    });
  }

  function isEntryControlTarget(target: EventTarget | null) {
    return (
      target instanceof Element &&
      Boolean(target.closest("input, button, a, label, select, textarea, [role='menu']"))
    );
  }

  function selectEntry(entryId: string, additive = false) {
    setSelectedIds((previous) => {
      if (!additive) {
        return new Set([entryId]);
      }
      const next = new Set(previous);
      if (next.has(entryId)) next.delete(entryId);
      else next.add(entryId);
      return next;
    });
  }

  function openEntry(entry: EntryDto) {
    if (entry.kind === "folder") {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId, folderId: entry.id },
        search: fromShares ? { from: "shares" } : {},
      });
      return;
    }
    if (isPreviewableFile(entry.contentType, entry.name)) {
      openPreview(entry);
    } else {
      setDetailsEntry(entry as EntryWithMeta);
    }
  }

  function handleEntryClick(event: ReactMouseEvent<HTMLElement>, entry: EntryDto) {
    if (isEntryControlTarget(event.target)) return;
    selectEntry(entry.id, event.ctrlKey || event.metaKey);
  }

  function handleEntryDoubleClick(
    event: ReactMouseEvent<HTMLElement>,
    entry: EntryDto,
  ) {
    if (isEntryControlTarget(event.target)) return;
    event.preventDefault();
    event.stopPropagation();
    openEntry(entry);
  }

  function handleEntryKeyDown(
    event: ReactKeyboardEvent<HTMLElement>,
    entry: EntryDto,
  ) {
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter") {
      event.preventDefault();
      openEntry(entry);
    } else if (event.key === " ") {
      event.preventDefault();
      selectEntry(entry.id, event.ctrlKey || event.metaKey);
    }
  }

  const displaySpaceName = currentSpace?.name ?? "共享目录";
  const liveDetails = detailsEntry
    ? entries.find((entry) => entry.id === detailsEntry.id) ?? detailsEntry
    : null;

  return (
    <section
      className={`files-page${dragActive ? " drag-active" : ""}${selectedEntries.length > 0 ? " selecting" : ""}`}
      aria-labelledby="files-title"
      onDragEnter={handleDragEnter}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      {dragActive ? (
        <div className="file-drop-overlay" aria-hidden="true">
          <Upload size={28} />
          <strong>释放以上传到当前目录</strong>
          <span>{displaySpaceName}</span>
        </div>
      ) : null}

      <div className="files-toolbar">
        <div className="files-toolbar-left">

          {currentSpace ? (
            <span className="role-pill">{roleLabel(currentSpace.role)}</span>
          ) : (
            <span className="role-pill">共享目录</span>
          )}
        </div>
      </div>

      <div className="location-bar">
        {editingLocation ? (
          <form className="location-jump-form" onSubmit={handleLocationSubmit}>
            <input
              aria-label="输入目录路径"
              type="text"
              value={locationDraft}
              placeholder="/a/c/dd 或 /"
              autoFocus
              onChange={(event) => {
                setLocationDraft(event.target.value);
                setLocationError(null);
              }}
            />
            <button
              className="button primary compact"
              type="submit"
              disabled={locationJumping}
            >
              {locationJumping ? "跳转中…" : "跳转"}
            </button>
            <button
              className="button ghost compact"
              type="button"
              onClick={() => {
                setEditingLocation(false);
                setLocationDraft(currentLocation);
                setLocationError(null);
              }}
            >
              取消
            </button>
          </form>
        ) : (
          <>
            <span className="location-current">当前位于</span>
            <nav className="breadcrumbs location-breadcrumbs" aria-label="目录路径">
              {currentSpace ? (
                <Link
                  className="crumb"
                  to="/files/space/$spaceId"
                  params={{ spaceId }}
                  search={fromShares ? { from: "shares" } : {}}
                >
                  {currentSpace.name}
                </Link>
              ) : (
                <Link className="crumb" to="/shares">
                  共享
                </Link>
              )}
              {currentSpace ? (
                <span className="crumb-wrap">
                  <ChevronRight size={14} aria-hidden="true" />
                  <Link
                    className="crumb"
                    to="/files/space/$spaceId"
                    params={{ spaceId }}
                    search={fromShares ? { from: "shares" } : {}}
                  >
                    /
                  </Link>
                </span>
              ) : null}
              {path.map((folder) => (
                <span className="crumb-wrap" key={folder.id}>
                  <ChevronRight size={14} aria-hidden="true" />
                  <Link
                    className="crumb"
                    to="/files/space/$spaceId/folder/$folderId"
                    params={{ spaceId, folderId: folder.id }}
                    search={fromShares ? { from: "shares" } : {}}
                  >
                    {folder.name}
                  </Link>
                </span>
              ))}
            </nav>
            {currentSpace ? (
              <span className="role-pill">{roleLabel(currentSpace.role)}</span>
            ) : (
              <span className="role-pill">共享目录</span>
            )}
            <button
              className="button ghost compact location-edit"
              type="button"
              aria-label="编辑路径"
              onClick={() => setEditingLocation(true)}
            >
              编辑路径
            </button>
          </>
        )}
        {locationError ? (
          <span className="form-error" role="alert">
            {locationError}
          </span>
        ) : null}
      </div>

      {fromShares ? (
        <div className="workspace-notice share-origin-notice">
          <span>正在从“共享”页面浏览内容</span>
          <Link to="/shares" search={{ tab: "received" }}>
            返回共享
          </Link>
        </div>
      ) : null}


      <div className={`files-commandbar${selectedEntries.length > 0 ? " selection-mode" : ""}`}>
        {selectedEntries.length > 0 ? (
          <>
            <div className="commandbar-left selection-summary">
              <span aria-live="polite">已选择 {selectedEntries.length} 项</span>
            </div>
            <div className="commandbar-right batch-actions" role="region" aria-label="批量操作">
              {canEdit ? (
                <button
                  className="button secondary compact"
                  type="button"
                  onClick={() => setBatchMoveOpen(true)}
                >
                  批量移动
                </button>
              ) : null}
              {canEdit ? (
                <button
                  className="button secondary compact"
                  type="button"
                  onClick={() => {
                    batchDeleteMutation.reset();
                    setBatchDeleteOpen(true);
                  }}
                >
                  移入回收站
                </button>
              ) : null}
              <button
                className="button ghost compact"
                type="button"
                onClick={() => setSelectedIds(new Set())}
              >
                取消选择
              </button>
            </div>
          </>
        ) : (
          <>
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
          <FileViewToggle value={view} onChange={handleSelectView} />
        </div>
          </>
        )}
      </div>

      {entriesQuery.isPending || (folderId && pathQuery.isPending) ? (
        <div className="files-skeleton" aria-label="正在加载目录">
          {Array.from({ length: 5 }, (_, index) => (
            <div className="skeleton-row" key={index} />
          ))}
        </div>
      ) : entriesQuery.isError ? (
        <div className="empty-state">
          <h2>无法读取目录</h2>
          <p className="form-error">
            {entriesQuery.error?.message ?? "目录不存在或无权访问。"}
          </p>
          <button className="button secondary" type="button" onClick={() => entriesQuery.refetch()}>
            <RefreshCw size={16} />
            重试
          </button>
        </div>
      ) : visibleEntries.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <FolderIcon size={34} />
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
        (() => {
          const listHeader = (
            <div className="file-row file-row-head" role="row">
              <span className="file-select-cell">
                <input
                  type="checkbox"
                  aria-label="选择全部当前结果"
                  checked={allVisibleSelected}
                  onChange={toggleSelectAllVisible}
                />
              </span>
              <span>名称</span>
              <span>大小</span>
              <span>修改时间</span>
              <span className="actions-col">操作</span>
            </div>
          );
          const renderListRow = (entry: EntryWithMeta) => (
            <div
              className={`file-row${selectedIds.has(entry.id) ? " selected" : ""}`}
              role="row"
              aria-selected={selectedIds.has(entry.id)}
              tabIndex={0}
              key={entry.id}
              data-kind={entry.kind}
              data-entry-id={entry.id}
              onClick={(event) => handleEntryClick(event, entry)}
              onDoubleClick={(event) => handleEntryDoubleClick(event, entry)}
              onKeyDown={(event) => handleEntryKeyDown(event, entry)}
            >
              <span className="file-select-cell">
                <input
                  type="checkbox"
                  aria-label={`选择 ${entry.name}`}
                  checked={selectedIds.has(entry.id)}
                  onChange={() => toggleSelected(entry.id)}
                />
              </span>
              <div className="file-name-cell">
                {entry.kind === "folder" ? (
                  <FolderIcon size={21} />
                ) : (
                  <FileThumbnail
                    fileId={entry.id}
                    name={entry.name}
                    contentType={entry.contentType}
                  />
                )}
                <button
                  className="file-name folder-link file-name-button"
                  type="button"
                  title={entry.name}
                  onClick={(event) => {
                    event.stopPropagation();
                    selectEntry(entry.id, event.ctrlKey || event.metaKey);
                  }}
                  onDoubleClick={(event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    openEntry(entry);
                  }}
                >
                  {entry.name}
                </button>
                {entry.tags &&
                entry.tags.space.length + entry.tags.personal.length > 0 ? (
                  <span className="file-meta">
                    {[...entry.tags.space, ...entry.tags.personal]
                      .map((tag) => `#${tag.name}`)
                      .join(" ")}
                  </span>
                ) : null}
                {(entry.commentCount ?? 0) > 0 ? (
                  <span className="file-meta">{entry.commentCount} 条评论</span>
                ) : null}
              </div>
              <span className="file-meta">
                {entry.kind === "folder" ? "—" : formatBytes(entry.sizeBytes ?? 0)}
              </span>
              <span className="file-meta">{formatDate(entry.updatedAt)}</span>
              <div className="row-actions actions-col">
                <FavoriteToggle
                  favorite={Boolean(entry.favorite)}
                  pending={pendingFavoriteIds.has(entry.id)}
                  onToggle={() => favoriteMutation.mutate(entry)}
                  label={entry.name}
                  compact
                />
                {entry.kind === "file" && isPreviewableFile(entry.contentType, entry.name) ? (
                  <button
                    className="icon-button"
                    type="button"
                    aria-label={`预览 ${entry.name}`}
                    title="预览"
                    onClick={() => openPreview(entry)}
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
                <FileActionMenu
                  entry={entry}
                  canEdit={canEdit}
                  previewable={
                    entry.kind === "file" &&
                    isPreviewableFile(entry.contentType, entry.name)
                  }
                  downloading={downloadingId === entry.id}
                  onPreview={() => openPreview(entry)}
                  onDetails={() => setDetailsEntry(entry)}
                  onDownload={() => void handleDownload(entry)}
                  onRename={() => openRename(entry)}
                  onMove={() => openMove(entry)}
                  onCopy={() => openCopy(entry)}
                  onDelete={() => openDelete(entry)}
                />
              </div>
            </div>
          );

          if (visibleEntries.length > VIRTUAL_SCROLL_THRESHOLD) {
            return (
              <VirtualizedFileList
                entries={visibleEntries}
                header={listHeader}
                renderRow={renderListRow}
                onClearSelection={() => setSelectedIds(new Set())}
              />
            );
          }

          return (
            <div
              className="file-table"
              role="table"
              aria-label="目录内容"
              onClick={(event) => {
                if (event.target === event.currentTarget) setSelectedIds(new Set());
              }}
            >
              {listHeader}
              {visibleEntries.map(renderListRow)}
            </div>
          );
        })()
      ) : (
        (() => {
          const renderGridCard = (entry: EntryWithMeta) => (
            <article
              className={`file-card${selectedIds.has(entry.id) ? " selected" : ""}`}
              role="option"
              aria-selected={selectedIds.has(entry.id)}
              tabIndex={0}
              key={entry.id}
              data-kind={entry.kind}
              data-entry-id={entry.id}
              onClick={(event) => handleEntryClick(event, entry)}
              onDoubleClick={(event) => handleEntryDoubleClick(event, entry)}
              onKeyDown={(event) => handleEntryKeyDown(event, entry)}
            >
              <label className="file-card-select">
                <input
                  type="checkbox"
                  aria-label={`选择 ${entry.name}`}
                  checked={selectedIds.has(entry.id)}
                  onChange={() => toggleSelected(entry.id)}
                />
              </label>
              <div className="file-card-preview">
                {entry.kind === "folder" ? (
                  <FolderIcon size={76} className="file-card-folder-icon" />
                ) : (
                  <FileThumbnail
                    fileId={entry.id}
                    name={entry.name}
                    contentType={entry.contentType}
                    variant="md"
                  />
                )}
              </div>
              <div className="file-card-name">
                <button
                  className="folder-link file-name-button"
                  type="button"
                  title={entry.name}
                  onClick={(event) => {
                    event.stopPropagation();
                    selectEntry(entry.id, event.ctrlKey || event.metaKey);
                  }}
                  onDoubleClick={(event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    openEntry(entry);
                  }}
                >
                  {entry.name}
                </button>
              </div>
              <div className="file-card-meta">
                {entry.kind === "folder" ? "文件夹" : formatBytes(entry.sizeBytes ?? 0)}
              </div>
              <div className="file-card-actions">
                <FavoriteToggle
                  favorite={Boolean(entry.favorite)}
                  pending={pendingFavoriteIds.has(entry.id)}
                  onToggle={() => favoriteMutation.mutate(entry)}
                  label={entry.name}
                  compact
                />
                {entry.kind === "file" && isPreviewableFile(entry.contentType, entry.name) ? (
                  <button
                    className="icon-button"
                    type="button"
                    aria-label={`预览 ${entry.name}`}
                    onClick={() => openPreview(entry)}
                  >
                    <Eye size={16} />
                  </button>
                ) : null}
                {entry.kind === "file" ? (
                  <button
                    className="icon-button"
                    type="button"
                    aria-label={`下载 ${entry.name}`}
                    disabled={downloadingId === entry.id}
                    onClick={() => void handleDownload(entry)}
                  >
                    <Download size={16} />
                  </button>
                ) : null}
                <FileActionMenu
                  entry={entry}
                  canEdit={canEdit}
                  previewable={
                    entry.kind === "file" &&
                    isPreviewableFile(entry.contentType, entry.name)
                  }
                  downloading={downloadingId === entry.id}
                  onPreview={() => openPreview(entry)}
                  onDetails={() => setDetailsEntry(entry)}
                  onDownload={() => void handleDownload(entry)}
                  onRename={() => openRename(entry)}
                  onMove={() => openMove(entry)}
                  onCopy={() => openCopy(entry)}
                  onDelete={() => openDelete(entry)}
                />
              </div>
            </article>
          );

          if (visibleEntries.length > VIRTUAL_SCROLL_THRESHOLD) {
            return (
              <VirtualizedFileGrid
                entries={visibleEntries}
                renderCard={renderGridCard}
                onClearSelection={() => setSelectedIds(new Set())}
              />
            );
          }

          return (
            <div
              className="file-grid"
              role="listbox"
              aria-label="目录内容"
              onClick={(event) => {
                if (event.target === event.currentTarget) setSelectedIds(new Set());
              }}
            >
              {visibleEntries.map(renderGridCard)}
            </div>
          );
        })()
      )}

      {liveDetails ? (
        <FileDetailsDrawer
          entry={liveDetails}
          spaceName={displaySpaceName}
          path={path}
          canEdit={canEdit}
          canManageComments={
            currentSpace?.role === "admin" || currentSpace?.role === "owner"
          }
          favoritePending={pendingFavoriteIds.has(liveDetails.id)}
          downloading={downloadingId === liveDetails.id}
          onToggleFavorite={() => favoriteMutation.mutate(liveDetails)}
          onClose={() => setDetailsEntry(null)}
          onPreview={() => {
            const target = liveDetails;
            setDetailsEntry(null);
            openPreview(target);
          }}
          onDownload={() => void handleDownload(liveDetails)}
          onRename={() => openRename(liveDetails)}
          onMove={() => openMove(liveDetails)}
          onDelete={() => openDelete(liveDetails)}
          onShare={() => openShare(liveDetails)}
          onCopy={() => openCopy(liveDetails)}
          onUploadVersion={() => openUploadVersion(liveDetails)}
          onFileRequest={() => openFileRequest(liveDetails)}
        />
      ) : null}

      {renameTarget ? (
        <RenameDialog
          key={renameTarget.id}
          entry={renameTarget}
          onClose={() => setRenameTarget(null)}
          onDone={() => setRenameTarget(null)}
        />
      ) : null}

      {moveTarget ? (
        <MoveDialog
          key={moveTarget.id}
          entry={moveTarget}
          spaceId={spaceId}
          onClose={() => setMoveTarget(null)}
          onDone={() => setMoveTarget(null)}
        />
      ) : null}

      {batchMoveOpen && selectedEntries.length > 0 ? (
        <BatchMoveDialog
          entries={selectedEntries}
          spaceId={spaceId}
          onClose={() => setBatchMoveOpen(false)}
          onDone={() => setSelectedIds(new Set())}
        />
      ) : null}

      <ConfirmDialog
        open={batchDeleteOpen}
        title="移入回收站"
        description={`确定将选中的 ${selectedEntries.length} 个项目移入回收站吗？`}
        confirmLabel="移入回收站"
        tone="danger"
        pending={batchDeleteMutation.isPending}
        error={batchDeleteMutation.error?.message ?? null}
        onConfirm={() => batchDeleteMutation.mutate(selectedEntries)}
        onClose={() => setBatchDeleteOpen(false)}
      />

      {shareTarget ? (
        <ShareDialog
          key={shareTarget.id}
          entry={shareTarget}
          onClose={() => setShareTarget(null)}
        />
      ) : null}

      {copyTarget ? (
        <CopyDialog
          key={copyTarget.id}
          entry={copyTarget}
          spaceId={spaceId}
          onClose={() => setCopyTarget(null)}
          onDone={() => setCopyTarget(null)}
        />
      ) : null}

      {versionTarget ? (
        <UploadVersionDialog
          key={versionTarget.id}
          entry={versionTarget}
          spaceId={spaceId}
          onClose={() => setVersionTarget(null)}
          onDone={() => setVersionTarget(null)}
        />
      ) : null}

      {fileRequestTarget ? (
        <FileRequestDialog
          key={fileRequestTarget.id}
          entry={fileRequestTarget}
          spaceId={spaceId}
          onClose={() => setFileRequestTarget(null)}
        />
      ) : null}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="移入回收站"
        description={
          deleteTarget ? (
            <>
              <p>
                确定删除 <strong>{deleteTarget.name}</strong> 吗？
              </p>
              {deleteTarget.kind === "folder" ? (
                <p className="dialog-hint">文件夹及其中的全部内容会一起移入回收站。</p>
              ) : null}
              <p className="dialog-hint">
                项目会移入回收站并保留一段可恢复期；保留期间仍占用空间配额，可在回收站中恢复或永久删除。
              </p>
            </>
          ) : null
        }
        confirmLabel="移入回收站"
        tone="danger"
        pending={deleteMutation.isPending}
        error={deleteMutation.isError ? deleteMutation.error.message : null}
        onConfirm={() => {
          if (deleteTarget) deleteMutation.mutate(deleteTarget);
        }}
        onClose={() => {
          if (!deleteMutation.isPending) {
            setDeleteTarget(null);
          }
        }}
      />

      {previewId && previewIndex >= 0 ? (
        <PreviewDialog
          entries={previewableEntries}
          index={previewIndex}
          onIndexChange={(nextIndex) => {
            const next = previewableEntries[nextIndex];
            if (next) setPreviewId(next.id);
          }}
          onClose={() => setPreviewId(null)}
          onDownload={(entry) => void handleDownload(entry)}
        />
      ) : null}
    </section>
  );
}
