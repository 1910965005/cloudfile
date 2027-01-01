import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
} from "../test/f4";

const sharedFolderId = "019b0000-0000-7000-8000-000000000701";

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("share origin navigation", () => {
  it("keeps the Shares sidebar item active when opening a received shared folder", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/shares/received") {
        return jsonResponse([
          {
            grantId: "grant-1",
            kind: "folder",
            nodeId: sharedFolderId,
            name: "共享项目",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            spaceKind: "personal",
            parentId: null,
            sourcePath: "/a/共享项目",
            sizeBytes: null,
            contentType: null,
            permission: "viewer",
            granteeType: "user",
            granteeId: mockUser.id,
            teamName: null,
            sharedBy: {
              userId: mockUser.id,
              displayName: "Mock User",
              avatarUrl: null,
              statusEmoji: null,
              statusText: null,
            },
            updatedAt: "2026-01-02T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/users/${mockUser.id}/profile`) {
        return jsonResponse({
          id: mockUser.id,
          username: "mock",
          displayName: mockUser.displayName,
          email: mockUser.email,
          status: "active",
          avatarUrl: null,
          statusEmoji: null,
          statusText: null,
          createdAt: mockUser.createdAt,
        });
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${sharedFolderId}/entries`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${sharedFolderId}/path`) {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt("/shares?tab=received");
    expect(await screen.findByRole("heading", { name: "共享" })).toBeInTheDocument();
    expect(await screen.findByText("共享项目")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("link", { name: "打开" }));
    await waitFor(() => {
      expect(window.location.pathname).toContain(`/folder/${sharedFolderId}`);
      expect(window.location.search).toContain("from=shares");
    });

    expect(await screen.findByText("正在从“共享”页面浏览内容")).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByRole("link", { name: "共享" })).toHaveClass("active");
      expect(screen.getByRole("link", { name: "文件" })).not.toHaveClass("active");
    });
    expect(screen.getByRole("link", { name: "返回共享" })).toBeInTheDocument();
  });

  it("opens a received folder by double-click and links shared-by to the profile page", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/shares/received") {
        return jsonResponse([
          {
            grantId: "grant-a",
            kind: "folder",
            nodeId: sharedFolderId,
            name: "同名目录",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            spaceKind: "personal",
            parentId: null,
            sourcePath: "/a/同名目录",
            sizeBytes: null,
            contentType: null,
            permission: "viewer",
            granteeType: "user",
            granteeId: mockUser.id,
            teamName: null,
            sharedBy: {
              userId: mockUser.id,
              displayName: "Mock User",
              avatarUrl: null,
              statusEmoji: "📅",
              statusText: "会议中",
            },
            updatedAt: "2026-01-02T00:00:00Z",
          },
          {
            grantId: "grant-b",
            kind: "folder",
            nodeId: "019b0000-0000-7000-8000-000000000702",
            name: "同名目录",
            spaceId: mockSpace.id,
            spaceName: "另一空间",
            spaceKind: "team",
            parentId: null,
            sourcePath: "/c/d/同名目录",
            sizeBytes: null,
            contentType: null,
            permission: "editor",
            granteeType: "team",
            granteeId: "team-1",
            teamName: "设计团队",
            sharedBy: null,
            updatedAt: "2026-01-02T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${sharedFolderId}/entries`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${sharedFolderId}/path`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/users/${mockUser.id}/profile`) {
        return jsonResponse({
          id: mockUser.id,
          username: "mock",
          displayName: mockUser.displayName,
          email: mockUser.email,
          status: "active",
          avatarUrl: null,
          statusEmoji: "📅",
          statusText: "会议中",
          createdAt: mockUser.createdAt,
        });
      }
      return undefined;
    });

    renderAppAt("/shares?tab=received");
    expect(await screen.findAllByText("同名目录")).toHaveLength(2);
    expect(screen.getByText("/a/同名目录")).toBeInTheDocument();
    expect(screen.getByText("/c/d/同名目录")).toBeInTheDocument();
    expect(screen.getByText("设计团队", { exact: false })).toBeInTheDocument();

    const row = screen.getByText("/a/同名目录").closest("tr")!;
    fireEvent.doubleClick(row);
    await waitFor(() => {
      expect(window.location.pathname).toContain(`/folder/${sharedFolderId}`);
      expect(window.location.search).toContain("from=shares");
    });
  });

  it("shows shared-by profile page from the received share list", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/shares/received") {
        return jsonResponse([
          {
            grantId: "grant-profile",
            kind: "folder",
            nodeId: sharedFolderId,
            name: "资料入口",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            spaceKind: "personal",
            parentId: null,
            sourcePath: "/资料入口",
            sizeBytes: null,
            contentType: null,
            permission: "viewer",
            granteeType: "user",
            granteeId: mockUser.id,
            teamName: null,
            sharedBy: {
              userId: mockUser.id,
              displayName: "Mock User",
              avatarUrl: null,
              statusEmoji: "📅",
              statusText: "会议中",
            },
            updatedAt: "2026-01-02T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/users/${mockUser.id}/profile`) {
        return jsonResponse({
          id: mockUser.id,
          username: "mock",
          displayName: mockUser.displayName,
          email: mockUser.email,
          status: "active",
          avatarUrl: null,
          statusEmoji: "📅",
          statusText: "会议中",
          createdAt: mockUser.createdAt,
        });
      }
      return undefined;
    });

    renderAppAt("/shares?tab=received");
    expect(await screen.findByText("资料入口")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("link", { name: /Mock User/ }));
    await waitFor(() => {
      expect(window.location.pathname).toBe(`/users/${mockUser.id}`);
    });
    expect(await screen.findByRole("heading", { name: "共享者资料" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Mock User" })).toBeInTheDocument();
    expect(screen.getAllByText(/会议中/).length).toBeGreaterThan(0);
    expect(screen.getAllByText("mock").length).toBeGreaterThan(0);
    expect(screen.getAllByText(mockUser.email).length).toBeGreaterThan(0);
    expect(screen.getByText("活跃")).toBeInTheDocument();
  });
});
