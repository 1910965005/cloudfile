import { getPlatform } from "../platform";
import { api } from "./client";
import type { components } from "./schema";

export type SpaceDto = components["schemas"]["SpaceDto"];
export type EntryDto = components["schemas"]["EntryDto"];
export type FolderDto = components["schemas"]["FolderDto"];
export type DownloadTicketDto = components["schemas"]["DownloadTicketDto"];
export type PreviewStatusDto = components["schemas"]["PreviewStatusDto"];
export type OpsSummaryResponse = components["schemas"]["OpsSummaryResponse"];
export type TrashEntryDto = components["schemas"]["TrashEntryDto"];
export type TrashDetailDto = components["schemas"]["TrashDetailDto"];
export type CopyJobDto = components["schemas"]["CopyJobDto"];
export type TrashBatchDto = components["schemas"]["TrashBatchDto"];
export type TrashEntryRef = components["schemas"]["TrashEntryRef"];

function errorMessage(error: unknown, status: number, prefix: string): string {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { message?: string } }).error;
    if (detail?.message) {
      return detail.message;
    }
  }
  return `${prefix}（HTTP ${status}）`;
}

export async function fetchSpaces(): Promise<SpaceDto[]> {
  const { data, error, response } = await api.GET("/api/v1/spaces");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "空间列表请求失败"));
  }
  return data;
}

export async function listEntries(
  spaceId: string,
  folderId: string | null,
): Promise<EntryDto[]> {
  if (folderId) {
    const { data, error, response } = await api.GET("/api/v1/folders/{folder_id}/entries", {
      params: { path: { folder_id: folderId } },
    });
    if (!response.ok || !data) {
      throw new Error(errorMessage(error, response.status, "目录内容请求失败"));
    }
    return data;
  }
  const { data, error, response } = await api.GET("/api/v1/spaces/{space_id}/entries", {
    params: { path: { space_id: spaceId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "目录内容请求失败"));
  }
  return data;
}

export async function fetchFolder(folderId: string): Promise<FolderDto> {
  const { data, error, response } = await api.GET("/api/v1/folders/{folder_id}", {
    params: { path: { folder_id: folderId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "文件夹信息请求失败"));
  }
  return data;
}

export async function fetchFolderPath(folderId: string): Promise<FolderDto[]> {
  const { data, error, response } = await api.GET("/api/v1/folders/{folder_id}/path", {
    params: { path: { folder_id: folderId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "目录路径请求失败"));
  }
  return data;
}

export async function fetchOpsSummary(): Promise<OpsSummaryResponse> {
  const { data, error, response } = await api.GET("/api/v1/admin/ops/summary");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "运维摘要请求失败"));
  }
  return data;
}

export async function createFolder(
  spaceId: string,
  parentId: string | null,
  name: string,
): Promise<FolderDto> {
  const { data, error, response } = await api.POST("/api/v1/spaces/{space_id}/folders", {
    params: { path: { space_id: spaceId } },
    body: { name, parentId },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "新建文件夹失败"));
  }
  return data;
}

export async function renameEntry(entry: EntryDto, name: string): Promise<void> {
  if (entry.kind === "folder") {
    const { error, response } = await api.PATCH("/api/v1/folders/{folder_id}", {
      params: { path: { folder_id: entry.id } },
      body: { name },
    });
    if (!response.ok) {
      throw new Error(errorMessage(error, response.status, "重命名文件夹失败"));
    }
    return;
  }
  const { error, response } = await api.PATCH("/api/v1/files/{file_id}", {
    params: { path: { file_id: entry.id } },
    body: { name },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "重命名文件失败"));
  }
}

