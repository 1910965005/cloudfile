import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
} from "../test/f4";

const now = "2026-01-02T00:00:00Z";
const folderId = "019b0000-0000-7000-8000-000000000311";
const fileId = "019b0000-0000-7000-8000-000000000312";
const imageId = "019b0000-0000-7000-8000-000000000313";

function entry(overrides: Record<string, unknown>) {
  return {
    id: fileId,
    kind: "file",
    spaceId: mockSpace.id,
    parentId: null,
    name: "report.txt",
    sizeBytes: 12,
    contentType: "text/plain",
    createdBy: mockUser.id,
    createdAt: now,
    updatedAt: now,
    favorite: false,
    commentCount: 0,
    tags: { space: [], personal: [] },
    ...overrides,
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("v0.11.4 files and settings refinements", () => {
  it("shows selection actions in the existing toolbar instead of adding a new row", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([
          entry({ id: folderId, kind: "folder", name: "Projects", sizeBytes: null, contentType: null }),
          entry({ id: fileId, kind: "file", name: "report.txt" }),
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/tags/personal") {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    await screen.findByText("report.txt");
    const commandbar = document.querySelector(".files-commandbar")!;
    expect(commandbar).not.toHaveClass("selection-mode");

    fireEvent.click(screen.getByRole("checkbox", { name: "选择 report.txt" }));
    expect(commandbar).toHaveClass("selection-mode");
    expect(within(commandbar as HTMLElement).getByText("已选择 1 项")).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "批量操作" })?.parentElement).toBe(commandbar);
    expect(document.querySelector(".batch-bar")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "取消选择" }));
    expect(commandbar).not.toHaveClass("selection-mode");
    expect(screen.getByLabelText("搜索当前目录")).toBeInTheDocument();
  });

  it("uses md previews in grid view and renders the solid folder icon", async () => {
    window.localStorage.setItem("cloudfile.files.view", "grid");
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([
          entry({ id: folderId, kind: "folder", name: "Projects", sizeBytes: null, contentType: null }),
          entry({ id: imageId, kind: "file", name: "photo.png", contentType: "image/png" }),
        ]);
      }
      if (method === "GET" && url.pathname.includes("/preview/md/status")) {
        return jsonResponse({ status: "ready", updatedAt: now, variant: "md" });
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/tags/personal") {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    expect(await screen.findByRole("listbox", { name: "目录内容" })).toBeInTheDocument();
    await waitFor(() => {
      expect(
        calls.some((call) => call.url.pathname.includes(`/files/${imageId}/preview/md/status`)),
      ).toBe(true);
    });
    expect(document.querySelector(".folder-icon")).toBeInTheDocument();
    expect(document.querySelector(".entry-icon.folder")).toBeNull();
  });

  it("toggles the upload queue from its buttons and closes it on an outside click", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    await screen.findByText("此目录为空");
    const drawer = document.querySelector(".upload-drawer")!;
    expect(drawer).not.toHaveClass("open");

    const topUpload = screen.getByRole("button", { name: "上传", exact: true });
    fireEvent.click(topUpload);
    expect(drawer).toHaveClass("open");
    fireEvent.click(topUpload);
    expect(drawer).not.toHaveClass("open");

    const sidebarButton = screen.getByRole("button", { name: "打开上传队列" });
    fireEvent.click(sidebarButton);
    expect(drawer).toHaveClass("open");
    fireEvent.pointerDown(document.querySelector(".app-content")!);
    expect(drawer).not.toHaveClass("open");

    fireEvent.click(sidebarButton);
    expect(drawer).toHaveClass("open");
    fireEvent.pointerDown(drawer);
    expect(drawer).toHaveClass("open");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(drawer).not.toHaveClass("open");
  });

  it("renders the redesigned settings overview with core cards and compact shortcuts", async () => {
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
      return undefined;
    });

    renderAppAt("/settings");
    expect(await screen.findByRole("heading", { name: "设置" })).toBeInTheDocument();
    const core = document.querySelector(".settings-core-grid")!;
    expect(core).toHaveClass("settings-core-grid");
    expect(core.querySelectorAll(":scope > .settings-card")).toHaveLength(3);
    const shortcuts = screen.getByRole("region", { name: "安全与连接" });
    expect(shortcuts).toHaveClass("settings-shortcuts");
    expect(within(shortcuts).getByRole("link", { name: "管理 API Token" })).toBeInTheDocument();
    expect(within(shortcuts).getByRole("link", { name: "打开 WebDAV 配置引导" })).toBeInTheDocument();
  });

  it("uses trash read-only preview endpoints for images inside a trashed folder", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/trash/${folderId}`) {
        return jsonResponse({
          kind: "folder",
          nodeId: folderId,
          name: "照片",
          spaceId: mockSpace.id,
          spaceName: mockSpace.name,
          parentId: null,
          sizeBytes: null,
          contentType: null,
          deletedAt: now,
          purgeAfter: "2027-02-01T00:00:00Z",
          originalPath: "/照片",
          ancestors: [{ nodeId: folderId, name: "照片", kind: "folder" }],
        });
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${folderId}/entries`) {
        return jsonResponse([
          {
            kind: "file",
            nodeId: imageId,
            name: "photo.png",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            parentId: folderId,
            sizeBytes: 123,
            contentType: "image/png",
            deletedAt: now,
            purgeAfter: "2027-02-01T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${imageId}/preview/md/status`) {
        return jsonResponse({ status: "ready", updatedAt: now, variant: "md" });
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${imageId}/preview/sm/status`) {
        return jsonResponse({ status: "ready", updatedAt: now, variant: "sm" });
      }
      return undefined;
    });

    renderAppAt(`/trash/folder/${folderId}`);
    expect(await screen.findByRole("heading", { name: "照片" })).toBeInTheDocument();
    const imageButton = await screen.findByRole("button", { name: "photo.png" });
    fireEvent.click(imageButton);
    expect(await screen.findByRole("dialog", { name: "photo.png 预览" })).toBeInTheDocument();
    await waitFor(() => {
      expect(
        calls.some(
          (call) =>
            call.method === "GET" &&
            call.url.pathname === `/api/v1/trash/${imageId}/preview/md/status`,
        ),
      ).toBe(true);
    });
  });
});
