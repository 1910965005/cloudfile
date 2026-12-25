import { useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { Upload, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import type { EntryDto } from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { readUploadPreferences } from "../features/uploads/preferences";
import { formatBytes } from "../format";
import { uploadFile } from "@cloudfile/upload-core";

interface UploadVersionDialogProps {
  entry: EntryDto;
  spaceId: string;
  onClose: () => void;
  onDone: () => void;
}

export function UploadVersionDialog({
  entry,
  spaceId,
  onClose,
  onDone,
}: UploadVersionDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [file, setFile] = useState<File | null>(null);
  const [progress, setProgress] = useState(0);
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!file || uploading) return;
    setUploading(true);
    setError(null);
    setProgress(0);
    const preferences = readUploadPreferences();
    try {
      await uploadFile({
        spaceId,
        parentId: entry.parentId ?? null,
        targetFileId: entry.id,
        file,
        preferredMode: preferences.mode === "auto" ? null : preferences.mode,
        allowFallback: preferences.mode === "direct",
        concurrency: preferences.concurrency,
        onProgress: (update) => setProgress(update.percent),
      });
      toast.notify("已上传新版本", "success");
      await queryClient.invalidateQueries({ queryKey: ["file-versions", entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
      onDone();
      onClose();
    } catch (uploadError) {
      const message = uploadError instanceof Error ? uploadError.message : "上传新版本失败";
      setError(message);
      toast.notify(message, "error");
    } finally {
      setUploading(false);
    }
  }

  return (
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next && !uploading) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>上传新版本“{entry.name}”</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭" disabled={uploading}>
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <p className="dialog-description">
            选择的新文件内容会生成新版本并成为当前内容；文件名保持为{" "}
            <strong>{entry.name}</strong>，历史版本保留并计入空间配额。
          </p>
          <form className="dialog-form" onSubmit={handleSubmit}>
            <label>
              <span>新版本文件</span>
              <input
                aria-label="新版本文件"
                type="file"
                disabled={uploading}
                onChange={(event) => setFile(event.target.files?.[0] ?? null)}
              />
            </label>
            {file ? (
              <p className="dialog-hint">
                已选择 {file.name} · {formatBytes(file.size)}
              </p>
            ) : null}
            {uploading ? (
              <div className="version-upload-progress">
                <div
                  className="progress-track"
                  role="progressbar"
                  aria-label="新版本上传进度"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={progress}
                >
                  <span style={{ width: `${progress}%` }} />
                </div>
                <span className="cell-muted">{progress}%</span>
              </div>
            ) : null}
            {error ? (
              <p className="form-error" role="alert">
                {error}
              </p>
            ) : null}
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <button className="button secondary" type="button" disabled={uploading}>
                  取消
                </button>
              </Dialog.Close>
              <button
                className="button primary"
                type="submit"
                disabled={!file || uploading}
              >
                <Upload size={16} />
                {uploading ? "上传中…" : "上传新版本"}
              </button>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
