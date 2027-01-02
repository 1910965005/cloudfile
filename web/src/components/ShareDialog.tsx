import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { Copy, Link2, QrCode, Trash2, Users, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createShareLink,
  fetchNodeGrants,
  fetchShareLinks,
  revokeNodeGrant,
  revokeShareLink,
  setNodeGrant,
  type ShareLinkDto,
} from "../api/share";
import { fetchFileVersions } from "../api/versions";
import type { EntryDto } from "../api/workspace";
import { getPlatform } from "../platform";
import { useToast } from "../app/ToastProvider";
import { formatBytes, formatDate } from "../format";
import { ConfirmDialog } from "./ConfirmDialog";
import { DirectoryPicker, type DirectorySelection } from "./DirectoryPicker";
import { QrCodeDialog } from "./QrCodeDialog";

interface ShareDialogProps {
  entry: EntryDto;
  onClose: () => void;
}

function optionalPositiveInt(value: string, label: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const parsed = Number(trimmed);
  if (!Number.isInteger(parsed) || parsed < 1) {
    throw new Error(`${label}必须为正整数`);
  }
  return parsed;
}

const permissionOptions = [
  { value: "viewer", label: "查看者" },
  { value: "editor", label: "编辑者" },
  { value: "admin", label: "管理员" },
];

