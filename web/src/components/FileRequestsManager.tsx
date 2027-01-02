import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  ChevronRight,
  FileUp,
  FolderOpen,
  Plus,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";

import {
  listFileRequests,
  revokeFileRequest,
  type FileRequestDto,
} from "../api/extras";
import {
  fetchFolderPath,
  fetchSpaces,
  listEntries,
  type EntryDto,
  type SpaceDto,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import {
  formatAllowedContentTypes,
  getFileRequestStatus,
} from "../file-request-utils";
import { formatBytes, formatDate } from "../format";
import { ConfirmDialog } from "./ConfirmDialog";
import { FileRequestDialog } from "./FileRequestDialog";
import { FolderIcon } from "./FolderIcon";

type RequestStatusFilter = "all" | "active" | "inactive";

const statusLabels: Record<"active" | "expired" | "revoked", string> = {
  active: "生效中",
  expired: "已过期",
  revoked: "已撤销",
};

function progressPercent(uploaded: number, max: number): number {
  if (max <= 0) return 0;
  return Math.min(100, Math.round((uploaded / max) * 100));
}

export function FileRequestsManager() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [selectedSpaceId, setSelectedSpaceId] = useState("");
  const [statusFilter, setStatusFilter] = useState<RequestStatusFilter>("all");
  const [revokeTarget, setRevokeTarget] = useState<FileRequestDto | null>(null);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [browsingFolderId, setBrowsingFolderId] = useState<string | null>(null);
  const [pickedFolder, setPickedFolder] = useState<EntryDto | null>(null);
  const [createTargetFolder, setCreateTargetFolder] = useState<EntryDto | null>(null);

  const spacesQuery = useQuery({
    queryKey: ["spaces"],
    queryFn: fetchSpaces,
    retry: false,
  });

  const spaces = spacesQuery.data ?? [];
  const selectedSpace =
    spaces.find((space: SpaceDto) => space.id === selectedSpaceId) ?? null;

  useEffect(() => {
    if (
      spaces.length > 0 &&
      !spaces.some((space: SpaceDto) => space.id === selectedSpaceId)
    ) {
      setSelectedSpaceId(spaces[0]!.id);
    }
  }, [selectedSpaceId, spaces]);

  const requestsQuery = useQuery({
    queryKey: ["file-requests", selectedSpaceId],
    queryFn: () => listFileRequests(selectedSpaceId),
    enabled: Boolean(selectedSpaceId),
    retry: false,
  });

  const folderEntriesQuery = useQuery({
    queryKey: ["entries", selectedSpaceId, browsingFolderId],
    queryFn: () => listEntries(selectedSpaceId, browsingFolderId),
    enabled: folderPickerOpen && Boolean(selectedSpaceId),
    retry: false,
  });

  const folderPathQuery = useQuery({
    queryKey: ["folder-path", browsingFolderId],
    queryFn: () =>
      browsingFolderId ? fetchFolderPath(browsingFolderId) : Promise.resolve([]),
    enabled: folderPickerOpen && browsingFolderId !== null,
    retry: false,
  });

  const revokeMutation = useMutation({
    mutationFn: (requestId: string) => revokeFileRequest(requestId),
    onSuccess: async () => {
      setRevokeTarget(null);
      toast.notify("文件请求已撤销", "success");
      await queryClient.invalidateQueries({
        queryKey: ["file-requests", selectedSpaceId],
      });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const allRequests = requestsQuery.data ?? [];
  const filteredRequests = allRequests.filter((request) => {
    if (statusFilter === "all") return true;
    const status = getFileRequestStatus(request);
    return statusFilter === "active" ? status === "active" : status !== "active";
  });

  const folders = (folderEntriesQuery.data ?? []).filter(
    (entry) => entry.kind === "folder",
  );
  const canCreate = Boolean(selectedSpace && selectedSpace.role !== "viewer");

  function openFolderPicker() {
    setBrowsingFolderId(null);
    setPickedFolder(null);
    setFolderPickerOpen(true);
  }

  return (
    <article className="settings-card">
      <div className="settings-card-head">
        <div className="settings-icon">
          <FileUp size={20} />
        </div>
        <div>
          <h2>文件请求</h2>
          <p>
            管理空间内的公开文件收集链接；外部人员可通过 /r/… 向指定目录上传文件，无法浏览目录内容
          </p>
        </div>
      </div>

      <div className="file-requests-toolbar">
        <label className="shares-space-select">
          <span>空间</span>
          <select
            aria-label="选择文件请求空间"
            value={selectedSpaceId}
            disabled={spacesQuery.isPending || spaces.length === 0}
            onChange={(event) => {
              setSelectedSpaceId(event.target.value);
              setBrowsingFolderId(null);
              setPickedFolder(null);
            }}
          >
            {spaces.map((space: SpaceDto) => (
              <option key={space.id} value={space.id}>
                {space.name}（{space.kind === "team" ? "团队空间" : "个人空间"}）
              </option>
            ))}
          </select>
        </label>

        <div className="file-requests-filter" role="group" aria-label="筛选文件请求状态">
          {(
            [
              { id: "all", label: "全部" },
              { id: "active", label: "生效中" },
              { id: "inactive", label: "已失效" },
            ] as const
          ).map((option) => (
            <button
              key={option.id}
              type="button"
              className={`button compact${statusFilter === option.id ? " primary" : " secondary"}`}
              aria-pressed={statusFilter === option.id}
              onClick={() => setStatusFilter(option.id)}
            >
              {option.label}
            </button>
          ))}
        </div>

        <button
          className="button primary compact"
          type="button"
          disabled={!canCreate}
          onClick={openFolderPicker}
        >
          <Plus size={14} />
          新建文件请求
        </button>
      </div>

      {spacesQuery.isPending ? (
        <p className="settings-note">正在加载空间…</p>
      ) : spacesQuery.isError ? (
        <div className="empty-state compact-empty" role="alert">
          <p className="form-error">{spacesQuery.error.message}</p>
          <button
            className="button secondary compact"
            type="button"
            onClick={() => void spacesQuery.refetch()}
          >
            <RefreshCw size={14} />
            重试
          </button>
        </div>
      ) : spaces.length === 0 ? (
        <p className="workspace-notice">暂无可用空间。</p>
      ) : requestsQuery.isPending ? (
        <p className="settings-note">正在加载文件请求…</p>
      ) : requestsQuery.isError ? (
        <div className="empty-state compact-empty" role="alert">
          <p className="form-error">{requestsQuery.error.message}</p>
          <button
            className="button secondary compact"
            type="button"
            onClick={() => void requestsQuery.refetch()}
          >
            <RefreshCw size={14} />
            重试
          </button>
        </div>
      ) : filteredRequests.length === 0 ? (
        <p className="workspace-notice">
          {allRequests.length === 0
            ? "当前空间尚未创建文件请求。"
            : "当前筛选条件下没有文件请求。"}
        </p>
      ) : (
        <div className="simple-table-wrap">
          <table className="simple-table file-requests-table">
            <thead>
              <tr>
                <th>标题</th>
                <th>状态</th>
                <th>收集进度</th>
                <th>允许类型</th>
                <th>有效期</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {filteredRequests.map((request) => {
                const status = getFileRequestStatus(request);
                const bytesPct = progressPercent(
                  request.uploadedBytes,
                  request.maxTotalBytes,
                );
                const mimeSummary = formatAllowedContentTypes(
                  request.allowedContentTypes,
                );
                return (
                  <tr key={request.id}>
                    <td>
                      <div className="cell-stack">
                        <strong>{request.title}</strong>
                        {request.description ? (
                          <span className="cell-muted">{request.description}</span>
                        ) : null}
                        <code className="cell-muted">{request.tokenPrefix}…</code>
                      </div>
                    </td>
                    <td>
                      <span className={`status-pill status-${status}`}>
                        {statusLabels[status]}
                      </span>
                    </td>
                    <td>
                      <div className="cell-stack file-request-progress-cell">
                        <span>
                          {request.uploadedFiles}/{request.maxFiles} 个文件
                        </span>
                        <span className="cell-muted">
                          {formatBytes(request.uploadedBytes)} /{" "}
                          {formatBytes(request.maxTotalBytes)}
                        </span>
                        <div
                          className="file-request-progress-bar"
                          aria-hidden="true"
                        >
                          <div
                            className="file-request-progress-fill"
                            style={{ width: `${bytesPct}%` }}
                          />
                        </div>
                      </div>
                    </td>
                    <td>
                      <span
                        title={
                          request.allowedContentTypes?.length
                            ? request.allowedContentTypes.join(", ")
                            : "不限制"
                        }
                      >
                        {mimeSummary}
                      </span>
                    </td>
                    <td>
                      <div className="cell-stack">
                        <span>
                          {request.expiresAt
                            ? formatDate(request.expiresAt)
                            : "长期有效"}
                        </span>
                        <span className="cell-muted">
                          创建于 {formatDate(request.createdAt)}
                        </span>
                      </div>
                    </td>
                    <td>
                      <div className="row-actions">
                        {request.folderId ? (
                          <Link
                            className="button ghost compact"
                            to="/files/space/$spaceId/folder/$folderId"
                            params={{
                              spaceId: request.spaceId,
                              folderId: request.folderId,
                            }}
                            search={{ from: "shares" }}
                          >
                            <FolderOpen size={14} />
                            目标目录
                          </Link>
                        ) : (
                          <span className="cell-muted">目录已删除</span>
                        )}
                        {!request.revokedAt ? (
                          <button
                            className="text-button danger-text"
                            type="button"
                            aria-label={`撤销文件请求 ${request.title}`}
                            onClick={() => {
                              revokeMutation.reset();
                              setRevokeTarget(request);
                            }}
                          >
                            <Trash2 size={14} />
                            撤销
                          </button>
                        ) : null}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <Dialog.Root
        open={folderPickerOpen}
        onOpenChange={(next) => {
          if (!next) setFolderPickerOpen(false);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>选择接收文件的目标目录</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <p className="dialog-description">
              选择一个现有文件夹作为外部提交文件的存放位置；选中后即可配置标题、配额、有效期与 MIME 白名单。
            </p>

            <nav className="breadcrumbs move-breadcrumbs" aria-label="目标目录路径">
              <button
                className="crumb"
                type="button"
                onClick={() => {
                  setBrowsingFolderId(null);
                  setPickedFolder(null);
                }}
              >
                空间根目录
              </button>
              {(folderPathQuery.data ?? []).map((folder) => (
                <span className="crumb-wrap" key={folder.id}>
                  <ChevronRight size={14} aria-hidden="true" />
                  <button
                    className="crumb"
                    type="button"
                    onClick={() => {
                      setBrowsingFolderId(folder.id);
                      setPickedFolder({
                        id: folder.id,
                        kind: "folder",
                        spaceId: folder.spaceId,
                        parentId: folder.parentId,
                        name: folder.name,
                        sizeBytes: null,
                        contentType: null,
                        createdBy: folder.createdBy,
                        createdAt: folder.createdAt,
                        updatedAt: folder.updatedAt,
                      });
                    }}
                  >
                    {folder.name}
                  </button>
                </span>
              ))}
            </nav>

            <div className="move-list" aria-label="可选目标文件夹">
              {folderEntriesQuery.isPending ||
              (browsingFolderId !== null && folderPathQuery.isPending) ? (
                <p className="workspace-notice">正在加载文件夹…</p>
              ) : folderEntriesQuery.isError ? (
                <p className="form-error">{folderEntriesQuery.error.message}</p>
              ) : folders.length === 0 ? (
                browsingFolderId === null ? (
                  <div className="workspace-notice">
                    <p>该空间暂无文件夹，请先前往文件页新建文件夹后再创建文件请求。</p>
                    {selectedSpaceId ? (
                      <Link
                        className="button secondary compact"
                        to="/files/space/$spaceId"
                        params={{ spaceId: selectedSpaceId }}
                        onClick={() => setFolderPickerOpen(false)}
                      >
                        前往文件页
                      </Link>
                    ) : null}
                  </div>
                ) : (
                  <p className="workspace-notice">
                    此目录下没有子文件夹，可直接使用当前目录作为接收目标。
                  </p>
                )
              ) : (
                folders.map((folder) => {
                  const selected = pickedFolder?.id === folder.id;
                  return (
                    <div
                      key={folder.id}
                      className={`folder-picker-row${selected ? " selected" : ""}`}
                    >
                      <button
                        className="move-folder-row folder-picker-select"
                        type="button"
                        aria-pressed={selected}
                        onClick={() => setPickedFolder(folder)}
                      >
                        <FolderIcon size={18} />
                        <span>{folder.name}</span>
                      </button>
                      <button
                        className="button ghost compact"
                        type="button"
                        aria-label={`进入 ${folder.name}`}
                        onClick={() => {
                          setBrowsingFolderId(folder.id);
                          setPickedFolder(folder);
                        }}
                      >
                        进入
                      </button>
                    </div>
                  );
                })
              )}
            </div>

            {pickedFolder ? (
              <p className="dialog-hint">
                已选择目标目录：<strong>{pickedFolder.name}</strong>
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
                type="button"
                disabled={!pickedFolder}
                onClick={() => {
                  if (!pickedFolder) return;
                  setCreateTargetFolder(pickedFolder);
                  setFolderPickerOpen(false);
                }}
              >
                下一步：配置请求
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {createTargetFolder && selectedSpaceId ? (
        <FileRequestDialog
          entry={createTargetFolder}
          spaceId={selectedSpaceId}
          onClose={() => setCreateTargetFolder(null)}
        />
      ) : null}

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        title="撤销文件请求"
        description={
          revokeTarget ? (
            <p>
              确定撤销 <strong>{revokeTarget.title}</strong> 吗？公开上传链接{" "}
              <code>{revokeTarget.tokenPrefix}…</code> 将立即失效。
            </p>
          ) : null
        }
        confirmLabel="确认撤销"
        tone="danger"
        pending={revokeMutation.isPending}
        error={revokeMutation.isError ? revokeMutation.error.message : null}
        onConfirm={() => {
          if (revokeTarget) revokeMutation.mutate(revokeTarget.id);
        }}
        onClose={() => {
          if (!revokeMutation.isPending) setRevokeTarget(null);
        }}
      />
    </article>
  );
}
