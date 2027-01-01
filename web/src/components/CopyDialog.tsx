import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import {ChevronRight, Copy, X} from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";

import {
  cancelCopyJob,
  copyFile,
  copyFolder,
  type EntryDto,
  fetchCopyJob,
  fetchFolderPath,
  listEntries,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { FolderIcon } from "./FolderIcon";
import { formatBytes } from "../format";

interface CopyDialogProps {
  entry: EntryDto;
  spaceId: string;
  onClose: () => void;
  onDone: () => void;
}

export function CopyDialog({ entry, spaceId, onClose, onDone }: CopyDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [browsingFolderId, setBrowsingFolderId] = useState<string | null>(null);
  const [name, setName] = useState(entry.name);
  const [jobId, setJobId] = useState<string | null>(null);
  const isFolder = entry.kind === "folder";

  const entriesQuery = useQuery({
    queryKey: ["entries", spaceId, browsingFolderId],
    queryFn: () => listEntries(spaceId, browsingFolderId),
    enabled: jobId === null,
  });
  const pathQuery = useQuery({
    queryKey: ["folder-path", browsingFolderId],
    queryFn: () =>
      browsingFolderId ? fetchFolderPath(browsingFolderId) : Promise.resolve([]),
    enabled: browsingFolderId !== null && jobId === null,
  });
  const jobQuery = useQuery({
    queryKey: ["copy-job", jobId],
    queryFn: () => fetchCopyJob(jobId!),
    enabled: jobId !== null,
    refetchInterval: (query) => {
      const status = query.state.data?.status;
      return status && ["succeeded", "failed", "cancelled"].includes(status)
        ? false
        : 1000;
    },
  });

  const mutation = useMutation({
    mutationFn: async () => {
      if (isFolder) {
        return copyFolder(entry.id, {
          targetParentId: browsingFolderId,
          name,
          conflictPolicy: "fail",
        });
      }
      await copyFile(entry.id, browsingFolderId, name);
      return null;
    },
    onSuccess: async (job) => {
      if (job) {
        setJobId(job.id);
        toast.notify("已开始复制文件夹", "success");
        return;
      }
      toast.notify("已复制", "success");
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
      onDone();
      onClose();
    },
  });

  const cancelMutation = useMutation({
    mutationFn: (id: string) => cancelCopyJob(id),
    onSuccess: () => {
      toast.notify("已请求取消复制", "info");
      void jobQuery.refetch();
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  useEffect(() => {
    const job = jobQuery.data;
    if (!job) return;
    if (job.status === "succeeded") {
      toast.notify(`文件夹“${job.targetName}”复制完成`, "success");
      void queryClient.invalidateQueries({ queryKey: ["entries"] });
      void queryClient.invalidateQueries({ queryKey: ["spaces"] });
      void queryClient.invalidateQueries({ queryKey: ["folder-path"] });
      onDone();
      onClose();
    } else if (job.status === "failed") {
      toast.notify(job.error ?? "文件夹复制失败", "error");
    } else if (job.status === "cancelled") {
      toast.notify("文件夹复制已取消", "info");
      void queryClient.invalidateQueries({ queryKey: ["spaces"] });
    }
  }, [jobQuery.data, onClose, onDone, queryClient, toast]);

  const folders = (entriesQuery.data ?? []).filter((item) => item.kind === "folder");
  const path = pathQuery.data ?? [];
  const job = jobQuery.data;
  const jobActive =
    job !== null &&
    job !== undefined &&
    ["pending", "running", "cleaning"].includes(job.status);
  const progressPercent =
    job && job.totalFiles > 0
      ? Math.min(100, Math.round((job.copiedFiles / job.totalFiles) * 100))
      : job?.status === "succeeded"
        ? 100
        : 0;

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!name.trim() || mutation.isPending || jobActive) return;
    mutation.mutate();
  }

  return (
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next && !mutation.isPending && !jobActive) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>复制“{entry.name}”</Dialog.Title>
            <Dialog.Close asChild>
              <button
                className="icon-button"
                type="button"
                aria-label="关闭"
                disabled={mutation.isPending || jobActive}
              >
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <p className="dialog-description">
            {isFolder
              ? "文件夹复制在后台异步执行，进度可在此查看；完成前目标不会显示半成品，失败或取消会清理已复制的数据并释放配额。"
              : "复制会在目标目录创建一个新文件并复制内容，同时计入目标空间配额。"}
          </p>

          {jobId ? (
            <div className="copy-job-panel" aria-label="复制任务进度">
              {jobQuery.isPending ? (
                <p className="workspace-notice">正在读取复制任务…</p>
              ) : jobQuery.isError ? (
                <p className="form-error">{jobQuery.error.message}</p>
              ) : job ? (
                <>
                  <div className="copy-job-head">
                    <strong>{job.targetName}</strong>
                    <span className={`role-pill copy-status-${job.status}`}>{job.status}</span>
                  </div>
                  <div
                    className="progress-track"
                    role="progressbar"
                    aria-label="文件夹复制进度"
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={progressPercent}
                  >
                    <span style={{ width: `${progressPercent}%` }} />
                  </div>
                  <p className="cell-muted">
                    已复制 {job.copiedFiles}/{job.totalFiles} 个文件 ·{" "}
                    {formatBytes(job.copiedBytes)} / {formatBytes(job.totalBytes)}
                  </p>
                  {job.error ? <p className="form-error">{job.error}</p> : null}
                  {job.status === "failed" || job.status === "cancelled" ? (
                    <div className="dialog-actions">
                      <button className="button secondary" type="button" onClick={onClose}>
                        关闭
                      </button>
                    </div>
                  ) : (
                    <div className="dialog-actions">
                      <button
                        className="button danger"
                        type="button"
                        disabled={cancelMutation.isPending || !jobActive}
                        onClick={() => cancelMutation.mutate(job.id)}
                      >
                        {cancelMutation.isPending ? "取消中…" : "取消复制"}
                      </button>
                    </div>
                  )}
                </>
              ) : null}
            </div>
          ) : (
            <>
              <nav className="breadcrumbs move-breadcrumbs" aria-label="复制目标位置">
                <button className="crumb" type="button" onClick={() => setBrowsingFolderId(null)}>
                  空间根目录
                </button>
                {path.map((folder) => (
                  <span className="crumb-wrap" key={folder.id}>
                    <ChevronRight size={14} aria-hidden="true" />
                    <button className="crumb" type="button" onClick={() => setBrowsingFolderId(folder.id)}>
                      {folder.name}
                    </button>
                  </span>
                ))}
              </nav>

              <div className="move-list" aria-label="复制目标文件夹列表">
                {entriesQuery.isPending || (browsingFolderId && pathQuery.isPending) ? (
                  <p className="workspace-notice">正在加载文件夹…</p>
                ) : entriesQuery.isError ? (
                  <p className="form-error">{entriesQuery.error.message}</p>
                ) : folders.length === 0 ? (
                  <p className="workspace-notice">此目录下没有子文件夹。</p>
                ) : (
                  folders.map((folder) => (
                    <button
                      key={folder.id}
                      className="move-folder-row"
                      type="button"
                      onClick={() => setBrowsingFolderId(folder.id)}
                    >
                      <FolderIcon size={18} />
                      <span>{folder.name}</span>
                    </button>
                  ))
                )}
              </div>

              <form className="dialog-form" onSubmit={handleSubmit}>
                <label>
                  <span>{isFolder ? "新文件夹名称" : "新文件名称"}</span>
                  <input
                    aria-label={isFolder ? "新文件夹名称" : "新文件名称"}
                    value={name}
                    maxLength={255}
                    onChange={(event) => setName(event.target.value)}
                    autoFocus
                  />
                </label>
                {mutation.isError ? (
                  <p className="form-error" role="alert">
                    {mutation.error.message}
                  </p>
                ) : null}
                <div className="dialog-actions">
                  <Dialog.Close asChild>
                    <button className="button secondary" type="button" disabled={mutation.isPending}>
                      取消
                    </button>
                  </Dialog.Close>
                  <button
                    className="button primary"
                    type="submit"
                    disabled={mutation.isPending || !name.trim()}
                  >
                    <Copy size={16} />
                    {mutation.isPending ? "提交中…" : isFolder ? "开始复制" : "复制到此目录"}
                  </button>
                </div>
              </form>
            </>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
