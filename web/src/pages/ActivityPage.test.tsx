import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

function activityItems(start: number, count: number) {
  return Array.from({ length: count }, (_, index) => ({
    id: `event-${start + index}`,
    action: "file.created",
    actorUserId: "user-1",
    actorName: "Mock User",
    targetType: "file",
    targetId: `node-${start + index}`,
    metadata: null,
    createdAt: "2026-01-01T00:00:00Z",
  }));
}

function activityCalls(calls: MockRequest[]) {
  return calls.filter((call) => call.url.pathname === "/api/v1/activity");
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("ActivityPage", () => {
  it("loads 50 items by default, appends the next page and supports page sizes", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/activity") {
        const limit = Number(url.searchParams.get("limit"));
        const offset = Number(url.searchParams.get("offset"));
        const total = 52;
        const remaining = Math.max(0, total - offset);
        return jsonResponse(activityItems(offset, Math.min(limit, remaining)));
      }
      return undefined;
    });

    renderAppAt("/activity");
    expect(await screen.findByText("file.created", { selector: "code" })).toBeInTheDocument();
    await waitFor(() => expect(activityCalls(calls).length).toBeGreaterThan(0));
    const first = activityCalls(calls)[0]!;
    expect(first.url.searchParams.get("limit")).toBe("50");
    expect(first.url.searchParams.get("offset")).toBe("0");
    expect(screen.getByText("已显示 50 条，默认每次加载 50 条")).toBeInTheDocument();
    expect(screen.getAllByText("创建文件")).toHaveLength(50);

    fireEvent.click(screen.getByRole("button", { name: "加载更多" }));
    await waitFor(() => {
      expect(activityCalls(calls).at(-1)!.url.searchParams.get("offset")).toBe("50");
    });
    await waitFor(() => expect(screen.getAllByText("创建文件")).toHaveLength(52));
    expect(screen.queryByRole("button", { name: "加载更多" })).not.toBeInTheDocument();
    expect(screen.getByText("已加载全部记录")).toBeInTheDocument();

    const pageSize = screen.getByLabelText("活动每页数量");
    expect(Array.from((pageSize as HTMLSelectElement).options).map((option) => option.value)).toEqual([
      "20",
      "50",
      "100",
      "200",
    ]);
    fireEvent.change(pageSize, { target: { value: "20" } });
    await waitFor(() => {
      const last = activityCalls(calls).at(-1)!;
      expect(last.url.searchParams.get("limit")).toBe("20");
      expect(last.url.searchParams.get("offset")).toBe("0");
    });
    await waitFor(() => expect(screen.getAllByText("创建文件")).toHaveLength(20));
  });
});
