import { crc64NvmeBase64 } from "./crc64";
import {
  defaultUploadSessionStore,
  type StoredUploadSession,
  type UploadSessionStore,
  uploadSessionKey,
} from "./session-store";

export type UploadMode = "proxy" | "direct";
export type UploadPhase = "preparing" | "uploading" | "verifying" | "completed";

export interface UploadProgress {
  phase: UploadPhase;
  loadedBytes: number;
  totalBytes: number;
  percent: number;
  mode?: string;
  strategy?: string;
  completedParts: number;
  totalParts: number;
}

export interface UploadFileDto {
  id: string;
  tenantId: string;
  spaceId: string;
  parentId?: string | null;
  name: string;
  sizeBytes: number;
  contentType?: string | null;
  blobId?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface UploadSessionDto {
  id: string;
  tenantId: string;
  spaceId: string;
  parentId?: string | null;
  name: string;
  contentType?: string | null;
  sizeBytes: number;
  mode: string;
  requestedMode?: string | null;
  fallbackUsed: boolean;
  status: string;
  strategy: string;
  blobId: string;
  partSizeBytes: number;
  partCount: number;
  checksumAlgorithm: string;
  expiresAt: string;
  idleExpiresAt: string;
  createdAt: string;
  updatedAt: string;
  completedAt?: string | null;
  lastError?: string | null;
}

interface UploadPartDto {
  partNumber: number;
  etag: string;
  sizeBytes?: number | null;
  checksumCrc64Nvme?: string | null;
}

interface UploadPartsResponse {
  upload: UploadSessionDto;
  parts: UploadPartDto[];
}

interface CompleteUploadResponse {
  upload: UploadSessionDto;
  file: UploadFileDto;
}

interface PresignedUploadDto {
  method: string;
  url: string;
  headers: Record<string, string>;
  expiresAt: string;
}

export interface UploadResult {
  file: UploadFileDto;
  upload: UploadSessionDto;
  mode: string;
  strategy: string;
  resumed: boolean;
}

export class UploadCoreError extends Error {
  readonly status?: number;
  readonly code?: string;
  readonly retryable: boolean;

