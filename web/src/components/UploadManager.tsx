import { useQueryClient } from "@tanstack/react-query";
import { type ChangeEvent, type DragEvent, useCallback, useEffect, useRef, useState } from "react";

import { X } from "lucide-react";

import { useToast } from "../app/ToastProvider";
import { formatBytes } from "../format";
import {
  collectFileSources,
  prepareUploadDataTransfer,
  prepareUploadSources,
} from "../features/uploads/directory-upload";
import type { UploadQueueItem } from "../features/uploads/types";
import {
  readUploadPreferences,
  UPLOAD_PREFERENCES_EVENT,
} from "../features/uploads/preferences";
import {
  clearAllResumableSessions,
  listResumableSessions,
  type StoredUploadSessionRecord,
  UploadAbortError,
  type UploadMode,
  type UploadProgress,
  type UploadResult,
  uploadFile,
} from "@cloudfile/upload-core";

type TaskStatus =
  | "queued"
  | "preparing"
  | "uploading"
  | "verifying"
  | "completed"
  | "failed"
  | "canceled";

interface UploadTask {
  id: string;
  file: File;
  spaceId: string;
  parentId: string | null;
  relativePath?: string;
  preferredMode: UploadMode | null;
  allowFallback: boolean;
  status: TaskStatus;
  progress: UploadProgress | null;
  error: string | null;
  result: UploadResult | null;
}

interface UploadManagerProps {
  spaceId: string | null;
  parentId: string | null;
  canEdit: boolean;
  open: boolean;
  onClose: () => void;
  registerEnqueue?: (handler: ((items: UploadQueueItem[]) => void) | null) => void;
}

const statusLabels: Record<TaskStatus, string> = {
  queued: "等待中",
  preparing: "准备中",
  uploading: "上传中",
  verifying: "校验中",
  completed: "已完成",
  failed: "失败",
  canceled: "已取消",
};

const modeLabels: Record<string, string> = {
  proxy: "服务端中转",
  direct: "客户端直传",
};

const strategyLabels: Record<string, string> = {
  single: "单次",
  multipart: "分片",
};

function activeStatus(status: TaskStatus): boolean {
  return (
    status === "preparing" ||
    status === "uploading" ||
    status === "verifying"
  );
}

