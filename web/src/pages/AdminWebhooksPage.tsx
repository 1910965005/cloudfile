import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  Check,
  Copy,
  History,
  Plus,
  RefreshCw,
  ShieldAlert,
  Trash2,
  Webhook,
  X,
} from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createAdminWebhook,
  deleteAdminWebhook,
  fetchAdminWebhooks,
  fetchWebhookDeliveries,
  type WebhookCreatedResponse,
  type WebhookDto,
} from "../api/admin";
import { fetchAuthMe } from "../api/auth";
import { useToast } from "../app/ToastProvider";
import { AdminNav } from "../components/AdminNav";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { formatDate } from "../format";

const EVENT_PRESETS = [
  { pattern: "*", label: "全部事件 (*)" },
  { pattern: "file.*", label: "文件 (file.*)" },
  { pattern: "folder.*", label: "文件夹 (folder.*)" },
  { pattern: "share.*", label: "共享 (share.*)" },
  { pattern: "file_request.*", label: "文件请求 (file_request.*)" },
  { pattern: "quota.*", label: "配额 (quota.*)" },
] as const;

const EVENT_PATTERN_RE = /^[A-Za-z0-9_.*-]+$/;

function resolveWebhookEvents(
  selectedPresets: string[],
  customInput: string,
): { events: string[] | null; error: string | null } {
  const candidates = [...selectedPresets];
  for (const part of customInput.split(/[\s,;]+/)) {
    const trimmed = part.trim();
    if (trimmed) candidates.push(trimmed);
  }
  const normalized: string[] = [];
  const seen = new Set<string>();
  for (const event of candidates) {
    if (event.length > 100 || !EVENT_PATTERN_RE.test(event)) {
      return { events: null, error: `事件模式无效：${event}` };
    }
    if (!seen.has(event)) {
      seen.add(event);
      normalized.push(event);
    }
  }
  return { events: normalized.length > 0 ? normalized : ["*"], error: null };
}

function deliveryStatusClass(status: string): string {
  const lower = status.toLowerCase();
  if (lower === "delivered" || lower === "succeeded" || lower === "success") {
    return "status-active";
  }
  if (lower === "failed" || lower === "dead") {
    return "status-failed";
  }
  return "";
}

function formatPayload(payload: unknown): string {
  try {
    return JSON.stringify(payload, null, 2);
  } catch {
    return String(payload);
  }
}

