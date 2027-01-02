import { describe, expect, it, vi } from "vitest";

import {
  IndexedDbUploadSessionStore,
  LocalStorageUploadSessionStore,
  MemoryUploadSessionStore,
  UPLOAD_SESSION_TTL_MS,
  clearAllResumableSessions,
  clearResumableSession,
  listResumableSessions,
  uploadFile,
  uploadSessionKey,
  type StoredUploadSession,
  type UploadSessionStore,
} from "./index";

function makeSession(overrides: Partial<StoredUploadSession> = {}): StoredUploadSession {
  return {
    uploadId: "up-1",
    spaceId: "space-1",
    parentId: null,
    name: "archive.tar.gz",
    sizeBytes: 1024,
    lastModified: 1700000000000,
    targetFileId: null,
    mode: "proxy",
    strategy: "single",
    partSizeBytes: 1024,
    partCount: 1,
    savedAt: Date.now(),
    ...overrides,
  };
}

function createFakeIndexedDb(options: { failOpen?: boolean } = {}): IDBFactory {
  const stores = new Map<string, Map<string, unknown>>();

  function createRequest<T>(executor: () => T): IDBRequest<T> {
    const request = {
      result: undefined as unknown as T,
      error: null as DOMException | null,
      onsuccess: null as ((ev: Event) => void) | null,
      onerror: null as ((ev: Event) => void) | null,
    };
    queueMicrotask(() => {
      try {
        request.result = executor();
        request.onsuccess?.(new Event("success"));
      } catch (error) {
        request.error = error as DOMException;
        request.onerror?.(new Event("error"));
      }
    });
    return request as unknown as IDBRequest<T>;
  }

  return {
    open(_name: string, _version?: number) {
      const request = {
        result: null as unknown as IDBDatabase,
        error: null as DOMException | null,
        onsuccess: null as ((ev: Event) => void) | null,
        onerror: null as ((ev: Event) => void) | null,
        onupgradeneeded: null as ((ev: IDBVersionChangeEvent) => void) | null,
      };
      queueMicrotask(() => {
        if (options.failOpen) {
          request.error = new DOMException("blocked");
          request.onerror?.(new Event("error"));
          return;
        }
        const db = {
          objectStoreNames: {
            contains: (storeName: string) => stores.has(storeName),
          },
          createObjectStore: (storeName: string) => {
            if (!stores.has(storeName)) {
              stores.set(storeName, new Map<string, unknown>());
            }
            return {} as IDBObjectStore;
          },
          transaction: (storeName: string) => {
            const map = stores.get(storeName) ?? new Map<string, unknown>();
            stores.set(storeName, map);
            return {
              objectStore: () => ({
                get: (key: string) => createRequest(() => map.get(key)),
                getAll: () => createRequest(() => Array.from(map.values())),
                put: (value: { key: string }) =>
                  createRequest(() => {
                    map.set(value.key, value);
                    return value.key;
                  }),
                delete: (key: string) =>
                  createRequest(() => {
                    map.delete(key);
                    return undefined;
                  }),
              }),
            } as unknown as IDBTransaction;
          },
        } as unknown as IDBDatabase;
        request.result = db;
        request.onupgradeneeded?.(new Event("upgradeneeded") as IDBVersionChangeEvent);
        request.onsuccess?.(new Event("success"));
      });
      return request as unknown as IDBOpenDBRequest;
    },
  } as unknown as IDBFactory;
}