export async function moveEntry(
  entry: EntryDto,
  targetParentId: string | null,
): Promise<void> {
  if (entry.kind === "folder") {
    const { error, response } = await api.POST("/api/v1/folders/{folder_id}/move", {
      params: { path: { folder_id: entry.id } },
      body: { parentId: targetParentId },
    });
    if (!response.ok) {
      throw new Error(errorMessage(error, response.status, "移动文件夹失败"));
    }
    return;
  }
  const { error, response } = await api.POST("/api/v1/files/{file_id}/move", {
    params: { path: { file_id: entry.id } },
    body: { parentId: targetParentId },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "移动文件失败"));
  }
}

export async function copyFile(
  fileId: string,
  targetParentId: string | null,
  name?: string,
): Promise<void> {
  const { error, response } = await api.POST("/api/v1/files/{file_id}/copy", {
    params: { path: { file_id: fileId } },
    body: {
      targetParentId,
      name: name?.trim() ? name.trim() : undefined,
    },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "复制文件失败"));
  }
}

export async function deleteEntry(entry: EntryDto): Promise<void> {
  if (entry.kind === "folder") {
    const { error, response } = await api.DELETE("/api/v1/folders/{folder_id}", {
      params: { path: { folder_id: entry.id } },
    });
    if (!response.ok) {
      throw new Error(errorMessage(error, response.status, "删除文件夹失败"));
    }
    return;
  }
  const { error, response } = await api.DELETE("/api/v1/files/{file_id}", {
    params: { path: { file_id: entry.id } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "删除文件失败"));
  }
}

export async function requestDownload(
  fileId: string,
  preferredMode: "proxy" | "direct" | null = "direct",
  allowFallback = true,
): Promise<DownloadTicketDto> {
  const { data, error, response } = await api.POST("/api/v1/files/{file_id}/download", {
    params: { path: { file_id: fileId } },
    body: {
      preferredMode,
      allowFallback,
    },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "下载请求失败"));
  }
  return data;
}

export async function performDownload(ticket: DownloadTicketDto): Promise<void> {
  const headerNames = Object.keys(ticket.headers);
  if (headerNames.length > 0) {
    const response = await getPlatform().transport.fetch(ticket.url, {
      method: ticket.method,
      headers: ticket.headers,
      credentials: ticket.mode === "proxy" ? "same-origin" : "omit",
    });
    if (!response.ok) {
      throw new Error(`下载失败（HTTP ${response.status}）`);
    }
    const blob = await response.blob();
    const objectUrl = URL.createObjectURL(blob);
    try {
      triggerAnchor(objectUrl, ticket.name);
    } finally {
      setTimeout(() => URL.revokeObjectURL(objectUrl), 1000);
    }
    return;
  }
  triggerAnchor(ticket.url, ticket.name);
}

function triggerAnchor(url: string, filename: string) {
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.rel = "noopener";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
}

export async function fetchPreviewStatus(
  fileId: string,
  variant: "sm" | "md",
  retry = false,
): Promise<PreviewStatusDto> {
  const { data, error, response } = await api.GET(
    "/api/v1/files/{file_id}/preview/{variant}/status",
    {
      params: {
        path: { file_id: fileId, variant },
        query: retry ? { retry: true } : {},
      },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "预览状态请求失败"));
  }
  return data;
}

export function previewContentUrl(
  fileId: string,
  variant: "sm" | "md",
  version?: string | null,
): string {
  const base = `/api/v1/files/${encodeURIComponent(fileId)}/preview/${variant}`;
  return version ? `${base}?v=${encodeURIComponent(version)}` : base;
}

export function fileContentUrl(
  fileId: string,
  options?: { disposition?: "attachment" | "inline" },
): string {
  const base = `/api/v1/files/${encodeURIComponent(fileId)}/content`;
  const path = options?.disposition === "inline" ? `${base}?disposition=inline` : base;
  return getPlatform().media.mediaUrl(path);
}

export async function fetchTrashPreviewStatus(
  nodeId: string,
  variant: "sm" | "md",
  retry = false,
): Promise<PreviewStatusDto> {
  const { data, error, response } = await api.GET(
    "/api/v1/trash/{node_id}/preview/{variant}/status",
    {
      params: {
        path: { node_id: nodeId, variant },
        query: retry ? { retry: true } : {},
      },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "回收站预览状态请求失败"));
  }
  return data;
}

