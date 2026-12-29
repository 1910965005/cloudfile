import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { Copy, KeyRound, Trash2, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createApiToken,
  fetchApiTokens,
  fetchAuthMe,
  purgeApiToken,
  revokeApiToken,
  updateApiToken,
  type ApiTokenDto,
} from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { SettingsNav } from "../components/SettingsNav";
import { formatDate } from "../format";

const availableScopes = [
  { id: "spaces:read", label: "读取空间与文件" },
  { id: "spaces:write", label: "写入空间与文件" },
];

function tokenStatus(token: ApiTokenDto): { label: string; tone: "active" | "revoked" | "expired" } {
  if (token.revokedAt) return { label: "已撤销", tone: "revoked" };
  if (token.expiresAt && new Date(token.expiresAt).getTime() <= Date.now()) {
    return { label: "已过期", tone: "expired" };
  }
  return { label: "有效", tone: "active" };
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

export function TokensSettingsPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const tokensQuery = useQuery({
    queryKey: ["api-tokens"],
    queryFn: fetchApiTokens,
    enabled: Boolean(authMe.data),
    retry: false,
  });

  const [tokenName, setTokenName] = useState("");
  const [tokenScopes, setTokenScopes] = useState<string[]>(["spaces:read"]);
  const [tokenExpires, setTokenExpires] = useState("");
  const [createdToken, setCreatedToken] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<ApiTokenDto | null>(null);
  const [purgeTarget, setPurgeTarget] = useState<ApiTokenDto | null>(null);
  const [showRevoked, setShowRevoked] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editName, setEditName] = useState("");
  const [editExpires, setEditExpires] = useState("");
  const [editError, setEditError] = useState<string | null>(null);

  const createTokenMutation = useMutation({
    mutationFn: () => {
      let expiresAt: string | null = null;
      if (tokenExpires) {
        const parsed = new Date(tokenExpires);
        if (Number.isNaN(parsed.getTime())) {
          throw new Error("有效期时间格式无效");
        }
        expiresAt = parsed.toISOString();
      }
      return createApiToken({
        name: tokenName.trim(),
        scopes: tokenScopes,
        expiresAt,
      });
    },
    onSuccess: async (created) => {
      setCreatedToken(created.token);
      setTokenName("");
      setTokenExpires("");
      toast.notify("API Token 已创建", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
  });

  const revokeTokenMutation = useMutation({
    mutationFn: (tokenId: string) => revokeApiToken(tokenId),
    onSuccess: async () => {
      setRevokeTarget(null);
      toast.notify("API Token 已撤销", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  const updateTokenMutation = useMutation({
    mutationFn: (input: { id: string; name: string; expiresAt: string | null }) =>
      updateApiToken(input.id, { name: input.name, expiresAt: input.expiresAt }),
    onSuccess: async () => {
      setEditingId(null);
      setEditError(null);
      toast.notify("API Token 已更新", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
    onError: (error) => {
      setEditError(error.message);
      toast.notify(error.message, "error");
    },
  });

  const purgeTokenMutation = useMutation({
    mutationFn: (tokenId: string) => purgeApiToken(tokenId),
    onSuccess: async () => {
      setPurgeTarget(null);
      toast.notify("API Token 已删除", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
    onError: (error) => {
      toast.notify(error.message, "error");
    },
  });

  function toggleScope(scope: string) {
    setTokenScopes((previous) =>
      previous.includes(scope)
        ? previous.filter((item) => item !== scope)
        : [...previous, scope],
    );
  }

  function handleCreateToken(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (createTokenMutation.isPending) return;
    if (!tokenName.trim()) {
      toast.notify("请输入 Token 名称", "error");
      return;
    }
    if (tokenScopes.length === 0) {
      toast.notify("至少选择一个 scope", "error");
      return;
    }
    createTokenMutation.mutate();
  }

  function startEdit(token: ApiTokenDto) {
    setEditingId(token.id);
    setEditName(token.name);
    setEditExpires(toDateTimeLocal(token.expiresAt));
    setEditError(null);
  }

  function handleSaveEdit(token: ApiTokenDto) {
    if (updateTokenMutation.isPending) return;
    if (!editName.trim()) {
      setEditError("Token 名称不能为空");
      return;
    }
    let expiresAt: string | null = null;
    if (editExpires) {
      const parsed = new Date(editExpires);
      if (Number.isNaN(parsed.getTime())) {
        setEditError("有效期时间格式无效");
        return;
      }
      expiresAt = parsed.toISOString();
    }
    updateTokenMutation.mutate({ id: token.id, name: editName.trim(), expiresAt });
  }

  async function copyCreatedToken() {
    if (!createdToken) return;
    try {
      await navigator.clipboard.writeText(createdToken);
      toast.notify("已复制 Token", "success");
    } catch {
      toast.notify("复制失败，请手动选择复制", "error");
    }
  }

  const tokens = tokensQuery.data ?? [];
  const activeTokens = tokens.filter((token) => !token.revokedAt);
  const revokedTokens = tokens.filter((token) => Boolean(token.revokedAt));

  return (
    <section className="page-stack" aria-labelledby="tokens-settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">API Tokens</p>
          <h1 id="tokens-settings-title">API Token</h1>
          <p className="page-desc">用于 CLI、脚本与第三方客户端；明文仅在创建后显示一次。</p>
        </div>
      </header>

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <KeyRound size={20} />
          </div>
          <div>
            <h2>创建与管理 API Token</h2>
            <p>可原地编辑名称和过期时间；撤销后可折叠或永久删除</p>
          </div>
        </div>

        <form className="token-create-form" onSubmit={handleCreateToken}>
          <label>
            <span>Token 名称</span>
            <input
              aria-label="Token 名称"
              value={tokenName}
              maxLength={100}
              placeholder="例如：backup-cli"
              onChange={(event) => setTokenName(event.target.value)}
            />
          </label>
          <label>
            <span>有效期（可选）</span>
            <input
              aria-label="Token 有效期"
              type="datetime-local"
              value={tokenExpires}
              onChange={(event) => setTokenExpires(event.target.value)}
            />
          </label>
          <div className="token-scopes" role="group" aria-label="Token 权限范围">
            {availableScopes.map((scope) => {
              const checked = tokenScopes.includes(scope.id);
              return (
                <label className="checkbox-row" key={scope.id}>
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={() => toggleScope(scope.id)}
                  />
                  <span>
                    <code>{scope.id}</code> {scope.label}
                  </span>
                </label>
              );
            })}
          </div>
          <button
            className="button primary"
            type="submit"
            disabled={createTokenMutation.isPending}
          >
            {createTokenMutation.isPending ? "创建中…" : "创建 Token"}
          </button>
        </form>
        {createTokenMutation.isError ? (
          <p className="form-error" role="alert">
            {createTokenMutation.error.message}
          </p>
        ) : null}

        {tokensQuery.isPending ? (
          <p className="settings-note">正在加载 API Token…</p>
        ) : tokensQuery.isError ? (
          <p className="form-error" role="alert">
            {tokensQuery.error.message}
          </p>
        ) : activeTokens.length === 0 && revokedTokens.length === 0 ? (
          <p className="workspace-notice">尚未创建 API Token。</p>
        ) : activeTokens.length === 0 ? (
          <p className="workspace-notice">没有有效或已过期的 API Token。</p>
        ) : (
          <div className="simple-table-wrap">
            <table className="simple-table token-table">
              <thead>
                <tr>
                  <th>名称</th>
                  <th>前缀</th>
                  <th>Scopes</th>
                  <th>状态</th>
                  <th>创建 / 最后使用</th>
                  <th>过期时间</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {activeTokens.map((token) => {
                  const status = tokenStatus(token);
                  const editing = editingId === token.id;
                  return (
                    <tr key={token.id}>
                      <td>
                        {editing ? (
                          <input
                            aria-label="编辑 Token 名称"
                            value={editName}
                            maxLength={128}
                            onChange={(event) => {
                              setEditName(event.target.value);
                              setEditError(null);
                            }}
                          />
                        ) : (
                          token.name
                        )}
                      </td>
                      <td>
                        <code>{token.tokenPrefix}…</code>
                      </td>
                      <td>
                        <div className="scope-list">
                          {token.scopes.map((scope) => (
                            <span className="scope-chip" key={scope}>
                              {scope}
                            </span>
                          ))}
                        </div>
                      </td>
                      <td>
                        <span className={`status-pill status-${status.tone}`}>
                          {status.label}
                        </span>
                      </td>
                      <td>
                        <div className="cell-stack">
                          <span>{formatDate(token.createdAt)}</span>
                          <span className="cell-muted">
                            {token.lastUsedAt ? formatDate(token.lastUsedAt) : "从未使用"}
                          </span>
                        </div>
                      </td>
                      <td>
                        {editing ? (
                          <input
                            aria-label="编辑 Token 有效期"
                            type="datetime-local"
                            value={editExpires}
                            onChange={(event) => {
                              setEditExpires(event.target.value);
                              setEditError(null);
                            }}
                          />
                        ) : token.expiresAt ? (
                          formatDate(token.expiresAt)
                        ) : (
                          "不过期"
                        )}
                        {editing && editError ? (
                          <p className="form-error" role="alert">
                            {editError}
                          </p>
                        ) : null}
                      </td>
                      <td>
                        {editing ? (
                          <div className="row-actions">
                            <button
                              className="button primary compact"
                              type="button"
                              disabled={updateTokenMutation.isPending}
                              onClick={() => handleSaveEdit(token)}
                            >
                              {updateTokenMutation.isPending ? "保存中…" : "保存"}
                            </button>
                            <button
                              className="button ghost compact"
                              type="button"
                              disabled={updateTokenMutation.isPending}
                              onClick={() => {
                                setEditingId(null);
                                setEditError(null);
                              }}
                            >
                              取消
                            </button>
                          </div>
                        ) : (
                          <div className="row-actions">
                            <button
                              className="text-button"
                              type="button"
                              onClick={() => startEdit(token)}
                            >
                              编辑
                            </button>
                            {status.tone === "active" ? (
                              <button
                                className="text-button danger-text"
                                type="button"
                                onClick={() => setRevokeTarget(token)}
                              >
                                <Trash2 size={14} />
                                撤销
                              </button>
                            ) : (
                              <button
                                className="text-button danger-text"
                                type="button"
                                onClick={() => setPurgeTarget(token)}
                              >
                                <Trash2 size={14} />
                                删除
                              </button>
                            )}
                          </div>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}

        {revokedTokens.length > 0 ? (
          <div className="revoked-token-section">
            <button
              className="button ghost compact"
              type="button"
              aria-expanded={showRevoked}
              onClick={() => setShowRevoked((current) => !current)}
            >
              <span>已撤销</span>
              <span className="cell-muted">（{revokedTokens.length}）</span>
              <span>{showRevoked ? "收起" : "展开"}</span>
            </button>
            {showRevoked ? (
              <div className="simple-table-wrap">
                <table className="simple-table token-table">
                  <thead>
                    <tr>
                      <th>名称</th>
                      <th>前缀</th>
                      <th>状态</th>
                      <th>创建时间</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {revokedTokens.map((token) => (
                      <tr key={token.id}>
                        <td>{token.name}</td>
                        <td>
                          <code>{token.tokenPrefix}…</code>
                        </td>
                        <td>
                          <span className="status-pill status-revoked">已撤销</span>
                        </td>
                        <td>{formatDate(token.createdAt)}</td>
                        <td>
                          <button
                            className="text-button danger-text"
                            type="button"
                            onClick={() => setPurgeTarget(token)}
                          >
                            <Trash2 size={14} />
                            删除
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : null}
          </div>
        ) : null}
      </article>

      <Dialog.Root
        open={Boolean(createdToken)}
        onOpenChange={(next) => {
          if (!next) setCreatedToken(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>API Token 已创建</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <p className="dialog-description">
              请立即复制并妥善保存。关闭后服务端不会再返回明文 Token。
            </p>
            <div className="token-reveal-wrap">
              <code className="token-reveal">{createdToken}</code>
              <button
                className="button secondary"
                type="button"
                onClick={() => void copyCreatedToken()}
              >
                <Copy size={16} />
                复制
              </button>
            </div>
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <button className="button primary" type="button">
                  我已保存
                </button>
              </Dialog.Close>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <ConfirmDialog
        open={Boolean(revokeTarget)}
        title="撤销 API Token"
        description={
          revokeTarget ? (
            <p>
              确定撤销 <strong>{revokeTarget.name}</strong>（{revokeTarget.tokenPrefix}…）吗？使用该
              Token 的客户端将立即无法访问 API。
            </p>
          ) : null
        }
        confirmLabel="确认撤销"
        tone="danger"
        pending={revokeTokenMutation.isPending}
        error={revokeTokenMutation.isError ? revokeTokenMutation.error.message : null}
        onConfirm={() => {
          if (revokeTarget) revokeTokenMutation.mutate(revokeTarget.id);
        }}
        onClose={() => {
          if (!revokeTokenMutation.isPending) setRevokeTarget(null);
        }}
      />

      <ConfirmDialog
        open={Boolean(purgeTarget)}
        title="永久删除 API Token"
        description={
          purgeTarget ? (
            <p>
              确定永久删除 <strong>{purgeTarget.name}</strong>（{purgeTarget.tokenPrefix}…）的 Token
              记录吗？此操作不可恢复。
            </p>
          ) : null
        }
        confirmLabel="确认删除"
        tone="danger"
        pending={purgeTokenMutation.isPending}
        error={purgeTokenMutation.isError ? purgeTokenMutation.error.message : null}
        onConfirm={() => {
          if (purgeTarget) purgeTokenMutation.mutate(purgeTarget.id);
        }}
        onClose={() => {
          if (!purgeTokenMutation.isPending) setPurgeTarget(null);
        }}
      />
    </section>
  );
}
