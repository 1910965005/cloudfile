import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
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

const defaultAuthConfig: {
  localAdminEnabled: boolean;
  oidcProviders: Array<{ slug: string; issuer: string }>;
  emergencyModeActive: boolean;
} = {
  localAdminEnabled: true,
  oidcProviders: [],
  emergencyModeActive: false,
};

const anonymousMe = {
  error: { code: "unauthenticated", message: "authentication is required" },
};

const adminUser = {
  id: "019b0000-0000-7000-8000-000000000010",
  tenantId: "019b0000-0000-7000-8000-000000000020",
  displayName: "Root Admin",
  email: "admin@cloudfile.local",
  status: "active",
  isPlatformAdmin: true,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
};

const regularUser = { ...adminUser, displayName: "Dex User", isPlatformAdmin: false };

const now = "2026-12-24T10:00:00Z";

function makeSpace(role = "editor") {
  return {
    id: "019b0000-0000-7000-8000-000000000101",
    tenantId: adminUser.tenantId,
    name: "个人空间",
    description: "",
    kind: "personal",
    role,
    ownerUserId: adminUser.id,
    teamId: null,
    createdAt: now,
    updatedAt: now,
  };
}

const rootEntries = [
  {
    id: "019b0000-0000-7000-8000-000000000201",
    spaceId: "019b0000-0000-7000-8000-000000000101",
    parentId: null,
    kind: "folder",
    name: "项目资料",
    sizeBytes: null,
    contentType: null,
    createdBy: adminUser.id,
    createdAt: now,
    updatedAt: now,
  },
  {
    id: "019b0000-0000-7000-8000-000000000202",
    spaceId: "019b0000-0000-7000-8000-000000000101",
    parentId: null,
    kind: "file",
    name: "说明.txt",
    sizeBytes: 2048,
    contentType: "text/plain",
    createdBy: adminUser.id,
    createdAt: now,
    updatedAt: now,
  },
];

interface ApiOptions {
  user?: typeof adminUser | null;
  role?: string;
  authConfig?: typeof defaultAuthConfig;
  readiness?: { status: string; database: string; storage: string };
  readinessStatus?: number;
  operations?: (request: Request) => Response | undefined | Promise<Response | undefined>;
}

function mockApi(options: ApiOptions = {}) {
  const state = {
    loggedIn: options.user !== null,
    user: options.user ?? adminUser,
  };
  const readiness = options.readiness ?? readyHealth;

  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request =
        input instanceof Request
          ? input
          : new Request(input instanceof URL ? input.href : input, init);
      const custom = await options.operations?.(request);
      if (custom) {
        return custom;
      }
      const url = new URL(request.url);
      const path = url.pathname;

      if (path === "/api/v1/system/info") return jsonResponse(readySystem);
      if (path === "/readyz") return jsonResponse(readiness, options.readinessStatus ?? 200);
      if (path === "/api/v1/auth/config") {
        return jsonResponse(options.authConfig ?? defaultAuthConfig);
      }
      if (path === "/api/v1/auth/me") {
        if (!state.loggedIn) return jsonResponse(anonymousMe, 401);
        return jsonResponse({
          user: state.user,
          method: "local_admin",
          sessionId: "019b0000-0000-7000-8000-000000000030",
          emergencyModeId: null,
        });
      }
      if (path === "/api/v1/auth/local/login" && request.method === "POST") {
        state.loggedIn = true;
        return jsonResponse({
          user: state.user,
          method: "local_admin",
          sessionId: "019b0000-0000-7000-8000-000000000030",
          emergencyModeId: null,
        });
      }
      if (path === "/api/v1/auth/logout" && request.method === "POST") {
        state.loggedIn = false;
        return new Response(null, { status: 204 });
      }
      if (path === "/api/v1/spaces" && state.loggedIn) {
        return jsonResponse([makeSpace(options.role ?? "editor")]);
      }
      if (path === "/api/v1/spaces/019b0000-0000-7000-8000-000000000101/entries") {
        return jsonResponse(rootEntries);
      }
      if (path === "/api/v1/folders/019b0000-0000-7000-8000-000000000201") {
        return jsonResponse({
          id: "019b0000-0000-7000-8000-000000000201",
          tenantId: adminUser.tenantId,
          spaceId: "019b0000-0000-7000-8000-000000000101",
          parentId: null,
          name: "项目资料",
          createdBy: adminUser.id,
          createdAt: now,
          updatedAt: now,
        });
      }
      if (path === "/api/v1/folders/019b0000-0000-7000-8000-000000000201/entries") {
        return jsonResponse([
          {
            ...rootEntries[1],
            id: "019b0000-0000-7000-8000-000000000203",
            parentId: "019b0000-0000-7000-8000-000000000201",
            name: "方案.txt",
          },
        ]);
      }
      if (path === "/api/v1/admin/ops/summary") {
        return jsonResponse({
          tasks: { available: 2, leased: 1, completed: 10, dead: 1, cancelled: 0 },
          activeUploadSessions: 3,
          staleUploadSessions: 1,
          deadTasks: [
            {
              id: "019b0000-0000-7000-8000-000000000301",
              kind: "preview.generate",
              queue: "preview",
              referenceId: null,
              referenceType: null,
              attempts: 5,
              maxAttempts: 5,
              lastError: "decode failed",
              completedAt: now,
            },
          ],
          generatedAt: now,
        });
      }
      return new Response(null, { status: 404 });
    }),
  );
  return state;
}

