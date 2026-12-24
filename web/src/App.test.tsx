import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import App from "./App";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

const readySystem = {
  name: "cloudfile",
  version: "0.1.0",
  apiVersion: "v1",
  instanceId: "019b0000-0000-7000-8000-000000000001",
};

const readyHealth = { status: "ready", database: "ok", storage: "ok" };

const defaultAuthConfig = {
  localAdminEnabled: true,
  oidcProviders: [],
  emergencyModeActive: false,
};

const anonymousMe = {
  error: { code: "unauthenticated", message: "authentication is required" },
};

type RequestHandler = (
  request: Request,
) => Response | undefined | Promise<Response | undefined>;

function mockApi(handler?: RequestHandler) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request =
        input instanceof Request
          ? input
          : new Request(input instanceof URL ? input.href : input, init);
      const custom = await handler?.(request);
      if (custom) {
        return custom;
      }
      const url = new URL(request.url);
      if (url.pathname === "/api/v1/system/info") {
        return jsonResponse(readySystem);
      }
      if (url.pathname === "/readyz") {
        return jsonResponse(readyHealth);
      }
      if (url.pathname === "/api/v1/auth/config") {
        return jsonResponse(defaultAuthConfig);
      }
      if (url.pathname === "/api/v1/auth/me") {
        return jsonResponse(anonymousMe, 401);
      }
      if (url.pathname === "/api/v1/spaces") {
        return jsonResponse([]);
      }
      return new Response(null, { status: 404 });
    }),
  );
}

function renderApp() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <App />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("App", () => {
  it("shows ready when API and PostgreSQL respond", async () => {
    mockApi();

    renderApp();

    expect(await screen.findByText("控制面就绪")).toBeInTheDocument();
    expect(await screen.findByText("ready")).toBeInTheDocument();
    expect(screen.getAllByText("ok")).toHaveLength(2);
    expect(screen.getByText("对象存储")).toBeInTheDocument();
  });

  it("reports object storage as not ready when PostgreSQL is ready", async () => {
    mockApi((request) => {
      if (new URL(request.url).pathname === "/readyz") {
        return jsonResponse(
          { status: "not_ready", database: "ok", storage: "unavailable" },
          503,
        );
      }
    });

    renderApp();

    expect(await screen.findByText("对象存储未就绪")).toBeInTheDocument();
  });

  it("stays not ready when PostgreSQL is unavailable", async () => {
    mockApi((request) => {
      if (new URL(request.url).pathname === "/readyz") {
        return jsonResponse(
          { status: "not_ready", database: "unavailable", storage: "ok" },
          503,
        );
      }
    });

    renderApp();

    expect(await screen.findByText("数据库未就绪")).toBeInTheDocument();
  });

  it("renders OIDC providers and logs in a local administrator", async () => {
    const user = {
      id: "019b0000-0000-7000-8000-000000000010",
      tenantId: "019b0000-0000-7000-8000-000000000020",
      displayName: "Root Admin",
      email: "admin@cloudfile.local",
      status: "active",
      isPlatformAdmin: true,
      createdAt: "2026-01-01T00:00:00Z",
      updatedAt: "2026-01-01T00:00:00Z",
    };
    let loggedIn = false;
    let submitted: unknown = null;
    mockApi(async (request) => {
      const url = new URL(request.url);
      if (url.pathname === "/api/v1/auth/config") {
        return jsonResponse({
          localAdminEnabled: true,
          oidcProviders: [{ slug: "dex", issuer: "http://127.0.0.1:5556/dex" }],
          emergencyModeActive: false,
        });
      }
      if (url.pathname === "/api/v1/auth/me") {
        if (!loggedIn) {
          return jsonResponse(anonymousMe, 401);
        }
        return jsonResponse({
          user,
          method: "local_admin",
          sessionId: "019b0000-0000-7000-8000-000000000030",
          emergencyModeId: null,
        });
      }
      if (url.pathname === "/api/v1/auth/local/login" && request.method === "POST") {
        submitted = await request.json();
        loggedIn = true;
        return jsonResponse({
          user,
          method: "local_admin",
          sessionId: "019b0000-0000-7000-8000-000000000030",
          emergencyModeId: null,
        });
      }
    });

    renderApp();

    const oidcLink = await screen.findByRole("link", { name: "使用 dex 登录" });
    expect(oidcLink).toHaveAttribute("href", "/api/v1/auth/oidc/dex/login");

    fireEvent.change(screen.getByLabelText("用户名"), { target: { value: "root.admin" } });
    fireEvent.change(screen.getByLabelText("密码"), {
      target: { value: "stage1-admin-password" },
    });
    fireEvent.click(screen.getByRole("button", { name: "登录" }));

    expect(await screen.findByText("当前登录状态")).toBeInTheDocument();
    expect(screen.getAllByText("Root Admin").length).toBeGreaterThan(0);
    expect(screen.getByText(/平台管理员/)).toBeInTheDocument();
    expect(submitted).toEqual({
      username: "root.admin",
      password: "stage1-admin-password",
    });
  });

  it("shows the current user and signs out", async () => {
    const user = {
      id: "019b0000-0000-7000-8000-000000000010",
      tenantId: "019b0000-0000-7000-8000-000000000020",
      displayName: "Dex Admin",
      email: "admin@cloudfile.local",
      status: "active",
      isPlatformAdmin: false,
      createdAt: "2026-01-01T00:00:00Z",
      updatedAt: "2026-01-01T00:00:00Z",
    };
    let loggedIn = true;
    mockApi((request) => {
      const url = new URL(request.url);
      if (url.pathname === "/api/v1/auth/config") {
        return jsonResponse({
          localAdminEnabled: true,
          oidcProviders: [],
          emergencyModeActive: true,
        });
      }
      if (url.pathname === "/api/v1/auth/me") {
        if (!loggedIn) {
          return jsonResponse(anonymousMe, 401);
        }
        return jsonResponse({
          user,
          method: "oidc",
          sessionId: "019b0000-0000-7000-8000-000000000031",
          emergencyModeId: null,
        });
      }
      if (url.pathname === "/api/v1/auth/logout" && request.method === "POST") {
        loggedIn = false;
        return new Response(null, { status: 204 });
      }
    });

    renderApp();

    expect(await screen.findByText("当前登录状态")).toBeInTheDocument();
    expect(screen.getAllByText("Dex Admin").length).toBeGreaterThan(0);
    expect(screen.getByText("OIDC")).toBeInTheDocument();
    expect(await screen.findByText("应急模式当前处于激活状态。")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "退出登录" }));

    expect(await screen.findByRole("button", { name: "登录" })).toBeInTheDocument();
    expect(screen.queryByText("当前登录状态")).not.toBeInTheDocument();
  });
});
