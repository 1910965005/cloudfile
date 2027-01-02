import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  emptyResponse,
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

const now = "2027-01-02T00:00:00Z";
const fileAId = "019b0000-0000-7000-8000-000000000801";
const fileBId = "019b0000-0000-7000-8000-000000000802";
const adminUser = {
  ...mockUser,
  displayName: "Admin User",
  email: "admin@example.test",
  isPlatformAdmin: true,
};

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("v0.12.1 UX consistency, UUID search, and persistent nav", () => {
  it("selects trash rows on click and exposes inline batch controls", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/trash") {
        return jsonResponse([
          {
            kind: "file",
            nodeId: fileAId,
            name: "old-a.txt",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            parentId: null,
            sizeBytes: 12,
            contentType: "text/plain",
            deletedAt: now,
            purgeAfter: "2027-02-01T00:00:00Z",
          },
          {
            kind: "file",
            nodeId: fileBId,
            name: "old-b.txt",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            parentId: null,
            sizeBytes: 34,
            contentType: "text/plain",
            deletedAt: now,
            purgeAfter: "2027-02-01T00:00:00Z",
          },
        ]);
      }
      return undefined;
    });

    renderAppAt("/trash");
    const rowA = (await screen.findByText("old-a.txt")).closest("tr")!;
    expect(rowA).not.toHaveClass("selected");
    fireEvent.click(rowA.querySelectorAll("td")[2]!);
    expect(rowA).toHaveClass("selected");
    expect(screen.getByText("已选 1 项")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "恢复所选" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "永久删除所选" })).toBeInTheDocument();
    expect(document.querySelector(".trash-page")).toHaveClass("selecting");

    fireEvent.click(screen.getByRole("button", { name: "取消选择" }));
    expect(rowA).not.toHaveClass("selected");
    expect(document.querySelector(".trash-page")).not.toHaveClass("selecting");
  });

  it("supports checkboxes and batch unfavorite in favorites list and grid views", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/favorites") {
        return jsonResponse({
          items: [
            {
              kind: "file",
              nodeId: fileAId,
              name: "fav-a.txt",
              spaceId: mockSpace.id,
              spaceName: mockSpace.name,
              parentId: null,
              sizeBytes: 10,
              contentType: "text/plain",
              favoritedAt: now,
              updatedAt: now,
            },
            {
              kind: "file",
              nodeId: fileBId,
              name: "fav-b.txt",
              spaceId: mockSpace.id,
              spaceName: mockSpace.name,
              parentId: null,
              sizeBytes: 20,
              contentType: "text/plain",
              favoritedAt: now,
              updatedAt: now,
            },
          ],
          total: 2,
          limit: 50,
          offset: 0,
        });
      }
      if (method === "DELETE" && /^\/api\/v1\/nodes\/[^/]+\/favorite$/.test(url.pathname)) {
        return emptyResponse();
      }
      return undefined;
    });

    renderAppAt("/favorites");
    expect(await screen.findByText("fav-a.txt")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 fav-a.txt" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 fav-b.txt" }));
    expect(screen.getByText("已选择 2 项")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "批量取消收藏" }));
    await waitFor(() => {
      expect(
        calls.filter((call) => call.method === "DELETE" && call.url.pathname.endsWith("/favorite")),
      ).toHaveLength(2);
    });

    // Grid view also renders checkboxes
    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    expect(await screen.findByRole("checkbox", { name: "选择 fav-a.txt" })).toBeInTheDocument();
  });

  it("supports UUID search with scope=id and displays the node ID match label", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/search") {
        return jsonResponse({
          items: [
            {
              kind: "file",
              nodeId: fileAId,
              name: "audio-note.mp3",
              spaceId: mockSpace.id,
              spaceName: mockSpace.name,
              parentId: null,
              sizeBytes: 2048,
              contentType: "audio/mpeg",
              createdBy: mockUser.id,
              createdByName: "Mock User",
              createdAt: now,
              updatedAt: now,
              tags: [],
              favorite: false,
              commentCount: 0,
              matchedFields: ["id"],
            },
          ],
          total: 1,
          limit: 50,
          offset: 0,
        });
      }
      return undefined;
    });

    renderAppAt(`/search?q=${fileAId}&scope=id`);
    expect(await screen.findByText("audio-note.mp3")).toBeInTheDocument();
    expect(screen.getByLabelText("匹配范围")).toHaveValue("id");
    expect(
      within(screen.getByRole("table", { name: "搜索结果" })).getByText(/节点 ID/),
    ).toBeInTheDocument();
    expect(
      calls.some(
        (call) =>
          call.url.pathname === "/api/v1/search" &&
          call.url.searchParams.get("q") === fileAId &&
          call.url.searchParams.get("scope") === "id",
      ),
    ).toBe(true);
  });

  it("renders accurate audit labels and clickable file target links in activity and admin audit", async () => {
    installF4Fetch(({ url, method }: MockRequest) => {
      if (url.pathname === "/api/v1/auth/me") {
        return jsonResponse({
          user: adminUser,
          method: "api_token",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      if (method === "GET" && url.pathname === "/api/v1/activity") {
        return jsonResponse([
          {
            id: "act-1",
            action: "file.previewed",
            actorUserId: adminUser.id,
            actorName: "Admin User",
            targetType: "file",
            targetId: fileAId,
            metadata: { intent: "preview" },
            createdAt: now,
          },
          {
            id: "act-2",
            action: "share_link.created",
            actorUserId: adminUser.id,
            actorName: "Admin User",
            targetType: "share_link",
            targetId: "019b0000-0000-7000-8000-000000000999",
            metadata: {},
            createdAt: now,
          },
        ]);
      }
      if (method === "GET" && url.pathname === "/api/v1/admin/audit") {
        return jsonResponse({
          items: [
            {
              id: "aud-1",
              action: "emergency.activated",
              actorUserId: adminUser.id,
              actorName: "Admin User",
              targetType: "file",
              targetId: fileAId,
              metadata: {},
              createdAt: now,
            },
          ],
          total: 1,
          limit: 50,
          offset: 0,
        });
      }
      return undefined;
    });

    const { unmount } = renderAppAt("/activity");
    expect(await screen.findByText("预览文件")).toBeInTheDocument();
    expect(screen.getByText("创建分享链接")).toBeInTheDocument();
    const link = screen.getByRole("link", { name: fileAId });
    expect(link.getAttribute("href")).toContain(`/search?q=${fileAId}`);
    unmount();

    renderAppAt("/admin/audit");
    const select = await screen.findByLabelText("常用事件类型");
    expect(within(select).getByRole("option", { name: /share_link\.created/ })).toBeInTheDocument();
    expect(within(select).getByRole("option", { name: /emergency\.activated/ })).toBeInTheDocument();
    const tableLink = await screen.findByRole("link", { name: fileAId });
    expect(tableLink.getAttribute("href")).toContain(`/search?q=${fileAId}`);
  });

  it("keeps the same SettingsNav DOM node mounted across settings subpage navigation", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/auth/me/storage") {
        return jsonResponse({
          spaceId: mockSpace.id,
          spaceName: mockSpace.name,
          quotaBytes: 1000,
          usedBytes: 100,
          reservedBytes: 0,
          remainingBytes: 900,
          fileCount: 1,
          folderCount: 1,
          updatedAt: now,
        });
      }
      if (method === "GET" && url.pathname === "/api/v1/system/capabilities") {
        return jsonResponse({
          webdav: { enabled: false },
          rateLimitBackend: "memory",
          multiInstance: false,
          redisConfigured: false,
          totpEnabled: false,
          totpConfigured: false,
        });
      }
      return undefined;
    });

    renderAppAt("/settings");
    const navBefore = await screen.findByRole("navigation", { name: "设置分类" });
    fireEvent.click(within(navBefore).getByRole("link", { name: "WebDAV" }));
    expect(await screen.findByRole("heading", { name: "WebDAV 连接", level: 1 })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "设置分类" })).toBe(navBefore);

    fireEvent.click(within(navBefore).getByRole("link", { name: "上传偏好" }));
    expect(await screen.findByRole("heading", { name: "上传偏好", level: 1 })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "设置分类" })).toBe(navBefore);
  });
});