export function ShareDialog({ entry, onClose }: ShareDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const nodeType = entry.kind === "folder" ? "folder" : "file";
  const [expires, setExpires] = useState("");
  const [password, setPassword] = useState("");
  const [maxDownloads, setMaxDownloads] = useState("");
  const [maxViews, setMaxViews] = useState("");
  const [pinnedVersionId, setPinnedVersionId] = useState("");
  const [createdUrl, setCreatedUrl] = useState<string | null>(null);
  const [createdDownloadUrl, setCreatedDownloadUrl] = useState<string | null>(null);
  const [qrOpen, setQrOpen] = useState(false);
  const [revokeTarget, setRevokeTarget] = useState<ShareLinkDto | null>(null);
  const [grantSelection, setGrantSelection] = useState<DirectorySelection | null>(null);
  const [grantPermission, setGrantPermission] = useState("viewer");

  const linksQuery = useQuery({
    queryKey: ["share-links", nodeType, entry.id],
    queryFn: () => fetchShareLinks(entry.id),
    retry: false,
  });

  const versionsQuery = useQuery({
    queryKey: ["versions", entry.id],
    queryFn: () => fetchFileVersions(entry.id),
    enabled: nodeType === "file",
    retry: false,
  });

  const grantsQuery = useQuery({
    queryKey: ["node-grants", nodeType, entry.id],
    queryFn: () => fetchNodeGrants(entry.id),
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
      return createShareLink(entry.id, {
        expiresAt,
        password: password.trim() ? password : null,
        maxDownloads: optionalPositiveInt(maxDownloads, "最大下载次数"),
        maxViews: optionalPositiveInt(maxViews, "最大访问次数"),
        pinnedVersionId:
          nodeType === "file" && pinnedVersionId ? pinnedVersionId : null,
      });
    },
    onSuccess: async (created) => {
      const platform = getPlatform();
      setCreatedUrl(platform.media.publicShareUrl(created.token));
      setCreatedDownloadUrl(platform.media.publicShareDownloadUrl(created.token));
      setExpires("");
      setPassword("");
      setMaxDownloads("");
      setMaxViews("");
      setPinnedVersionId("");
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

  const addGrantMutation = useMutation({
    mutationFn: () => {
      if (!grantSelection) {
        throw new Error("请先查找并选择用户或团队");
      }
      return setNodeGrant(
        entry.id,
        grantSelection.granteeType,
        grantSelection.granteeId,
        grantPermission,
      );
    },
    onSuccess: async () => {
      setGrantSelection(null);
      toast.notify("已添加内部共享授权", "success");
      await queryClient.invalidateQueries({ queryKey: ["node-grants", nodeType, entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["shares"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const updateGrantMutation = useMutation({
    mutationFn: (input: { granteeType: string; granteeId: string; permission: string }) =>
      setNodeGrant(
        entry.id,
        input.granteeType,
        input.granteeId,
        input.permission,
      ),
    onSuccess: async () => {
      toast.notify("已更新共享授权", "success");
      await queryClient.invalidateQueries({ queryKey: ["node-grants", nodeType, entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["shares"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const removeGrantMutation = useMutation({
    mutationFn: (input: { granteeType: string; granteeId: string }) =>
      revokeNodeGrant(entry.id, input.granteeType, input.granteeId),
    onSuccess: async () => {
      toast.notify("已移除共享授权", "success");
      await queryClient.invalidateQueries({ queryKey: ["node-grants", nodeType, entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["shares"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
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
              创建只读公开链接（可设访问密码、访问/下载次数与固定版本），或为空间成员/团队配置内部授权；明文链接仅在创建后显示一次。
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
              <label>
                <span>访问密码（可选）</span>
                <input
                  aria-label="分享访问密码"
                  type="password"
                  autoComplete="new-password"
                  placeholder="至少 4 位；留空表示无密码"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                />
              </label>
              <label>
                <span>最大访问次数（可选）</span>
                <input
                  aria-label="最大访问次数"
                  type="number"
                  min={1}
                  placeholder="不限"
                  value={maxViews}
                  onChange={(event) => setMaxViews(event.target.value)}
                />
              </label>
              <label>
                <span>最大下载次数（可选）</span>
                <input
                  aria-label="最大下载次数"
                  type="number"
                  min={1}
                  placeholder="不限"
                  value={maxDownloads}
                  onChange={(event) => setMaxDownloads(event.target.value)}
                />
              </label>
              {nodeType === "file" ? (
                <label>
                  <span>固定版本（可选）</span>
                  <select
                    aria-label="固定版本"
                    value={pinnedVersionId}
                    onChange={(event) => setPinnedVersionId(event.target.value)}
                  >
                    <option value="">跟随最新版本</option>
                    {(versionsQuery.data ?? []).map((version) => (
                      <option key={version.id} value={version.id}>
                        版本 v{version.versionNo} · {formatBytes(version.sizeBytes)} ·{" "}
                        {version.isCurrent ? "当前" : formatDate(version.createdAt)}
                      </option>
                    ))}
                  </select>
                </label>
              ) : null}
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
                  <button
                    className="button secondary"
                    type="button"
                    aria-label="查看分享二维码"
                    onClick={() => setQrOpen(true)}
                  >
                    <QrCode size={16} />
                    二维码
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
                        {link.passwordProtected ? " · 密码保护" : " · 无密码"}
                        {link.pinnedVersionId ? " · 固定版本" : ""}
                      </span>
                      <span className="cell-muted">
                        创建于 {formatDate(link.createdAt)}
                        {link.expiresAt ? ` · 过期 ${formatDate(link.expiresAt)}` : " · 不过期"}
                        {link.lastAccessedAt
                          ? ` · 最近访问 ${formatDate(link.lastAccessedAt)}`
                          : " · 尚未访问"}
                        {` · 访问 ${link.viewCount ?? 0}/${link.maxViews ?? "∞"}`}
                        {` · 下载 ${link.downloadCount ?? 0}/${link.maxDownloads ?? "∞"}`}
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

            <div className="share-section-divider" />
            <div className="settings-card-head share-grant-head">
              <div className="settings-icon">
                <Users size={18} />
              </div>
              <div>
                <h3>内部共享（节点授权）</h3>
                <p>为同租户用户或团队授予该节点的查看/编辑/管理权限</p>
              </div>
            </div>

            {grantsQuery.isPending ? (
              <p className="settings-note">正在加载内部授权…</p>
            ) : grantsQuery.isError ? (
              <p className="settings-note">当前账号无法管理该节点的内部授权（需要空间管理员或所有者）。</p>
            ) : (
              <>
                {(grantsQuery.data ?? []).length === 0 ? (
                  <p className="workspace-notice">该节点尚未直接授权给其他用户或团队。</p>
                ) : (
                  <div className="share-link-list" aria-label="节点内部授权">
                    {(grantsQuery.data ?? []).map((grant) => (
                      <div
                        className="share-link-row"
                        key={`${grant.granteeType}-${grant.granteeId}`}
                      >
                        <div className="cell-stack">
                          <span>
                            {grant.granteeName ?? grant.granteeId} ·{" "}
                            {grant.granteeType === "team" ? "团队" : "用户"}
                          </span>
                          <span className="cell-muted">
                            更新于 {formatDate(grant.updatedAt)}
                          </span>
                        </div>
                        <div className="share-grant-actions">
                          <select
                            aria-label={`调整 ${grant.granteeName ?? grant.granteeId} 的权限`}
                            value={grant.permission}
                            disabled={updateGrantMutation.isPending}
                            onChange={(event) =>
                              updateGrantMutation.mutate({
                                granteeType: grant.granteeType,
                                granteeId: grant.granteeId,
                                permission: event.target.value,
                              })
                            }
                          >
                            {permissionOptions.map((option) => (
                              <option key={option.value} value={option.value}>
                                {option.label}
                              </option>
                            ))}
                          </select>
                          <button
                            className="text-button danger-text"
                            type="button"
                            aria-label={`移除授权 ${grant.granteeName ?? grant.granteeId}`}
                            disabled={removeGrantMutation.isPending}
                            onClick={() =>
                              removeGrantMutation.mutate({
                                granteeType: grant.granteeType,
                                granteeId: grant.granteeId,
                              })
                            }
                          >
                            <Trash2 size={14} />
                            移除
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
                <div className="share-grant-add">
                  <DirectoryPicker value={grantSelection} onChange={setGrantSelection} />
                  <select
                    aria-label="节点授权权限"
                    value={grantPermission}
                    onChange={(event) => setGrantPermission(event.target.value)}
                  >
                    {permissionOptions.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </select>
                  <button
                    className="button secondary compact"
                    type="button"
                    disabled={addGrantMutation.isPending}
                    onClick={() => addGrantMutation.mutate()}
                  >
                    添加授权
                  </button>
                </div>
              </>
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
      <QrCodeDialog
        open={qrOpen && Boolean(createdUrl)}
        url={createdUrl ?? ""}
        title="分享链接二维码"
        subtitle={entry.name}
        fileName={`share-${entry.id.slice(0, 8)}.png`}
        onClose={() => setQrOpen(false)}
      />
    </>
  );
}