function makeTaskId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID();
  }
  return `upload-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function statusFromPhase(phase: UploadProgress["phase"]): TaskStatus {
  switch (phase) {
    case "preparing":
      return "preparing";
    case "verifying":
      return "verifying";
    case "completed":
      return "completed";
    default:
      return "uploading";
  }
}

export function UploadManager({
  spaceId,
  parentId,
  canEdit,
  open,
  onClose,
  registerEnqueue,
}: UploadManagerProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [tasks, setTasks] = useState<UploadTask[]>([]);
  const [mode, setMode] = useState<"auto" | UploadMode>(() => readUploadPreferences().mode);
  const [concurrency, setConcurrency] = useState(() => readUploadPreferences().concurrency);
  const [dragging, setDragging] = useState(false);
  const [preparing, setPreparing] = useState(false);
  const [preparationError, setPreparationError] = useState<string | null>(null);
  const [resumableSessions, setResumableSessions] = useState<StoredUploadSessionRecord[]>([]);
  const folderInputRef = useRef<HTMLInputElement>(null);
  const drawerRef = useRef<HTMLElement>(null);
  const controllers = useRef(new Map<string, AbortController>());

  const updateTask = useCallback(
    (id: string, updater: (task: UploadTask) => UploadTask) => {
      setTasks((previous) =>
        previous.map((task) => (task.id === id ? updater(task) : task)),
      );
    },
    [],
  );

  const startTask = useCallback(
    async (task: UploadTask) => {
      const controller = new AbortController();
      controllers.current.set(task.id, controller);
      updateTask(task.id, (current) => ({
        ...current,
        status: "preparing",
        error: null,
        progress: null,
      }));
      try {
        const result = await uploadFile({
          spaceId: task.spaceId,
          parentId: task.parentId,
          file: task.file,
          preferredMode: task.preferredMode,
          allowFallback: task.allowFallback,
          concurrency,
          signal: controller.signal,
          onProgress: (progress) => {
            updateTask(task.id, (current) => {
              if (current.status === "completed" || current.status === "canceled") {
                return current;
              }
              return { ...current, status: statusFromPhase(progress.phase), progress };
            });
          },
        });
        updateTask(task.id, (current) => ({
          ...current,
          status: "completed",
          result,
          error: null,
          progress:
            current.progress ? { ...current.progress, percent: 100 } : current.progress,
        }));
        await queryClient.invalidateQueries({
          queryKey: ["entries", task.spaceId, task.parentId],
        });
      } catch (error) {
        if (error instanceof UploadAbortError || controller.signal.aborted) {
          updateTask(task.id, (current) => ({
            ...current,
            status: "canceled",
            error: null,
          }));
        } else {
          updateTask(task.id, (current) => ({
            ...current,
            status: "failed",
            error: error instanceof Error ? error.message : "上传失败",
          }));
        }
      } finally {
        controllers.current.delete(task.id);
      }
    },
    [concurrency, queryClient, updateTask],
  );

  useEffect(() => {
    if (!canEdit) {
      return;
    }
    const activeCount = tasks.filter((task) => activeStatus(task.status)).length;
    if (activeCount >= 2) {
      return;
    }
    const next = tasks.find((task) => task.status === "queued");
    if (next) {
      void startTask(next);
    }
  }, [tasks, canEdit, startTask]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (target.closest("[data-upload-toggle]")) return;
      if (drawerRef.current?.contains(target)) return;
      onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open, onClose]);

  useEffect(() => {
    const activeControllers = controllers.current;
    return () => {
      for (const controller of activeControllers.values()) {
        controller.abort();
      }
    };
  }, []);

  const queueItems = useCallback(
    (items: UploadQueueItem[]) => {
      if (!canEdit || items.length === 0) {
        return;
      }
      const preferredMode = mode === "auto" ? null : mode;
      const created: UploadTask[] = items.map((item) => ({
        id: makeTaskId(),
        file: item.file,
        spaceId: item.spaceId,
        parentId: item.parentId,
        relativePath: item.relativePath,
        preferredMode,
        allowFallback: mode === "direct",
        status: "queued",
        progress: null,
        error: null,
        result: null,
      }));
      setTasks((previous) => [...previous, ...created]);
    },
    [canEdit, mode],
  );

  const prepareSources = useCallback(
    async (sources: ReturnType<typeof collectFileSources>) => {
      if (!spaceId) return;
      if (sources.directories.length === 0) {
        queueItems(
          sources.files.map((source) => ({
            file: source.file,
            spaceId,
            parentId,
          })),
        );
        return;
      }
      setPreparing(true);
      setPreparationError(null);
      try {
        const result = await prepareUploadSources({
          spaceId,
          parentId,
          files: sources.files,
          directories: sources.directories,
        });
        if (result.errors.length > 0) {
          setPreparationError(result.errors.slice(0, 3).join("；"));
        }
        if (result.items.length > 0) {
          queueItems(result.items);
        }
        if (result.folderCount > 0) {
          await queryClient.invalidateQueries({ queryKey: ["entries", spaceId, parentId] });
        }
        if (result.items.length === 0 && result.folderCount > 0 && result.errors.length === 0) {
          toast.notify(`已创建 ${result.folderCount} 个空文件夹`, "success");
        }
      } catch (error) {
        setPreparationError(error instanceof Error ? error.message : "整理文件夹失败");
      } finally {
        setPreparing(false);
      }
    },
    [parentId, queryClient, queueItems, spaceId, toast],
  );

  useEffect(() => {
    const syncPreferences = () => {
      const preferences = readUploadPreferences();
      setMode(preferences.mode);
      setConcurrency(preferences.concurrency);
    };
    window.addEventListener(UPLOAD_PREFERENCES_EVENT, syncPreferences);
    return () => window.removeEventListener(UPLOAD_PREFERENCES_EVENT, syncPreferences);
  }, []);

  useEffect(() => {
    registerEnqueue?.(queueItems);
    return () => registerEnqueue?.(null);
  }, [registerEnqueue, queueItems]);

  useEffect(() => {
    if (folderInputRef.current) {
      folderInputRef.current.setAttribute("webkitdirectory", "");
      folderInputRef.current.setAttribute("directory", "");
    }
  }, []);

  const taskStatusSignature = tasks
    .map((task) => `${task.id}:${task.status}`)
    .join("|");

  useEffect(() => {
    if (!open) {
      return;
    }
    let cancelled = false;
    void listResumableSessions()
      .then((records) => {
        if (!cancelled) {
          setResumableSessions(records);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setResumableSessions([]);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [open, taskStatusSignature]);

  async function handleClearResumable() {
    try {
      await clearAllResumableSessions();
      setResumableSessions([]);
      toast.notify("已清理未完成上传记录", "success");
    } catch {
      toast.notify("清理未完成上传记录失败", "error");
    }
  }

  function handlePickedFiles(files: File[]) {
    if (!canEdit || !spaceId || files.length === 0) return;
    const sources = collectFileSources(files);
    void prepareSources(sources);
  }

  function handleFileChange(event: ChangeEvent<HTMLInputElement>) {
    const files = Array.from(event.target.files ?? []);
    handlePickedFiles(files);
    event.target.value = "";
  }

  async function handleDrop(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    setDragging(false);
    if (!canEdit || !spaceId || preparing) return;
    setPreparing(true);
    setPreparationError(null);
    try {
      const result = await prepareUploadDataTransfer(spaceId, parentId, event.dataTransfer);
      if (result.errors.length > 0) {
        setPreparationError(result.errors.slice(0, 3).join("；"));
      }
      if (result.items.length > 0) {
        queueItems(result.items);
      }
      if (result.folderCount > 0) {
        await queryClient.invalidateQueries({ queryKey: ["entries", spaceId, parentId] });
      }
      if (result.items.length === 0 && result.folderCount > 0 && result.errors.length === 0) {
        toast.notify(`已创建 ${result.folderCount} 个空文件夹`, "success");
      }
      if (result.items.length === 0 && result.folderCount === 0 && result.errors.length === 0) {
        setPreparationError("未发现可上传的文件或文件夹");
      }
    } catch (error) {
      setPreparationError(error instanceof Error ? error.message : "读取拖放内容失败");
    } finally {
      setPreparing(false);
    }
  }

  function cancelTask(task: UploadTask) {
    if (task.status === "queued") {
      updateTask(task.id, (current) => ({ ...current, status: "canceled" }));
      return;
    }
    controllers.current.get(task.id)?.abort();
  }

  function retryTask(task: UploadTask) {
    updateTask(task.id, (current) => ({
      ...current,
      status: "queued",
      error: null,
      progress: null,
    }));
  }

  function removeTask(taskId: string) {
    setTasks((previous) => previous.filter((task) => task.id !== taskId));
  }

  const activeCount = tasks.filter((task) => activeStatus(task.status)).length;
  const visibleResumable = resumableSessions.filter(
    (record) =>
      !tasks.some(
        (task) =>
          task.spaceId === record.session.spaceId &&
          (task.parentId ?? null) === (record.session.parentId ?? null) &&
          task.file.name === record.session.name &&
          task.file.size === record.session.sizeBytes,
      ),
  );
  const resumablePreview = visibleResumable
    .slice(0, 2)
    .map((record) => record.session.name)
    .join("、");

  const canUpload = canEdit && Boolean(spaceId);

  return (
    <aside
      ref={drawerRef}
      className={`upload-drawer${open ? " open" : ""}`}
      aria-labelledby="upload-title"
      aria-hidden={!open}
    >
      <div className="upload-heading">
        <div>
          <p className="card-label">Uploads</p>
          <h3 id="upload-title">上传队列</h3>
          <span className="queue-count">{activeCount} 个进行中</span>
        </div>
        <button
          className="icon-button"
          type="button"
          aria-label="关闭上传队列"
          onClick={onClose}
        >
          <X size={18} />
        </button>
      </div>
      <div className="upload-drawer-body">

      <div
        className={`upload-dropzone${dragging ? " dragging" : ""}${canUpload ? "" : " disabled"}`}
        onDragOver={(event) => {
          event.preventDefault();
          if (canUpload) {
            setDragging(true);
          }
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={handleDrop}
      >
        <p>{preparing ? "正在整理文件夹…" : "拖放文件或文件夹到此处，或选择文件。"}</p>
        <div className="upload-controls">
          <label className="mode-field">
            <span>上传方式</span>
            <select
              aria-label="上传方式"
              value={mode}
              onChange={(event) => setMode(event.target.value as "auto" | UploadMode)}
              disabled={!canUpload}
            >
              <option value="auto">自动（服务端策略）</option>
              <option value="proxy">服务端中转</option>
              <option value="direct">客户端直传</option>
            </select>
          </label>
          <label className={`button primary upload-picker${canUpload ? "" : " disabled"}`}>
            选择文件
            <input
              type="file"
              multiple
              aria-label="选择文件"
              onChange={handleFileChange}
              disabled={!canUpload || preparing}
            />
          </label>
          <label className={`button secondary upload-picker${canUpload ? "" : " disabled"}`}>
            选择文件夹
            <input
              ref={folderInputRef}
              type="file"
              multiple
              aria-label="选择文件夹"
              onChange={handleFileChange}
              disabled={!canUpload || preparing}
            />
          </label>
        </div>
        {preparationError ? (
          <p className="form-error" role="alert">
            {preparationError}
          </p>
        ) : null}
        {!canUpload ? (
          <p className="upload-hint">当前空间角色为只读或未选择空间，无法上传文件。</p>
        ) : (
          <p className="upload-hint">
            小文件单次上传，大文件自动分片（默认 16 MiB）并支持失败重试与刷新后续传。
          </p>
        )}
      </div>

      {visibleResumable.length > 0 ? (
        <div className="upload-resumable-banner" role="status">
          <div className="upload-resumable-copy">
            <strong>
              发现 {visibleResumable.length} 个未完成上传，重新选择同名文件即可断点续传
            </strong>
            <span className="cell-muted">
              {resumablePreview}
              {visibleResumable.length > 2 ? ` 等 ${visibleResumable.length} 项` : ""}
            </span>
          </div>
          <button
            className="text-button"
            type="button"
            onClick={() => void handleClearResumable()}
          >
            清理记录
          </button>
        </div>
      ) : null}

      {tasks.length === 0 ? (
        <p className="upload-empty">尚未添加文件。每个分片都会显示进度，失败后可重试或取消。</p>
      ) : (
        <ul className="upload-list" aria-label="上传任务">
          {tasks.map((task) => {
            const percent =
              task.status === "completed"
                ? 100
                : (task.progress?.percent ?? 0);
            const resolvedMode = task.result?.mode ?? task.progress?.mode;
            const strategy = task.result?.strategy ?? task.progress?.strategy;
            const loaded = task.progress?.loadedBytes ?? 0;
            const total = task.progress?.totalBytes ?? task.file.size;
            const canCancel = task.status === "queued" || activeStatus(task.status);
            const displayName = task.relativePath
              ? `${task.relativePath}/${task.file.name}`
              : task.file.name;
            return (
              <li key={task.id} className="upload-item" data-status={task.status}>
                <div className="upload-item-head">
                  <div className="upload-name" title={displayName}>
                    {displayName}
                  </div>
                  <span className={`task-status status-${task.status}`}>
                    {statusLabels[task.status]}
                  </span>
                </div>
                <div className="upload-meta">
                  <span>{formatBytes(task.file.size)}</span>
                  {resolvedMode ? (
                    <span>{modeLabels[resolvedMode] ?? resolvedMode}</span>
                  ) : null}
                  {strategy ? (
                    <span>{strategyLabels[strategy] ?? strategy}</span>
                  ) : null}
                  <span>{percent}%</span>
                </div>
                <div
                  className="progress-track"
                  role="progressbar"
                  aria-label={`${displayName} 上传进度`}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={percent}
                >
                  <span style={{ width: `${percent}%` }} />
                </div>
                <div className="upload-item-foot">
                  <span className="upload-bytes">
                    {formatBytes(Math.min(loaded, total))} / {formatBytes(total)}
                  </span>
                  <div className="upload-actions">
                    {canCancel ? (
                      <button
                        className="text-button"
                        type="button"
                        onClick={() => cancelTask(task)}
                      >
                        取消
                      </button>
                    ) : null}
                    {task.status === "failed" ? (
                      <button
                        className="text-button"
                        type="button"
                        onClick={() => retryTask(task)}
                      >
                        重试
                      </button>
                    ) : null}
                    {!canCancel ? (
                      <button
                        className="text-button"
                        type="button"
                        onClick={() => removeTask(task.id)}
                      >
                        移除
                      </button>
                    ) : null}
                  </div>
                </div>
                {task.error ? (
                  <p className="upload-item-error" role="alert">
                    {task.error}
                  </p>
                ) : null}
              </li>
            );
          })}
        </ul>
      )}
      </div>
    </aside>
  );
}
