import { getPlatform } from "../platform";
import { api } from "./client";
import type { components } from "./schema";

export type ShareLinkDto = components["schemas"]["ShareLinkDto"];
export type CreatedShareLinkResponse = components["schemas"]["CreatedShareLinkResponse"];
export type PublicShareDto = components["schemas"]["PublicShareDto"];
export type PublicShareEntryDto = components["schemas"]["PublicShareEntryDto"];
export type ReceivedShareDto = components["schemas"]["ReceivedShareDto"];
export type OutgoingShareDto = components["schemas"]["OutgoingShareDto"];
export type PublicLinkItemDto = components["schemas"]["PublicLinkItemDto"];
export type UpdateShareLinkRequest = components["schemas"]["UpdateShareLinkRequest"];
export type NodeGrantDto = components["schemas"]["NodeGrantDto"];
export type PublicShareUnlockResponse = components["schemas"]["PublicShareUnlockResponse"];
export type DirectoryUserDto = components["schemas"]["DirectoryUserDto"];
export type DirectoryTeamDto = components["schemas"]["DirectoryTeamDto"];
export type SpaceMemberDto = components["schemas"]["SpaceMemberDto"];

function errorCode(error: unknown): string | null {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { code?: string } }).error;
    return detail?.code ?? null;
  }
  return null;
}

function errorMessage(error: unknown, status: number, prefix: string): string {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { message?: string } }).error;
    if (detail?.message) {
      return detail.message;
    }
  }
  return `${prefix}（HTTP ${status}）`;
}

export class PublicShareError extends Error {
  status: number;
  code: string | null;

  constructor(message: string, status: number, code: string | null) {
    super(message);
    this.name = "PublicShareError";
    this.status = status;
    this.code = code;
  }
}

export interface CreateShareLinkInput {
  expiresAt?: string | null;
  password?: string | null;
  maxDownloads?: number | null;
  maxViews?: number | null;
  pinnedVersionId?: string | null;
}

export async function createShareLink(
  nodeId: string,
  input: CreateShareLinkInput,
): Promise<CreatedShareLinkResponse> {
  const { data, error, response } = await api.POST(
    "/api/v1/nodes/{node_id}/share-links",
    {
      params: { path: { node_id: nodeId } },
      body: {
        expiresAt: input.expiresAt ?? null,
        password: input.password ?? null,
        maxDownloads: input.maxDownloads ?? null,
        maxViews: input.maxViews ?? null,
        pinnedVersionId: input.pinnedVersionId ?? null,
      },
    },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "创建分享链接失败"));
  }
  return data;
}

export async function fetchShareLinks(nodeId: string): Promise<ShareLinkDto[]> {
  const { data, error, response } = await api.GET("/api/v1/nodes/{node_id}/share-links", {
    params: { path: { node_id: nodeId } },
  });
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
    throw new PublicShareError(
      errorMessage(error, response.status, "分享链接不可用"),
      response.status,
      errorCode(error),
    );
  }
  return data;
}

export async function unlockPublicShare(
  token: string,
  password: string,
): Promise<PublicShareUnlockResponse> {
  const { data, error, response } = await api.POST(
    "/api/v1/public/shares/{token}/unlock",
    {
      params: { path: { token } },
      body: { password },
    },
  );
  if (!response.ok || !data) {
    throw new PublicShareError(
      errorMessage(error, response.status, "解锁失败"),
      response.status,
      errorCode(error),
    );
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
    throw new PublicShareError(
      errorMessage(error, response.status, "共享目录请求失败"),
      response.status,
      errorCode(error),
    );
  }
  return data;
}

export function publicShareContentUrl(
  token: string,
  disposition?: "attachment" | "inline",
): string {
  const base = `/api/v1/public/shares/${encodeURIComponent(token)}/content`;
  const path = disposition === "inline" ? `${base}?disposition=inline` : base;
  return getPlatform().media.mediaUrl(path);
}

