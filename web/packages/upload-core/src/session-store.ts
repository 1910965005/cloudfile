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

export interface StoredUploadSessionRecord {
  key: string;
  session: StoredUploadSession;
}

export interface UploadSessionStore {
  get(key: string): StoredUploadSession | null | Promise<StoredUploadSession | null>;
  set(key: string, value: StoredUploadSession): void | Promise<void>;
  remove(key: string): void | Promise<void>;
  list?(): StoredUploadSessionRecord[] | Promise<StoredUploadSessionRecord[]>;
  clearExpired?(nowMs?: number): number | Promise<number>;
}

export interface UploadFingerprint {
  spaceId: string;
  parentId: string | null;
  name: string;
  sizeBytes: number;
  lastModified: number;
  targetFileId?: string | null;
}

export const UPLOAD_SESSION_TTL_MS = 24 * 60 * 60 * 1000;
export const DEFAULT_IDB_NAME = "cloudfile-upload-sessions";
export const DEFAULT_IDB_STORE = "sessions";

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

export function isUploadSessionExpired(
  session: StoredUploadSession,
  nowMs: number = Date.now(),
  ttlMs: number = UPLOAD_SESSION_TTL_MS,
): boolean {
  if (!Number.isFinite(session.savedAt)) {
    return true;
  }
  return nowMs - session.savedAt > ttlMs;
}

function safeLocalStorage(): Storage | null {
  try {
    return typeof window === "undefined" ? null : (window.localStorage ?? null);
  } catch {
    return null;
  }
}

function safeIndexedDB(): IDBFactory | null {
  try {
    return typeof window === "undefined" ? null : (window.indexedDB ?? null);
  } catch {
    return null;
  }
}

function readLegacyKeys(storage: Storage): string[] {
  const keys: string[] = [];
  for (let i = 0; i < storage.length; i += 1) {
    const fullKey = storage.key(i);
    if (fullKey && fullKey.startsWith(PREFIX)) {
      keys.push(fullKey.slice(PREFIX.length));
    }
  }
  return keys;
}

function readLegacyEntry(
  storage: Storage,
  key: string,
  nowMs: number,
  ttlMs: number,
): StoredUploadSession | null {
  try {
    const raw = storage.getItem(PREFIX + key);
    if (!raw) {
      return null;
    }
    const parsed: unknown = JSON.parse(raw);
    if (!isStoredSession(parsed) || isUploadSessionExpired(parsed, nowMs, ttlMs)) {
      storage.removeItem(PREFIX + key);
      return null;
    }
    return parsed;
  } catch {
    try {
      storage.removeItem(PREFIX + key);
    } catch {
      // Ignore cleanup errors.
    }
    return null;
  }
}

function sortRecordsDesc(records: StoredUploadSessionRecord[]): StoredUploadSessionRecord[] {
  return records.sort((a, b) => b.session.savedAt - a.session.savedAt);
}

export class LocalStorageUploadSessionStore implements UploadSessionStore {
  private readonly storage: Storage | null;
  private readonly ttlMs: number;

  constructor(storage?: Storage | null, ttlMs: number = UPLOAD_SESSION_TTL_MS) {
    this.ttlMs = ttlMs;
    if (storage !== undefined) {
      this.storage = storage;
    } else {
      this.storage = safeLocalStorage();
    }
  }

  get(key: string): StoredUploadSession | null {
    if (!this.storage) {
      return null;
    }
    return readLegacyEntry(this.storage, key, Date.now(), this.ttlMs);
  }

