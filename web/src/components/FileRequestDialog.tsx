import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { Check, Copy, FileUp, Link2, QrCode, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createFileRequest,
  listFileRequests,
  revokeFileRequest,
  type CreatedFileRequest,
} from "../api/extras";
import type { EntryDto } from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import {
  FILE_REQUEST_MIME_PRESETS,
  formatAllowedContentTypes,
  resolveAllowedContentTypes,
} from "../file-request-utils";
import { getPlatform } from "../platform";
import { formatBytes, formatDate } from "../format";
import { QrCodeDialog } from "./QrCodeDialog";

interface FileRequestDialogProps {
  entry: EntryDto;
  spaceId: string;
  onClose: () => void;
}

export function FileRequestDialog({ entry, spaceId, onClose }: FileRequestDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [title, setTitle] = useState(`向“${entry.name}”提交文件`);
  const [description, setDescription] = useState("");
  const [maxFiles, setMaxFiles] = useState(100);
  const [maxFileMb, setMaxFileMb] = useState(100);
  const [maxTotalMb, setMaxTotalMb] = useState(1024);
  const [expires, setExpires] = useState("");
  const [selectedPresets, setSelectedPresets] = useState<string[]>([]);
  const [customMimeInput, setCustomMimeInput] = useState("");
  const [validationError, setValidationError] = useState<string | null>(null);
  const [created, setCreated] = useState<CreatedFileRequest | null>(null);
  const [copied, setCopied] = useState(false);
  const [qrOpen, setQrOpen] = useState(false);

  const requestsQuery = useQuery({
    queryKey: ["file-requests", spaceId],
    queryFn: () => listFileRequests(spaceId),
    retry: false,
  });

  const createMutation = useMutation({
    mutationFn: () => {
      let expiresAt: string | null = null;
      if (expires) {
        const parsed = new Date(expires);
        if (Number.isNaN(parsed.getTime())) throw new Error("有效期时间格式无效");
        expiresAt = parsed.toISOString();
      }
      const resolvedMime = resolveAllowedContentTypes(selectedPresets, customMimeInput);
      if (resolvedMime.error) {
        throw new Error(resolvedMime.error);
      }
      const payload: {
        folderId: string;
        title: string;
        description: string;
        expiresAt: string | null;
        maxFiles: number;
        maxFileBytes: number;
        maxTotalBytes: number;
        allowedContentTypes?: string[];
      } = {
        folderId: entry.id,
        title: title.trim(),
        description: description.trim(),
        expiresAt,
        maxFiles,
        maxFileBytes: maxFileMb * 1024 * 1024,
        maxTotalBytes: maxTotalMb * 1024 * 1024,
      };
      if (resolvedMime.values !== null) {
        payload.allowedContentTypes = resolvedMime.values;
      }
      return createFileRequest(spaceId, payload);
    },
    onSuccess: async (result) => {
      setValidationError(null);
      setCreated(result);
      toast.notify("文件请求已创建", "success");
      await queryClient.invalidateQueries({ queryKey: ["file-requests", spaceId] });
      await queryClient.invalidateQueries({ queryKey: ["file-requests"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const revokeMutation = useMutation({
    mutationFn: (requestId: string) => revokeFileRequest(requestId),
    onSuccess: async () => {
      toast.notify("文件请求已撤销", "success");
      await queryClient.invalidateQueries({ queryKey: ["file-requests", spaceId] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const folderRequests = (requestsQuery.data ?? []).filter(
    (request) => request.folderId === entry.id,
  );
  const shareUrl = created ? getPlatform().media.mediaUrl(created.path) : "";

  async function copyLink() {
    try {
      await navigator.clipboard.writeText(shareUrl);
      setCopied(true);
      toast.notify("已复制文件请求链接", "success");
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      toast.notify("复制失败，请手动复制", "error");
    }
  }

  function togglePreset(presetId: string) {
    setValidationError(null);
    setSelectedPresets((current) =>
      current.includes(presetId)
        ? current.filter((id) => id !== presetId)
        : [...current, presetId],
    );
  }

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!title.trim() || createMutation.isPending) return;
    const resolvedMime = resolveAllowedContentTypes(selectedPresets, customMimeInput);
    if (resolvedMime.error) {
      setValidationError(resolvedMime.error);
      return;
    }
    setValidationError(null);
    createMutation.mutate();
  }

  return (
    <>
    <Dialog.Root open onOpenChange={(open) => { if (!open) onClose(); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>文件请求“{entry.name}”</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭">
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <p className="dialog-description">
            外部或内部人员通过公开链接 /r/… 向你指定的目录提交文件，无需登录，也不能浏览目录内其他
            内容。提交文件仍会计入目标空间配额并通过标准上传校验。
          </p>

          {created ? (
            <div className="file-request-created" data-testid="file-request-created">
              <p className="settings-note">
                <Link2 size={15} /> 公开提交链接（Token 仅显示一次，请妥善保存）
              </p>
              <div className="token-reveal-wrap">
                <code className="token-reveal">{shareUrl}</code>
                <button className="button secondary" type="button" onClick={() => void copyLink()}>
                  {copied ? <Check size={16} /> : <Copy size={16} />}
                  复制
                </button>
                <button
                  className="button secondary"
                  type="button"
                  aria-label="查看文件请求二维码"
                  onClick={() => setQrOpen(true)}
                >
                  <QrCode size={16} />
                  二维码
                </button>
              </div>
              <p className="dialog-hint">
                限制：最多 {created.request.maxFiles} 个文件，单文件 ≤{" "}
                {formatBytes(created.request.maxFileBytes)}，总计 ≤{" "}
                {formatBytes(created.request.maxTotalBytes)}
                {created.request.allowedContentTypes?.length
                  ? `，允许类型：${formatAllowedContentTypes(created.request.allowedContentTypes)}`
                  : ""}
                。
              </p>
              <div className="dialog-actions">
                <button className="button secondary" type="button" onClick={() => setCreated(null)}>
                  继续创建
                </button>
                <Dialog.Close asChild>
                  <button className="button primary" type="button">
                    完成
                  </button>
                </Dialog.Close>
              </div>
            </div>
          ) : (
            <form className="dialog-form" onSubmit={handleSubmit}>
              <label>
                <span>请求标题</span>
                <input
                  aria-label="文件请求标题"
                  value={title}
                  maxLength={200}
                  onChange={(event) => setTitle(event.target.value)}
                  autoFocus
                />
              </label>
              <label>
                <span>说明（可选）</span>
                <textarea
                  aria-label="文件请求说明"
                  rows={2}
                  value={description}
                  onChange={(event) => setDescription(event.target.value)}
                />
              </label>
              <div className="file-request-limits">
                <label>
                  <span>最多文件数</span>
                  <input
                    aria-label="最多文件数"
                    type="number"
                    min={1}
                    max={10000}
                    value={maxFiles}
                    onChange={(event) => setMaxFiles(Number(event.target.value))}
                  />
                </label>
                <label>
                  <span>单文件上限 MB</span>
                  <input
                    aria-label="单文件上限 MB"
                    type="number"
                    min={1}
                    max={100}
                    value={maxFileMb}
                    onChange={(event) => setMaxFileMb(Number(event.target.value))}
                  />
                </label>
                <label>
                  <span>总大小上限 MB</span>
                  <input
                    aria-label="总大小上限 MB"
                    type="number"
                    min={1}
                    value={maxTotalMb}
                    onChange={(event) => setMaxTotalMb(Number(event.target.value))}
                  />
                </label>
              </div>
              <label>
                <span>有效期（可选）</span>
                <input
                  aria-label="文件请求有效期"
                  type="datetime-local"
                  value={expires}
                  onChange={(event) => setExpires(event.target.value)}
                />
              </label>
              <div className="file-request-mime-section">
                <span className="field-label">允许的文件类型（可选，留空不限制）</span>
                <div className="file-request-preset-grid" role="group" aria-label="允许的文件类型预设">
                  {FILE_REQUEST_MIME_PRESETS.map((preset) => {
                    const checked = selectedPresets.includes(preset.id);
                    return (
                      <label
                        key={preset.id}
                        className={`file-request-preset-chip${checked ? " active" : ""}`}
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => togglePreset(preset.id)}
                        />
                        <span>{preset.label}</span>
                      </label>
                    );
                  })}
                </div>
                <textarea
                  aria-label="自定义允许的 MIME 类型"
                  rows={2}
                  placeholder="例如 application/json, text/csv（逗号或换行分隔，留空不限制）"
                  value={customMimeInput}
                  onChange={(event) => {
                    setValidationError(null);
                    setCustomMimeInput(event.target.value);
                  }}
                />
              </div>
              {validationError ? (
                <p className="form-error" role="alert">{validationError}</p>
              ) : createMutation.isError ? (
                <p className="form-error" role="alert">{createMutation.error.message}</p>
              ) : null}
              <div className="dialog-actions">
                <Dialog.Close asChild>
                  <button className="button secondary" type="button">关闭</button>
                </Dialog.Close>
                <button className="button primary" type="submit" disabled={!title.trim() || createMutation.isPending}>
                  <FileUp size={16} />
                  {createMutation.isPending ? "创建中…" : "创建文件请求"}
                </button>
              </div>
            </form>
          )}

          {folderRequests.length > 0 ? (
            <div className="file-request-list">
              <h3>此文件夹的文件请求</h3>
              <ul>
                {folderRequests.map((request) => (
                  <li key={request.id}>
                    <div>
                      <strong>{request.title}</strong>
                      <span className="cell-muted">
                        {request.uploadedFiles}/{request.maxFiles} 个文件 ·{" "}
                        {formatBytes(request.uploadedBytes)} / {formatBytes(request.maxTotalBytes)}
                        {request.revokedAt
                          ? ` · 已撤销（${formatDate(request.revokedAt)}）`
                          : request.expiresAt
                            ? ` · 到期 ${formatDate(request.expiresAt)}`
                            : " · 长期有效"}
                      </span>
                    </div>
                    {!request.revokedAt ? (
                      <button
                        className="button danger compact"
                        type="button"
                        disabled={revokeMutation.isPending}
                        onClick={() => revokeMutation.mutate(request.id)}
                      >
                        撤销
                      </button>
                    ) : null}
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
    <QrCodeDialog
      open={qrOpen && Boolean(shareUrl)}
      url={shareUrl}
      title="文件请求二维码"
      subtitle={created?.request.title}
      fileName={
        created ? `file-request-${created.request.tokenPrefix}.png` : "file-request-qr.png"
      }
      onClose={() => setQrOpen(false)}
    />
    </>
  );
}
