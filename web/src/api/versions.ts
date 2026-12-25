import { api } from "./client";
import type { components } from "./schema";

export type VersionDto = components["schemas"]["VersionDto"];

function errorMessage(error: unknown, status: number, prefix: string): string {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { message?: string } }).error;
    if (detail?.message) {
      return detail.message;
    }
  }
  return `${prefix}（HTTP ${status}）`;
}

export async function fetchFileVersions(fileId: string): Promise<VersionDto[]> {
  const { data, error, response } = await api.GET("/api/v1/files/{file_id}/versions", {
    params: {
      path: { file_id: fileId },
      query: { limit: 100, offset: 0 },
    },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "版本历史请求失败"));
  }
  return data;
}

export async function restoreFileVersion(
  fileId: string,
  versionId: string,
): Promise<void> {
  const { error, response } = await api.POST(
    "/api/v1/files/{file_id}/versions/{version_id}/restore",
    { params: { path: { file_id: fileId, version_id: versionId } } },
  );
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "恢复版本失败"));
  }
}

export async function deleteFileVersion(
  fileId: string,
  versionId: string,
): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/files/{file_id}/versions/{version_id}", {
    params: { path: { file_id: fileId, version_id: versionId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "删除版本失败"));
  }
}

export function versionDownloadUrl(fileId: string, versionId: string): string {
  return `/api/v1/files/${encodeURIComponent(fileId)}/versions/${encodeURIComponent(versionId)}/download`;
}
