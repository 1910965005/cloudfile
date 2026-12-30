import { browserCapabilities } from "./browser";
import type { PlatformProvider } from "./types";

interface FakePlatformOptions {
  session?: unknown;
  fetch?: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;
}

export function createFakePlatform(options: FakePlatformOptions = {}): PlatformProvider {
  let session = options.session ?? null;
  const fetchImpl =
    options.fetch ??
    (async () =>
      new Response("{}", {
        status: 200,
        headers: { "Content-Type": "application/json" },
      }));
  const origin = "http://cloudfile.test";
  return {
    transport: { fetch: fetchImpl },
    capabilities: { ...browserCapabilities(), runtime: "web" },
    environment: {
      runtime: "web",
      origin: () => origin,
      baseUrl: () => origin,
      serviceWorkerEnabled: () => false,
      registerServiceWorker: () => {},
    },
    files: { openExternal: () => {} },
    media: {
      mediaUrl: (path) => new URL(path, origin).toString(),
      publicShareUrl: (token) => `${origin}/s/${token}`,
      publicShareDownloadUrl: (token) => `${origin}/s/${token}/download`,
    },
    auth: {
      getAuthConfig: async () => ({ localEnabled: false, oidcProviders: [] }),
      getSession: async () => session,
      localLogin: async () => {
        session = { user: null, method: "local_admin" };
        return session;
      },
      logout: async () => {
        session = null;
      },
      oidcLoginUrl: (slug) =>
        `/api/v1/auth/oidc/${encodeURIComponent(slug)}/login`,
      lookupDeviceAuthorization: async () => ({
        userCode: "TEST-CODE",
        clientName: "fake",
        scopes: [],
        approved: false,
        denied: false,
        expired: false,
      }),
      approveDeviceAuthorization: async () => "approved",
      denyDeviceAuthorization: async () => "denied",
    },
  };
}
