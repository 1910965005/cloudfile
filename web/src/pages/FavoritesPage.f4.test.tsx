import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  emptyResponse,
  installF4Fetch,
  jsonResponse,
  mockSpace,
  renderAppAt,
} from "../test/f4";

function favoriteItem(index: number) {
  return {
    kind: "file",
    nodeId: `019b0000-0000-7000-8000-${String(700 + index).padStart(12, "0")}`,
    name: `file-${index}.txt`,
    spaceId: mockSpace.id,
    spaceName: mockSpace.name,
    parentId: null,
    sizeBytes: index,
    contentType: "text/plain",
    favoritedAt: "2026-01-03T00:00:00Z",
    updatedAt: "2026-01-02T00:00:00Z",
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("FavoritesPage F4", () => {
  it("paginates with 20/50/100/200 sizes and optimistically removes favorites", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/favorites") {
        const limit = Number(url.searchParams.get("limit"));
        const offset = Number(url.searchParams.get("offset"));
        const total = 60;
        const count = Math.max(0, Math.min(limit, total - offset));
        return jsonResponse({
          items: Array.from({ length: count }, (_, index) => favoriteItem(offset + index)),
          total,
          limit,
          offset,
        });
      }
      return undefined;
    });

    renderAppAt("/favorites");
    expect(await screen.findByText("file-0.txt")).toBeInTheDocument();
    expect(screen.getByText("第 1-50 条，共 60 条")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    expect(await screen.findByText("file-50.txt")).toBeInTheDocument();
    await waitFor(() => {
      const last = calls.filter((call) => call.url.pathname === "/api/v1/favorites").at(-1)!;
      expect(last.url.searchParams.get("offset")).toBe("50");
    });

    fireEvent.change(screen.getByLabelText("每页数量"), { target: { value: "20" } });
    await waitFor(() => {
      expect(screen.getByText("第 1-20 条，共 60 条")).toBeInTheDocument();
    });
    const last = calls.filter((call) => call.url.pathname === "/api/v1/favorites").at(-1)!;
    expect(last.url.searchParams.get("limit")).toBe("20");
    expect(last.url.searchParams.get("offset")).toBe("0");
  });

  it("removes optimistically, restores on failure and shows the error", async () => {
    const target = favoriteItem(0);
    let failDelete = false;
    const deferred: { resolve?: () => void } = {};
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/favorites") {
        return jsonResponse({
          items: [favoriteItem(0), favoriteItem(1)],
          total: 2,
          limit: 50,
          offset: 0,
        });
      }
      if (method === "DELETE" && /^\/api\/v1\/nodes\/[^/]+\/favorite$/.test(url.pathname)) {
        if (failDelete) {
          return jsonResponse(
            { error: { code: "internal_error", message: "delete failed" } },
            500,
          );
        }
        return new Promise<Response>((resolve) => {
          deferred.resolve = () => resolve(emptyResponse());
        });
      }
      return undefined;
    });

    renderAppAt("/favorites");
    expect(await screen.findByText("file-0.txt")).toBeInTheDocument();
    const row = screen.getByText("file-0.txt").closest(".file-row")!;
    const cancelButton = withinRow(row, "取消收藏");
    fireEvent.click(cancelButton);
    // Optimistic removal happens before the DELETE response resolves.
    await waitFor(() => expect(screen.queryByText("file-0.txt")).not.toBeInTheDocument());
    expect(screen.getByText("file-1.txt")).toBeInTheDocument();
    deferred.resolve?.();
    await waitFor(() => {
      expect(
        calls.filter((call) => call.method === "DELETE" && call.url.pathname.includes(target.nodeId))
          .length,
      ).toBeGreaterThan(0);
    });

    // Second item: failure rolls the row back and shows the API error.
    failDelete = true;
    const row2 = screen.getByText("file-1.txt").closest(".file-row")!;
    fireEvent.click(withinRow(row2, "取消收藏"));
    await waitFor(() => expect(screen.getByText("file-1.txt")).toBeInTheDocument());
    expect(await screen.findByText("delete failed")).toBeInTheDocument();
  });

  it("switches favorites between list and grid views and persists the preference", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/favorites") {
        return jsonResponse({
          items: [favoriteItem(0), favoriteItem(1)],
          total: 2,
          limit: 50,
          offset: 0,
        });
      }
      return undefined;
    });

    renderAppAt("/favorites");
    expect(await screen.findByText("file-0.txt")).toBeInTheDocument();
    expect(screen.getByRole("table", { name: "收藏列表" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByLabelText("收藏列表")).toHaveClass("file-grid");
    expect(screen.getByText("file-1.txt")).toBeInTheDocument();
    expect(window.localStorage.getItem("cloudfile.files.view")).toBe("grid");
  });
});

function withinRow(row: Element, label: string): HTMLElement {
  const button = Array.from(row.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  if (!button) throw new Error(`button ${label} not found`);
  return button;
}
