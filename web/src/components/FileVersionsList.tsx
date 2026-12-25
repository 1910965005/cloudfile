import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, History, RotateCcw, Trash2 } from "lucide-react";
import { useState } from "react";

import {
  deleteFileVersion,
  fetchFileVersions,
  restoreFileVersion,
  versionDownloadUrl,
  type VersionDto,
} from "../api/versions";
import { useToast } from "../app/ToastProvider";
import { formatBytes, formatDate } from "../format";
import { ConfirmDialog } from "./ConfirmDialog";

interface FileVersionsListProps {
  fileId: string;
  canEdit: boolean;
  onChanged?: () => void;
}

const sourceLabels: Record<string, string> = {
  upload: "上传",
  restore: "恢复",
  import: "导入",
};

export function FileVersionsList({ fileId, canEdit, onChanged }: FileVersionsListProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [restoreTarget, setRestoreTarget] = useState<VersionDto | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<VersionDto | null>(null);

  const versionsQuery = useQuery({
    queryKey: ["file-versions", fileId],
    queryFn: () => fetchFileVersions(fileId),
    retry: false,
  });

  async function invalidateAll() {
    await queryClient.invalidateQueries({ queryKey: ["file-versions", fileId] });
    await queryClient.invalidateQueries({ queryKey: ["entries"] });
    await queryClient.invalidateQueries({ queryKey: ["spaces"] });
    onChanged?.();
  }

  const restoreMutation = useMutation({
    mutationFn: (versionId: string) => restoreFileVersion(fileId, versionId),
    onSuccess: async (_data, _versionId) => {
      toast.notify("已恢复为新的当前版本", "success");
      setRestoreTarget(null);
      await invalidateAll();
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const deleteMutation = useMutation({
    mutationFn: (versionId: string) => deleteFileVersion(fileId, versionId),
    onSuccess: async () => {
      toast.notify("已删除历史版本", "success");
      setDeleteTarget(null);
      await invalidateAll();
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const versions = versionsQuery.data ?? [];
  const current = versions.find((version) => version.isCurrent);
  const historyBytes = versions
    .filter((version) => !version.isCurrent)
    .reduce((total, version) => total + version.sizeBytes, 0);

  return (
    <section className="version-section" aria-label="版本历史">
      <div className="version-heading">
        <div>
          <p className="card-label">Versions</p>
          <h3>
            <History size={16} />
            版本历史
            {current ? <span className="version-current-pill">当前 v{current.versionNo}</span> : null}
          </h3>
        </div>
        {versions.length > 1 ? (
          <span className="cell-muted">
            共 {versions.length} 个版本 · 历史占用 {formatBytes(historyBytes)}
          </span>
        ) : null}
      </div>

      {versionsQuery.isPending ? (
        <p className="settings-note">正在加载版本历史…</p>
      ) : versionsQuery.isError ? (
        <div className="version-error">
          <p className="form-error">{versionsQuery.error.message}</p>
          <button
            className="button secondary compact"
            type="button"
            onClick={() => versionsQuery.refetch()}
          >
            重试
          </button>
        </div>
      ) : versions.length === 0 ? (
        <p className="workspace-notice">暂无版本记录。</p>
      ) : (
        <ul className="version-list">
          {versions.map((version) => (
            <li
              key={version.id}
              className={`version-row${version.isCurrent ? " current" : ""}`}
            >
              <div className="version-row-main">
                <div className="version-row-title">
                  <strong>v{version.versionNo}</strong>
                  {version.isCurrent ? <span className="role-pill">当前</span> : null}
                  {version.isPinned ? <span className="role-pill">已固定</span> : null}
                  <span className="file-meta">{formatBytes(version.sizeBytes)}</span>
                </div>
                <div className="version-row-meta">
                  <span>{formatDate(version.createdAt)}</span>
                  <span>
                    {sourceLabels[version.source] ?? version.source}
                    {version.createdByName ? ` · ${version.createdByName}` : ""}
                  </span>
                  {version.restoredFromVersionId ? <span>由旧版本恢复生成</span> : null}
                </div>
              </div>
              <div className="version-row-actions">
                <a
                  className="button secondary compact"
                  href={versionDownloadUrl(fileId, version.id)}
                  download
                  aria-label={`下载版本 v${version.versionNo}`}
                >
                  <Download size={14} />
                  下载
                </a>
                {canEdit && !version.isCurrent ? (
                  <>
                    <button
                      className="button secondary compact"
                      type="button"
                      aria-label={`恢复版本 v${version.versionNo}`}
                      onClick={() => {
                        restoreMutation.reset();
                        setRestoreTarget(version);
                      }}
                    >
                      <RotateCcw size={14} />
                      恢复
                    </button>
                    <button
                      className="button danger compact"
                      type="button"
                      aria-label={`删除版本 v${version.versionNo}`}
                      disabled={version.isPinned}
                      title={version.isPinned ? "固定版本需先取消固定" : "删除此历史版本"}
                      onClick={() => {
                        deleteMutation.reset();
                        setDeleteTarget(version);
                      }}
                    >
                      <Trash2 size={14} />
                      删除
                    </button>
                  </>
                ) : null}
              </div>
            </li>
          ))}
        </ul>
      )}

      <ConfirmDialog
        open={Boolean(restoreTarget)}
        title="恢复历史版本"
        description={
          restoreTarget ? (
            <>
              <p>
                确定将 <strong>v{restoreTarget.versionNo}</strong>（{formatBytes(restoreTarget.sizeBytes)}）恢复为新的当前版本吗？
              </p>
              <p className="dialog-hint">
                恢复会生成一个新的版本号并保留现有全部历史版本；所有保留版本均计入空间配额。
              </p>
            </>
          ) : null
        }
        confirmLabel="确认恢复"
        pending={restoreMutation.isPending}
        error={restoreMutation.isError ? restoreMutation.error.message : null}
        onConfirm={() => {
          if (restoreTarget) restoreMutation.mutate(restoreTarget.id);
        }}
        onClose={() => {
          if (!restoreMutation.isPending) setRestoreTarget(null);
        }}
      />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="删除历史版本"
        description={
          deleteTarget ? (
            <>
              <p>
                确定删除历史版本 <strong>v{deleteTarget.versionNo}</strong> 吗？此操作不可恢复。
              </p>
              <p className="dialog-hint">
                删除后将释放该版本占用的空间配额，并在无其他引用时清理文件内容与预览。
              </p>
            </>
          ) : null
        }
        confirmLabel="确认删除"
        tone="danger"
        pending={deleteMutation.isPending}
        error={deleteMutation.isError ? deleteMutation.error.message : null}
        onConfirm={() => {
          if (deleteTarget) deleteMutation.mutate(deleteTarget.id);
        }}
        onClose={() => {
          if (!deleteMutation.isPending) setDeleteTarget(null);
        }}
      />
    </section>
  );
}
