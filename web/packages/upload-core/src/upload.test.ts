import { describe, expect, it, vi } from "vitest";

import { crc64NvmeBase64 } from "./crc64";
import { MemoryUploadSessionStore, uploadSessionKey } from "./session-store";
import {
  UploadAbortError,
  UploadCoreError,
  type UploadPutRequest,
  type UploadSessionDto,
  type UploadTransport,
  uploadFile,
} from "./upload";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function makeFile(content: Uint8Array, name: string, lastModified = 123) {
  const buffer = new ArrayBuffer(content.byteLength);
  new Uint8Array(buffer).set(content);
  return new File([buffer], name, {
    type: "application/octet-stream",
    lastModified,
  });
}

const baseSession: UploadSessionDto = {
  id: "upload-1",
  tenantId: "tenant-1",
  spaceId: "space-1",
  parentId: null,
  name: "small.txt",
  contentType: "text/plain",
  sizeBytes: 5,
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
};

function completedResponse(session: UploadSessionDto, name: string, sizeBytes: number) {
  return {
    upload: {
      ...session,
      status: "committed",
      completedAt: "2026-12-24T00:01:00Z",
    },
    file: {
      id: "file-1",
      tenantId: session.tenantId,
      spaceId: session.spaceId,
      parentId: session.parentId ?? null,
      name,
      sizeBytes,
      contentType: session.contentType,
      blobId: session.blobId,
      createdAt: "2026-12-24T00:01:00Z",
      updatedAt: "2026-12-24T00:01:00Z",
    },
  };
}

describe("crc64NvmeBase64", () => {
  it("matches the standard CRC64/NVME check vectors", () => {
    expect(crc64NvmeBase64(new Uint8Array())).toBe("AAAAAAAAAAA=");
    expect(crc64NvmeBase64(new TextEncoder().encode("123456789"))).toBe(
      "rosUhgp5mIg=",
    );
  });
});