export function AdminWebhooksPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const isAdmin = Boolean(authMe.data?.user.isPlatformAdmin);

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [selectedEvents, setSelectedEvents] = useState<string[]>(["*"]);
  const [customEvents, setCustomEvents] = useState("");
  const [customSecret, setCustomSecret] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [createdReveal, setCreatedReveal] = useState<WebhookCreatedResponse | null>(null);
  const [copiedSecret, setCopiedSecret] = useState(false);
  const [deliveriesTarget, setDeliveriesTarget] = useState<WebhookDto | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<WebhookDto | null>(null);

  const webhooksQuery = useQuery({
    queryKey: ["admin-webhooks"],
    queryFn: fetchAdminWebhooks,
    enabled: isAdmin,
    retry: false,
  });

  const deliveriesQuery = useQuery({
    queryKey: ["admin-webhook-deliveries", deliveriesTarget?.id],
    queryFn: () => fetchWebhookDeliveries(deliveriesTarget!.id, 100),
    enabled: isAdmin && Boolean(deliveriesTarget),
    retry: false,
  });

  const createMutation = useMutation({
    mutationFn: () => {
      const trimmedName = name.trim();
      if (!trimmedName || trimmedName.length > 120) {
        throw new Error("名称长度必须为 1-120 个字符");
      }
      const trimmedUrl = url.trim();
      try {
        const parsed = new URL(trimmedUrl);
        if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
          throw new Error("invalid protocol");
        }
      } catch {
        throw new Error("目标 URL 必须为有效的 http/https 地址");
      }
      const resolved = resolveWebhookEvents(selectedEvents, customEvents);
      if (resolved.error || !resolved.events) {
        throw new Error(resolved.error ?? "订阅事件无效");
      }
      const trimmedSecret = customSecret.trim();
      if (trimmedSecret && (trimmedSecret.length < 8 || trimmedSecret.length > 256)) {
        throw new Error("自定义签名密钥长度必须为 8-256 个字符");
      }
      return createAdminWebhook({
        name: trimmedName,
        url: trimmedUrl,
        events: resolved.events,
        secret: trimmedSecret || null,
      });
    },
    onSuccess: async (result) => {
      setCreatedReveal(result);
      setCopiedSecret(false);
      setCreateOpen(false);
      setName("");
      setUrl("");
      setSelectedEvents(["*"]);
      setCustomEvents("");
      setCustomSecret("");
      setFormError(null);
      toast.notify("Webhook 已创建", "success");
      await queryClient.invalidateQueries({ queryKey: ["admin-webhooks"] });
    },
    onError: (error) => {
      setFormError(error.message);
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (webhookId: string) => deleteAdminWebhook(webhookId),
    onSuccess: async () => {
      const deletedId = deleteTarget?.id;
      setDeleteTarget(null);
      if (deliveriesTarget && deliveriesTarget.id === deletedId) {
        setDeliveriesTarget(null);
      }
      toast.notify("Webhook 已删除", "success");
      await queryClient.invalidateQueries({ queryKey: ["admin-webhooks"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  function toggleEventPreset(pattern: string) {
    setFormError(null);
    setSelectedEvents((current) =>
      current.includes(pattern)
        ? current.filter((item) => item !== pattern)
        : [...current, pattern],
    );
  }

  function handleCreateSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (createMutation.isPending) return;
    setFormError(null);
    createMutation.mutate();
  }

  async function copySecret() {
    if (!createdReveal) return;
    try {
      await navigator.clipboard.writeText(createdReveal.secret);
      setCopiedSecret(true);
      toast.notify("已复制签名密钥", "success");
      window.setTimeout(() => setCopiedSecret(false), 1500);
    } catch {
      toast.notify("复制失败，请手动复制签名密钥", "error");
    }
  }

  if (authMe.isPending) {
    return (
      <section className="page-stack">
        <p className="settings-note">正在验证权限…</p>
      </section>
    );
  }

  if (!isAdmin) {
    return (
      <div className="empty-state">
        <div className="empty-icon" aria-hidden="true">
          <ShieldAlert size={30} />
        </div>
        <h2>需要平台管理员权限</h2>
        <p>当前账户无权访问管理后台。</p>
        <Link className="button primary" to="/files">
          返回文件
        </Link>
      </div>
    );
  }

  const webhooks = webhooksQuery.data ?? [];

  return (
    <section className="page-stack" aria-labelledby="admin-webhooks-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Admin</p>
          <h1 id="admin-webhooks-title">Webhook</h1>
          <p className="page-desc">
            配置租户事件回调端点、签名密钥与投递记录排查。仅平台管理员可管理。
          </p>
        </div>
        <div className="activity-actions">
          <button
            className="button secondary"
            type="button"
            disabled={webhooksQuery.isFetching}
            onClick={() => void webhooksQuery.refetch()}
          >
            <RefreshCw size={16} className={webhooksQuery.isFetching ? "spin" : ""} />
            刷新
          </button>
          <button
            className="button primary"
            type="button"
            onClick={() => {
              setFormError(null);
              setCreateOpen(true);
            }}
          >
            <Plus size={16} />
            新建 Webhook
          </button>
        </div>
      </header>
      <AdminNav />

      {createdReveal ? (
        <article
          className="settings-card webhook-secret-card"
          data-testid="webhook-secret-reveal"
          role="status"
        >
          <div className="settings-card-head">
            <div>
              <h2>已创建 Webhook：{createdReveal.webhook.name}</h2>
              <p>签名密钥仅显示一次，关闭后无法再次查看，请妥善保存。</p>
            </div>
          </div>
          <div className="token-reveal-wrap">
            <code className="token-reveal" data-testid="webhook-secret-value">
              {createdReveal.secret}
            </code>
            <button className="button secondary" type="button" onClick={() => void copySecret()}>
              {copiedSecret ? <Check size={16} /> : <Copy size={16} />}
              复制 Secret
            </button>
          </div>
          <div className="dialog-actions">
            <button
              className="button primary"
              type="button"
              onClick={() => setCreatedReveal(null)}
            >
              我已保存，关闭
            </button>
          </div>
        </article>
      ) : null}

      <article className="settings-card">
        <div className="settings-card-head">
          <div className="settings-icon">
            <Webhook size={20} />
          </div>
          <div>
            <h2>租户 Webhook 端点</h2>
            <p>支持 * 或前缀通配模式订阅文件、文件夹、共享、文件请求与配额事件</p>
          </div>
        </div>

        {webhooksQuery.isPending ? (
          <p className="settings-note">正在加载 Webhook 列表…</p>
        ) : webhooksQuery.isError ? (
          <div className="empty-state compact-empty" role="alert">
            <p className="form-error">{webhooksQuery.error.message}</p>
            <button
              className="button secondary compact"
              type="button"
              onClick={() => void webhooksQuery.refetch()}
            >
              重试
            </button>
          </div>
        ) : webhooks.length === 0 ? (
          <p className="workspace-notice">尚未配置租户 Webhook。</p>
        ) : (
          <div className="simple-table-wrap">
            <table className="simple-table">
              <thead>
                <tr>
                  <th>名称</th>
                  <th>目标 URL</th>
                  <th>订阅事件</th>
                  <th>状态</th>
                  <th>创建时间</th>
                  <th>操作</th>
                </tr>
              </thead>
              <tbody>
                {webhooks.map((hook) => (
                  <tr key={hook.id}>
                    <td>
                      <strong>{hook.name}</strong>
                    </td>
                    <td className="webhook-url-cell">
                      <code title={hook.url}>{hook.url}</code>
                    </td>
                    <td>
                      <div className="webhook-events-list">
                        {hook.events.map((pattern) => (
                          <span key={pattern} className="webhook-event-tag">
                            {pattern}
                          </span>
                        ))}
                      </div>
                    </td>
                    <td>
                      <span
                        className={`status-pill ${
                          hook.enabled ? "status-active" : "status-revoked"
                        }`}
                      >
                        {hook.enabled ? "启用" : "已停用"}
                      </span>
                    </td>
                    <td>{formatDate(hook.createdAt)}</td>
                    <td>
                      <div className="row-actions">
                        <button
                          className="button ghost compact"
                          type="button"
                          aria-label={`查看投递记录 ${hook.name}`}
                          onClick={() => setDeliveriesTarget(hook)}
                        >
                          <History size={14} />
                          投递记录
                        </button>
                        <button
                          className="text-button danger-text"
                          type="button"
                          aria-label={`删除 Webhook ${hook.name}`}
                          onClick={() => {
                            deleteMutation.reset();
                            setDeleteTarget(hook);
                          }}
                        >
                          <Trash2 size={14} />
                          删除
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </article>

      <Dialog.Root
        open={createOpen}
        onOpenChange={(next) => {
          if (!next && !createMutation.isPending) setCreateOpen(false);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>新建 Webhook</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            <p className="dialog-description">
              默认自动生成随机签名密钥；创建成功后仅展示一次。
            </p>
            <form className="dialog-form" onSubmit={handleCreateSubmit}>
              <label>
                <span>名称</span>
                <input
                  aria-label="Webhook 名称"
                  maxLength={120}
                  required
                  value={name}
                  placeholder="例如：审计同步服务"
                  onChange={(event) => setName(event.target.value)}
                  autoFocus
                />
              </label>
              <label>
                <span>目标 URL</span>
                <input
                  aria-label="目标 URL"
                  type="url"
                  required
                  value={url}
                  placeholder="https://example.com/webhooks/cloudfile"
                  onChange={(event) => setUrl(event.target.value)}
                />
              </label>
              <div className="file-request-mime-section">
                <span className="field-label">订阅事件</span>
                <div className="file-request-preset-grid" role="group" aria-label="订阅事件预设">
                  {EVENT_PRESETS.map((preset) => {
                    const checked = selectedEvents.includes(preset.pattern);
                    return (
                      <label
                        key={preset.pattern}
                        className={`file-request-preset-chip${checked ? " active" : ""}`}
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => toggleEventPreset(preset.pattern)}
                        />
                        <span>{preset.label}</span>
                      </label>
                    );
                  })}
                </div>
                <textarea
                  aria-label="自定义订阅事件"
                  rows={2}
                  placeholder="可选，逗号或换行分隔，例如 file.created, share.revoked"
                  value={customEvents}
                  onChange={(event) => {
                    setFormError(null);
                    setCustomEvents(event.target.value);
                  }}
                />
              </div>
              <label>
                <span>自定义签名密钥（可选）</span>
                <input
                  aria-label="自定义签名密钥（可选）"
                  type="password"
                  autoComplete="new-password"
                  placeholder="留空自动生成；填写需 8-256 位"
                  value={customSecret}
                  onChange={(event) => {
                    setFormError(null);
                    setCustomSecret(event.target.value);
                  }}
                />
              </label>
              {formError ? (
                <p className="form-error" role="alert">
                  {formError}
                </p>
              ) : null}
              <div className="dialog-actions">
                <Dialog.Close asChild>
                  <button
                    className="button secondary"
                    type="button"
                    disabled={createMutation.isPending}
                  >
                    取消
                  </button>
                </Dialog.Close>
                <button
                  className="button primary"
                  type="submit"
                  disabled={createMutation.isPending}
                >
                  {createMutation.isPending ? "创建中…" : "创建 Webhook"}
                </button>
              </div>
            </form>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root
        open={Boolean(deliveriesTarget)}
        onOpenChange={(next) => {
          if (!next) setDeliveriesTarget(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>
                投递记录：{deliveriesTarget?.name ?? ""}
              </Dialog.Title>
              <div className="activity-actions">
                <button
                  className="button secondary compact"
                  type="button"
                  disabled={deliveriesQuery.isFetching}
                  onClick={() => void deliveriesQuery.refetch()}
                >
                  <RefreshCw size={14} className={deliveriesQuery.isFetching ? "spin" : ""} />
                  刷新
                </button>
                <Dialog.Close asChild>
                  <button className="icon-button" type="button" aria-label="关闭">
                    <X size={18} />
                  </button>
                </Dialog.Close>
              </div>
            </div>
            {deliveriesTarget ? (
              <p className="dialog-description">
                <code>{deliveriesTarget.url}</code>
              </p>
            ) : null}

            {deliveriesQuery.isPending ? (
              <p className="settings-note">正在加载投递记录…</p>
            ) : deliveriesQuery.isError ? (
              <p className="form-error" role="alert">
                {deliveriesQuery.error.message}
              </p>
            ) : (deliveriesQuery.data ?? []).length === 0 ? (
              <p className="workspace-notice">暂无投递记录。</p>
            ) : (
              <div className="delivery-list">
                {(deliveriesQuery.data ?? []).map((delivery) => (
                  <div key={delivery.id} className="delivery-card">
                    <div className="delivery-card-head">
                      <code>{delivery.eventAction}</code>
                      <span className={`status-pill ${deliveryStatusClass(delivery.status)}`}>
                        {delivery.status}
                      </span>
                    </div>
                    <div className="delivery-meta cell-muted">
                      <span>尝试 {delivery.attempts} 次</span>
                      <span>HTTP {delivery.lastStatusCode ?? "—"}</span>
                      <span>创建 {formatDate(delivery.createdAt)}</span>
                      {delivery.deliveredAt ? (
                        <span>完成 {formatDate(delivery.deliveredAt)}</span>
                      ) : null}
                    </div>
                    {delivery.lastError ? (
                      <p className="form-error">{delivery.lastError}</p>
                    ) : null}
                    <details className="delivery-payload-details">
                      <summary>查看 Payload</summary>
                      <pre className="delivery-payload-pre">
                        {formatPayload(delivery.payload)}
                      </pre>
                    </details>
                  </div>
                ))}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="删除 Webhook"
        description={
          deleteTarget ? (
            <p>
              确定删除 <strong>{deleteTarget.name}</strong> 吗？后续事件将不再投递到{" "}
              <code>{deleteTarget.url}</code>。
            </p>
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
