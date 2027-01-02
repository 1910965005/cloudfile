import type { FileRequestDto } from "./api/extras";

export interface FileRequestMimePreset {
  id: string;
  label: string;
  types: readonly string[];
}

export const FILE_REQUEST_MIME_PRESETS: readonly FileRequestMimePreset[] = [
  {
    id: "images",
    label: "图片",
    types: ["image/*"],
  },
  {
    id: "pdf",
    label: "PDF",
    types: ["application/pdf"],
  },
  {
    id: "documents",
    label: "文档",
    types: [
      "application/pdf",
      "text/plain",
      "text/markdown",
      "text/csv",
      "application/msword",
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
      "application/vnd.ms-excel",
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
      "application/vnd.ms-powerpoint",
      "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ],
  },
  {
    id: "archives",
    label: "压缩包",
    types: [
      "application/zip",
      "application/gzip",
      "application/x-tar",
      "application/x-7z-compressed",
      "application/vnd.rar",
    ],
  },
  {
    id: "media",
    label: "音视频",
    types: ["video/*", "audio/*"],
  },
];

const MIME_TOKEN_RE = /^[a-z0-9!#$&^_.+-]+$/;

export function isValidMimePattern(raw: string): boolean {
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed.length > 200) {
    return false;
  }
  const lower = trimmed.toLowerCase();
  if (lower === "*" || lower === "*/*") {
    return true;
  }
  const slashIndex = lower.indexOf("/");
  if (slashIndex === -1 || slashIndex !== lower.lastIndexOf("/")) {
    return false;
  }
  const kind = lower.slice(0, slashIndex);
  const subtype = lower.slice(slashIndex + 1);
  return (
    MIME_TOKEN_RE.test(kind) &&
    (subtype === "*" || MIME_TOKEN_RE.test(subtype))
  );
}

export function resolveAllowedContentTypes(
  selectedPresetIds: string[],
  customInput: string,
): { values: string[] | null; error: string | null } {
  const presetSet = new Set(selectedPresetIds);
  const rawEntries: string[] = [];

  for (const preset of FILE_REQUEST_MIME_PRESETS) {
    if (presetSet.has(preset.id)) {
      rawEntries.push(...preset.types);
    }
  }

  for (const part of customInput.split(/[\s,;]+/)) {
    const trimmed = part.trim();
    if (trimmed.length > 0) {
      rawEntries.push(trimmed);
    }
  }

  const normalized: string[] = [];
  const seen = new Set<string>();

  for (const raw of rawEntries) {
    if (!isValidMimePattern(raw)) {
      return { values: null, error: `MIME 类型格式无效：${raw}` };
    }
    const lower = raw.trim().toLowerCase();
    const pattern = lower === "*/*" ? "*" : lower;
    if (!seen.has(pattern)) {
      seen.add(pattern);
      normalized.push(pattern);
    }
  }

  return {
    values: normalized.length > 0 ? normalized : null,
    error: null,
  };
}

export type FileRequestStatus = "active" | "expired" | "revoked";

export function getFileRequestStatus(
  req: Pick<FileRequestDto, "revokedAt" | "expiresAt">,
  nowMs: number = Date.now(),
): FileRequestStatus {
  if (req.revokedAt) {
    return "revoked";
  }
  if (req.expiresAt) {
    const expiresMs = new Date(req.expiresAt).getTime();
    if (!Number.isNaN(expiresMs) && expiresMs <= nowMs) {
      return "expired";
    }
  }
  return "active";
}

export function formatAllowedContentTypes(
  types: string[] | null | undefined,
): string {
  if (!types || types.length === 0) {
    return "不限制";
  }
  if (types.length <= 3) {
    return types.join("、");
  }
  return `${types.slice(0, 3).join("、")} 等 ${types.length} 项`;
}