  set(key: string, value: StoredUploadSession): void {
    if (!this.storage) {
      return;
    }
    try {
      const normalized: StoredUploadSession = {
        ...value,
        savedAt: Number.isFinite(value.savedAt) ? value.savedAt : Date.now(),
      };
      this.storage.setItem(PREFIX + key, JSON.stringify(normalized));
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

  list(): StoredUploadSessionRecord[] {
    if (!this.storage) {
      return [];
    }
    const nowMs = Date.now();
    const records: StoredUploadSessionRecord[] = [];
    try {
      for (const key of readLegacyKeys(this.storage)) {
        const session = readLegacyEntry(this.storage, key, nowMs, this.ttlMs);
        if (session) {
          records.push({ key, session });
        }
      }
    } catch {
      return [];
    }
    return sortRecordsDesc(records);
  }

  clearExpired(nowMs: number = Date.now()): number {
    if (!this.storage) {
      return 0;
    }
    let removed = 0;
    try {
      for (const key of readLegacyKeys(this.storage)) {
        const raw = this.storage.getItem(PREFIX + key);
        if (!raw) {
          continue;
        }
        try {
          const parsed: unknown = JSON.parse(raw);
          if (!isStoredSession(parsed) || isUploadSessionExpired(parsed, nowMs, this.ttlMs)) {
            this.storage.removeItem(PREFIX + key);
            removed += 1;
          }
        } catch {
          this.storage.removeItem(PREFIX + key);
          removed += 1;
        }
      }
    } catch {
      return removed;
    }
    return removed;
  }
}

export class MemoryUploadSessionStore implements UploadSessionStore {
  private readonly values = new Map<string, StoredUploadSession>();
  private readonly ttlMs: number;

  constructor(ttlMs: number = UPLOAD_SESSION_TTL_MS) {
    this.ttlMs = ttlMs;
  }

  get(key: string): StoredUploadSession | null {
    const entry = this.values.get(key);
    if (!entry) {
      return null;
    }
    if (isUploadSessionExpired(entry, Date.now(), this.ttlMs)) {
      this.values.delete(key);
      return null;
    }
    return entry;
  }

  set(key: string, value: StoredUploadSession): void {
    this.values.set(key, {
      ...value,
      savedAt: Number.isFinite(value.savedAt) ? value.savedAt : Date.now(),
    });
  }

  remove(key: string): void {
    this.values.delete(key);
  }

  list(): StoredUploadSessionRecord[] {
    const nowMs = Date.now();
    const records: StoredUploadSessionRecord[] = [];
    for (const [key, session] of this.values.entries()) {
      if (isUploadSessionExpired(session, nowMs, this.ttlMs)) {
        this.values.delete(key);
      } else {
        records.push({ key, session });
      }
    }
    return sortRecordsDesc(records);
  }

  clearExpired(nowMs: number = Date.now()): number {
    let removed = 0;
    for (const [key, session] of this.values.entries()) {
      if (isUploadSessionExpired(session, nowMs, this.ttlMs)) {
        this.values.delete(key);
        removed += 1;
      }
    }
    return removed;
  }
}

export interface IndexedDbStoreOptions {
  dbName?: string;
  storeName?: string;
  ttlMs?: number;
  indexedDB?: IDBFactory | null;
  legacyStorage?: Storage | null;
  fallback?: UploadSessionStore;
}

function requestToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error("IndexedDB request failed"));
  });
}

function isStoredRecord(value: unknown): value is StoredUploadSessionRecord {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Partial<StoredUploadSessionRecord>;
  return typeof candidate.key === "string" && isStoredSession(candidate.session);
}

export class IndexedDbUploadSessionStore implements UploadSessionStore {
  private readonly dbName: string;
  private readonly storeName: string;
  private readonly ttlMs: number;
  private readonly idbFactory: IDBFactory | null;
  private readonly legacyStorage: Storage | null;
  private readonly fallback: UploadSessionStore;
  private dbPromise: Promise<IDBDatabase> | null = null;
  private idbFailed = false;

  constructor(options: IndexedDbStoreOptions = {}) {
    this.dbName = options.dbName ?? DEFAULT_IDB_NAME;
    this.storeName = options.storeName ?? DEFAULT_IDB_STORE;
    this.ttlMs = options.ttlMs ?? UPLOAD_SESSION_TTL_MS;
    this.idbFactory = options.indexedDB !== undefined ? options.indexedDB : safeIndexedDB();
    this.legacyStorage =
      options.legacyStorage !== undefined ? options.legacyStorage : safeLocalStorage();
    this.fallback =
      options.fallback ??
      (this.legacyStorage
        ? new LocalStorageUploadSessionStore(this.legacyStorage, this.ttlMs)
        : new MemoryUploadSessionStore(this.ttlMs));
  }

  private async openDb(): Promise<IDBDatabase | null> {
    if (this.idbFailed || !this.idbFactory) {
      return null;
    }
    if (!this.dbPromise) {
      this.dbPromise = new Promise<IDBDatabase>((resolve, reject) => {
        try {
          const request = this.idbFactory!.open(this.dbName, 1);
          request.onupgradeneeded = () => {
            const db = request.result;
            if (!db.objectStoreNames.contains(this.storeName)) {
              db.createObjectStore(this.storeName, { keyPath: "key" });
            }
          };
          request.onsuccess = () => resolve(request.result);
          request.onerror = () => reject(request.error ?? new Error("IndexedDB open failed"));
        } catch (error) {
          reject(error);
        }
      });
    }
    try {
      return await this.dbPromise;
    } catch {
      this.idbFailed = true;
      this.dbPromise = null;
      return null;
    }
  }

  private removeLegacyKey(key: string): void {
    if (!this.legacyStorage) {
      return;
    }
    try {
      this.legacyStorage.removeItem(PREFIX + key);
    } catch {
      // Ignore legacy cleanup failures.
    }
  }

  async get(key: string): Promise<StoredUploadSession | null> {
    const db = await this.openDb();
    if (!db) {
      return await this.fallback.get(key);
    }
    const nowMs = Date.now();
    try {
      const tx = db.transaction(this.storeName, "readonly");
      const store = tx.objectStore(this.storeName);
      const raw = await requestToPromise<unknown>(store.get(key));
      if (isStoredRecord(raw)) {
        if (isUploadSessionExpired(raw.session, nowMs, this.ttlMs)) {
          await this.remove(key);
          return null;
        }
        return raw.session;
      }
      if (this.legacyStorage) {
        const legacy = readLegacyEntry(this.legacyStorage, key, nowMs, this.ttlMs);
        if (legacy) {
          await this.set(key, legacy);
          return legacy;
        }
      }
      return null;
    } catch {
      this.idbFailed = true;
      return await this.fallback.get(key);
    }
  }

