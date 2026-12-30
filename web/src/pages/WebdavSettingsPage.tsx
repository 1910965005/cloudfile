import { getPlatform } from "../platform";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  ArrowLeft,
  Check,
  Copy,
  KeyRound,
  RefreshCw,
  Server,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { type FormEvent, useState } from "react";

import { createApiToken } from "../api/auth";
import { fetchCapabilities } from "../api/system";
import { fetchSpaces } from "../api/workspace";
import { SettingsNav } from "../components/SettingsNav";
import { useToast } from "../app/ToastProvider";
import { formatBytes } from "../format";

const PROPFIND_BODY =
  '<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:displayname/></d:prop></d:propfind>';

const scopeLabels: Record<string, string> = {
  "spaces:read": "读取空间与文件（浏览/下载）",
  "spaces:write": "写入空间与文件（上传/修改/删除）",
};

type CheckState =
  | { kind: "idle"; message: string }
  | { kind: "checking"; message: string }
  | { kind: "success"; message: string }
  | { kind: "error"; message: string };

export function WebdavSettingsPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const capabilitiesQuery = useQuery({
    queryKey: ["system-capabilities"],
    queryFn: fetchCapabilities,
    retry: false,
  });
  const enabled = capabilitiesQuery.data?.webdav.enabled ?? false;
  const spacesQuery = useQuery({
    queryKey: ["spaces"],
    queryFn: fetchSpaces,
    enabled,
    retry: false,
  });

  const [tokenName, setTokenName] = useState("webdav-device");
  const [tokenScopes, setTokenScopes] = useState<string[]>([
    "spaces:read",
    "spaces:write",
  ]);
  const [tokenExpires, setTokenExpires] = useState("");
  const [createdToken, setCreatedToken] = useState<string | null>(null);
  const [checkToken, setCheckToken] = useState("");
  const [checkState, setCheckState] = useState<CheckState>({
    kind: "idle",
    message: "使用 API Token 对 /dav/me 发起 PROPFIND 探测，验证网关、端点与凭据。",
  });
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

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
      setCheckToken(created.token);
      setCheckState({
        kind: "idle",
        message: "Token 已创建，可点击“检查连接”验证 WebDAV 端点。",
      });
      toast.notify("WebDAV API Token 已创建", "success");
      await queryClient.invalidateQueries({ queryKey: ["api-tokens"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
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

  async function copyText(key: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedKey(key);
      toast.notify("已复制", "success");
      window.setTimeout(() => setCopiedKey((current) => (current === key ? null : current)), 1500);
    } catch {
      toast.notify("复制失败，请手动选择复制", "error");
    }
  }

  async function runConnectionCheck() {
    const token = checkToken.trim();
    if (!token) {
      setCheckState({ kind: "error", message: "请输入要检查的 API Token。" });
      return;
    }
    setCheckState({ kind: "checking", message: "正在通过 WebDAV 网关认证并读取 /dav/me/…" });
    try {
      const platform = getPlatform();
      const response = await platform.transport.fetch(
        new URL("/dav/me/", platform.environment.origin()).toString(),
        {
          method: "PROPFIND",
          headers: {
            Authorization: `Bearer ${token}`,
            "Content-Type": "application/xml",
            Depth: "0",
          },
          body: PROPFIND_BODY,
        },
      );
      if (response.status === 207) {
        const body = await response.text();
        const ok =
          body.includes("<d:collection") || body.includes(":collection");
        setCheckState(
          ok
            ? {
                kind: "success",
                message: "连接成功：已通过 WebDAV 网关认证并读取个人空间（207 Multi-Status）。",
              }
            : {
                kind: "success",
                message:
                  "连接成功：WebDAV 网关返回 207 Multi-Status，但响应中未包含集合属性，请检查客户端兼容性。",
              },
        );
      } else if (response.status === 401) {
        setCheckState({
          kind: "error",
          message: "认证失败（401）：Token 无效、已撤销或已过期；请重新创建 Token。",
        });
      } else if (response.status === 403) {
        setCheckState({
          kind: "error",
          message: "权限不足（403）：Token 缺少 spaces:read scope。",
        });
      } else if (response.status === 404) {
        setCheckState({
          kind: "error",
          message: "端点不存在（404）：反向代理可能未挂载 /dav/ 或网关未启动。",
        });
      } else if (response.status === 429) {
        setCheckState({
          kind: "error",
          message: "请求过于频繁（429）：请稍后重试或检查网关限流配置。",
        });
      } else {
        setCheckState({
          kind: "error",
          message: `连接检查失败（HTTP ${response.status}）：请查看网关就绪状态与管理员日志。`,
        });
      }
    } catch (error) {
      setCheckState({
        kind: "error",
        message: `无法连接到 /dav/：${error instanceof Error ? error.message : "网络错误"}。请检查 HTTPS 证书、反向代理与网关状态。`,
      });
    }
  }

  const origin = getPlatform().environment.origin();
  const webdav = capabilitiesQuery.data?.webdav;
  const meUrl = webdav ? `${origin}${webdav.endpoints.me}` : "";
  const spacesTemplate = webdav ? `${origin}${webdav.endpoints.spaces}` : "";
  const curlExample = webdav
    ? `curl -fsS -u "用户名:API_TOKEN" -X PROPFIND \\\n  -H "Depth: 0" \\\n  --data '${PROPFIND_BODY}' \\\n  "${meUrl}/"`
    : "";

  return (
    <section className="page-stack" aria-labelledby="webdav-settings-title">
      <SettingsNav />
      <header className="page-header">
        <div>
          <p className="eyebrow">Settings · WebDAV</p>
          <h1 id="webdav-settings-title">WebDAV 连接</h1>
          <p className="page-desc">
            使用 WebDAV 客户端挂载个人空间或指定团队空间；认证使用 API Token，不接受浏览器 Cookie。
          </p>
        </div>
        <Link className="button secondary" to="/settings">
          <ArrowLeft size={16} />
          返回设置
        </Link>
      </header>

      {capabilitiesQuery.isPending ? (
        <article className="settings-card">
          <p className="settings-note">正在读取部署 WebDAV 能力状态…</p>
        </article>
      ) : capabilitiesQuery.isError ? (
        <article className="settings-card" role="alert">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Server size={20} />
            </div>
            <div>
              <h2>无法获取 WebDAV 状态</h2>
              <p className="form-error">{capabilitiesQuery.error.message}</p>
            </div>
          </div>
          <div className="dialog-actions">
            <button
              className="button primary"
              type="button"
              onClick={() => capabilitiesQuery.refetch()}
            >
              <RefreshCw size={16} />
              重试
            </button>
          </div>
        </article>
      ) : !enabled ? (
        <article className="settings-card wide" data-testid="webdav-disabled">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Server size={20} />
            </div>
            <div>
              <h2>当前部署未启用 WebDAV 网关</h2>
              <p>
                服务端 capabilities 报告 WebDAV 未启用（独立 <code>cloudfile-dav</code>{" "}
                服务未启动、未就绪或未在 API 中显式启用），因此不会显示连接地址或伪装连接成功。
              </p>
            </div>
          </div>
          <p className="settings-note">
            请联系管理员启动 <code>cloudfile-dav</code> 服务，在反向代理中挂载{" "}
            <code>/dav/</code>，并在 API 环境中设置{" "}
            <code>CLOUDFILE_DAV_ENABLED=true</code> 与{" "}
            <code>CLOUDFILE_DAV_INTERNAL_URL</code>。详细步骤见运维/部署文档与{" "}
            <code>docs/wiki/WebDAV-Guide.md</code>。
          </p>
          <p className="settings-note">
            当前仍可使用 API Token 访问 REST API；WebDAV 网关不可用不影响文件、共享与回收站功能。
          </p>
        </article>
      ) : (
        <>
          <article className="settings-card wide">
            <div className="settings-card-head">
              <div className="settings-icon">
                <Server size={20} />
              </div>
              <div>
                <h2>连接地址</h2>
                <p>
                  网关已启用（挂载路径 <code>{webdav?.mountPath}</code>，单次上传上限{" "}
                  {webdav ? formatBytes(webdav.maxUploadBytes) : ""}）。地址使用当前站点 origin 生成。
                </p>
              </div>
            </div>
            <div className="webdav-endpoint-list">
              <div className="webdav-endpoint-row">
                <div>
                  <span className="card-label">个人空间</span>
                  <code data-testid="webdav-me-url">{meUrl || `${origin}/dav/me`}</code>
                </div>
                <button
                  className="button secondary compact"
                  type="button"
                  onClick={() => void copyText("me", `${meUrl}/`)}
                >
                  {copiedKey === "me" ? <Check size={14} /> : <Copy size={14} />}
                  复制
                </button>
              </div>
              <div className="webdav-endpoint-row">
                <div>
                  <span className="card-label">指定空间模板</span>
                  <code data-testid="webdav-spaces-template">
                    {spacesTemplate || `${origin}/dav/spaces/{spaceId}`}
                  </code>
                </div>
                <button
                  className="button secondary compact"
                  type="button"
                  onClick={() =>
                    void copyText("spaces", spacesTemplate || `${origin}/dav/spaces/{spaceId}`)
                  }
                >
                  {copiedKey === "spaces" ? <Check size={14} /> : <Copy size={14} />}
                  复制
                </button>
              </div>
              {(spacesQuery.data ?? []).map((space) => {
                const url = `${origin}/dav/spaces/${space.id}`;
                return (
                  <div className="webdav-endpoint-row" key={space.id}>
                    <div>
                      <span className="card-label">
                        {space.kind === "personal" ? "个人空间" : "团队空间"} · {space.name}
                      </span>
                      <code>{url}</code>
                    </div>
                    <button
                      className="button secondary compact"
                      type="button"
                      onClick={() => void copyText(`space-${space.id}`, `${url}/`)}
                    >
                      {copiedKey === `space-${space.id}` ? (
                        <Check size={14} />
                      ) : (
                        <Copy size={14} />
                      )}
                      复制
                    </button>
                  </div>
                );
              })}
            </div>
            <p className="settings-note">
              必须通过 HTTPS 访问公网域名；WebDAV 地址不接受浏览器 Cookie，只接受 API Token
              （Basic 密码或 Bearer）。删除操作会进入回收站；文件夹 COPY 当前为同步小目录拷贝。
            </p>
          </article>

          <div className="settings-grid">
            <article className="settings-card wide">
              <div className="settings-card-head">
                <div className="settings-icon">
                  <KeyRound size={20} />
                </div>
                <div>
                  <h2>认证方式与 Token</h2>
                  <p>
                    Basic 用户名填写你的显示名称、邮箱或本地用户名；密码填写 API Token（不是登录密码）。
                    Bearer 认证直接发送 API Token。
                  </p>
                </div>
              </div>
              <form className="dialog-form" onSubmit={handleCreateToken}>
                <label>
                  <span>Token 名称</span>
                  <input
                    aria-label="Token 名称"
                    type="text"
                    value={tokenName}
                    onChange={(event) => setTokenName(event.target.value)}
                    placeholder="webdav-device"
                  />
                </label>
                <fieldset className="scope-fieldset">
                  <legend>Scope（建议同时选择读取与写入）</legend>
                  {(webdav?.tokenScopes ?? ["spaces:read", "spaces:write"]).map((scope) => (
                    <label key={scope} className="scope-option">
                      <input
                        type="checkbox"
                        checked={tokenScopes.includes(scope)}
                        onChange={() => toggleScope(scope)}
                      />
                      <span>
                        <code>{scope}</code> · {scopeLabels[scope] ?? "访问空间"}
                      </span>
                    </label>
                  ))}
                </fieldset>
                <label>
                  <span>有效期（可选，留空为长期有效）</span>
                  <input
                    aria-label="Token 有效期"
                    type="datetime-local"
                    value={tokenExpires}
                    onChange={(event) => setTokenExpires(event.target.value)}
                  />
                </label>
                <div className="dialog-actions">
                  <button
                    className="button primary"
                    type="submit"
                    disabled={createTokenMutation.isPending}
                  >
                    <KeyRound size={16} />
                    {createTokenMutation.isPending ? "创建中…" : "创建 WebDAV Token"}
                  </button>
                </div>
              </form>
              {createTokenMutation.isError ? (
                <p className="form-error" role="alert">
                  {createTokenMutation.error.message}
                </p>
              ) : null}
              {createdToken ? (
                <div className="webdav-created-token" data-testid="webdav-created-token">
                  <p className="dialog-hint">
                    新 Token 仅显示一次，请立即复制保存；请勿写入页面持久化存储或提交到版本库。
                  </p>
                  <div className="token-reveal-wrap">
                    <code className="token-reveal">{createdToken}</code>
                    <button
                      className="button secondary"
                      type="button"
                      onClick={() => void copyText("created-token", createdToken)}
                    >
                      {copiedKey === "created-token" ? (
                        <Check size={16} />
                      ) : (
                        <Copy size={16} />
                      )}
                      复制
                    </button>
                  </div>
                </div>
              ) : null}
              <p className="settings-note">
                建议为每台设备单独创建 Token，命名如 <code>webdav-laptop</code>，以便随时撤销。
                Token 可在 <Link to="/settings">设置页</Link> 的 API Token 列表中查看和撤销。
              </p>
            </article>

            <article className="settings-card wide">
              <div className="settings-card-head">
                <div className="settings-icon">
                  <ShieldCheck size={20} />
                </div>
                <div>
                  <h2>连接检查</h2>
                  <p>
                    使用 Token 发送只读 PROPFIND Depth: 0 请求验证网关与认证；Token 仅保存在当前页面内存。
                  </p>
                </div>
              </div>
              <div className="dialog-form">
                <label>
                  <span>用于检查的 API Token</span>
                  <input
                    aria-label="用于检查的 API Token"
                    type="password"
                    autoComplete="off"
                    value={checkToken}
                    onChange={(event) => setCheckToken(event.target.value)}
                    placeholder="创建 Token 后会自动填入，也可粘贴已有只读 Token"
                  />
                </label>
                <div className="dialog-actions">
                  <button
                    className="button primary"
                    type="button"
                    disabled={checkState.kind === "checking"}
                    onClick={() => void runConnectionCheck()}
                  >
                    <Terminal size={16} />
                    {checkState.kind === "checking" ? "检查中…" : "检查连接"}
                  </button>
                </div>
              </div>
              {checkState.kind !== "idle" ? (
                <p
                  className={
                    checkState.kind === "success"
                      ? "settings-note webdav-check-success"
                      : checkState.kind === "error"
                        ? "form-error"
                        : "settings-note"
                  }
                  role={checkState.kind === "error" ? "alert" : "status"}
                >
                  {checkState.message}
                </p>
              ) : (
                <p className="settings-note">{checkState.message}</p>
              )}
            </article>
          </div>

          <article className="settings-card wide">
            <div className="settings-card-head">
              <div className="settings-icon">
                <Terminal size={20} />
              </div>
              <div>
                <h2>客户端配置示例</h2>
                <p>所有示例均使用上面显示的个人空间地址与 API Token 作为密码。</p>
              </div>
            </div>
            <div className="webdav-guide-grid">
              <details className="webdav-guide" open>
                <summary>Windows 文件资源管理器</summary>
                <ol>
                  <li>此电脑 → 映射网络驱动器（或添加网络位置）</li>
                  <li>文件夹地址填写 <code>{meUrl}/</code></li>
                  <li>勾选“使用其他凭据连接”，用户名填显示名称/邮箱，密码填 API Token</li>
                  <li>等待映射完成后即可浏览、上传、重命名和删除</li>
                </ol>
              </details>
              <details className="webdav-guide" open>
                <summary>macOS Finder</summary>
                <ol>
                  <li>Finder → 前往 → 连接服务器（⌘K）</li>
                  <li>输入 <code>{meUrl}/</code></li>
                  <li>选择注册用户，填写显示名称/邮箱与 API Token</li>
                  <li>挂载后可浏览和拖放文件</li>
                </ol>
              </details>
              <details className="webdav-guide" open>
                <summary>rclone</summary>
                <pre>{`rclone config
# Storage: webdav
# url: ${meUrl}/
# vendor: other
# user: <显示名称或邮箱>
# pass: <API Token>`}</pre>
              </details>
              <details className="webdav-guide">
                <summary>Cyberduck / Office</summary>
                <p>
                  新建 WebDAV (HTTPS) 连接，服务器填写 <code>{meUrl}/</code>，用户名与密码规则同上。
                  Office 通过已挂载位置打开/保存文件时会使用 LOCK/UNLOCK 排他锁与临时文件。
                </p>
              </details>
              <details className="webdav-guide">
                <summary>curl 探测</summary>
                <pre>{curlExample}</pre>
                <p className="settings-note">
                  也可使用 <code>-H "Authorization: Bearer API_TOKEN"</code> 替代 Basic。
                </p>
              </details>
            </div>
          </article>

          <article className="settings-card wide">
            <div className="settings-card-head">
              <div className="settings-icon">
                <ShieldCheck size={20} />
              </div>
              <div>
                <h2>安全与行为提示</h2>
                <p>WebDAV 与网页共享相同的空间权限、配额、版本和回收站策略。</p>
              </div>
            </div>
            <ul className="webdav-safety-list">
              <li>必须使用 HTTPS；不要在公共电脑或不可信网络保存凭据。</li>
              <li>只使用 API Token，不要使用登录密码；Token 泄露后立即在设置页撤销。</li>
              <li>只读 Token 或 viewer 角色只能浏览/下载；写入需要 <code>spaces:write</code> 与 editor+ 权限。</li>
              <li>覆盖已有文件会按版本策略生成新版本；旧版本目前同样计入空间配额。</li>
              <li>删除的文件进入回收站，可在回收站恢复或永久删除；配额不足时写入返回 507。</li>
              <li>文件被 LOCK 时其他客户端写入返回 423；关闭占用客户端或等待锁过期后可继续。</li>
            </ul>
          </article>
        </>
      )}
    </section>
  );
}
