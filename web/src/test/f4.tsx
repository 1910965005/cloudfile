import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import { vi } from "vitest";

import App from "../App";

export interface MockRequest {
  url: URL;
  method: string;
  body: unknown;
}

export type MockFetchHandler = (
  request: MockRequest,
) => Response | Promise<Response> | undefined;

export function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

export function emptyResponse(status = 204): Response {
  return new Response(null, { status });
}

export const mockUser = {
  id: "019b0000-0000-7000-8000-000000000010",
  tenantId: "019b0000-0000-7000-8000-000000000001",
  displayName: "Mock User",
  email: "mock@example.test",
  status: "active",
  isPlatformAdmin: false,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
};

export const mockSpace = {
  id: "019b0000-0000-7000-8000-000000000101",
  tenantId: mockUser.tenantId,
  name: "Mock Space",
  description: "",
  kind: "personal",
  role: "owner",
  ownerUserId: mockUser.id,
  teamId: null,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
};

async function readRequestBody(request: Request): Promise<unknown> {
  if (request.method === "GET" || request.method === "HEAD") return null;
  const text = await request.text();
  if (!text) return null;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}

/**
 * Small fetch mock shared by independent F4 tests. Tests can override routes
 * through the handler; default routes cover the app shell/auth bootstrap.
 */
export function installF4Fetch(handler?: MockFetchHandler): MockRequest[] {
  const calls: MockRequest[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request =
        input instanceof Request
          ? input.clone()
          : new Request(input instanceof URL ? input.href : input, init);
      const url = new URL(request.url);
      const body = await readRequestBody(request);
      const record: MockRequest = { url, method: request.method, body };
      calls.push(record);
      const custom = await handler?.(record);
      if (custom) return custom;

      const path = url.pathname;
      if (path === "/api/v1/auth/me") {
        return jsonResponse({
          user: mockUser,
          method: "api_token",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      if (path === "/api/v1/spaces") return jsonResponse([mockSpace]);
      if (path === "/api/v1/tags/personal") return jsonResponse([]);
      if (path === "/api/v1/auth/config") {
        return jsonResponse({
          localAdminEnabled: true,
          oidcProviders: [],
          emergencyModeActive: false,
        });
      }
      if (path === "/api/v1/system/capabilities") {
        return jsonResponse({
          webdav: { enabled: false },
          rateLimitBackend: "memory",
          multiInstance: false,
          redisConfigured: false,
          totpEnabled: false,
          totpConfigured: false,
        });
      }
      if (path === "/api/v1/system/info") {
        return jsonResponse({
          name: "cloudfile",
          version: "0.8.1",
          apiVersion: "v1",
          instanceId: "019b0000-0000-7000-8000-000000000900",
        });
      }
      if (path === "/readyz") {
        return jsonResponse({ status: "ready", database: "ok", storage: "ok" });
      }
      return jsonResponse(
        { error: { code: "not_found", message: "resource not found" } },
        404,
      );
    }),
  );
  return calls;
}

export function renderAppAt(path: string) {
  window.history.replaceState({}, "", path);
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <App />
    </QueryClientProvider>,
  );
}