  async set(key: string, value: StoredUploadSession): Promise<void> {
    const normalized: StoredUploadSession = {
      ...value,
      savedAt: Number.isFinite(value.savedAt) ? value.savedAt : Date.now(),
    };
    const db = await this.openDb();
    if (!db) {
      await this.fallback.set(key, normalized);
      return;
    }
    try {
      const tx = db.transaction(this.storeName, "readwrite");
      const store = tx.objectStore(this.storeName);
      await requestToPromise(store.put({ key, session: normalized }));
      this.removeLegacyKey(key);
    } catch {
      this.idbFailed = true;
      await this.fallback.set(key, normalized);
    }
  }

  async remove(key: string): Promise<void> {
    this.removeLegacyKey(key);
    const db = await this.openDb();
    if (!db) {
      await this.fallback.remove(key);
      return;
    }
    try {
      const tx = db.transaction(this.storeName, "readwrite");
      const store = tx.objectStore(this.storeName);
      await requestToPromise(store.delete(key));
    } catch {
      this.idbFailed = true;
      await this.fallback.remove(key);
    }
  }

  async list(): Promise<StoredUploadSessionRecord[]> {
    const db = await this.openDb();
    if (!db) {
      return this.fallback.list ? await this.fallback.list() : [];
    }
    const nowMs = Date.now();
    try {
      if (this.legacyStorage) {
        for (const key of readLegacyKeys(this.legacyStorage)) {
          const legacy = readLegacyEntry(this.legacyStorage, key, nowMs, this.ttlMs);
          if (legacy) {
            const writeTx = db.transaction(this.storeName, "readwrite");
            await requestToPromise(writeTx.objectStore(this.storeName).put({ key, session: legacy }));
            this.removeLegacyKey(key);
          }
        }
      }
      const tx = db.transaction(this.storeName, "readonly");
      const all = await requestToPromise<unknown[]>(tx.objectStore(this.storeName).getAll());
      const records: StoredUploadSessionRecord[] = [];
      const expiredKeys: string[] = [];
      for (const item of all) {
        if (!isStoredRecord(item)) {
          continue;
        }
        if (isUploadSessionExpired(item.session, nowMs, this.ttlMs)) {
          expiredKeys.push(item.key);
        } else {
          records.push(item);
        }
      }
      if (expiredKeys.length > 0) {
        const cleanTx = db.transaction(this.storeName, "readwrite");
        const cleanStore = cleanTx.objectStore(this.storeName);
        for (const key of expiredKeys) {
          await requestToPromise(cleanStore.delete(key));
        }
      }
      return sortRecordsDesc(records);
    } catch {
      this.idbFailed = true;
      return this.fallback.list ? await this.fallback.list() : [];
    }
  }

  async clearExpired(nowMs: number = Date.now()): Promise<number> {
    let removed = 0;
    if (this.legacyStorage) {
      removed += new LocalStorageUploadSessionStore(this.legacyStorage, this.ttlMs).clearExpired(
        nowMs,
      );
    }
    const db = await this.openDb();
    if (!db) {
      if (this.fallback.clearExpired) {
        removed += await this.fallback.clearExpired(nowMs);
      }
      return removed;
    }
    try {
      const tx = db.transaction(this.storeName, "readonly");
      const all = await requestToPromise<unknown[]>(tx.objectStore(this.storeName).getAll());
      const staleKeys: string[] = [];
      for (const item of all) {
        if (isStoredRecord(item) && isUploadSessionExpired(item.session, nowMs, this.ttlMs)) {
          staleKeys.push(item.key);
        }
      }
      if (staleKeys.length > 0) {
        const cleanTx = db.transaction(this.storeName, "readwrite");
        const cleanStore = cleanTx.objectStore(this.storeName);
        for (const key of staleKeys) {
          await requestToPromise(cleanStore.delete(key));
        }
        removed += staleKeys.length;
      }
      return removed;
    } catch {
      this.idbFailed = true;
      return removed;
    }
  }
}

const fallbackStore = new MemoryUploadSessionStore();

export function defaultUploadSessionStore(): UploadSessionStore {
  if (typeof window !== "undefined") {
    const idb = safeIndexedDB();
    const ls = safeLocalStorage();
    if (idb) {
      return new IndexedDbUploadSessionStore({ indexedDB: idb, legacyStorage: ls });
    }
    if (ls) {
      return new LocalStorageUploadSessionStore(ls);
    }
  }
  return fallbackStore;
}

export async function listResumableSessions(
  store: UploadSessionStore = defaultUploadSessionStore(),
): Promise<StoredUploadSessionRecord[]> {
  if (!store.list) {
    return [];
  }
  return await store.list();
}

export async function clearResumableSession(
  key: string,
  store: UploadSessionStore = defaultUploadSessionStore(),
): Promise<void> {
  await store.remove(key);
}

export async function clearAllResumableSessions(
  store: UploadSessionStore = defaultUploadSessionStore(),
): Promise<void> {
  if (!store.list) {
    return;
  }
  const records = await store.list();
  for (const record of records) {
    await store.remove(record.key);
  }
}
