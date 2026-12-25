import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { Copy, Link2, Trash2, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createShareLink,
  fetchShareLinks,
  revokeShareLink,
  type ShareLinkDto,
} from "../api/share";
import type { EntryDto } from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "./ConfirmDialog";
import { formatDate } from "../format";

interface ShareDialogProps {
  entry: EntryDto;
  onClose: () => void;
}

export function ShareDialog({ entry, onClose }: ShareDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const nodeType = entry.kind === "folder" ? "folder" : "file";
  const [expires, setExpires] = useState("");
  const [createdUrl, setCreatedUrl] = useState<string | null>(null);
  const [createdDownloadUrl, setCreatedDownloadUrl] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<ShareLinkDto | null>(null);

  const linksQuery = useQuery({
    queryKey: ["share-links", nodeType, entry.id],
    queryFn: () => fetchShareLinks(nodeType, entry.id),
    retry: false,
  });

  const createMutation = useMutation({
    mutationFn: () => {
      let expiresAt: string | null = null;
      if (expires) {
        const parsed = new Date(expires);
        if (Number.isNaN(parsed.getTime())) {
          throw new Error("过期时间格式无效");
        }
        expiresAt = parsed.toISOString();
      }
      return createShareLink(nodeType, entry.id, expiresAt);
    },
    onSuccess: async (created) => {
      const url = `${window.location.origin}/s/${created.token}`;
      setCreatedUrl(url);
      setCreatedDownloadUrl(`${window.location.origin}/s/${created.token}/download`);
      setExpires("");
      toast.notify("分享链接已创建", "success");
      await queryClient.invalidateQueries({
        queryKey: ["share-links", nodeType, entry.id],
      });
    },
  });

  const revokeMutation = useMutation({
    mutationFn: (linkId: string) => revokeShareLink(linkId),
    onSuccess: async () => {
      setRevokeTarget(null);
      toast.notify("分享链接已撤销", "success");
      await queryClient.invalidateQueries({
        queryKey: ["share-links", nodeType, entry.id],
      });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  function handleCreate(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (createMutation.isPending) return;
    createMutation.mutate();
  }

  async function copyUrl() {
    if (!createdUrl) return;
    try {
      await navigator.clipboard.writeText(createdUrl);
      toast.notify("已复制分享链接", "success");
    } catch {
      toast.notify("复制失败，请手动选择复制", "error");
    }
  }

  return (
    <>
      <Dialog.Root
        open
        onOpenChange={(next) => {
          if (!next) onClose();
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>分享“{entry.name}”</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <p className="dialog-description">
              创建只读公开链接，任何获得链接的人都可以查看元数据并下载内容；可随时撤销，明文链接仅在创建后显示一次。
            </p>

            <form className="token-create-form share-create-form" onSubmit={handleCreate}>
              <label>
                <span>过期时间（可选）</span>
                <input
                  aria-label="分享过期时间"
                  type="datetime-local"
                  value={expires}
                  onChange={(event) => setExpires(event.target.value)}
                />
              </label>
              <button
                className="button primary"
                type="submit"
                disabled={createMutation.isPending}
              >
                <Link2 size={16} />
                {createMutation.isPending ? "创建中…" : "创建分享链接"}
              </button>
            </form>
            {createMutation.isError ? (
              <p className="form-error" role="alert">
                {createMutation.error.message}
              </p>
            ) : null}

            {createdUrl ? (
              <div className="share-reveal">
                <p className="field-label">新分享链接（仅展示一次）</p>
                <div className="token-reveal-wrap">
                  <code className="token-reveal" data-testid="share-url">
                    {createdUrl}
                  </code>
                  <button className="button secondary" type="button" onClick={() => void copyUrl()}>
                    <Copy size={16} />
                    复制
                  </button>
                </div>
                {createdDownloadUrl ? (
                  <>
                    <p className="field-label">CLI / aria2 下载链接</p>
                    <div className="token-reveal-wrap">
                      <code className="token-reveal" data-testid="share-download-url">
                        {createdDownloadUrl}
                      </code>
                      <button
                        className="button secondary"
                        type="button"
                        onClick={() => {
                          void navigator.clipboard
                            ?.writeText(createdDownloadUrl)
                            .then(() => toast.notify("已复制下载链接", "success"))
                            .catch(() => toast.notify("复制失败，请手动选择复制", "error"));
                        }}
                      >
                        <Copy size={16} />
                        复制
                      </button>
                    </div>
                  </>
                ) : null}
              </div>
            ) : null}

            {linksQuery.isPending ? (
              <p className="settings-note">正在加载分享链接…</p>
            ) : linksQuery.isError ? (
              <p className="form-error" role="alert">
                {linksQuery.error.message}
              </p>
            ) : (linksQuery.data ?? []).length === 0 ? (
              <p className="workspace-notice">尚未创建分享链接。</p>
            ) : (
              <div className="share-link-list" aria-label="现有分享链接">
                {(linksQuery.data ?? []).map((link) => (
                  <div className="share-link-row" key={link.id}>
                    <div className="cell-stack">
                      <span>
                        <code>{link.tokenPrefix}…</code> · 只读
                      </span>
                      <span className="cell-muted">
                        创建于 {formatDate(link.createdAt)}
                        {link.expiresAt ? ` · 过期 ${formatDate(link.expiresAt)}` : " · 不过期"}
                        {link.lastAccessedAt
                          ? ` · 最近访问 ${formatDate(link.lastAccessedAt)}`
                          : " · 尚未访问"}
                      </span>
                    </div>
                    <button
                      className="text-button danger-text"
                      type="button"
                      onClick={() => {
                        revokeMutation.reset();
                        setRevokeTarget(link);
                      }}
                    >
                      <Trash2 size={14} />
                      撤销
                    </button>
                  </div>
                ))}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        title="撤销分享链接"
        description={
          revokeTarget ? (
            <p>
              确定撤销 <code>{revokeTarget.tokenPrefix}…</code> 吗？已分享的链接将立即失效。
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
    </>
  );
}
