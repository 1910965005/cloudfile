import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
} from "../test/f4";

const now = "2026-01-02T00:00:00Z";
const folderId = "019b0000-0000-7000-8000-000000000231";
const childFolderId = "019b0000-0000-7000-8000-000000000232";
const textFileId = "019b0000-0000-7000-8000-000000000233";
const imageFileId = "019b0000-0000-7000-8000-000000000234";

function entry(overrides: Record<string, unknown>) {
  return {
    id: "node",
    kind: "file",
    spaceId: mockSpace.id,
    parentId: null,
    name: "file.txt",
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

function trashEntry(overrides: Record<string, unknown> = {}) {
  return {
    kind: "folder",
    nodeId: folderId,
    name: "根目录",
    spaceId: mockSpace.id,
    spaceName: mockSpace.name,
    parentId: null,
    sizeBytes: null,
    contentType: null,
    deletedAt: now,
    purgeAfter: "2027-02-01T00:00:00Z",
    ...overrides,
  };
}

function trashDetail(overrides: Record<string, unknown> = {}) {
  return {
    ...trashEntry(),
    originalPath: "/根目录",
    deletedBy: mockUser.id,
    deletedByName: mockUser.displayName,
    ...overrides,
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("v0.10.2 file interactions", () => {
  it("selects on click, clears on blank click and opens folders/files on double-click", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([
          entry({ id: folderId, kind: "folder", name: "文件夹A", sizeBytes: null, contentType: null }),
          entry({ id: textFileId, kind: "file", name: "notes.txt" }),
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${folderId}/entries`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${folderId}/path`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/tags/personal`) {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    const folderButton = await screen.findByRole("button", { name: "文件夹A" });
    const folderRow = folderButton.closest(".file-row")!;
    expect(folderRow).toHaveAttribute("aria-selected", "false");
    fireEvent.click(folderRow);
    expect(folderRow).toHaveAttribute("aria-selected", "true");

    fireEvent.click(screen.getByRole("table", { name: "目录内容" }));
    expect(folderRow).toHaveAttribute("aria-selected", "false");

    fireEvent.doubleClick(folderButton);
    await waitFor(() => {
      expect(window.location.pathname).toContain(`/folder/${folderId}`);
    });
  });

  it("opens non-previewable files in the details drawer on double-click and fills grid thumbnails", async () => {
    window.localStorage.setItem("cloudfile.files.view", "grid");
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([
          entry({ id: textFileId, kind: "file", name: "archive.bin", contentType: "application/octet-stream" }),
          entry({ id: imageFileId, kind: "file", name: "photo.png", contentType: "image/png" }),
        ]);
      }
      if (method === "GET" && url.pathname.includes("/preview/md/status")) {
        return jsonResponse({ status: "ready", updatedAt: now, variant: "sm" });
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/tags`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/tags/personal`) {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    expect(await screen.findByRole("listbox", { name: "目录内容" })).toHaveClass("file-grid");
    const bin = await screen.findByRole("button", { name: "archive.bin" });
    const card = bin.closest(".file-card")!;
    fireEvent.click(card);
    expect(card).toHaveAttribute("aria-selected", "true");
    fireEvent.doubleClick(bin);
    expect(await screen.findByRole("dialog", { name: "文件详情" })).toBeInTheDocument();
  });
});

describe("v0.10.2 trash read-only details", () => {
  it("opens a trashed folder as a dedicated read-only page and browses child folders", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/trash") {
        return jsonResponse([trashEntry()]);
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${folderId}`) {
        return jsonResponse(trashDetail({
          ancestors: [{ nodeId: folderId, name: "根目录", kind: "folder" }],
        }));
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${folderId}/entries`) {
        return jsonResponse([
          trashEntry({ kind: "folder", nodeId: childFolderId, name: "子目录", parentId: folderId }),
          trashEntry({
            kind: "file",
            nodeId: textFileId,
            name: "子文件.txt",
            parentId: folderId,
            sizeBytes: 42,
            contentType: "text/plain",
          }),
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${childFolderId}`) {
        return jsonResponse(
          trashDetail({
            kind: "folder",
            nodeId: childFolderId,
            name: "子目录",
            originalPath: "/根目录/子目录",
            ancestors: [
              { nodeId: folderId, name: "根目录", kind: "folder" },
              { nodeId: childFolderId, name: "子目录", kind: "folder" },
            ],
          }),
        );
      }
      if (method === "GET" && url.pathname === `/api/v1/trash/${childFolderId}/entries`) {
        return jsonResponse([
          trashEntry({
            kind: "file",
            nodeId: textFileId,
            name: "深层文件.txt",
            parentId: childFolderId,
            sizeBytes: 7,
            contentType: "text/plain",
          }),
        ]);
      }
      return undefined;
    });

    renderAppAt("/trash");
    expect(await screen.findByText("根目录")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("link", { name: "打开 根目录" }));
    await waitFor(() => {
      expect(window.location.pathname).toBe(`/trash/folder/${folderId}`);
    });
    expect(await screen.findByRole("heading", { name: "根目录" })).toBeInTheDocument();
    expect(screen.getByRole("table", { name: "回收站目录内容" })).toBeInTheDocument();
    expect(screen.getByText("子目录")).toBeInTheDocument();
    expect(screen.getByText("子文件.txt")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "进入目录 子目录" }));
    await waitFor(() => {
      expect(window.location.pathname).toBe(`/trash/folder/${childFolderId}`);
    });
    expect(await screen.findByText("深层文件.txt")).toBeInTheDocument();
    const breadcrumb = screen.getByRole("navigation", { name: "回收站目录路径" });
    expect(breadcrumb).toHaveTextContent("回收站");
    expect(breadcrumb).toHaveTextContent("根目录");
    expect(breadcrumb).toHaveTextContent("子目录");
  });
});
