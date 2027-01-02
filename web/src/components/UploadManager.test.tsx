import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ToastProvider } from "../app/ToastProvider";
import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
} from "../test/f4";
import { UploadManager } from "./UploadManager";

vi.mock("@cloudfile/upload-core", () => ({
  UploadAbortError: class UploadAbortError extends Error {},
  uploadFile: vi.fn(() => new Promise(() => {})),
  listResumableSessions: vi.fn(async () => []),
  clearAllResumableSessions: vi.fn(async () => {}),
}));

function folderFile(name: string, relativePath: string): File {
  const file = new File(["hello"], name, { type: "text/plain" });
  Object.defineProperty(file, "webkitRelativePath", { value: relativePath });
  return file;
}

function renderManager() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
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
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
});

describe("UploadManager", () => {
  it("offers folder selection, creates the directory hierarchy and queues files with relative paths", async () => {
    const calls = installF4Fetch(({ url, method, body }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([]);
      }
      if (method === "POST" && url.pathname === `/api/v1/spaces/${mockSpace.id}/folders`) {
        const input = body as { name: string; parentId: string | null };
        return jsonResponse(
          {
            id: `folder-${input.name}`,
            tenantId: mockSpace.tenantId,
            spaceId: mockSpace.id,
            parentId: input.parentId,
            name: input.name,
            createdBy: null,
            createdAt: "2026-01-01T00:00:00Z",
            updatedAt: "2026-01-01T00:00:00Z",
          },
          201,
        );
      }
      return undefined;
    });

    renderManager();
    const folderInput = screen.getByLabelText("选择文件夹");
    await waitFor(() => expect(folderInput).toHaveAttribute("webkitdirectory"));

    fireEvent.change(folderInput, {
      target: { files: [folderFile("photo.txt", "photos/photo.txt")] },
    });

    expect(await screen.findByText("photos/photo.txt")).toBeInTheDocument();
    await waitFor(() => {
      const create = calls.find((call) => call.method === "POST");
      expect(create?.body).toEqual({ name: "photos", parentId: null });
    });
    expect(screen.queryByText("正在整理文件夹…")).not.toBeInTheDocument();
  });
});
