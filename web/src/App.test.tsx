import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import App from "./App";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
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
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
        if (url.endsWith("/api/v1/system/info")) {
          return jsonResponse({
            name: "cloudfile",
            version: "0.1.0",
            apiVersion: "v1",
            instanceId: "019b0000-0000-7000-8000-000000000001",
          });
        }
        if (url.endsWith("/readyz")) {
          return jsonResponse({ status: "ready", database: "ok", storage: "ok" });
        }
        return new Response(null, { status: 404 });
      }),
    );

    renderApp();

    expect(await screen.findByText("控制面就绪")).toBeInTheDocument();
    expect(await screen.findByText("ready")).toBeInTheDocument();
    expect(screen.getAllByText("ok")).toHaveLength(2);
    expect(screen.getByText("对象存储")).toBeInTheDocument();
  });

  it("reports object storage as not ready when PostgreSQL is ready", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
        if (url.endsWith("/api/v1/system/info")) {
          return jsonResponse({
            name: "cloudfile",
            version: "0.1.0",
            apiVersion: "v1",
            instanceId: "019b0000-0000-7000-8000-000000000001",
          });
        }
        if (url.endsWith("/readyz")) {
          return jsonResponse(
            { status: "not_ready", database: "ok", storage: "unavailable" },
            503,
          );
        }
        return new Response(null, { status: 404 });
      }),
    );

    renderApp();

    expect(await screen.findByText("对象存储未就绪")).toBeInTheDocument();
  });

  it("stays not ready when PostgreSQL is unavailable", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
        if (url.endsWith("/api/v1/system/info")) {
          return jsonResponse({
            name: "cloudfile",
            version: "0.1.0",
            apiVersion: "v1",
            instanceId: "019b0000-0000-7000-8000-000000000001",
          });
        }
        if (url.endsWith("/readyz")) {
          return jsonResponse(
            { status: "not_ready", database: "unavailable", storage: "ok" },
            503,
          );
        }
        return new Response(null, { status: 404 });
      }),
    );

    renderApp();

    expect(await screen.findByText("数据库未就绪")).toBeInTheDocument();
  });
});
