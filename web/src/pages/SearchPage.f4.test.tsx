import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

const tagId = "019b0000-0000-7000-8000-000000000501";

function searchHit() {
  return {
    kind: "file",
    nodeId: "019b0000-0000-7000-8000-000000000401",
    name: "report.txt",
    spaceId: mockSpace.id,
    spaceName: mockSpace.name,
    parentId: null,
    sizeBytes: 12,
    contentType: "text/plain",
    createdBy: null,
    createdByName: null,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-02T00:00:00Z",
    tags: [
      {
        id: tagId,
        name: "alpha",
        color: null,
        spaceId: mockSpace.id,
        ownerUserId: null,
      },
    ],
    favorite: true,
    commentCount: 2,
    matchedFields: ["name", "comment"],
    commentSnippet: "needle in comment",
  };
}

function searchCalls(calls: MockRequest[]) {
  return calls.filter((call) => call.url.pathname === "/api/v1/search");
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("SearchPage F4", () => {
  it("initializes filters from URL, updates URL with filters only and renders summaries", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([
          {
            id: tagId,
            tenantId: mockSpace.tenantId,
            spaceId: mockSpace.id,
            ownerUserId: null,
            name: "alpha",
            color: null,
            createdBy: mockUser.id,
            createdAt: "2026-01-01T00:00:00Z",
            updatedAt: "2026-01-01T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === "/api/v1/search") {
        return jsonResponse({ items: [searchHit()], total: 60, limit: 50, offset: 0 });
      }
      return undefined;
    });

    renderAppAt(
      `/search?q=needle&kind=file&scope=tag&favorite=true&hasComments=true&tagId=${tagId}`,
    );

    expect(await screen.findByRole("heading", { name: "全局搜索" })).toBeInTheDocument();
    expect(screen.getByLabelText("搜索文件或文件夹")).toHaveValue("needle");
    expect(screen.getByLabelText("搜索类型")).toHaveValue("file");
    expect(screen.getByLabelText("匹配范围")).toHaveValue("tag");
    expect(screen.getByLabelText("收藏筛选")).toHaveValue("true");
    expect(screen.getByLabelText("仅显示有评论")).toBeChecked();
    await waitFor(() =>
      expect(screen.getByLabelText("标签筛选")).toHaveTextContent("alpha"),
    );

    await waitFor(() => expect(searchCalls(calls).length).toBeGreaterThan(0));
    const first = searchCalls(calls)[0]!;
    expect(first.url.searchParams.get("q")).toBe("needle");
    expect(first.url.searchParams.get("scope")).toBe("tag");
    expect(first.url.searchParams.get("favorite")).toBe("true");
    expect(first.url.searchParams.get("hasComments")).toBe("true");
    expect(first.url.searchParams.get("tagIds")).toBe(tagId);
    expect(first.url.searchParams.get("limit")).toBe("50");
    expect(first.url.searchParams.get("offset")).toBe("0");

    expect(await screen.findByText("report.txt")).toBeInTheDocument();
    expect(screen.getByText(/名称\/评论/)).toBeInTheDocument();
    expect(screen.getAllByText("#alpha").length).toBeGreaterThan(0);
    expect(screen.getByText("评论匹配：needle in comment")).toBeInTheDocument();
    expect(screen.getByText("找到 60 个结果")).toBeInTheDocument();

    // Pagination actions are not written into the URL.
    fireEvent.click(screen.getByRole("button", { name: "下一页" }));
    await waitFor(() => {
      const last = searchCalls(calls).at(-1)!;
      expect(last.url.searchParams.get("offset")).toBe("50");
    });
    expect(window.location.search).not.toContain("offset");

    fireEvent.change(screen.getByLabelText("匹配范围"), {
      target: { value: "comment" },
    });
    await waitFor(() => {
      expect(window.location.search).toContain("scope=comment");
    });
    expect(window.location.search).toContain("q=needle");

    fireEvent.click(screen.getByRole("button", { name: "清空筛选" }));
    await waitFor(() => {
      expect(window.location.search).toBe("");
    });
    expect(screen.getByLabelText("搜索文件或文件夹")).toHaveValue("");
    expect(await screen.findByText("开始搜索")).toBeInTheDocument();
  });

  it("shows a section error with retry when search fails", async () => {
    let failOnce = true;
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/search") {
        if (failOnce) {
          failOnce = false;
          return jsonResponse(
            { error: { code: "internal_error", message: "search exploded" } },
            500,
          );
        }
        return jsonResponse({ items: [searchHit()], total: 1, limit: 50, offset: 0 });
      }
      return undefined;
    });
    renderAppAt("/search?q=needle");
    expect(await screen.findByText(/搜索失败：search exploded/)).toBeInTheDocument();
    const before = searchCalls(calls).length;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("report.txt")).toBeInTheDocument();
    expect(searchCalls(calls).length).toBeGreaterThan(before);
  });

  it("switches search results between list and grid views without writing view to the URL", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/search") {
        return jsonResponse({ items: [searchHit()], total: 1, limit: 50, offset: 0 });
      }
      return undefined;
    });

    renderAppAt("/search?q=needle");
    expect(await screen.findByText("report.txt")).toBeInTheDocument();
    expect(screen.getByRole("table", { name: "搜索结果" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByLabelText("搜索结果")).toHaveClass("file-grid");
    expect(screen.getByText("report.txt")).toBeInTheDocument();
    expect(screen.getByText("#alpha")).toBeInTheDocument();
    expect(window.localStorage.getItem("cloudfile.files.view")).toBe("grid");
    expect(window.location.search).toContain("q=needle");
    expect(window.location.search).not.toContain("view=");

    fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
    expect(screen.getByRole("table", { name: "搜索结果" })).toBeInTheDocument();
    expect(window.localStorage.getItem("cloudfile.files.view")).toBe("list");
  });

  it("searches and multi-selects tags, persists tagIds in URL and sends comma-separated filters", async () => {
    const secondTagId = "019b0000-0000-7000-8000-000000000502";
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([
          {
            id: tagId,
            tenantId: mockSpace.tenantId,
            spaceId: mockSpace.id,
            ownerUserId: null,
            name: "alpha",
            color: null,
            createdBy: mockUser.id,
            createdAt: "2026-01-01T00:00:00Z",
            updatedAt: "2026-01-01T00:00:00Z",
          },
          {
            id: secondTagId,
            tenantId: mockSpace.tenantId,
            spaceId: mockSpace.id,
            ownerUserId: null,
            name: "beta",
            color: null,
            createdBy: mockUser.id,
            createdAt: "2026-01-01T00:00:00Z",
            updatedAt: "2026-01-01T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === "/api/v1/tags/personal") {
        return jsonResponse([
          {
            id: "tag-personal",
            tenantId: mockSpace.tenantId,
            spaceId: null,
            ownerUserId: mockUser.id,
            name: "mine",
            color: null,
            createdBy: mockUser.id,
            createdAt: "2026-01-01T00:00:00Z",
            updatedAt: "2026-01-01T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === "/api/v1/search") {
        return jsonResponse({ items: [searchHit()], total: 1, limit: 50, offset: 0 });
      }
      return undefined;
    });

    renderAppAt("/search?q=needle");
    expect(await screen.findByText("report.txt")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "标签筛选" }));
    await screen.findByRole("dialog", { name: "选择标签" });
    fireEvent.change(screen.getByLabelText("搜索标签"), { target: { value: "beta" } });
    expect(screen.queryByText("Mock Space · alpha")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: /Mock Space · beta/ }));
    fireEvent.change(screen.getByLabelText("搜索标签"), { target: { value: "" } });
    fireEvent.click(screen.getByRole("checkbox", { name: /Mock Space · alpha/ }));

    await waitFor(() => {
      const last = searchCalls(calls).at(-1)!;
      expect(last.url.searchParams.get("tagIds")).toBe(`${tagId},${secondTagId}`);
    });
    expect(window.location.search).toContain(`tagIds=${tagId}%2C${secondTagId}`);
    expect(screen.getByRole("button", { name: "标签筛选" })).toHaveTextContent("alpha、beta");
    expect(screen.getByLabelText("已选标签")).toHaveTextContent("#alpha");
    expect(screen.getByLabelText("已选标签")).toHaveTextContent("#beta");

    fireEvent.click(screen.getByRole("button", { name: "移除标签 alpha" }));
    await waitFor(() => {
      const last = searchCalls(calls).at(-1)!;
      expect(last.url.searchParams.get("tagIds")).toBe(secondTagId);
    });
    expect(window.location.search).toContain(`tagIds=${secondTagId}`);
  });
});
