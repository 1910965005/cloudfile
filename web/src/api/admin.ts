import { getPlatform } from "../platform";
import { api } from "./client";
import type { components } from "./schema";

export type AdminSpaceQuotaDto = components["schemas"]["AdminSpaceQuotaDto"];
export type SpaceQuotaDto = components["schemas"]["SpaceQuotaDto"];
export type EmergencyModeStatusResponse =
  components["schemas"]["EmergencyModeStatusResponse"];
export type EmergencyModeDto = components["schemas"]["EmergencyModeDto"];
export type WebhookDto = components["schemas"]["WebhookDto"];
export type WebhookCreatedResponse = components["schemas"]["WebhookCreatedResponse"];
export type WebhookDeliveryDto = components["schemas"]["WebhookDeliveryDto"];
export type CreateWebhookRequest = components["schemas"]["CreateWebhookRequest"];
export type AdminAuditListResponse = components["schemas"]["AdminAuditListResponse"];
export type AuditEventDto = components["schemas"]["ActivityEventDto"];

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

export async function fetchAdminWebhooks(): Promise<WebhookDto[]> {
  const { data, error, response } = await api.GET("/api/v1/webhooks");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "Webhook 列表请求失败"));
  }
  return data;
}

export async function createAdminWebhook(
  body: CreateWebhookRequest,
): Promise<WebhookCreatedResponse> {
  const { data, error, response } = await api.POST("/api/v1/webhooks", { body });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "创建 Webhook 失败"));
  }
  return data;
}

export async function deleteAdminWebhook(webhookId: string): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/webhooks/{webhook_id}", {
    params: { path: { webhook_id: webhookId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "删除 Webhook 失败"));
  }
}

export async function fetchWebhookDeliveries(
  webhookId: string,
  limit = 100,
): Promise<WebhookDeliveryDto[]> {
  const { data, error, response } = await api.GET(
    "/api/v1/webhooks/{webhook_id}/deliveries",
    {
      params: {
        path: { webhook_id: webhookId },
        query: { limit },
      },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "Webhook 投递记录请求失败"));
  }
  return data;
}

export interface AdminAuditQueryInput {
  from?: string;
  to?: string;
  action?: string;
  actorUserId?: string;
  limit?: number;
  offset?: number;
}

export async function fetchAdminAudit(
  query: AdminAuditQueryInput = {},
): Promise<AdminAuditListResponse> {
  const { data, error, response } = await api.GET("/api/v1/admin/audit", {
    params: {
      query: {
        from: query.from || undefined,
        to: query.to || undefined,
        action: query.action?.trim() || undefined,
        actorUserId: query.actorUserId?.trim() || undefined,
        limit: query.limit ?? 50,
        offset: query.offset ?? 0,
      },
    },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "审计日志请求失败"));
  }
  return data;
}

export function adminAuditExportUrl(query: {
  format: "json" | "csv";
  from?: string;
  to?: string;
  action?: string;
}): string {
  const params = new URLSearchParams();
  params.set("format", query.format);
  if (query.from) params.set("from", query.from);
  if (query.to) params.set("to", query.to);
  if (query.action?.trim()) params.set("action", query.action.trim());
  return getPlatform().media.mediaUrl(`/api/v1/admin/audit/export?${params.toString()}`);
}