describe("uploadFile", () => {
  it("uploads a single proxy file with progress and completes it", async () => {
    const store = new MemoryUploadSessionStore();
    const file = makeFile(new TextEncoder().encode("hello"), "small.txt");
    const requests: string[] = [];
    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input instanceof Request ? input.url : input);
      const method = init?.method ?? (input instanceof Request ? input.method : "GET");
      requests.push(`${method} ${url}`);
      if (url.endsWith("/api/v1/spaces/space-1/uploads") && method === "POST") {
        return jsonResponse(baseSession, 201);
      }
      if (url.endsWith("/api/v1/uploads/upload-1/complete") && method === "POST") {
        return jsonResponse(completedResponse(baseSession, "small.txt", 5));
      }
      return new Response(null, { status: 404 });
    }) as unknown as typeof fetch;
    const put = vi.fn(async (request: UploadPutRequest) => {
      request.onProgress?.(2);
      request.onProgress?.(request.body.size);
    });
    const progress: number[] = [];
    const phases: string[] = [];

    const result = await uploadFile({
      spaceId: "space-1",
      file,
      apiBaseUrl: "http://api.test",
      fetchImpl,
      transport: { put },
      store,
      onProgress: (event) => {
        progress.push(event.percent);
        phases.push(event.phase);
      },
    });

    expect(result.file.name).toBe("small.txt");
    expect(result.mode).toBe("proxy");
    expect(result.resumed).toBe(false);
    expect(put).toHaveBeenCalledTimes(1);
    expect(put.mock.calls[0][0].url).toBe(
      "http://api.test/api/v1/uploads/upload-1/content",
    );
    expect(put.mock.calls[0][0].body.size).toBe(5);
    expect(requests).toEqual([
      "POST http://api.test/api/v1/spaces/space-1/uploads",
      "POST http://api.test/api/v1/uploads/upload-1/complete",
    ]);
    expect(progress.at(-1)).toBe(100);
    expect(phases).toContain("uploading");
    expect(phases.at(-1)).toBe("completed");
    expect(
      store.get(
        uploadSessionKey({
          spaceId: "space-1",
          parentId: null,
          name: "small.txt",
          sizeBytes: 5,
          lastModified: 123,
        }),
      ),
    ).toBeNull();
  });

  it("resumes a direct multipart session from server ListParts", async () => {
    const store = new MemoryUploadSessionStore();
    const data = new TextEncoder().encode("abcdefghij");
    const file = makeFile(data, "big.bin", 456);
    const key = uploadSessionKey({
      spaceId: "space-1",
      parentId: null,
      name: "big.bin",
      sizeBytes: 10,
      lastModified: 456,
    });
    const multipartSession: UploadSessionDto = {
      ...baseSession,
      id: "upload-2",
      name: "big.bin",
      sizeBytes: 10,
      mode: "direct",
      requestedMode: "direct",
      strategy: "multipart",
      partSizeBytes: 4,
      partCount: 3,
      status: "uploading",
    };
    store.set(key, {
      uploadId: "upload-2",
      spaceId: "space-1",
      parentId: null,
      name: "big.bin",
      sizeBytes: 10,
      lastModified: 456,
      mode: "direct",
      strategy: "multipart",
      partSizeBytes: 4,
      partCount: 3,
      savedAt: Date.now(),
    });
    const presignedParts: number[] = [];
    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input instanceof Request ? input.url : input);
      const method = init?.method ?? (input instanceof Request ? input.method : "GET");
      if (url.endsWith("/api/v1/uploads/upload-2") && method === "GET") {
        return jsonResponse(multipartSession);
      }
      if (url.endsWith("/api/v1/uploads/upload-2/parts") && method === "GET") {
        return jsonResponse({
          upload: multipartSession,
          parts: [{ partNumber: 1, etag: "etag-1", sizeBytes: 4 }],
        });
      }
      const partPresign = url.match(/\/parts\/(\d+)\/presign$/);
      if (partPresign && method === "POST") {
        const part = Number(partPresign[1]);
        presignedParts.push(part);
        const body = JSON.parse(String(init?.body)) as { checksumValue: string };
        const slice = data.slice((part - 1) * 4, part === 3 ? 10 : part * 4);
        expect(body.checksumValue).toBe(crc64NvmeBase64(slice));
        return jsonResponse({
          method: "PUT",
          url: `https://storage.test/part-${part}`,
          headers: { "x-amz-checksum-crc64nvme": body.checksumValue },
          expiresAt: "2026-12-24T01:00:00Z",
        });
      }
      if (url.endsWith("/api/v1/uploads/upload-2/complete") && method === "POST") {
        return jsonResponse(completedResponse(multipartSession, "big.bin", 10));
      }
      return new Response(null, { status: 404 });
    }) as unknown as typeof fetch;
    const uploaded = new Map<number, Uint8Array>();
    const put = vi.fn(async (request: UploadPutRequest) => {
      const match = request.url.match(/part-(\d+)$/);
      const part = Number(match?.[1]);
      const bytes = new Uint8Array(await request.body.arrayBuffer());
      uploaded.set(part, bytes);
      expect(request.headers["x-amz-checksum-crc64nvme"]).toBe(
        crc64NvmeBase64(bytes),
      );
      request.onProgress?.(bytes.length);
    });

    const progress: number[] = [];
    const result = await uploadFile({
      spaceId: "space-1",
      file,
      apiBaseUrl: "http://api.test",
      fetchImpl,
      transport: { put },
      store,
      onProgress: (event) => progress.push(event.percent),
    });

    expect(result.resumed).toBe(true);
    expect(result.strategy).toBe("multipart");
    expect(presignedParts.sort()).toEqual([2, 3]);
    expect(put).toHaveBeenCalledTimes(2);
    expect([...uploaded.keys()].sort()).toEqual([2, 3]);
    expect(new TextDecoder().decode(uploaded.get(2))).toBe("efgh");
    expect(new TextDecoder().decode(uploaded.get(3))).toBe("ij");
    expect(progress.at(-1)).toBe(100);
    expect(store.get(key)).toBeNull();
  });

  it("retries retryable transport failures and succeeds", async () => {
    const store = new MemoryUploadSessionStore();
    const file = makeFile(new TextEncoder().encode("abc"), "retry.txt");
    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input instanceof Request ? input.url : input);
      const method = init?.method ?? (input instanceof Request ? input.method : "GET");
      if (url.endsWith("/api/v1/spaces/space-1/uploads") && method === "POST") {
        return jsonResponse({ ...baseSession, name: "retry.txt", sizeBytes: 3 }, 201);
      }
      if (url.endsWith("/api/v1/uploads/upload-1/complete") && method === "POST") {
        return jsonResponse({
          ...completedResponse(baseSession, "retry.txt", 3),
        });
      }
      return new Response(null, { status: 404 });
    }) as unknown as typeof fetch;
    let attempts = 0;
    const transport: UploadTransport = {
      put: vi.fn(async (request) => {
        attempts += 1;
        if (attempts === 1) {
          throw new UploadCoreError("temporary outage", {
            status: 503,
            retryable: true,
          });
        }
        request.onProgress?.(request.body.size);
      }),
    };

    const result = await uploadFile({
      spaceId: "space-1",
      file,
      apiBaseUrl: "http://api.test",
      fetchImpl,
      transport,
      store,
      maxRetries: 2,
      retryDelayMs: 0,
    });

    expect(result.file.name).toBe("retry.txt");
    expect(attempts).toBe(2);
  });

  it("aborts the server session when cancelled", async () => {
    const store = new MemoryUploadSessionStore();
    const file = makeFile(new TextEncoder().encode("hello"), "cancel.txt");
    const methods: string[] = [];
    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input instanceof Request ? input.url : input);
      const method = init?.method ?? (input instanceof Request ? input.method : "GET");
      methods.push(`${method} ${url}`);
      if (url.endsWith("/api/v1/spaces/space-1/uploads") && method === "POST") {
        return jsonResponse({ ...baseSession, name: "cancel.txt" }, 201);
      }
      if (url.endsWith("/api/v1/uploads/upload-1") && method === "DELETE") {
        return new Response(null, { status: 204 });
      }
      return new Response(null, { status: 404 });
    }) as unknown as typeof fetch;
    const controller = new AbortController();
    let started!: () => void;
    const startedPromise = new Promise<void>((resolve) => {
      started = resolve;
    });
    const transport: UploadTransport = {
      put: ({ signal }) =>
        new Promise<void>((_resolve, reject) => {
          started();
          signal?.addEventListener("abort", () => reject(new UploadAbortError()), {
            once: true,
          });
        }),
    };

    const promise = uploadFile({
      spaceId: "space-1",
      file,
      apiBaseUrl: "http://api.test",
      fetchImpl,
      transport,
      store,
      signal: controller.signal,
    });
    await startedPromise;
    controller.abort();

    await expect(promise).rejects.toBeInstanceOf(UploadAbortError);
    expect(methods).toContain("DELETE http://api.test/api/v1/uploads/upload-1");
    expect(
      store.get(
        uploadSessionKey({
          spaceId: "space-1",
          parentId: null,
          name: "cancel.txt",
          sizeBytes: 5,
          lastModified: 123,
        }),
      ),
    ).toBeNull();
  });
});
