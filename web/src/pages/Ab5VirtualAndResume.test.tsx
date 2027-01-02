import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  LocalStorageUploadSessionStore,
  uploadSessionKey,
} from "@cloudfile/upload-core";
import { ToastProvider } from "../app/ToastProvider";
import { UploadManager } from "../components/UploadManager";
import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

function makeEntries(count: number) {
  return Array.from({ length: count }, (_, index) => ({
    id: `019b0000-0000-7000-8000-${String(index + 1).padStart(12, "0")}`,
    kind: "file",
    spaceId: mockSpace.id,
    parentId: null,
    name: `file-${String(index + 1).padStart(4, "0")}.txt`,
    sizeBytes: 1024 + index,
    contentType: "text/plain",
    createdBy: mockUser.id,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
    favorite: false,
    commentCount: 0,
    tags: { space: [], personal: [] },
  }));
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("AB-5 FilesPage virtual scrolling", () => {
  it("keeps direct DOM rendering when entries count <= 100", async () => {
    const entries = makeEntries(50);
    installF4Fetch(({ method, url }: MockRequest) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse(entries);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    expect(await screen.findByText("file-0001.txt")).toBeInTheDocument();
    const table = screen.getByRole("table", { name: "目录内容" });
    expect(table).not.toHaveAttribute("data-virtualized");
    expect(table.querySelectorAll("[data-entry-id]")).toHaveLength(50);
  });

  it("virtualizes list and grid views when entries count > 100 (2000 items)", async () => {
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.classList.contains("file-virtual-viewport") ? 600 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.classList.contains("file-virtual-viewport") ? 1024 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.classList.contains("file-virtual-viewport") ? 600 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.classList.contains("file-virtual-viewport") ? 1024 : 0;
    });

    const entries = makeEntries(2000);
    installF4Fetch(({ method, url }: MockRequest) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse(entries);
      }
      return undefined;
    });

    renderAppAt(`/files/space/${mockSpace.id}`);
    expect(await screen.findByText("file-0001.txt")).toBeInTheDocument();

    const table = screen.getByRole("table", { name: "目录内容" });
    expect(table).toHaveAttribute("data-virtualized", "true");
    const listCount = table.querySelectorAll("[data-entry-id]").length;
    expect(listCount).toBeGreaterThan(0);
    expect(listCount).toBeLessThan(60);

    // Click row to confirm selection still works inside virtualized viewport
    const firstRow = table.querySelector("[data-entry-id]")!;
    fireEvent.click(firstRow);
    expect(firstRow).toHaveClass("selected");

    // Exit selection mode so the view toggle is visible again
    fireEvent.click(screen.getByRole("button", { name: "取消选择" }));

    // Switch to grid view
    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    const grid = await screen.findByRole("listbox", { name: "目录内容" });
    expect(grid).toHaveAttribute("data-virtualized", "true");
    const cardCount = grid.querySelectorAll(".file-card").length;
    expect(cardCount).toBeGreaterThan(0);
    expect(cardCount).toBeLessThan(100);
  });
});

describe("AB-5 UploadManager resumable session hint", () => {
  it("shows resumable upload banner from persisted session and clears records", async () => {
    window.localStorage.clear();
    const store = new LocalStorageUploadSessionStore(window.localStorage);
    const key = uploadSessionKey({
      spaceId: mockSpace.id,
      parentId: null,
      name: "interrupted.iso",
      sizeBytes: 50_000_000,
      lastModified: 1700000000000,
    });
    store.set(key, {
      uploadId: "up-int-1",
      spaceId: mockSpace.id,
      parentId: null,
      name: "interrupted.iso",
      sizeBytes: 50_000_000,
      lastModified: 1700000000000,
      targetFileId: null,
      mode: "direct",
      strategy: "multipart",
      partSizeBytes: 16 * 1024 * 1024,
      partCount: 4,
      savedAt: Date.now(),
    });

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={queryClient}>
        <ToastProvider>
          <UploadManager
            spaceId={mockSpace.id}
            parentId={null}
            canEdit
            open
            onClose={() => {}}
          />
        </ToastProvider>
      </QueryClientProvider>,
    );

    const banner = await screen.findByRole("status");
    expect(banner).toHaveTextContent("发现 1 个未完成上传");
    expect(banner).toHaveTextContent("interrupted.iso");

    fireEvent.click(screen.getByRole("button", { name: "清理记录" }));
    await waitFor(() => {
      expect(screen.queryByText(/发现 1 个未完成上传/)).not.toBeInTheDocument();
    });
    expect(store.get(key)).toBeNull();
  });
});
