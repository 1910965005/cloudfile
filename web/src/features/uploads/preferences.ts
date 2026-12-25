import type { UploadMode } from "@cloudfile/upload-core";

export type PreferredUploadMode = "auto" | UploadMode;

export interface UploadPreferences {
  mode: PreferredUploadMode;
  concurrency: number;
}

export const UPLOAD_PREFERENCES_KEY = "cloudfile.upload.preferences";
export const UPLOAD_PREFERENCES_EVENT = "cloudfile:upload-preferences";

const DEFAULT_PREFERENCES: UploadPreferences = {
  mode: "auto",
  concurrency: 4,
};

function normalizeMode(value: unknown): PreferredUploadMode {
  return value === "proxy" || value === "direct" ? value : "auto";
}

function normalizeConcurrency(value: unknown): number {
  const parsed = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(parsed)) return DEFAULT_PREFERENCES.concurrency;
  return Math.min(8, Math.max(1, Math.trunc(parsed)));
}

export function readUploadPreferences(): UploadPreferences {
  try {
    const raw = window.localStorage.getItem(UPLOAD_PREFERENCES_KEY);
    if (!raw) return { ...DEFAULT_PREFERENCES };
    const parsed = JSON.parse(raw) as Partial<UploadPreferences>;
    return {
      mode: normalizeMode(parsed.mode),
      concurrency: normalizeConcurrency(parsed.concurrency),
    };
  } catch {
    return { ...DEFAULT_PREFERENCES };
  }
}

export function saveUploadPreferences(preferences: UploadPreferences): UploadPreferences {
  const normalized: UploadPreferences = {
    mode: normalizeMode(preferences.mode),
    concurrency: normalizeConcurrency(preferences.concurrency),
  };
  try {
    window.localStorage.setItem(UPLOAD_PREFERENCES_KEY, JSON.stringify(normalized));
  } catch {
    // Ignore storage failures.
  }
  window.dispatchEvent(new CustomEvent(UPLOAD_PREFERENCES_EVENT, { detail: normalized }));
  return normalized;
}
