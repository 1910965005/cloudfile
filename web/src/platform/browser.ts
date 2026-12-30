import type {
  PlatformCapabilities,
  PlatformProvider,
  PlatformRuntime,
} from "./types";

function parsePayload(payload: unknown, status: number, prefix: string): string {
  if (typeof payload === "object" && payload !== null && "error" in payload) {
    const detail = (payload as { error?: { message?: string } }).error;
    if (detail?.message) return detail.message;
  }
  return `${prefix}（HTTP ${status}）`;
}

async function parseJsonResponse(response: Response): Promise<unknown> {
  const text = await response.text();
  if (!text) return null;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}

export function browserCapabilities(): PlatformCapabilities {
  return {
    localFileAccess: false,
    offline: false,
    nativeSave: false,
    nativeDragDrop: false,
    streamingMedia: true,
    backgroundSync: false,
    notifications: false,
    serviceWorker: true,
    runtime: "web",
  };
}

interface BrowserPlatformOptions {
  origin?: string;
  fetch?: typeof fetch;
  runtime?: PlatformRuntime;
}

export function createBrowserPlatform(options: BrowserPlatformOptions = {}): PlatformProvider {
  const runtime: PlatformRuntime = options.runtime ?? "web";
  const origin = () =>
    options.origin ?? (typeof window === "undefined" ? "" : window.location.origin);
  const fetchImpl = (input: RequestInfo | URL, init?: RequestInit) =>
    options.fetch ? options.fetch(input, init) : globalThis.fetch(input, init);
  const transport = { fetch: fetchImpl };

  async function requestJson(
    path: string,
    init: RequestInit | undefined,
    prefix: string,
  ): Promise<unknown> {
    const url = origin() ? new URL(path, origin()).toString() : path;
    const response = await transport.fetch(url, init);
    const payload = await parseJsonResponse(response);
    if (!response.ok) {
      throw new Error(parsePayload(payload, response.status, prefix));
    }
    return payload;
  }

  const capabilities = { ...browserCapabilities(), runtime };
  return {
    transport,
    capabilities,
    environment: {
      runtime,
      origin,
      baseUrl: origin,
      serviceWorkerEnabled: () =>
        import.meta.env.PROD &&
        typeof navigator !== "undefined" &&
        "serviceWorker" in navigator,
      registerServiceWorker: () => {
        if (
          !import.meta.env.PROD ||
          typeof window === "undefined" ||
          typeof navigator === "undefined" ||
          !("serviceWorker" in navigator)
        ) {
          return;
        }
        const register = () => {
          void navigator.serviceWorker.register("/sw.js").catch(() => {
            // PWA is optional; ignore registration failures in unsupported environments.
          });
        };
        if (document.readyState === "complete") {
          register();
        } else {
          window.addEventListener("load", register, { once: true });
        }
      },
    },
    files: {
      openExternal: (url: string) => {
        if (typeof window !== "undefined") {
          window.open(url, "_blank", "noopener,noreferrer");
        }
      },
    },
    media: {
      mediaUrl: (path: string) =>
        origin() ? new URL(path, origin()).toString() : path,
      publicShareUrl: (token: string) => `${origin()}/s/${token}`,
      publicShareDownloadUrl: (token: string) =>
        `${origin()}/s/${token}/download`,
    },
    auth: {
      getAuthConfig: async () => {
        const response = await transport.fetch(
          origin() ? new URL("/api/v1/auth/config", origin()).toString() : "/api/v1/auth/config",
        );
        const payload = await parseJsonResponse(response);
        if (!response.ok || !payload) {
          throw new Error(`认证配置请求失败（HTTP ${response.status}）`);
        }
        return payload;
      },
      getSession: async () => {
        const response = await transport.fetch(
          origin() ? new URL("/api/v1/auth/me", origin()).toString() : "/api/v1/auth/me",
        );
        if (response.status === 401) {
          return null;
        }
        const payload = await parseJsonResponse(response);
        if (!response.ok || !payload) {
          throw new Error(`当前用户请求失败（HTTP ${response.status}）`);
        }
        return payload;
      },
      localLogin: async (username: string, password: string) => {
        const response = await transport.fetch(
          origin() ? new URL("/api/v1/auth/local/login", origin()).toString() : "/api/v1/auth/local/login",
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ username, password }),
          },
        );
        const payload = await parseJsonResponse(response);
        if (!response.ok || !payload) {
          throw new Error(parsePayload(payload, response.status, "登录失败"));
        }
        return payload;
      },
      logout: async () => {
        const response = await transport.fetch(
          origin() ? new URL("/api/v1/auth/logout", origin()).toString() : "/api/v1/auth/logout",
          { method: "POST" },
        );
        if (!response.ok) {
          throw new Error(`退出登录失败（HTTP ${response.status}）`);
        }
      },
      oidcLoginUrl: (slug: string) =>
        `/api/v1/auth/oidc/${encodeURIComponent(slug)}/login`,
      lookupDeviceAuthorization: async (userCode: string) =>
        requestJson(
          `/api/v1/auth/device?user_code=${encodeURIComponent(userCode)}`,
          undefined,
          "读取设备授权请求失败",
        ),
      approveDeviceAuthorization: async (userCode: string) => {
        const payload = await requestJson(
          "/api/v1/auth/device/approve",
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ userCode }),
          },
          "批准设备登录失败",
        );
        return (payload as { status: string }).status;
      },
      denyDeviceAuthorization: async (userCode: string) => {
        const payload = await requestJson(
          "/api/v1/auth/device/deny",
          {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ userCode }),
          },
          "拒绝设备登录失败",
        );
        return (payload as { status: string }).status;
      },
    },
  };
}