  constructor(
    message: string,
    options: { status?: number; code?: string; retryable?: boolean } = {},
  ) {
    super(message);
    this.name = "UploadCoreError";
    this.status = options.status;
    this.code = options.code;
    this.retryable = options.retryable ?? false;
  }
}

export class UploadAbortError extends Error {
  constructor() {
    super("上传已取消");
    this.name = "AbortError";
  }
}

export interface UploadPutRequest {
  url: string;
  headers: Record<string, string>;
  body: Blob;
  signal?: AbortSignal;
  onProgress?: (loadedBytes: number) => void;
}

export interface UploadTransport {
  put(request: UploadPutRequest): Promise<void>;
}

function errorFromXhr(xhr: XMLHttpRequest): UploadCoreError {
  const status = xhr.status;
  let message = status === 0 ? "网络连接失败，无法上传文件" : `上传失败（HTTP ${status}）`;
  let code: string | undefined;
  try {
    const parsed = JSON.parse(xhr.responseText) as {
      error?: { code?: string; message?: string };
    };
    if (parsed.error?.message) {
      message = parsed.error.message;
    }
    code = parsed.error?.code;
  } catch {
    // Non-JSON responses retain the HTTP status message.
  }
  return new UploadCoreError(message, {
    status,
    code,
    retryable: status === 0 || status === 408 || status === 429 || status >= 500,
  });
}

/** XHR transport gives reliable upload progress events for proxy and S3 PUTs. */
export const xhrUploadTransport: UploadTransport = {
  put({ url, headers, body, signal, onProgress }) {
    return new Promise<void>((resolve, reject) => {
      if (signal?.aborted) {
        reject(new UploadAbortError());
        return;
      }
      const xhr = new XMLHttpRequest();
      let settled = false;
      const cleanup = () => {
        signal?.removeEventListener("abort", handleAbort);
      };
      const handleAbort = () => {
        xhr.abort();
      };
      const succeed = () => {
        if (settled) {
          return;
        }
        settled = true;
        cleanup();
        resolve();
      };
      const fail = (error: Error) => {
        if (settled) {
          return;
        }
        settled = true;
        cleanup();
        reject(error);
      };
      xhr.open("PUT", url, true);
      for (const [name, value] of Object.entries(headers)) {
        if (name.toLowerCase() === "host") {
          continue;
        }
        xhr.setRequestHeader(name, value);
      }
      if (xhr.upload) {
        xhr.upload.onprogress = (event) => {
          if (event.lengthComputable) {
            onProgress?.(event.loaded);
          }
        };
      }
      xhr.onload = () => {
        if (xhr.status >= 200 && xhr.status < 300) {
          onProgress?.(body.size);
          succeed();
        } else {
          fail(errorFromXhr(xhr));
        }
      };
      xhr.onerror = () => {
        fail(errorFromXhr(xhr));
      };
      xhr.onabort = () => {
        fail(
          signal?.aborted
            ? new UploadAbortError()
            : new UploadCoreError("上传已中止", { retryable: false }),
        );
      };
      signal?.addEventListener("abort", handleAbort, { once: true });
      xhr.send(body);
    });
  },
};

export interface UploadOptions {
  spaceId: string;
  parentId?: string | null;
  /** Optional existing file ID: uploads a new version instead of a new file. */
  targetFileId?: string | null;
  file: File;
  preferredMode?: UploadMode | null;
  allowFallback?: boolean;
  concurrency?: number;
  maxRetries?: number;
  retryDelayMs?: number;
  onProgress?: (progress: UploadProgress) => void;
  signal?: AbortSignal;
  store?: UploadSessionStore;
  fetchImpl?: typeof fetch;
  transport?: UploadTransport;
  apiBaseUrl?: string;
}

function defaultApiBaseUrl(): string {
  return typeof window === "undefined" ? "" : window.location.origin;
}

function isAbortError(error: unknown): boolean {
  return (
    error instanceof UploadAbortError ||
    (typeof error === "object" &&
      error !== null &&
      "name" in error &&
      (error as { name?: string }).name === "AbortError")
  );
}

function isRetryable(error: unknown): boolean {
  if (isAbortError(error)) {
    return false;
  }
  if (error instanceof UploadCoreError) {
    return error.retryable;
  }
  return error instanceof TypeError;
}

function delay(ms: number, signal?: AbortSignal): Promise<void> {
  if (ms <= 0) {
    return signal?.aborted ? Promise.reject(new UploadAbortError()) : Promise.resolve();
  }
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new UploadAbortError());
      return;
    }
    const handleAbort = () => {
      clearTimeout(timer);
      reject(new UploadAbortError());
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", handleAbort);
      resolve();
    }, ms);
    signal?.addEventListener("abort", handleAbort, { once: true });
  });
}

