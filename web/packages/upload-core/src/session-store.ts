export interface StoredUploadSession {
  uploadId: string;
  spaceId: string;
  parentId: string | null;
  name: string;
  sizeBytes: number;
  lastModified: number;
  targetFileId?: string | null;
  mode: string;
  strategy: string;
  partSizeBytes: number;
  partCount: number;
  savedAt: number;
}

export interface UploadSessionStore {
  get(key: string): StoredUploadSession | null;
  set(key: string, value: StoredUploadSession): void;
  remove(key: string): void;
}

export interface UploadFingerprint {
  spaceId: string;
  parentId: string | null;
  name: string;
  sizeBytes: number;
  lastModified: number;
  targetFileId?: string | null;
}

export function uploadSessionKey(fingerprint: UploadFingerprint): string {
  return [
    fingerprint.spaceId,
    fingerprint.parentId ?? "root",
    encodeURIComponent(fingerprint.name),
    fingerprint.sizeBytes,
    fingerprint.lastModified,
    fingerprint.targetFileId ?? "new",
  ].join(":");
}

const PREFIX = "cloudfile.upload.session.v1.";

function isStoredSession(value: unknown): value is StoredUploadSession {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Partial<StoredUploadSession>;
  return (
    typeof candidate.uploadId === "string" &&
    typeof candidate.spaceId === "string" &&
    typeof candidate.name === "string" &&
    typeof candidate.sizeBytes === "number" &&
    typeof candidate.mode === "string" &&
    typeof candidate.strategy === "string" &&
    typeof candidate.partSizeBytes === "number" &&
    typeof candidate.partCount === "number"
  );
}

export class LocalStorageUploadSessionStore implements UploadSessionStore {
  private readonly storage: Storage | null;

  constructor(storage?: Storage) {
    if (storage) {
      this.storage = storage;
    } else {
      try {
        this.storage = typeof window === "undefined" ? null : window.localStorage;
      } catch {
        this.storage = null;
      }
    }
  }

  get(key: string): StoredUploadSession | null {
    if (!this.storage) {
      return null;
    }
    try {
      const raw = this.storage.getItem(PREFIX + key);
      if (!raw) {
        return null;
      }
      const parsed: unknown = JSON.parse(raw);
      return isStoredSession(parsed) ? parsed : null;
    } catch {
      return null;
    }
  }

  set(key: string, value: StoredUploadSession): void {
    if (!this.storage) {
      return;
    }
    try {
      this.storage.setItem(PREFIX + key, JSON.stringify(value));
    } catch {
      // Storage can be unavailable or full; persistence is best-effort.
    }
  }

  remove(key: string): void {
    if (!this.storage) {
      return;
    }
    try {
      this.storage.removeItem(PREFIX + key);
    } catch {
      // Ignore storage access failures.
    }
  }
}

export class MemoryUploadSessionStore implements UploadSessionStore {
  private readonly values = new Map<string, StoredUploadSession>();

  get(key: string): StoredUploadSession | null {
    return this.values.get(key) ?? null;
  }

  set(key: string, value: StoredUploadSession): void {
    this.values.set(key, value);
  }

  remove(key: string): void {
    this.values.delete(key);
  }
}

const fallbackStore = new MemoryUploadSessionStore();

export function defaultUploadSessionStore(): UploadSessionStore {
  if (typeof window !== "undefined") {
    try {
      if (window.localStorage) {
        return new LocalStorageUploadSessionStore(window.localStorage);
      }
    } catch {
      // Fall through to the in-memory store.
    }
  }
  return fallbackStore;
}
