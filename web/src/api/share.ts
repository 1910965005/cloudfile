import { api } from "./client";
import type { components } from "./schema";

export type ShareLinkDto = components["schemas"]["ShareLinkDto"];
export type CreatedShareLinkResponse = components["schemas"]["CreatedShareLinkResponse"];
export type PublicShareDto = components["schemas"]["PublicShareDto"];
export type PublicShareEntryDto = components["schemas"]["PublicShareEntryDto"];
export type ReceivedShareDto = components["schemas"]["ReceivedShareDto"];
export type OutgoingShareDto = components["schemas"]["OutgoingShareDto"];
export type PublicLinkItemDto = components["schemas"]["PublicLinkItemDto"];
export type NodeGrantDto = components["schemas"]["NodeGrantDto"];

function errorMessage(error: unknown, status: number, prefix: string): string {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { message?: string } }).error;
    if (detail?.message) {
      return detail.message;
    }
  }
  return `${prefix}（HTTP ${status}）`;
}

export async function createShareLink(
  nodeType: "file" | "folder",
  nodeId: string,
  expiresAt: string | null,
): Promise<CreatedShareLinkResponse> {
  const { data, error, response } = await api.POST(
    "/api/v1/nodes/{node_type}/{node_id}/share-links",
    {
      params: { path: { node_type: nodeType, node_id: nodeId } },
      body: { expiresAt },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "创建分享链接失败"));
  }
  return data;
}

export async function fetchShareLinks(
  nodeType: "file" | "folder",
  nodeId: string,
): Promise<ShareLinkDto[]> {
  const { data, error, response } = await api.GET(
    "/api/v1/nodes/{node_type}/{node_id}/share-links",
    { params: { path: { node_type: nodeType, node_id: nodeId } } },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "分享链接列表请求失败"));
  }
  return data;
}

export async function revokeShareLink(linkId: string): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/share-links/{link_id}", {
    params: { path: { link_id: linkId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "撤销分享链接失败"));
  }
}

export async function fetchPublicShare(token: string): Promise<PublicShareDto> {
  const { data, error, response } = await api.GET("/api/v1/public/shares/{token}", {
    params: { path: { token } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "分享链接不可用"));
  }
  return data;
}

export async function fetchPublicShareEntries(
  token: string,
  parentId: string | null,
): Promise<PublicShareEntryDto[]> {
  const { data, error, response } = await api.GET(
    "/api/v1/public/shares/{token}/entries",
    {
      params: {
        path: { token },
        query: parentId ? { parentId } : {},
      },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "共享目录请求失败"));
  }
  return data;
}

export function publicShareContentUrl(token: string): string {
  return `/api/v1/public/shares/${encodeURIComponent(token)}/content`;
}

export function publicSharedFileContentUrl(token: string, fileId: string): string {
  return `/api/v1/public/shares/${encodeURIComponent(token)}/entries/${encodeURIComponent(fileId)}/content`;
}


export async function fetchReceivedShares(): Promise<ReceivedShareDto[]> {
  const { data, error, response } = await api.GET("/api/v1/shares/received", {
    params: { query: { limit: 100, offset: 0 } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "收到的共享请求失败"));
  }
  return data;
}

export async function fetchOutgoingShares(): Promise<OutgoingShareDto[]> {
  const { data, error, response } = await api.GET("/api/v1/shares/outgoing", {
    params: { query: { limit: 100, offset: 0 } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "共享授权请求失败"));
  }
  return data;
}

export async function fetchMyPublicLinks(): Promise<PublicLinkItemDto[]> {
  const { data, error, response } = await api.GET("/api/v1/shares/public-links", {
    params: { query: { limit: 100, offset: 0 } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "公开链接列表请求失败"));
  }
  return data;
}

export async function revokeNodeGrant(
  nodeType: string,
  nodeId: string,
  granteeType: string,
  granteeId: string,
): Promise<void> {
  const { error, response } = await api.DELETE(
    "/api/v1/grants/{node_type}/{node_id}/{grantee_type}/{grantee_id}",
    {
      params: {
        path: {
          node_type: nodeType,
          node_id: nodeId,
          grantee_type: granteeType,
          grantee_id: granteeId,
        },
      },
    },
  );
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "撤销共享授权失败"));
  }
}

export interface PublicDownloadOptions {
  entry?: string | null;
  path?: string | null;
  format?: "zip" | "tar.gz";
}

export function publicShareDownloadUrl(
  token: string,
  options: PublicDownloadOptions = {},
): string {
  const params = new URLSearchParams();
  if (options.entry) params.set("entry", options.entry);
  else if (options.path) params.set("path", options.path);
  if (options.format === "tar.gz") params.set("format", "tar.gz");
  const suffix = params.toString();
  return `/s/${encodeURIComponent(token)}/download${suffix ? `?${suffix}` : ""}`;
}

export function publicShareCompatibleDownloadUrl(token: string): string {
  return `/s/${encodeURIComponent(token)}?download=1`;
}
