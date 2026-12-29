import type { EntryDto } from "./workspace";
import { requestJson, requestVoid } from "./http";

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
  authorAvatarUrl?: string | null;
  authorStatusEmoji?: string | null;
  authorStatusText?: string | null;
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

function jsonInit(method: string, body: unknown): RequestInit {
  return {
    method,
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  };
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
    jsonInit("POST", { name }),
    "创建空间标签失败",
  );
}

export async function listPersonalTags(): Promise<TagDto[]> {
  return requestJson<TagDto[]>("/api/v1/tags/personal", undefined, "读取个人标签失败");
}

export async function createPersonalTag(name: string): Promise<TagDto> {
  return requestJson<TagDto>(
    "/api/v1/tags/personal",
    jsonInit("POST", { name }),
    "创建个人标签失败",
  );
}

export async function deleteTag(tagId: string): Promise<void> {
  return requestVoid(
    `/api/v1/tags/${encodeURIComponent(tagId)}`,
    { method: "DELETE" },
    "删除标签失败",
  );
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
    jsonInit("PUT", body),
    "更新节点标签失败",
  );
}

export async function listFavorites(
  limit = 50,
  offset = 0,
): Promise<FavoriteListResponse> {
  return requestJson<FavoriteListResponse>(
    `/api/v1/favorites?limit=${limit}&offset=${offset}`,
    undefined,
    "收藏列表请求失败",
  );
}

export async function setFavorite(nodeId: string): Promise<void> {
  return requestVoid(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/favorite`,
    { method: "PUT" },
    "收藏失败",
  );
}

export async function removeFavorite(nodeId: string): Promise<void> {
  return requestVoid(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/favorite`,
    { method: "DELETE" },
    "取消收藏失败",
    [404],
  );
}

export async function listComments(
  nodeId: string,
  limit = 50,
  offset = 0,
): Promise<CommentListResponse> {
  return requestJson<CommentListResponse>(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/comments?limit=${limit}&offset=${offset}`,
    undefined,
    "评论列表请求失败",
  );
}

export async function createComment(nodeId: string, body: string): Promise<CommentDto> {
  return requestJson<CommentDto>(
    `/api/v1/nodes/${encodeURIComponent(nodeId)}/comments`,
    jsonInit("POST", { body }),
    "发表评论失败",
  );
}

export async function updateComment(commentId: string, body: string): Promise<CommentDto> {
  return requestJson<CommentDto>(
    `/api/v1/comments/${encodeURIComponent(commentId)}`,
    jsonInit("PATCH", { body }),
    "编辑评论失败",
  );
}

export async function deleteComment(commentId: string): Promise<void> {
  return requestVoid(
    `/api/v1/comments/${encodeURIComponent(commentId)}`,
    { method: "DELETE" },
    "删除评论失败",
  );
}
