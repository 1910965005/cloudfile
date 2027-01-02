import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Copy, Pencil, Plus, QrCode, RefreshCw, RotateCcw, Trash2 } from "lucide-react";
import { Fragment, type FormEvent, useState } from "react";

import {
  fetchMyPublicLinks,
  revokeShareLink,
  rotateShareLinkToken,
  updateShareLink,
  type PublicLinkItemDto,
  type UpdateShareLinkRequest,
} from "../api/share";
import { fetchFileVersions } from "../api/versions";
import { getPlatform } from "../platform";
import { useToast } from "../app/ToastProvider";
import { formatDate } from "../format";
import { ConfirmDialog } from "./ConfirmDialog";
import { QrCodeDialog } from "./QrCodeDialog";

function isExpired(expiresAt: string | null | undefined): boolean {
  return Boolean(expiresAt && new Date(expiresAt).getTime() <= Date.now());
}

function shareUrl(token: string): string {
  return getPlatform().media.publicShareUrl(token);
}

function toDateTimeLocal(iso: string | null | undefined): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}`;
}

function parseOptionalPositiveInt(value: string, label: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const parsed = Number(trimmed);
  if (!Number.isInteger(parsed) || parsed < 1) {
    throw new Error(`${label}必须为正整数`);
  }
  return parsed;
}

interface EditFormState {
  revoked: boolean;
  password: string;
  clearPassword: boolean;
  maxDownloads: string;
  maxViews: string;
  expiresAt: string;
  pinnedVersionId: string;
}

function formFromItem(item: PublicLinkItemDto): EditFormState {
  return {
    revoked: Boolean(item.revokedAt),
    password: "",
    clearPassword: false,
    maxDownloads: item.maxDownloads == null ? "" : String(item.maxDownloads),
    maxViews: item.maxViews == null ? "" : String(item.maxViews),
    expiresAt: toDateTimeLocal(item.expiresAt),
    pinnedVersionId: item.pinnedVersionId ?? "",
  };
}

function updatePayloadFromItem(
  item: PublicLinkItemDto,
  revoked: boolean,
): UpdateShareLinkRequest {
  return {
    expiresAt: item.expiresAt,
    password: null,
    clearPassword: false,
    maxDownloads: item.maxDownloads ?? null,
    maxViews: item.maxViews ?? null,
    pinnedVersionId: item.pinnedVersionId ?? null,
    revoked,
  };
}

export function PublicLinksManager() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [editingId, setEditingId] = useState<string | null>(null);
  const [form, setForm] = useState<EditFormState | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<PublicLinkItemDto | null>(null);
  const [rotateTarget, setRotateTarget] = useState<PublicLinkItemDto | null>(null);
  const [qrTarget, setQrTarget] = useState<{
    url: string;
    name: string;
    tokenPrefix: string;
  } | null>(null);

  const publicQuery = useQuery({
    queryKey: ["shares", "public"],
    queryFn: fetchMyPublicLinks,
    retry: false,
  });
  const editingItem = (publicQuery.data ?? []).find((item) => item.id === editingId) ?? null;

  const versionsQuery = useQuery({
    queryKey: ["file-versions", editingItem?.nodeId],
    queryFn: () => fetchFileVersions(editingItem!.nodeId),
    enabled: Boolean(editingItem && editingItem.kind === "file"),
    retry: false,
  });

  async function invalidateLinks() {
    await queryClient.invalidateQueries({ queryKey: ["shares", "public"] });
  }

  const updateMutation = useMutation({
    mutationFn: (input: { id: string; body: UpdateShareLinkRequest }) =>
      updateShareLink(input.id, input.body),
    onSuccess: async () => {
      setEditingId(null);
      setForm(null);
      setFormError(null);
      toast.notify("公开链接已更新", "success");
      await invalidateLinks();
    },
    onError: (error) => {
      setFormError(error.message);
      toast.notify(error.message, "error");
    },
  });

  const revokeMutation = useMutation({
    mutationFn: (linkId: string) => revokeShareLink(linkId),
    onSuccess: async () => {
      setRevokeTarget(null);
      toast.notify("分享链接已撤销", "success");
      await invalidateLinks();
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const rotateMutation = useMutation({
    mutationFn: (linkId: string) => rotateShareLinkToken(linkId),
    onSuccess: async () => {
      setRotateTarget(null);
      toast.notify("已重新生成公开链接，旧链接立即失效", "success");
      await invalidateLinks();
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  function startEdit(item: PublicLinkItemDto) {
    setFormError(null);
    setEditingId(item.id);
    setForm(formFromItem(item));
  }

  function handleSave(event: FormEvent<HTMLFormElement>, item: PublicLinkItemDto) {
    event.preventDefault();
    if (!form || updateMutation.isPending) return;
    try {
      if (form.password && form.clearPassword) {
        throw new Error("不能同时设置新密码和移除密码");
      }
      if (form.password && (form.password.length < 4 || form.password.length > 128)) {
        throw new Error("密码长度必须为 4-128 个字符");
      }
      let expiresAt: string | null = null;
      if (form.expiresAt) {
        const parsed = new Date(form.expiresAt);
        if (Number.isNaN(parsed.getTime())) throw new Error("过期时间格式无效");
        expiresAt = parsed.toISOString();
      }
      const body: UpdateShareLinkRequest = {
        expiresAt,
        password: form.password ? form.password : null,
        clearPassword: form.clearPassword,
        maxDownloads: parseOptionalPositiveInt(form.maxDownloads, "最大下载次数"),
        maxViews: parseOptionalPositiveInt(form.maxViews, "最大访问次数"),
        pinnedVersionId:
          item.kind === "file" && form.pinnedVersionId ? form.pinnedVersionId : null,
        revoked: form.revoked,
      };
      setFormError(null);
      updateMutation.mutate({ id: item.id, body });
    } catch (error) {
      setFormError(error instanceof Error ? error.message : "表单内容无效");
    }
  }

  async function copyLink(token: string) {
    try {
      await navigator.clipboard.writeText(shareUrl(token));
      toast.notify("已复制公开链接", "success");
    } catch {
      toast.notify("复制失败，请手动复制链接", "error");
    }
  }

  function restoreLink(item: PublicLinkItemDto) {
    setFormError(null);
    updateMutation.mutate({
      id: item.id,
      body: updatePayloadFromItem(item, false),
    });
  }

  return (
    <article className="settings-card">
      <div className="settings-card-head">
        <div className="settings-icon">
          <Plus size={20} />
        </div>
        <div>
          <h2>我的公开只读链接</h2>
          <p>查看并复制原链接，原地编辑状态、密码保护、次数上限、固定版本和过期时间</p>
        </div>
      </div>
      {publicQuery.isPending ? (
        <p className="settings-note">正在加载公开链接…</p>
      ) : publicQuery.isError ? (
        <div className="empty-state compact-empty" role="alert">
          <p className="form-error">{publicQuery.error.message}</p>
          <button
            className="button secondary compact"
            type="button"
            onClick={() => void publicQuery.refetch()}
          >
            <RefreshCw size={14} />
            重试
          </button>
        </div>
      ) : (publicQuery.data ?? []).length === 0 ? (
        <p className="workspace-notice">尚未创建公开分享链接。</p>
      ) : (
        <div className="simple-table-wrap">
          <table className="simple-table public-links-table">
            <thead>
              <tr>
                <th>节点</th>
                <th>链接</th>
                <th>状态/保护</th>
                <th>次数</th>
                <th>版本</th>
                <th>创建/访问</th>
                <th>过期时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {(publicQuery.data ?? []).map((item) => {
                const expired = isExpired(item.expiresAt);
                const revoked = Boolean(item.revokedAt);
                const editing = editingId === item.id;
                return (
                  <Fragment key={item.id}>
                    <tr>
                      <td>
                        <div className="cell-stack">
                          <strong>{item.name}</strong>
                          <span className="cell-muted">
                            {item.kind === "folder" ? "文件夹" : "文件"}
                            {item.spaceName ? ` · ${item.spaceName}` : ""}
                          </span>
                        </div>
                      </td>
                      <td>
                        <div className="public-link-cell-inner">
                          {item.token ? (
                            <>
                              <code className="public-link-url" title={shareUrl(item.token)}>
                                {shareUrl(item.token)}
                              </code>
                              <button
                                className="icon-button compact"
                                type="button"
                                aria-label={`复制公开链接 ${item.name}`}
                                title="复制链接"
                                onClick={() => void copyLink(item.token!)}
                              >
                                <Copy size={14} />
                              </button>
                              <button
                                className="icon-button compact"
                                type="button"
                                aria-label={`查看公开链接二维码 ${item.name}`}
                                title="查看二维码"
                                onClick={() =>
                                  setQrTarget({
                                    url: shareUrl(item.token!),
                                    name: item.name,
                                    tokenPrefix: item.tokenPrefix,
                                  })
                                }
                              >
                                <QrCode size={14} />
                              </button>
                            </>
                          ) : (
                            <div className="cell-stack">
                              <code>{item.tokenPrefix}…</code>
                              <span className="cell-muted">旧链接无法恢复原链接，请重新生成</span>
                            </div>
                          )}
                        </div>
                      </td>
                      <td>
                        <div className="cell-stack">
                          <span
                            className={`status-pill ${
                              revoked
                                ? "status-revoked"
                                : expired
                                  ? "status-expired"
                                  : "status-active"
                            }`}
                          >
                            {revoked ? "已撤销" : expired ? "已过期" : "有效"}
                          </span>
                          <span className="cell-muted">
                            {item.passwordProtected ? "密码保护" : "无密码"}
                          </span>
                        </div>
                      </td>
                      <td>
                        <div className="cell-stack">
                          <span>
                            访问 {item.viewCount}/{item.maxViews ?? "∞"}
                          </span>
                          <span className="cell-muted">
                            下载 {item.downloadCount}/{item.maxDownloads ?? "∞"}
                          </span>
                        </div>
                      </td>
                      <td>
                        {item.pinnedVersionNo ? `固定 v${item.pinnedVersionNo}` : "跟随最新"}
                      </td>
                      <td>
                        <div className="cell-stack">
                          <span>{formatDate(item.createdAt)}</span>
                          <span className="cell-muted">
                            {item.lastAccessedAt ? formatDate(item.lastAccessedAt) : "尚未访问"}
                          </span>
                        </div>
                      </td>
                      <td>{item.expiresAt ? formatDate(item.expiresAt) : "不过期"}</td>
                      <td>
                        <div className="row-actions public-link-actions">
                          <button
                            className="button ghost compact"
                            type="button"
                            onClick={() => startEdit(item)}
                          >
                            <Pencil size={14} />
                            编辑
                          </button>
                          {revoked ? (
                            <button
                              className="button ghost compact"
                              type="button"
                              disabled={updateMutation.isPending}
                              onClick={() => restoreLink(item)}
                            >
                              <RotateCcw size={14} />
                              恢复
                            </button>
                          ) : (
                            <button
                              className="text-button danger-text"
                              type="button"
                              onClick={() => setRevokeTarget(item)}
                            >
                              <Trash2 size={14} />
                              撤销
                            </button>
                          )}
                          <button
                            className="text-button"
                            type="button"
                            onClick={() => setRotateTarget(item)}
                          >
                            重新生成
                          </button>
                        </div>
                      </td>
                    </tr>
                    {editing && form ? (
                      <tr className="public-link-edit-row">
                        <td colSpan={8}>
                          <form
                            className="public-link-edit-form"
                            aria-label={`编辑公开链接 ${item.name}`}
                            onSubmit={(event) => handleSave(event, item)}
                          >
                            <div className="public-link-edit-grid">
                              <label>
                                <span>状态</span>
                                <select
                                  aria-label="链接状态"
                                  value={form.revoked ? "revoked" : "active"}
                                  onChange={(event) =>
                                    setForm({
                                      ...form,
                                      revoked: event.target.value === "revoked",
                                    })
                                  }
                                >
                                  <option value="active">有效</option>
                                  <option value="revoked">已撤销</option>
                                </select>
                              </label>
                              <label>
                                <span>过期时间（留空不过期）</span>
                                <input
                                  aria-label="编辑链接过期时间"
                                  type="datetime-local"
                                  value={form.expiresAt}
                                  onChange={(event) =>
                                    setForm({ ...form, expiresAt: event.target.value })
                                  }
                                />
                              </label>
                              <label>
                                <span>新密码（留空保持不变）</span>
                                <input
                                  aria-label="编辑链接密码"
                                  type="password"
                                  minLength={4}
                                  maxLength={128}
                                  placeholder={item.passwordProtected ? "已设置密码" : "无密码"}
                                  value={form.password}
                                  disabled={form.clearPassword}
                                  onChange={(event) =>
                                    setForm({ ...form, password: event.target.value })
                                  }
                                />
                              </label>
                              <label className="checkbox-row public-link-checkbox">
                                <input
                                  type="checkbox"
                                  checked={form.clearPassword}
                                  onChange={(event) =>
                                    setForm({
                                      ...form,
                                      clearPassword: event.target.checked,
                                      password: event.target.checked ? "" : form.password,
                                    })
                                  }
                                />
                                <span>移除密码保护</span>
                              </label>
                              <label>
                                <span>最大访问次数（留空不限）</span>
                                <input
                                  aria-label="最大访问次数"
                                  type="number"
                                  min={1}
                                  value={form.maxViews}
                                  onChange={(event) =>
                                    setForm({ ...form, maxViews: event.target.value })
                                  }
                                />
                              </label>
                              <label>
                                <span>最大下载次数（留空不限）</span>
                                <input
                                  aria-label="最大下载次数"
                                  type="number"
                                  min={1}
                                  value={form.maxDownloads}
                                  onChange={(event) =>
                                    setForm({ ...form, maxDownloads: event.target.value })
                                  }
                                />
                              </label>
                              <label>
                                <span>固定版本</span>
                                <select
                                  aria-label="固定版本"
                                  value={form.pinnedVersionId}
                                  disabled={item.kind !== "file" || versionsQuery.isPending}
                                  onChange={(event) =>
                                    setForm({ ...form, pinnedVersionId: event.target.value })
                                  }
                                >
                                  <option value="">跟随最新</option>
                                  {(versionsQuery.data ?? []).map((version) => (
                                    <option key={version.id} value={version.id}>
                                      v{version.versionNo}
                                      {version.isCurrent ? "（当前）" : ""}
                                    </option>
                                  ))}
                                  {item.pinnedVersionId &&
                                  !(versionsQuery.data ?? []).some(
                                    (version) => version.id === item.pinnedVersionId,
                                  ) ? (
                                    <option value={item.pinnedVersionId}>
                                      固定 v{item.pinnedVersionNo ?? "?"}
                                    </option>
                                  ) : null}
                                </select>
                              </label>
                            </div>
                            {formError ? (
                              <p className="form-error" role="alert">
                                {formError}
                              </p>
                            ) : null}
                            <div className="dialog-actions">
                              <button
                                className="button secondary"
                                type="button"
                                disabled={updateMutation.isPending}
                                onClick={() => {
                                  setEditingId(null);
                                  setForm(null);
                                  setFormError(null);
                                }}
                              >
                                取消
                              </button>
                              <button
                                className="button primary"
                                type="submit"
                                disabled={updateMutation.isPending}
                              >
                                {updateMutation.isPending ? "保存中…" : "保存修改"}
                              </button>
                            </div>
                          </form>
                        </td>
                      </tr>
                    ) : null}
                  </Fragment>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        title="撤销分享链接"
        description={
          revokeTarget ? (
            <p>
              确定撤销 <strong>{revokeTarget.name}</strong> 的公开链接吗？已分享的链接将立即失效，稍后可在列表中重新启用。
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
      <ConfirmDialog
        open={Boolean(rotateTarget)}
        title="重新生成公开链接"
        description={
          rotateTarget ? (
            <p>
              将重新生成 <strong>{rotateTarget.name}</strong> 的公开链接，旧链接会立即失效，原链接无法恢复。
            </p>
          ) : null
        }
        confirmLabel="重新生成"
        tone="danger"
        pending={rotateMutation.isPending}
        error={rotateMutation.isError ? rotateMutation.error.message : null}
        onConfirm={() => {
          if (rotateTarget) rotateMutation.mutate(rotateTarget.id);
        }}
        onClose={() => {
          if (!rotateMutation.isPending) setRotateTarget(null);
        }}
      />
      <QrCodeDialog
        open={Boolean(qrTarget)}
        url={qrTarget?.url ?? ""}
        title="公开链接二维码"
        subtitle={qrTarget?.name}
        fileName={qrTarget ? `share-${qrTarget.tokenPrefix}.png` : "share-qr.png"}
        onClose={() => setQrTarget(null)}
      />
    </article>
  );
}