async function requestJson<T>(
  fetchImpl: typeof fetch,
  baseUrl: string,
  path: string,
  init: RequestInit = {},
): Promise<T> {
  const headers = new Headers(init.headers);
  if (init.body !== undefined && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  const response = await fetchImpl(`${baseUrl}${path}`, {
    credentials: "same-origin",
    ...init,
    headers,
  });
  if (!response.ok) {
    let message = `请求失败（HTTP ${response.status}）`;
    let code: string | undefined;
    try {
      const parsed = (await response.json()) as {
        error?: { code?: string; message?: string };
      };
      if (parsed.error?.message) {
        message = parsed.error.message;
      }
      code = parsed.error?.code;
    } catch {
      // Keep the fallback message for non-JSON errors.
    }
    throw new UploadCoreError(message, {
      status: response.status,
      code,
      retryable: response.status === 408 || response.status === 429 || response.status >= 500,
    });
  }
  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
}

async function withRetries<T>(
  task: (attempt: number) => Promise<T>,
  maxRetries: number,
  retryDelayMs: number,
  signal?: AbortSignal,
): Promise<T> {
  let attempt = 0;
  for (;;) {
    if (signal?.aborted) {
      throw new UploadAbortError();
    }
    try {
      return await task(attempt);
    } catch (error) {
      if (signal?.aborted) {
        throw new UploadAbortError();
      }
      if (attempt >= maxRetries || !isRetryable(error)) {
        throw error;
      }
      const wait = retryDelayMs * 2 ** attempt;
      attempt += 1;
      await delay(wait, signal);
    }
  }
}

async function runPool<T>(
  items: T[],
  concurrency: number,
  worker: (item: T, signal: AbortSignal) => Promise<void>,
  externalSignal?: AbortSignal,
): Promise<void> {
  if (items.length === 0) {
    return;
  }
  if (externalSignal?.aborted) {
    throw new UploadAbortError();
  }
  const controller = new AbortController();
  const forwardAbort = () => controller.abort();
  externalSignal?.addEventListener("abort", forwardAbort, { once: true });
  let nextIndex = 0;
  let firstError: unknown = null;
  const workerCount = Math.max(1, Math.min(concurrency, items.length));
  try {
    await Promise.all(
      Array.from({ length: workerCount }, async () => {
        for (;;) {
          if (controller.signal.aborted) {
            return;
          }
          const index = nextIndex;
          nextIndex += 1;
          if (index >= items.length) {
            return;
          }
          try {
            await worker(items[index], controller.signal);
          } catch (error) {
            if (!firstError) {
              firstError = error;
              controller.abort();
            }
            return;
          }
        }
      }),
    );
  } finally {
    externalSignal?.removeEventListener("abort", forwardAbort);
  }
  if (externalSignal?.aborted) {
    throw new UploadAbortError();
  }
  if (firstError) {
    throw firstError;
  }
}

function expectedPartSize(session: UploadSessionDto, partNumber: number): number {
  if (partNumber < 1 || partNumber > session.partCount) {
    throw new UploadCoreError("分片编号超出范围");
  }
  return partNumber < session.partCount
    ? session.partSizeBytes
    : session.sizeBytes - session.partSizeBytes * (partNumber - 1);
}

function isActiveStatus(status: string): boolean {
  return (
    status === "preparing" ||
    status === "created" ||
    status === "uploading" ||
    status === "verifying" ||
    status === "committing"
  );
}

function storedSessionFromCreate(
  session: UploadSessionDto,
  fingerprint: {
    spaceId: string;
    parentId: string | null;
    name: string;
    sizeBytes: number;
    lastModified: number;
    targetFileId?: string | null;
  },
): StoredUploadSession {
  return {
    uploadId: session.id,
    spaceId: session.spaceId,
    parentId: session.parentId ?? null,
    name: session.name,
    sizeBytes: session.sizeBytes,
    lastModified: fingerprint.lastModified,
    mode: session.mode,
    strategy: session.strategy,
    partSizeBytes: session.partSizeBytes,
    partCount: session.partCount,
    targetFileId: fingerprint.targetFileId ?? null,
    savedAt: Date.now(),
  };
}

function storedSessionMatches(
  stored: StoredUploadSession,
  session: UploadSessionDto,
  options: UploadOptions,
): boolean {
  return (
    stored.uploadId === session.id &&
    session.spaceId === options.spaceId &&
    session.name === options.file.name &&
    session.sizeBytes === options.file.size &&
    (session.parentId ?? null) === (options.parentId ?? null) &&
    (stored.targetFileId ?? null) === (options.targetFileId ?? null)
  );
}

export async function uploadFile(options: UploadOptions): Promise<UploadResult> {
  const { file, spaceId, parentId = null, signal } = options;
  const fetchImpl = options.fetchImpl ?? ((input, init) => globalThis.fetch(input, init));
  const transport = options.transport ?? xhrUploadTransport;
  const store = options.store ?? defaultUploadSessionStore();
  const baseUrl = options.apiBaseUrl ?? defaultApiBaseUrl();
  const concurrency = Math.max(1, Math.min(options.concurrency ?? 4, 16));
  const maxRetries = Math.max(0, options.maxRetries ?? 3);
  const retryDelayMs = Math.max(0, options.retryDelayMs ?? 500);
  const key = uploadSessionKey({
    spaceId,
    parentId,
    name: file.name,
    sizeBytes: file.size,
    lastModified: file.lastModified,
    targetFileId: options.targetFileId ?? null,
  });

  let uploadId: string | null = null;
  let session: UploadSessionDto | null = null;
  let resumed = false;

  const report = (
    phase: UploadPhase,
    loadedBytes: number,
    completedParts = 0,
    totalParts = 0,
  ) => {
    const totalBytes = file.size;
    if (!options.onProgress) {
      return;
    }
    const loaded = Math.max(0, Math.min(loadedBytes, totalBytes));
    const percent =
      totalBytes === 0
        ? phase === "completed"
          ? 100
          : 0
        : Math.min(100, Math.round((loaded / totalBytes) * 100));
    options.onProgress({
      phase,
      loadedBytes: loaded,
      totalBytes,
      percent,
      mode: session?.mode,
      strategy: session?.strategy,
      completedParts,
      totalParts,
    });
  };

  try {
    report("preparing", 0);
    if (signal?.aborted) {
      throw new UploadAbortError();
    }

    const stored = await store.get(key);
    if (stored) {
      uploadId = stored.uploadId;
      let existing: UploadSessionDto | null = null;
      try {
        existing = await requestJson<UploadSessionDto>(
          fetchImpl,
          baseUrl,
          `/api/v1/uploads/${stored.uploadId}`,
          { method: "GET", signal },
        );
      } catch (error) {
        if (error instanceof UploadCoreError && error.status === 404) {
          await store.remove(key);
          uploadId = null;
        } else if (isAbortError(error)) {
          throw new UploadAbortError();
        } else {
          throw error;
        }
      }
      if (existing) {
        if (!storedSessionMatches(stored, existing, options)) {
          await store.remove(key);
          uploadId = null;
        } else if (existing.status === "committed") {
          session = existing;
          const completed = await requestJson<CompleteUploadResponse>(
            fetchImpl,
            baseUrl,
            `/api/v1/uploads/${existing.id}/complete`,
            { method: "POST", signal },
          );
          await store.remove(key);
          report(
            "completed",
            file.size,
            existing.partCount,
            existing.partCount,
          );
          return {
            file: completed.file,
            upload: completed.upload,
            mode: existing.mode,
            strategy: existing.strategy,
            resumed: true,
          };
        } else if (isActiveStatus(existing.status)) {
          session = existing;
          resumed = true;
        } else {
          await store.remove(key);
          uploadId = null;
        }
      }
    }

    if (!session) {
      const created = await requestJson<UploadSessionDto>(
        fetchImpl,
        baseUrl,
        `/api/v1/spaces/${spaceId}/uploads`,
        {
          method: "POST",
          signal,
          body: JSON.stringify({
            parentId,
            name: file.name,
            contentType: file.type || null,
            sizeBytes: file.size,
            preferredMode: options.preferredMode ?? null,
            allowFallback: options.allowFallback ?? false,
            targetFileId: options.targetFileId ?? undefined,
          }),
        },
      );
      session = created;
      uploadId = created.id;
      await store.set(
        key,
        storedSessionFromCreate(created, {
          spaceId,
          parentId,
          name: file.name,
          sizeBytes: file.size,
          lastModified: file.lastModified,
          targetFileId: options.targetFileId ?? null,
        }),
      );
    }

    const activeSession = session;
    uploadId = activeSession.id;
    const totalParts = activeSession.strategy === "multipart" ? activeSession.partCount : 0;
    let completedParts = 0;

    if (activeSession.strategy === "single") {
      if (
        activeSession.status !== "verifying" &&
        activeSession.status !== "committing"
      ) {
        let loaded = 0;
        const setLoaded = (value: number) => {
          loaded = value;
          report("uploading", loaded, 0, 0);
        };
        if (activeSession.mode === "direct") {
          report("preparing", 0, 0, 0);
          const bytes = new Uint8Array(await file.arrayBuffer());
          const checksum = crc64NvmeBase64(bytes);
          await withRetries(
            async () => {
              setLoaded(0);
              const signed = await requestJson<PresignedUploadDto>(
                fetchImpl,
                baseUrl,
                `/api/v1/uploads/${activeSession.id}/content/presign`,
                {
                  method: "POST",
                  signal,
                  body: JSON.stringify({ checksumValue: checksum }),
                },
              );
              await transport.put({
                url: signed.url,
                headers: signed.headers,
                body: file,
                signal,
                onProgress: setLoaded,
              });
            },
            maxRetries,
            retryDelayMs,
            signal,
          );
        } else {
          await withRetries(
            async () => {
              setLoaded(0);
              await transport.put({
                url: `${baseUrl}/api/v1/uploads/${activeSession.id}/content`,
                headers: {},
                body: file,
                signal,
                onProgress: setLoaded,
              });
            },
            maxRetries,
            retryDelayMs,
            signal,
          );
        }
        setLoaded(file.size);
      }
    } else if (activeSession.status !== "committing") {
      const partLoaded = new Map<number, number>();
      const uploadedParts = new Set<number>();
      let loadedTotal = 0;
      const partSizes = new Map<number, number>();
      for (let part = 1; part <= activeSession.partCount; part += 1) {
        partSizes.set(part, expectedPartSize(activeSession, part));
      }

      if (resumed || activeSession.status !== "created") {
        const listed = await requestJson<UploadPartsResponse>(
          fetchImpl,
          baseUrl,
          `/api/v1/uploads/${activeSession.id}/parts`,
          { method: "GET", signal },
        );
        for (const part of listed.parts) {
          const expected = partSizes.get(part.partNumber);
          if (expected !== undefined && part.sizeBytes === expected) {
            uploadedParts.add(part.partNumber);
            partLoaded.set(part.partNumber, expected);
            loadedTotal += expected;
            completedParts += 1;
          }
        }
      }
      report("uploading", loadedTotal, completedParts, totalParts);

      const missingParts: number[] = [];
      for (let part = 1; part <= activeSession.partCount; part += 1) {
        if (!uploadedParts.has(part)) {
          missingParts.push(part);
        }
      }

      const setPartLoaded = (partNumber: number, value: number) => {
        const expected = partSizes.get(partNumber) ?? 0;
        const previous = partLoaded.get(partNumber) ?? 0;
        const next = Math.max(0, Math.min(value, expected));
        partLoaded.set(partNumber, next);
        loadedTotal += next - previous;
        report("uploading", loadedTotal, completedParts, totalParts);
      };

      await runPool(
        missingParts,
        concurrency,
        async (partNumber, poolSignal) => {
          const expected = partSizes.get(partNumber) ?? 0;
          const start = activeSession.partSizeBytes * (partNumber - 1);
          const partBlob = file.slice(start, start + expected);
          let checksum: string | null = null;
          if (activeSession.mode === "direct") {
            const bytes = new Uint8Array(await partBlob.arrayBuffer());
            checksum = crc64NvmeBase64(bytes);
          }
          await withRetries(
            async () => {
              setPartLoaded(partNumber, 0);
              if (activeSession.mode === "direct" && checksum !== null) {
                const signed = await requestJson<PresignedUploadDto>(
                  fetchImpl,
                  baseUrl,
                  `/api/v1/uploads/${activeSession.id}/parts/${partNumber}/presign`,
                  {
                    method: "POST",
                    signal: poolSignal,
                    body: JSON.stringify({ checksumValue: checksum }),
                  },
                );
                await transport.put({
                  url: signed.url,
                  headers: signed.headers,
                  body: partBlob,
                  signal: poolSignal,
                  onProgress: (loaded) => setPartLoaded(partNumber, loaded),
                });
              } else {
                await transport.put({
                  url: `${baseUrl}/api/v1/uploads/${activeSession.id}/parts/${partNumber}`,
                  headers: {},
                  body: partBlob,
                  signal: poolSignal,
                  onProgress: (loaded) => setPartLoaded(partNumber, loaded),
                });
              }
            },
            maxRetries,
            retryDelayMs,
            poolSignal,
          );
          setPartLoaded(partNumber, expected);
          completedParts += 1;
          report("uploading", loadedTotal, completedParts, totalParts);
        },
        signal,
      );
    }

    report("verifying", file.size, completedParts, totalParts);
    const completed = await withRetries(
      () =>
        requestJson<CompleteUploadResponse>(
          fetchImpl,
          baseUrl,
          `/api/v1/uploads/${activeSession.id}/complete`,
          { method: "POST", signal },
        ),
      maxRetries,
      retryDelayMs,
      signal,
    );
    await store.remove(key);
    report("completed", file.size, totalParts, totalParts);
    return {
      file: completed.file,
      upload: completed.upload,
      mode: activeSession.mode,
      strategy: activeSession.strategy,
      resumed,
    };
  } catch (error) {
    if (signal?.aborted || isAbortError(error)) {
      if (uploadId) {
        try {
          await requestJson<void>(fetchImpl, baseUrl, `/api/v1/uploads/${uploadId}`, {
            method: "DELETE",
          });
        } catch {
          // The upload may already be terminal; cancellation stays best-effort.
        }
      }
      await store.remove(key);
      throw new UploadAbortError();
    }
    throw error;
  }
}