describe("AB-5 IndexedDbUploadSessionStore and resume helpers", () => {
  it("supports set/get/list/remove and cleans up entries older than 24h", async () => {
    const now = Date.now();
    const store = new IndexedDbUploadSessionStore({
      indexedDB: createFakeIndexedDb(),
      legacyStorage: null,
      ttlMs: UPLOAD_SESSION_TTL_MS,
    });

    const freshKey = "k-fresh";
    const staleKey = "k-stale";
    await store.set(freshKey, makeSession({ uploadId: "fresh", savedAt: now }));
    await store.set(
      staleKey,
      makeSession({ uploadId: "stale", savedAt: now - UPLOAD_SESSION_TTL_MS - 1000 }),
    );

    expect((await store.get(freshKey))?.uploadId).toBe("fresh");
    expect(await store.get(staleKey)).toBeNull();

    const listed = await listResumableSessions(store);
    expect(listed).toHaveLength(1);
    expect(listed[0]?.key).toBe(freshKey);

    await store.set(
      "k-stale-2",
      makeSession({ uploadId: "stale-2", savedAt: now - UPLOAD_SESSION_TTL_MS - 5000 }),
    );
    expect(await store.clearExpired(now)).toBe(1);

    await clearResumableSession(freshKey, store);
    expect(await store.get(freshKey)).toBeNull();
  });

  it("migrates legacy localStorage sessions into IndexedDB", async () => {
    const legacy = new LocalStorageUploadSessionStore(window.localStorage);
    const key = uploadSessionKey({
      spaceId: "space-1",
      parentId: null,
      name: "legacy.bin",
      sizeBytes: 2048,
      lastModified: 1,
    });
    legacy.set(key, makeSession({ uploadId: "legacy-id", name: "legacy.bin", sizeBytes: 2048 }));

    const store = new IndexedDbUploadSessionStore({
      indexedDB: createFakeIndexedDb(),
      legacyStorage: window.localStorage,
    });

    const migrated = await store.get(key);
    expect(migrated?.uploadId).toBe("legacy-id");
    expect(legacy.get(key)).toBeNull();

    await clearAllResumableSessions(store);
    expect(await listResumableSessions(store)).toEqual([]);
  });

  it("falls back to LocalStorage and Memory when IndexedDB fails or is absent", async () => {
    window.localStorage.clear();
    const brokenIdbStore = new IndexedDbUploadSessionStore({
      indexedDB: createFakeIndexedDb({ failOpen: true }),
      legacyStorage: window.localStorage,
    });
    await brokenIdbStore.set("fb-1", makeSession({ uploadId: "fb-id" }));
    expect((await brokenIdbStore.get("fb-1"))?.uploadId).toBe("fb-id");
    expect(new LocalStorageUploadSessionStore(window.localStorage).get("fb-1")?.uploadId).toBe(
      "fb-id",
    );

    const memory = new MemoryUploadSessionStore();
    const noStorageStore = new IndexedDbUploadSessionStore({
      indexedDB: null,
      legacyStorage: null,
      fallback: memory,
    });
    await noStorageStore.set("mem-1", makeSession({ uploadId: "mem-id" }));
    expect((await noStorageStore.get("mem-1"))?.uploadId).toBe("mem-id");
  });

  it("awaits async UploadSessionStore methods inside uploadFile", async () => {
    const backing = new Map<string, StoredUploadSession>();
    const asyncStore: UploadSessionStore = {
      get: vi.fn(async (key: string) => backing.get(key) ?? null),
      set: vi.fn(async (key: string, value: StoredUploadSession) => {
        backing.set(key, value);
      }),
      remove: vi.fn(async (key: string) => {
        backing.delete(key);
      }),
    };

    const file = new File(["hello"], "async.txt", { type: "text/plain" });
    const session = {
      id: "up-async-1",
      tenantId: "t-1",
      spaceId: "space-1",
      parentId: null,
      name: "async.txt",
      contentType: "text/plain",
      sizeBytes: file.size,
      mode: "proxy",
      requestedMode: "proxy",
      fallbackUsed: false,
      status: "created",
      strategy: "single",
      blobId: "b-1",
      partSizeBytes: file.size,
      partCount: 1,
      checksumAlgorithm: "crc64nvme",
      expiresAt: "2099-01-01T00:00:00Z",
      idleExpiresAt: "2099-01-01T00:00:00Z",
      createdAt: "2027-01-01T00:00:00Z",
      updatedAt: "2027-01-01T00:00:00Z",
    };

    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith("/api/v1/spaces/space-1/uploads") && init?.method === "POST") {
        return new Response(JSON.stringify(session), {
          status: 201,
          headers: { "content-type": "application/json" },
        });
      }
      if (url.endsWith("/api/v1/uploads/up-async-1/complete") && init?.method === "POST") {
        return new Response(
          JSON.stringify({
            upload: { ...session, status: "completed" },
            file: {
              id: "f-async-1",
              tenantId: "t-1",
              spaceId: "space-1",
              parentId: null,
              name: "async.txt",
              sizeBytes: file.size,
              contentType: "text/plain",
              blobId: "b-1",
              createdAt: "2027-01-01T00:00:00Z",
              updatedAt: "2027-01-01T00:00:00Z",
            },
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      return new Response("not found", { status: 404 });
    });

    const result = await uploadFile({
      spaceId: "space-1",
      file,
      store: asyncStore,
      fetchImpl,
      transport: { put: vi.fn(async () => {}) },
      apiBaseUrl: "http://example.test",
    });

    expect(result.file.id).toBe("f-async-1");
    expect(asyncStore.get).toHaveBeenCalledTimes(1);
    expect(asyncStore.set).toHaveBeenCalledTimes(1);
    expect(asyncStore.remove).toHaveBeenCalledTimes(1);
  });
});
