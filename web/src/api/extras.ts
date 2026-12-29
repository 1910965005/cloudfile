// Typed helpers for v0.8 M10 capabilities (search, activity, public file
// requests, webhooks). These use plain same-origin fetch so the SPA can ship
// independently of generated schema regeneration timing.

function apiUrl(path: string): string {
  // jsdom Request construction requires an absolute URL; browsers work with
  // either, so resolve against the current origin in all environments.
  return typeof window === "undefined"
    ? path
    : new URL(path, window.location.origin).toString();
}

function messageFromError(payload: unknown, status: number, prefix: string): string {
  if (typeof payload === "object" && payload !== null && "error" in payload) {
    const detail = (payload as { error?: { message?: string } }).error;
    if (detail?.message) return detail.message;
  }
  return `${prefix}（HTTP ${status}）`;
}

async function parseJson(response: Response): Promise<unknown> {
  const text = await response.text();
  if (!text) return null;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}

export interface SearchHitTag {
  id: string;
  name: string;
  color: string | null;
  spaceId: string | null;
  ownerUserId: string | null;
}

export interface SearchHit {
  kind: "file" | "folder";
  nodeId: string;
  name: string;
  spaceId: string;
  spaceName: string;
  parentId: string | null;
  sizeBytes: number | null;
  contentType: string | null;
  createdBy: string | null;
  createdByName: string | null;
  createdAt: string;
  updatedAt: string;
  tags?: SearchHitTag[];
  favorite?: boolean;
  commentCount?: number;
  matchedFields?: string[];
  commentSnippet?: string | null;
}

export interface SearchResponse {
  items: SearchHit[];
  total: number;
  limit: number;
  offset: number;
}

export async function searchFiles(input: {
  q: string;
  spaceId?: string | null;
  kind?: "file" | "folder" | null;
  ownerId?: string | null;
  updatedAfter?: string | null;
  updatedBefore?: string | null;
  minSize?: number | null;
  maxSize?: number | null;
  scope?: "all" | "name" | "tag" | "comment" | "favorite" | null;
  tagIds?: string[] | null;
  favorite?: boolean | null;
  hasComments?: boolean | null;
  limit?: number;
  offset?: number;
}): Promise<SearchResponse> {
  const params = new URLSearchParams();
  params.set("q", input.q);
  if (input.spaceId) params.set("spaceId", input.spaceId);
  if (input.kind) params.set("kind", input.kind);
  if (input.ownerId) params.set("ownerId", input.ownerId);
  if (input.updatedAfter) params.set("updatedAfter", input.updatedAfter);
  if (input.updatedBefore) params.set("updatedBefore", input.updatedBefore);
  if (input.minSize != null) params.set("minSize", String(input.minSize));
  if (input.maxSize != null) params.set("maxSize", String(input.maxSize));
  if (input.scope) params.set("scope", input.scope);
  if (input.tagIds && input.tagIds.length > 0) params.set("tagIds", input.tagIds.join(","));
  if (input.favorite != null) params.set("favorite", String(input.favorite));
  if (input.hasComments != null) params.set("hasComments", String(input.hasComments));
  params.set("limit", String(input.limit ?? 50));
  params.set("offset", String(input.offset ?? 0));
  const response = await fetch(apiUrl(`/api/v1/search?${params.toString()}`));
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "搜索失败"));
  }
  return payload as SearchResponse;
}

export interface ActivityEvent {
  id: string;
  action: string;
  actorUserId: string | null;
  actorName: string | null;
  targetType: string | null;
  targetId: string | null;
  metadata: Record<string, unknown>;
  createdAt: string;
}

export async function fetchActivity(input?: {
  limit?: number;
  offset?: number;
  action?: string | null;
  spaceId?: string | null;
}): Promise<ActivityEvent[]> {
  const params = new URLSearchParams();
  params.set("limit", String(input?.limit ?? 100));
  params.set("offset", String(input?.offset ?? 0));
  if (input?.action) params.set("action", input.action);
  if (input?.spaceId) params.set("spaceId", input.spaceId);
  const response = await fetch(apiUrl(`/api/v1/activity?${params.toString()}`));
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "活动时间线请求失败"));
  }
  return payload as ActivityEvent[];
}

