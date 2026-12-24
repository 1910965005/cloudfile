import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useEffect, useMemo, useState } from "react";

import {
  createFolder,
  type EntryDto,
  fetchSpaces,
  listEntries,
  performDownload,
  requestDownload,
} from "../api/workspace";
import { connectSyncEvents } from "../api/sync";
import { formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";
import { FileThumbnail } from "./FileThumbnail";
import { PreviewDialog } from "./PreviewDialog";
import { UploadManager } from "./UploadManager";

interface Crumb {
  id: string;
  name: string;
}

const roleLabels: Record<string, string> = {
  owner: "所有者",
  admin: "管理员",
  editor: "编辑者",
  viewer: "查看者",
};

const editableRoles = new Set(["owner", "admin", "editor"]);

export function Workspace() {
  const queryClient = useQueryClient();
  const [selectedSpaceId, setSelectedSpaceId] = useState("");
  const [path, setPath] = useState<Crumb[]>([]);
  const [folderName, setFolderName] = useState("");
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [previewEntry, setPreviewEntry] = useState<EntryDto | null>(null);

  const spacesQuery = useQuery({
    queryKey: ["spaces"],
    queryFn: fetchSpaces,
  });

  useEffect(() => {
    const spaces = spacesQuery.data;
    if (!spaces || spaces.length === 0) {
      if (selectedSpaceId) {
        setSelectedSpaceId("");
        setPath([]);
      }
      return;
    }
    if (!spaces.some((space) => space.id === selectedSpaceId)) {
      setSelectedSpaceId(spaces[0].id);
      setPath([]);
    }
  }, [spacesQuery.data, selectedSpaceId]);

  const spaces = spacesQuery.data ?? [];
  const currentSpace =
    spaces.find((space) => space.id === selectedSpaceId) ?? spaces[0] ?? null;
  const activeSpaceId = currentSpace?.id ?? "";
  const folderId = path.length > 0 ? path[path.length - 1].id : null;
  const canEdit = currentSpace ? editableRoles.has(currentSpace.role) : false;

  useEffect(() => {
    return connectSyncEvents({
      onChange: (notice) => {
        if (notice.spaceId) {
          void queryClient.invalidateQueries({
            queryKey: ["entries", notice.spaceId],
          });
        } else {
          void queryClient.invalidateQueries({ queryKey: ["entries"] });
        }
      },
      onAccessChanged: () => {
        void queryClient.invalidateQueries({ queryKey: ["spaces"] });
        void queryClient.invalidateQueries({ queryKey: ["entries"] });
      },
      onResync: () => {
        void queryClient.invalidateQueries({ queryKey: ["spaces"] });
        void queryClient.invalidateQueries({ queryKey: ["entries"] });
      },
    });
  }, [queryClient]);

  const entriesQuery = useQuery({
    queryKey: ["entries", activeSpaceId, folderId],
    queryFn: () => listEntries(activeSpaceId, folderId),
    enabled: Boolean(currentSpace),
  });

  const createFolderMutation = useMutation({
    mutationFn: (name: string) => createFolder(activeSpaceId, folderId, name),
    onSuccess: async () => {
      setFolderName("");
      await queryClient.invalidateQueries({
        queryKey: ["entries", activeSpaceId, folderId],
      });
    },
  });

  const sortedEntries = useMemo(() => {
    const entries = entriesQuery.data ?? [];
    return [...entries].sort((left, right) => {
      const leftFolder = left.kind === "folder" ? 0 : 1;
      const rightFolder = right.kind === "folder" ? 0 : 1;
      if (leftFolder !== rightFolder) {
        return leftFolder - rightFolder;
      }
      return left.name.localeCompare(right.name, "zh-CN");
    });
  }, [entriesQuery.data]);

  function handleCreateFolder(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = folderName.trim();
    if (!name || createFolderMutation.isPending) {
      return;
    }
    createFolderMutation.mutate(name);
  }

  async function handleDownload(entry: EntryDto) {
    setDownloadError(null);
    setDownloadingId(entry.id);
    try {
      const ticket = await requestDownload(entry.id, "direct", true);
      await performDownload(ticket);
    } catch (error) {
      setDownloadError(error instanceof Error ? error.message : "下载失败");
    } finally {
      setDownloadingId(null);
    }
  }

  return (
    <section className="workspace-panel" id="files" aria-labelledby="workspace-title">
      <div className="workspace-header">
        <div>
          <p className="eyebrow">Workspace</p>
          <h2 id="workspace-title">空间文件与上传</h2>
          <p className="workspace-lede">
            浏览目录、切换空间并使用统一上传管理器发送文件。分片、并发、重试与续传由客户端统一处理。
          </p>
        </div>
        <label className="space-field">
          <span>当前空间</span>
          <select
            aria-label="选择空间"
            value={activeSpaceId}
            onChange={(event) => {
              setSelectedSpaceId(event.target.value);
              setPath([]);
              setDownloadError(null);
            }}
            disabled={
              spacesQuery.isPending || (spacesQuery.data?.length ?? 0) === 0
            }
          >
            {(spacesQuery.data ?? []).map((space) => (
              <option key={space.id} value={space.id}>
                {space.kind === "personal" ? "个人" : "团队"} · {space.name}（
                {roleLabels[space.role] ?? space.role}）
              </option>
            ))}
          </select>
        </label>
      </div>

      {spacesQuery.isPending ? (
        <p className="workspace-notice">正在加载空间…</p>
      ) : spacesQuery.isError ? (
        <p className="form-error" role="alert">
          无法读取空间列表：{spacesQuery.error.message}
        </p>
      ) : !currentSpace ? (
        <p className="workspace-notice">当前账户还没有可用空间。</p>
      ) : (
        <div className="workspace-grid">
          <div className="browser-card">
            <div className="browser-toolbar">
              <nav className="breadcrumbs" aria-label="目录路径">
                <button
                  type="button"
                  className="crumb"
                  onClick={() => setPath([])}
                >
                  根目录
                </button>
                {path.map((crumb, index) => (
                  <span className="crumb-wrap" key={crumb.id}>
                    <span aria-hidden="true">/</span>
                    <button
                      type="button"
                      className="crumb"
                      onClick={() => setPath(path.slice(0, index + 1))}
                    >
                      {crumb.name}
                    </button>
                  </span>
                ))}
              </nav>
              <span className="role-pill">
                {roleLabels[currentSpace.role] ?? currentSpace.role}
              </span>
            </div>

            {canEdit ? (
              <form className="folder-form" onSubmit={handleCreateFolder}>
                <input
                  aria-label="新建文件夹名称"
                  placeholder="新建文件夹名称"
                  value={folderName}
                  maxLength={255}
                  onChange={(event) => setFolderName(event.target.value)}
                />
                <button
                  className="button secondary small"
                  type="submit"
                  disabled={
                    createFolderMutation.isPending || !folderName.trim()
                  }
                >
                  {createFolderMutation.isPending ? "创建中…" : "新建文件夹"}
                </button>
              </form>
            ) : null}
            {createFolderMutation.isError ? (
              <p className="form-error" role="alert">
                {createFolderMutation.error.message}
              </p>
            ) : null}
            {downloadError ? (
              <p className="form-error" role="alert">
                {downloadError}
              </p>
            ) : null}

            {entriesQuery.isPending ? (
              <p className="workspace-notice">正在加载目录…</p>
            ) : entriesQuery.isError ? (
              <p className="form-error" role="alert">
                无法读取目录：{entriesQuery.error.message}
              </p>
            ) : sortedEntries.length === 0 ? (
              <p className="workspace-empty">
                此目录为空。右侧选择文件即可开始上传。
              </p>
            ) : (
              <ul className="entry-list" aria-label="目录内容">
                {sortedEntries.map((entry) => (
                  <li className="entry-row" key={entry.id} data-kind={entry.kind}>
                    {entry.kind === "folder" ? (
                      <span className="entry-icon folder" aria-hidden="true">
                        DIR
                      </span>
                    ) : (
                      <FileThumbnail
                        fileId={entry.id}
                        name={entry.name}
                        contentType={entry.contentType}
                      />
                    )}
                    <div className="entry-main">
                      {entry.kind === "folder" ? (
                        <button
                          type="button"
                          className="entry-name folder-link"
                          onClick={() =>
                            setPath((previous) => [
                              ...previous,
                              { id: entry.id, name: entry.name },
                            ])
                          }
                        >
                          {entry.name}
                        </button>
                      ) : (
                        <span className="entry-name">{entry.name}</span>
                      )}
                      <span className="entry-meta">
                        {entry.kind === "folder"
                          ? "文件夹"
                          : formatBytes(entry.sizeBytes ?? 0)}
                        {" · "}
                        {formatDate(entry.updatedAt)}
                      </span>
                    </div>
                    {entry.kind === "folder" ? (
                      <span className="entry-chevron" aria-hidden="true">
                        →
                      </span>
                    ) : (
                      <div className="entry-actions">
                        {isPreviewableImage(entry.contentType, entry.name) ? (
                          <button
                            type="button"
                            className="button secondary small"
                            onClick={() => setPreviewEntry(entry)}
                          >
                            预览
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="button secondary small"
                          onClick={() => void handleDownload(entry)}
                          disabled={downloadingId === entry.id}
                        >
                          {downloadingId === entry.id ? "下载中…" : "下载"}
                        </button>
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </div>

          <UploadManager
            spaceId={currentSpace.id}
            parentId={folderId}
            canEdit={canEdit}
          />
        </div>
      )}
      {previewEntry ? (
        <PreviewDialog entry={previewEntry} onClose={() => setPreviewEntry(null)} />
      ) : null}
    </section>
  );
}