export function publicSharedFileContentUrl(
  token: string,
  fileId: string,
  disposition?: "attachment" | "inline",
): string {
  const base = `/api/v1/public/shares/${encodeURIComponent(token)}/entries/${encodeURIComponent(fileId)}/content`;
  const path = disposition === "inline" ? `${base}?disposition=inline` : base;
  return getPlatform().media.mediaUrl(path);
}

export function publicShareManifestUrl(token: string, format: "json" | "aria2"): string {
  return `/api/v1/public/shares/${encodeURIComponent(token)}/manifest?format=${format}`;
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
    params: { query: { limit: 100, offset: 0, includeRevoked: true } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "公开链接列表请求失败"));
  }
  return data;
}

export async function updateShareLink(
  linkId: string,
  input: UpdateShareLinkRequest,
): Promise<PublicLinkItemDto> {
  const { data, error, response } = await api.PUT("/api/v1/share-links/{link_id}", {
    params: { path: { link_id: linkId } },
    body: input,
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "更新公开链接失败"));
  }
  return data;
}

export async function rotateShareLinkToken(linkId: string): Promise<PublicLinkItemDto> {
  const { data, error, response } = await api.POST(
    "/api/v1/share-links/{link_id}/rotate-token",
    { params: { path: { link_id: linkId } } },
  );
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "重新生成公开链接失败"));
  }
  return data;
}

export async function revokeNodeGrant(
  nodeId: string,
  granteeType: string,
  granteeId: string,
): Promise<void> {
  const { error, response } = await api.DELETE(
    "/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}",
    {
      params: {
        path: {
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

export async function fetchNodeGrants(nodeId: string): Promise<NodeGrantDto[]> {
  const { data, error, response } = await api.GET("/api/v1/nodes/{node_id}/grants", {
    params: { path: { node_id: nodeId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "节点授权列表请求失败"));
  }
  return data;
}

export async function setNodeGrant(
  nodeId: string,
  granteeType: string,
  granteeId: string,
  permission: string,
): Promise<void> {
  const { error, response } = await api.PUT(
    "/api/v1/nodes/{node_id}/grants/{grantee_type}/{grantee_id}",
    {
      params: {
        path: {
          node_id: nodeId,
          grantee_type: granteeType,
          grantee_id: granteeId,
        },
      },
      body: { permission },
    },
  );
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "设置共享授权失败"));
  }
}

export async function searchDirectoryUsers(query: string): Promise<DirectoryUserDto[]> {
  const { data, error, response } = await api.GET("/api/v1/directory/users", {
    params: { query: { q: query, limit: 20 } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "用户查找失败"));
  }
  return data;
}

export async function searchDirectoryTeams(query: string): Promise<DirectoryTeamDto[]> {
  const { data, error, response } = await api.GET("/api/v1/directory/teams", {
    params: { query: { q: query, limit: 20 } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "团队查找失败"));
  }
  return data;
}

export async function fetchSpaceMembers(spaceId: string): Promise<SpaceMemberDto[]> {
  const { data, error, response } = await api.GET("/api/v1/spaces/{space_id}/members", {
    params: { path: { space_id: spaceId } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "空间成员请求失败"));
  }
  return data;
}

export async function setSpaceMemberRole(
  spaceId: string,
  userId: string,
  role: string,
): Promise<void> {
  const { error, response } = await api.PUT(
    "/api/v1/spaces/{space_id}/members/{user_id}",
    {
      params: { path: { space_id: spaceId, user_id: userId } },
      body: { role },
    },
  );
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "设置成员角色失败"));
  }
}

export async function removeSpaceMember(spaceId: string, userId: string): Promise<void> {
  const { error, response } = await api.DELETE(
    "/api/v1/spaces/{space_id}/members/{user_id}",
    {
      params: { path: { space_id: spaceId, user_id: userId } },
    },
  );
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "移除空间成员失败"));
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