export function trashPreviewContentUrl(
  nodeId: string,
  variant: "sm" | "md",
  version?: string | null,
): string {
  const base = `/api/v1/trash/${encodeURIComponent(nodeId)}/preview/${variant}`;
  return version ? `${base}?v=${encodeURIComponent(version)}` : base;
}


export async function fetchTrash(): Promise<TrashEntryDto[]> {
  const { data, error, response } = await api.GET("/api/v1/trash");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "回收站请求失败"));
  }
  return data;
}

export async function fetchTrashDetail(nodeId: string): Promise<TrashDetailDto> {
  const { data, error, response } = await api.GET("/api/v1/trash/{node_id}", {
    params: { path: { node_id: nodeId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "回收站详情请求失败"));
  }
  return data;
}

export async function fetchTrashChildren(nodeId: string): Promise<TrashEntryDto[]> {
  const { data, error, response } = await api.GET("/api/v1/trash/{node_id}/entries", {
    params: { path: { node_id: nodeId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "回收站目录请求失败"));
  }
  return data;
}

export async function restoreTrashEntry(entry: TrashEntryDto): Promise<void> {
  const { error, response } = await api.POST("/api/v1/trash/{node_id}/restore", {
    params: { path: { node_id: entry.nodeId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "恢复失败"));
  }
}

export async function purgeTrashEntry(entry: TrashEntryDto): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/trash/{node_id}", {
    params: { path: { node_id: entry.nodeId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "永久删除失败"));
  }
}


export async function copyFolder(
  folderId: string,
  input: {
    targetSpaceId?: string | null;
    targetParentId?: string | null;
    name?: string | null;
    conflictPolicy?: "fail" | "rename" | null;
  },
): Promise<CopyJobDto> {
  const { data, error, response } = await api.POST(
    "/api/v1/folders/{folder_id}/copy",
    {
      params: { path: { folder_id: folderId } },
      body: {
        targetSpaceId: input.targetSpaceId ?? null,
        targetParentId: input.targetParentId ?? null,
        name: input.name ?? null,
        conflictPolicy: input.conflictPolicy ?? "fail",
      },
    },
  );
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `文件夹复制请求失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}

export async function fetchCopyJob(jobId: string): Promise<CopyJobDto> {
  const { data, error, response } = await api.GET("/api/v1/copy-jobs/{job_id}", {
    params: { path: { job_id: jobId } },
  });
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `复制任务状态请求失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}

export async function cancelCopyJob(jobId: string): Promise<CopyJobDto> {
  const { data, error, response } = await api.POST("/api/v1/copy-jobs/{job_id}/cancel", {
    params: { path: { job_id: jobId } },
  });
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `取消复制任务失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}

export async function purgeTrashBatch(entries: TrashEntryRef[]): Promise<TrashBatchDto> {
  const { data, error, response } = await api.POST("/api/v1/trash/purge", {
    body: { entries },
  });
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `批量永久删除请求失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}

export async function restoreTrashBatch(entries: TrashEntryRef[]): Promise<TrashBatchDto> {
  const { data, error, response } = await api.POST("/api/v1/trash/restore", {
    body: { entries },
  });
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `批量恢复请求失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}

export async function clearTrash(): Promise<TrashBatchDto> {
  const { data, error, response } = await api.DELETE("/api/v1/trash");
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `清空回收站请求失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}

export async function fetchTrashBatch(batchId: string): Promise<TrashBatchDto> {
  const { data, error, response } = await api.GET("/api/v1/trash/batches/{batch_id}", {
    params: { path: { batch_id: batchId } },
  });
  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `回收站批次状态请求失败（HTTP ${response.status}）`;
    throw new Error(message);
  }
  return data;
}