export interface PublicFileRequest {
  title: string;
  description: string;
  expiresAt: string | null;
  maxFiles: number;
  maxTotalBytes: number;
  maxFileBytes: number;
  allowedContentTypes: string[] | null;
  uploadedFiles: number;
  uploadedBytes: number;
}

export async function fetchPublicFileRequest(token: string): Promise<PublicFileRequest> {
  const response = await fetch(
    apiUrl(`/api/v1/public/file-requests/${encodeURIComponent(token)}`),
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "文件请求不可用"));
  }
  return payload as PublicFileRequest;
}

export interface PublicUploadSession {
  uploadId: string;
  name: string;
  sizeBytes: number;
  expiresAt: string;
}

export async function createPublicFileRequestUpload(
  token: string,
  input: { name: string; contentType: string | null; sizeBytes: number },
): Promise<PublicUploadSession> {
  const response = await fetch(
    apiUrl(`/api/v1/public/file-requests/${encodeURIComponent(token)}/uploads`),
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(input),
    },
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "创建上传失败"));
  }
  return payload as PublicUploadSession;
}

export interface PublicUploadResult {
  fileId: string;
  name: string;
  sizeBytes: number;
  uploadedFiles: number;
  uploadedBytes: number;
}

export async function uploadPublicFileRequestBody(
  token: string,
  uploadId: string,
  file: File,
): Promise<PublicUploadResult> {
  const response = await fetch(
    apiUrl(`/api/v1/public/file-requests/${encodeURIComponent(token)}/uploads/${encodeURIComponent(uploadId)}/content`),
    {
      method: "PUT",
      headers: {
        "Content-Type": file.type || "application/octet-stream",
      },
      body: file,
    },
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "上传文件失败"));
  }
  return payload as PublicUploadResult;
}


export interface FileRequestDto {
  id: string;
  spaceId: string;
  folderId?: string | null;
  tokenPrefix: string;
  title: string;
  description: string;
  expiresAt: string | null;
  revokedAt: string | null;
  maxFiles: number;
  maxTotalBytes: number;
  maxFileBytes: number;
  allowedContentTypes: string[] | null;
  uploadedFiles: number;
  uploadedBytes: number;
  createdBy: string | null;
  createdAt: string;
  updatedAt: string;
  lastUsedAt: string | null;
}

export interface CreatedFileRequest {
  request: FileRequestDto;
  token: string;
  path: string;
}

export async function createFileRequest(
  spaceId: string,
  input: {
    folderId: string;
    title: string;
    description?: string;
    expiresAt?: string | null;
    maxFiles?: number;
    maxTotalBytes?: number;
    maxFileBytes?: number;
    allowedContentTypes?: string[] | null;
  },
): Promise<CreatedFileRequest> {
  const response = await fetch(
    apiUrl(`/api/v1/spaces/${encodeURIComponent(spaceId)}/file-requests`),
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(input),
    },
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "创建文件请求失败"));
  }
  return payload as CreatedFileRequest;
}

export async function listFileRequests(
  spaceId: string,
): Promise<FileRequestDto[]> {
  const response = await fetch(
    apiUrl(`/api/v1/spaces/${encodeURIComponent(spaceId)}/file-requests`),
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "文件请求列表请求失败"));
  }
  return payload as FileRequestDto[];
}

export async function revokeFileRequest(requestId: string): Promise<FileRequestDto> {
  const response = await fetch(
    apiUrl(`/api/v1/file-requests/${encodeURIComponent(requestId)}`),
    { method: "DELETE" },
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "撤销文件请求失败"));
  }
  return payload as FileRequestDto;
}


export interface ResolvedFolder {
  id: string;
  tenantId: string;
  spaceId: string;
  parentId: string | null;
  name: string;
  createdBy: string | null;
  createdAt: string;
  updatedAt: string;
}

export async function resolveFolderPath(
  spaceId: string,
  path: string,
): Promise<ResolvedFolder> {
  const params = new URLSearchParams({ path });
  const response = await fetch(
    apiUrl(
      `/api/v1/spaces/${encodeURIComponent(spaceId)}/folders/resolve?${params.toString()}`,
    ),
  );
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, "目录路径不存在或无权访问"));
  }
  return payload as ResolvedFolder;
}
