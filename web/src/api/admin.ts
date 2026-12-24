import { api } from "./client";
import type { components } from "./schema";

export type AdminSpaceQuotaDto = components["schemas"]["AdminSpaceQuotaDto"];
export type SpaceQuotaDto = components["schemas"]["SpaceQuotaDto"];
export type EmergencyModeStatusResponse =
  components["schemas"]["EmergencyModeStatusResponse"];
export type EmergencyModeDto = components["schemas"]["EmergencyModeDto"];

function errorMessage(error: unknown, status: number, prefix: string): string {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { message?: string } }).error;
    if (detail?.message) {
      return detail.message;
    }
  }
  return `${prefix}（HTTP ${status}）`;
}

export async function fetchAdminSpaces(
  query: { q?: string; limit?: number; offset?: number } = {},
): Promise<AdminSpaceQuotaDto[]> {
  const { data, error, response } = await api.GET("/api/v1/admin/spaces", {
    params: {
      query: {
        q: query.q?.trim() || undefined,
        limit: query.limit ?? 100,
        offset: query.offset ?? 0,
      },
    },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "空间配额列表请求失败"));
  }
  return data;
}

export async function fetchSpaceQuota(spaceId: string): Promise<SpaceQuotaDto> {
  const { data, error, response } = await api.GET(
    "/api/v1/admin/spaces/{space_id}/quota",
    { params: { path: { space_id: spaceId } } },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "空间配额请求失败"));
  }
  return data;
}

export async function updateSpaceQuota(
  spaceId: string,
  quotaBytes: number,
): Promise<SpaceQuotaDto> {
  const { data, error, response } = await api.PUT(
    "/api/v1/admin/spaces/{space_id}/quota",
    {
      params: { path: { space_id: spaceId } },
      body: { quotaBytes },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "更新空间配额失败"));
  }
  return data;
}

export async function fetchEmergencyMode(): Promise<EmergencyModeStatusResponse> {
  const { data, error, response } = await api.GET("/api/v1/admin/emergency-mode");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "应急模式状态请求失败"));
  }
  return data;
}

export async function activateEmergencyMode(
  reason: string,
  ttlMinutes: number,
): Promise<EmergencyModeDto> {
  const { data, error, response } = await api.POST("/api/v1/admin/emergency-mode", {
    body: { reason, ttlMinutes },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "激活应急模式失败"));
  }
  return data;
}

export async function deactivateEmergencyMode(): Promise<EmergencyModeDto> {
  const { data, error, response } = await api.DELETE("/api/v1/admin/emergency-mode");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "解除应急模式失败"));
  }
  return data;
}