function renderAppAt(path: string) {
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

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.removeAttribute("data-mode");
  window.history.replaceState({}, "", "/");
});

describe("App shell and routes", () => {
  it("redirects anonymous visitors to login and shows OIDC providers plus readiness", async () => {
    mockApi({
      user: null,
      authConfig: {
        localAdminEnabled: true,
        oidcProviders: [{ slug: "dex", issuer: "http://127.0.0.1:5556/dex" }],
        emergencyModeActive: false,
      },
    });

    renderAppAt("/");

    const oidcLink = await screen.findByRole("link", { name: "使用 dex 登录" });
    expect(oidcLink).toHaveAttribute("href", "/api/v1/auth/oidc/dex/login");
    expect(await screen.findByText("控制面就绪")).toBeInTheDocument();
    expect(window.location.pathname).toBe("/login");
  });

  it("reports unavailable database and storage on the login page", async () => {
    mockApi({
      user: null,
      readiness: { status: "not_ready", database: "unavailable", storage: "unavailable" },
      readinessStatus: 503,
    });

    renderAppAt("/login");

    expect(await screen.findByText("数据库未就绪")).toBeInTheDocument();
    expect(screen.getByText("对象存储未就绪")).toBeInTheDocument();
    expect(screen.getByText("控制面未就绪")).toBeInTheDocument();
  });

  it("logs in and redirects to the default space with the original next path", async () => {
    let submitted: unknown = null;
    mockApi({
      user: null,
      operations: async (request) => {
        if (
          new URL(request.url).pathname === "/api/v1/auth/local/login" &&
          request.method === "POST"
        ) {
          submitted = await request.json();
        }
        return undefined;
      },
    });

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101/folder/019b0000-0000-7000-8000-000000000201");

    fireEvent.change(await screen.findByLabelText("用户名"), { target: { value: "admin" } });
    fireEvent.change(screen.getByLabelText("密码"), { target: { value: "secret" } });
    fireEvent.click(screen.getByRole("button", { name: "登录" }));

    expect(await screen.findByText("方案.txt")).toBeInTheDocument();
    expect(screen.getByText("项目资料")).toBeInTheDocument();
    expect(submitted).toEqual({ username: "admin", password: "secret" });
  });

  it("lists root entries, filters locally, switches views and respects viewer permissions", async () => {
    mockApi({ user: regularUser, role: "viewer" });

    renderAppAt("/files");

    expect(await screen.findByText("说明.txt")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "项目资料" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "上传" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "新建文件夹" })).toBeDisabled();

    fireEvent.change(screen.getByLabelText("搜索当前目录"), { target: { value: "项目" } });
    expect(screen.getByRole("link", { name: "项目资料" })).toBeInTheDocument();
    expect(screen.queryByText("说明.txt")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
    expect(window.location.search).toContain("view=grid");
  });

  it("restores a deep folder URL and renders the full breadcrumb", async () => {
    mockApi();

    renderAppAt(
      "/files/space/019b0000-0000-7000-8000-000000000101/folder/019b0000-0000-7000-8000-000000000201",
    );

    expect(await screen.findByText("方案.txt")).toBeInTheDocument();
    expect(await screen.findByRole("link", { name: "项目资料" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "目录路径" })).toHaveTextContent("个人空间");
  });

  it("switches display mode and theme pack with persistence", async () => {
    mockApi();

    renderAppAt("/settings");

    expect(await screen.findByRole("heading", { name: "设置" })).toBeInTheDocument();
    expect(document.documentElement.dataset.theme).toBe("fluent");
    expect(document.documentElement.dataset.mode).toBe("light");

    fireEvent.click(screen.getByRole("radio", { name: /深色/ }));
    await waitFor(() => {
      expect(document.documentElement.dataset.mode).toBe("dark");
    });
    fireEvent.click(screen.getByRole("radio", { name: /Apple HIG/ }));
    await waitFor(() => {
      expect(document.documentElement.dataset.theme).toBe("apple");
    });
    expect(window.localStorage.getItem("cloudfile.mode")).toBe("dark");
    expect(window.localStorage.getItem("cloudfile.theme")).toBe("apple");
  });

  it("shows the admin overview to platform administrators and signs out", async () => {
    const state = mockApi();

    renderAppAt("/admin/overview");

    expect(await screen.findByRole("heading", { name: "运维总览" })).toBeInTheDocument();
    expect(await screen.findByText("preview.generate")).toBeInTheDocument();
    expect(screen.getByText("decode failed")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "管理后台" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "退出登录" }));

    expect(await screen.findByRole("button", { name: "登录" })).toBeInTheDocument();
    expect(state.loggedIn).toBe(false);
    expect(window.location.pathname).toBe("/login");
  });

  it("hides admin navigation and denies the admin page to regular users", async () => {
    mockApi({ user: regularUser });

    renderAppAt("/admin/overview");

    expect(await screen.findByText("需要平台管理员权限")).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "管理后台" })).not.toBeInTheDocument();
  });
});
