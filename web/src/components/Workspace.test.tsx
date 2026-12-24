import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { Workspace } from "./Workspace";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function makeFile(name: string, bytes: number[], lastModified = 123) {
  const buffer = new ArrayBuffer(bytes.length);
  new Uint8Array(buffer).set(bytes);
  return new File([buffer], name, {
    type: "text/plain",
    lastModified,
  });
}

function renderWorkspace() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <Workspace />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("Workspace", () => {
  it("browses spaces and folders, uploads with progress and requests downloads", async () => {
    const space = {
      id: "space-1",
      tenantId: "tenant-1",
      name: "Alice Space",
      description: "",
      kind: "personal",
      ownerUserId: "user-1",
      teamId: null,
      role: "owner",
      createdAt: "2026-12-24T00:00:00Z",
      updatedAt: "2026-12-24T00:00:00Z",
    };
    const folderEntry = {
      id: "folder-1",
      spaceId: "space-1",
      parentId: null,
      kind: "folder",
      name: "Docs",
      sizeBytes: null,
      contentType: null,
      createdBy: "user-1",
      createdAt: "2026-12-24T00:00:00Z",
      updatedAt: "2026-12-24T00:00:00Z",
    };
    const fileEntry = {
      id: "file-1",
      spaceId: "space-1",
      parentId: null,
      kind: "file",
      name: "readme.txt",
      sizeBytes: 11,
      contentType: "text/plain",
      createdBy: "user-1",
      createdAt: "2026-12-24T00:00:00Z",
      updatedAt: "2026-12-24T00:00:00Z",
    };
    const insideEntry = {
      ...fileEntry,
      id: "file-2",
      parentId: "folder-1",
      name: "inside.txt",
    };
    let rootEntries: Array<typeof folderEntry | typeof fileEntry> = [
      folderEntry,
      fileEntry,
    ];
    let uploadRequest: Record<string, unknown> | null = null;
    let downloadRequest: Record<string, unknown> | null = null;
    const xhrRequests: Array<{ method: string; url: string }> = [];

    class MockXMLHttpRequest {
      status = 0;
      responseText = "";
      method = "";
      url = "";
      upload: { onprogress?: (event: ProgressEvent) => void } = {};
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onabort: (() => void) | null = null;

      open(method: string, url: string) {
        this.method = method;
        this.url = url;
      }

      setRequestHeader() {}

      send(body?: Document | XMLHttpRequestBodyInit | null) {
        xhrRequests.push({ method: this.method, url: this.url });
        const size = body instanceof Blob ? body.size : 0;
        queueMicrotask(() => {
          this.upload.onprogress?.({
            lengthComputable: true,
            loaded: size,
          } as ProgressEvent);
          this.status = 200;
          this.onload?.();
        });
      }

      abort() {
        this.onabort?.();
      }
    }
    vi.stubGlobal("XMLHttpRequest", MockXMLHttpRequest);
    const anchorClick = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => {});

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = input instanceof Request ? input : new Request(input, init);
      const url = new URL(request.url);
      const method = request.method;
      if (url.pathname === "/api/v1/spaces" && method === "GET") {
        return jsonResponse([space]);
      }
      if (url.pathname === "/api/v1/spaces/space-1/entries" && method === "GET") {
        return jsonResponse(rootEntries);
      }
      if (url.pathname === "/api/v1/folders/folder-1/entries" && method === "GET") {
        return jsonResponse([insideEntry]);
      }
      if (url.pathname === "/api/v1/spaces/space-1/folders" && method === "POST") {
        const body = (await request.json()) as { name: string };
        rootEntries = [
          ...rootEntries,
          {
            ...folderEntry,
            id: "folder-2",
            name: body.name,
          },
        ];
        return jsonResponse(
          {
            id: "folder-2",
            tenantId: "tenant-1",
            spaceId: "space-1",
            parentId: null,
            name: body.name,
            createdBy: "user-1",
            createdAt: "2026-12-24T00:00:00Z",
            updatedAt: "2026-12-24T00:00:00Z",
          },
          201,
        );
      }
      if (url.pathname === "/api/v1/spaces/space-1/uploads" && method === "POST") {
        uploadRequest = (await request.json()) as Record<string, unknown>;
        const file = makeFile("upload.txt", [1, 2, 3]);
        return jsonResponse(
          {
            id: "upload-1",
            tenantId: "tenant-1",
            spaceId: "space-1",
            parentId: null,
            name: "upload.txt",
            contentType: "text/plain",
            sizeBytes: file.size,
            mode: "proxy",
            requestedMode: null,
            fallbackUsed: false,
            status: "created",
            strategy: "single",
            blobId: "blob-1",
            partSizeBytes: 0,
            partCount: 0,
            checksumAlgorithm: "CRC64NVME",
            expiresAt: "2026-12-25T00:00:00Z",
            idleExpiresAt: "2026-12-24T12:00:00Z",
            createdAt: "2026-12-24T00:00:00Z",
            updatedAt: "2026-12-24T00:00:00Z",
            completedAt: null,
            lastError: null,
          },
          201,
        );
      }
      if (url.pathname === "/api/v1/uploads/upload-1/complete" && method === "POST") {
        return jsonResponse({
          upload: {
            id: "upload-1",
            tenantId: "tenant-1",
            spaceId: "space-1",
            parentId: null,
            name: "upload.txt",
            contentType: "text/plain",
            sizeBytes: 3,
            mode: "proxy",
            requestedMode: null,
            fallbackUsed: false,
            status: "committed",
            strategy: "single",
            blobId: "blob-1",
            partSizeBytes: 0,
            partCount: 0,
            checksumAlgorithm: "CRC64NVME",
            expiresAt: "2026-12-25T00:00:00Z",
            idleExpiresAt: "2026-12-24T12:00:00Z",
            createdAt: "2026-12-24T00:00:00Z",
            updatedAt: "2026-12-24T00:00:00Z",
            completedAt: "2026-12-24T00:01:00Z",
            lastError: null,
          },
          file: {
            id: "file-3",
            tenantId: "tenant-1",
            spaceId: "space-1",
            parentId: null,
            name: "upload.txt",
            sizeBytes: 3,
            contentType: "text/plain",
            blobId: "blob-1",
            createdBy: "user-1",
            createdAt: "2026-12-24T00:01:00Z",
            updatedAt: "2026-12-24T00:01:00Z",
          },
        });
      }
      if (url.pathname === "/api/v1/files/file-1/download" && method === "POST") {
        downloadRequest = (await request.json()) as Record<string, unknown>;
        return jsonResponse({
          fileId: "file-1",
          name: "readme.txt",
          sizeBytes: 11,
          contentType: "text/plain",
          mode: "proxy",
          requestedMode: "direct",
          fallbackUsed: true,
          method: "GET",
          url: "/api/v1/files/file-1/content",
          headers: {},
          expiresAt: null,
        });
      }
      return new Response(null, { status: 404 });
    });
    vi.stubGlobal("fetch", fetchMock);

    renderWorkspace();

    expect(await screen.findByText("Docs")).toBeInTheDocument();
    expect(screen.getByText("readme.txt")).toBeInTheDocument();
    expect(screen.getByLabelText("选择空间")).toHaveValue("space-1");

    fireEvent.change(screen.getByLabelText("新建文件夹名称"), {
      target: { value: "New Folder" },
    });
    fireEvent.click(screen.getByRole("button", { name: "新建文件夹" }));
    expect(await screen.findByText("New Folder")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Docs" }));
    expect(await screen.findByText("inside.txt")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "根目录" }));
    expect(await screen.findByText("readme.txt")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("选择文件"), {
      target: { files: [makeFile("upload.txt", [1, 2, 3])] },
    });
    expect(await screen.findByText("upload.txt")).toBeInTheDocument();
    await waitFor(() => {
      expect(
        screen.getByRole("progressbar", { name: "upload.txt 上传进度" }),
      ).toHaveAttribute("aria-valuenow", "100");
    });
    expect(await screen.findByText("已完成")).toBeInTheDocument();
    expect(uploadRequest).toEqual({
      parentId: null,
      name: "upload.txt",
      contentType: "text/plain",
      sizeBytes: 3,
      preferredMode: null,
      allowFallback: false,
    });
    expect(xhrRequests).toContainEqual({
      method: "PUT",
      url: `${window.location.origin}/api/v1/uploads/upload-1/content`,
    });

    fireEvent.click(screen.getByRole("button", { name: "下载" }));
    await waitFor(() => {
      expect(downloadRequest).toEqual({
        preferredMode: "direct",
        allowFallback: true,
      });
    });
    await waitFor(() => expect(anchorClick).toHaveBeenCalledTimes(1));
  });

  it("renders ready image thumbnails and opens an on-demand preview dialog", async () => {
    const space = {
      id: "space-1",
      tenantId: "tenant-1",
      name: "Alice Space",
      description: "",
      kind: "personal",
      ownerUserId: "user-1",
      teamId: null,
      role: "owner",
      createdAt: "2026-12-24T00:00:00Z",
      updatedAt: "2026-12-24T00:00:00Z",
    };
    const imageEntry = {
      id: "img-1",
      spaceId: "space-1",
      parentId: null,
      kind: "file",
      name: "photo.png",
      sizeBytes: 2048,
      contentType: "image/png",
      createdBy: "user-1",
      createdAt: "2026-12-24T00:00:00Z",
      updatedAt: "2026-12-24T00:00:00Z",
    };
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request = input instanceof Request ? input : new Request(input, init);
      const url = new URL(request.url);
      if (url.pathname === "/api/v1/spaces") {
        return jsonResponse([space]);
      }
      if (url.pathname === "/api/v1/spaces/space-1/entries") {
        return jsonResponse([imageEntry]);
      }
      if (url.pathname === "/api/v1/files/img-1/preview/sm/status") {
        return jsonResponse({
          fileId: "img-1",
          variant: "sm",
          status: "ready",
          contentType: "image/webp",
          width: 256,
          height: 128,
          byteLength: 1234,
          updatedAt: "2026-12-24T00:00:00Z",
          error: null,
        });
      }
      if (url.pathname === "/api/v1/files/img-1/preview/md/status") {
        return jsonResponse({
          fileId: "img-1",
          variant: "md",
          status: "ready",
          contentType: "image/webp",
          width: 1024,
          height: 512,
          byteLength: 4321,
          updatedAt: "2026-12-24T00:00:00Z",
          error: null,
        });
      }
      return new Response(null, { status: 404 });
    });
    vi.stubGlobal("fetch", fetchMock);

    renderWorkspace();

    expect(await screen.findByText("photo.png")).toBeInTheDocument();
    await waitFor(() => {
      const thumbnail = document.querySelector("img.entry-thumb");
      expect(thumbnail).not.toBeNull();
      expect(thumbnail?.getAttribute("src")).toContain("/api/v1/files/img-1/preview/sm");
    });

    fireEvent.click(screen.getByRole("button", { name: "预览" }));
    expect(
      await screen.findByRole("dialog", { name: "photo.png 预览" }),
    ).toBeInTheDocument();
    await waitFor(() => {
      const preview = document.querySelector("img.preview-image");
      expect(preview?.getAttribute("src")).toContain("/api/v1/files/img-1/preview/md");
    });

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });
});
