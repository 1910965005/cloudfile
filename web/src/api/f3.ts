import type { EntryDto } from "./workspace";

function apiUrl(path: string): string {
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

async function requestJson<T>(
  path: string,
  init: RequestInit | undefined,
  prefix: string,
): Promise<T> {
  const response = await fetch(apiUrl(path), init);
  const payload = await parseJson(response);
  if (!response.ok) {
    throw new Error(messageFromError(payload, response.status, prefix));
  }
  return payload as T;
}

export interface TagDto {
  id: string;
  tenantId: string;
  spaceId: string | null;
  ownerUserId: string | null;
  name: string;
  color: string | null;
  createdBy: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface NodeTagsDto {
  space: TagDto[];
  personal: TagDto[];
}

export interface EntryWithMeta extends EntryDto {
  tags?: NodeTagsDto;
  favorite?: boolean;
  commentCount?: number;
}

export interface FavoriteDto {
  kind: "file" | "folder";
  nodeId: string;
  name: string;
  spaceId: string;
  spaceName: string;
  parentId: string | null;
  sizeBytes: number | null;
  contentType: string | null;
  favoritedAt: string;
  updatedAt: string;
}

export interface FavoriteListResponse {
  items: FavoriteDto[];
  total: number;
  limit: number;
  offset: number;
}

export interface CommentDto {
  id: string;
  nodeId: string;
  authorId: string;
  authorName: string;
  body: string;
  editedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface CommentListResponse {
  items: CommentDto[];
  total: number;
  limit: number;
  offset: number;
}

export async function listEntriesWithMeta(
  spaceId: string,
  folderId: string | null,
): Promise<EntryWithMeta[]> {
  const path = folderId
    ? `/api/v1/folders/${encodeURIComponent(folderId)}/entries?include=tags,favorite,commentCount`
    : `/api/v1/spaces/${encodeURIComponent(spaceId)}/entries?include=tags,favorite,commentCount`;
  return requestJson<EntryWithMeta[]>(path, undefined, "目录内容请求失败");
}

export async function listSpaceTags(spaceId: string): Promise<TagDto[]> {
  return requestJson<TagDto[]>(
    `/api/v1/spaces/${encodeURIComponent(spaceId)}/tags`,
    undefined,
    "读取空间标签失败",
  );
}

export async function createSpaceTag(spaceId: string, name: string): Promise<TagDto> {
  return requestJson<TagDto>(
    `/api/v1/spaces/${encodeURIComponent(spaceId)}/tags`,
    {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name }),
    },
    "创建空间标签失败",
  );
}

export async function listPersonalTags(): Promise<TagDto[]> {
  return requestJson<TagDto[]>("/api/v1/tags/personal", undefined, "读取个人标签失败");
}

export async function createPersonalTag(name: string): Promise<TagDto> {
  return requestJson<TagDto>(
    "/api/v1/tags/personal",
    {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name }),
    },
    "创建个人标签失败",
  );
}

export async function deleteTag(tagId: string): Promise<void> {
  const response = await fetch(apiUrl(`/api/v1/tags/${encodeURIComponent(tagId)}`), {
    method: "DELETE",
  });
  if (!response.ok) {
    const payload = await parseJson(response);
    throw new Error(messageFromError(payload, response.status, "删除标签失败"));
  }
}

export async function getNodeTags(nodeId: string): Promise<NodeTagsDto> {
  return requestJson<NodeTagsDto>(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/tags`,
    undefined,
    "读取节点标签失败",
  );
}

export async function setNodeTags(
  nodeId: string,
  spaceTagIds?: string[],
  personalTagIds?: string[],
): Promise<NodeTagsDto> {
  const body: Record<string, string[]> = {};
  if (spaceTagIds) body.spaceTagIds = spaceTagIds;
  if (personalTagIds) body.personalTagIds = personalTagIds;
  return requestJson<NodeTagsDto>(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/tags`,
    {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    },
    "更新节点标签失败",
  );
}

export async function listFavorites(limit = 100, offset = 0): Promise<FavoriteListResponse> {
  return requestJson<FavoriteListResponse>(
    `/api/v1/favorites?limit=${limit}&offset=${offset}`,
    undefined,
    "收藏列表请求失败",
  );
}

export async function setFavorite(nodeId: string): Promise<void> {
  const response = await fetch(
    apiUrl(`/api/v1/nodes/${encodeURIComponent(nodeId)}/favorite`),
    { method: "PUT" },
  );
  if (!response.ok) {
    const payload = await parseJson(response);
    throw new Error(messageFromError(payload, response.status, "收藏失败"));
  }
}

export async function removeFavorite(nodeId: string): Promise<void> {
  const response = await fetch(
    apiUrl(`/api/v1/nodes/${encodeURIComponent(nodeId)}/favorite`),
    { method: "DELETE" },
  );
  if (!response.ok && response.status !== 404) {
    const payload = await parseJson(response);
    throw new Error(messageFromError(payload, response.status, "取消收藏失败"));
  }
}

export async function listComments(nodeId: string): Promise<CommentListResponse> {
  return requestJson<CommentListResponse>(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/comments?limit=100&offset=0`,
    undefined,
    "评论列表请求失败",
  );
}

export async function createComment(nodeId: string, body: string): Promise<CommentDto> {
  return requestJson<CommentDto>(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/comments`,
    {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ body }),
    },
    "发表评论失败",
  );
}

export async function updateComment(commentId: string, body: string): Promise<CommentDto> {
  return requestJson<CommentDto>(
    `/api/v1/comments/${encodeURIComponent(commentId)}`,
    {
      method: "PATCH",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ body }),
    },
    "编辑评论失败",
  );
}

export async function deleteComment(commentId: string): Promise<void> {
  const response = await fetch(apiUrl(`/api/v1/comments/${encodeURIComponent(commentId)}`), {
    method: "DELETE",
  });
  if (!response.ok) {
    const payload = await parseJson(response);
    throw new Error(messageFromError(payload, response.status, "删除评论失败"));
  }
}
