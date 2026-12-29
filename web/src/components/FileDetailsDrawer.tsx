import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Copy,
  Download,
  Eye,
  FolderInput,
  Pencil,
  Share2,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";

import { fetchAuthMe } from "../api/auth";
import {
  type EntryWithMeta,
  createComment,
  createPersonalTag,
  createSpaceTag,
  deleteComment,
  deleteTag,
  getNodeTags,
  listComments,
  listPersonalTags,
  listSpaceTags,
  removeFavorite,
  setFavorite,
  setNodeTags,
  updateComment,
} from "../api/f3";
import type { FolderDto } from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { describeEntryType, formatBytes, formatDate } from "../format";
import { isPreviewableImage } from "../preview-utils";
import { FileVersionsList } from "./FileVersionsList";

interface FileDetailsDrawerProps {
  entry: EntryWithMeta;
  spaceName: string;
  path: FolderDto[];
  canEdit: boolean;
  canManageComments?: boolean;
  downloading: boolean;
  onClose: () => void;
  onPreview: () => void;
  onDownload: () => void;
  onRename: () => void;
  onMove: () => void;
  onDelete: () => void;
  onShare: () => void;
  onCopy: () => void;
  onUploadVersion: () => void;
  onFileRequest: () => void;
}

export function FileDetailsDrawer({
  entry,
  spaceName,
  path,
  canEdit,
  canManageComments = false,
  downloading,
  onClose,
  onPreview,
  onDownload,
  onRename,
  onMove,
  onDelete,
  onShare,
  onCopy,
  onUploadVersion,
  onFileRequest,
}: FileDetailsDrawerProps) {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const tagsQuery = useQuery({
    queryKey: ["node-tags", entry.id],
    queryFn: () => getNodeTags(entry.id),
    retry: false,
  });
  const spaceTagsQuery = useQuery({
    queryKey: ["space-tags", entry.spaceId],
    queryFn: () => listSpaceTags(entry.spaceId),
    retry: false,
  });
  const personalTagsQuery = useQuery({
    queryKey: ["personal-tags"],
    queryFn: listPersonalTags,
    retry: false,
  });
  const commentsQuery = useQuery({
    queryKey: ["comments", entry.id],
    queryFn: () => listComments(entry.id),
    retry: false,
  });
  const favoriteMutation = useMutation({
    mutationFn: async () => {
      if (entry.favorite) {
        await removeFavorite(entry.id);
      } else {
        await setFavorite(entry.id);
      }
    },
    onSuccess: async () => {
      toast.notify(entry.favorite ? "已取消收藏" : "已收藏", "success");
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["favorites"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const toggleTagMutation = useMutation({
    mutationFn: async (input: { kind: "space" | "personal"; tagId: string }) => {
      const currentSpace = (tagsQuery.data?.space ?? []).map((tag) => tag.id);
      const currentPersonal = (tagsQuery.data?.personal ?? []).map((tag) => tag.id);
      const update = (ids: string[]) =>
        ids.includes(input.tagId)
          ? ids.filter((id) => id !== input.tagId)
          : [...ids, input.tagId];
      if (input.kind === "space") {
        return setNodeTags(entry.id, update(currentSpace));
      }
      return setNodeTags(entry.id, undefined, update(currentPersonal));
    },
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["node-tags", entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const createTagMutation = useMutation({
    mutationFn: async (input: { kind: "space" | "personal"; name: string }) =>
      input.kind === "space"
        ? createSpaceTag(entry.spaceId, input.name)
        : createPersonalTag(input.name),
    onSuccess: async (_tag, input) => {
      setNewTagName("");
      if (input.kind === "space") {
        await queryClient.invalidateQueries({ queryKey: ["space-tags", entry.spaceId] });
      } else {
        await queryClient.invalidateQueries({ queryKey: ["personal-tags"] });
      }
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const deleteTagMutation = useMutation({
    mutationFn: (tagId: string) => deleteTag(tagId),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["personal-tags"] });
      await queryClient.invalidateQueries({ queryKey: ["space-tags", entry.spaceId] });
      await queryClient.invalidateQueries({ queryKey: ["node-tags", entry.id] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const createCommentMutation = useMutation({
    mutationFn: (body: string) => createComment(entry.id, body),
    onSuccess: async () => {
      setCommentBody("");
      await queryClient.invalidateQueries({ queryKey: ["comments", entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const updateCommentMutation = useMutation({
    mutationFn: (input: { commentId: string; body: string }) =>
      updateComment(input.commentId, input.body),
    onSuccess: async () => {
      setEditingId(null);
      setEditingBody("");
      await queryClient.invalidateQueries({ queryKey: ["comments", entry.id] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const deleteCommentMutation = useMutation({
    mutationFn: (commentId: string) => deleteComment(commentId),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: ["comments", entry.id] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });
  const [newTagName, setNewTagName] = useState("");
  const [commentBody, setCommentBody] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingBody, setEditingBody] = useState("");

  function submitNewTag(kind: "space" | "personal", event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = newTagName.trim();
    if (!name || createTagMutation.isPending) return;
    createTagMutation.mutate({ kind, name });
  }

  function submitComment(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const body = commentBody.trim();
    if (!body || createCommentMutation.isPending) return;
    createCommentMutation.mutate(body);
  }

  const isFolder = entry.kind === "folder";
  const previewable = !isFolder && isPreviewableImage(entry.contentType, entry.name);
  const entryTypeLabel = describeEntryType(entry);
  const parentPath = path.length > 0 ? `/${path.map((folder) => folder.name).join("/")}` : "/";

  return (
    <>
      <button
        className="details-backdrop"
        type="button"
        aria-label="关闭文件详情"
        onClick={onClose}
      />
      <aside className="details-drawer" aria-label="文件详情">
        <div className="details-head">
          <div>
            <p className="card-label">Details</p>
            <h2>详情</h2>
          </div>
          <button className="icon-button" type="button" aria-label="关闭文件详情" onClick={onClose}>
            <X size={18} />
          </button>
        </div>

        <div className="details-summary">
          <div className="details-icon" aria-hidden="true">
            {isFolder ? "DIR" : previewable ? "IMG" : "FILE"}
          </div>
          <div className="details-title">
            <strong>{entry.name}</strong>
            <span>{entryTypeLabel}{entry.contentType ? ` · ${entry.contentType}` : ""}</span>
          </div>
        </div>

        <dl className="detail-list">
          <div>
            <dt>类型</dt>
            <dd>{entryTypeLabel}</dd>
          </div>
          {!isFolder ? (
            <div>
              <dt>大小</dt>
              <dd>{formatBytes(entry.sizeBytes ?? 0)}</dd>
            </div>
          ) : null}
          <div>
            <dt>所属空间</dt>
            <dd>{spaceName}</dd>
          </div>
          <div>
            <dt>父目录</dt>
            <dd>
              <code>{parentPath}</code>
            </dd>
          </div>
          <div>
            <dt>创建时间</dt>
            <dd>{formatDate(entry.createdAt)}</dd>
          </div>
          <div>
            <dt>修改时间</dt>
            <dd>{formatDate(entry.updatedAt)}</dd>
          </div>
          <div>
            <dt>{isFolder ? "目录 ID" : "文件 ID"}</dt>
            <dd className="detail-id">{entry.id}</dd>
          </div>
        </dl>

        <div className="details-actions">
          <button
            className="button secondary"
            type="button"
            disabled={favoriteMutation.isPending}
            onClick={() => favoriteMutation.mutate()}
          >
            <Star size={16} fill={entry.favorite ? "currentColor" : "none"} />
            {entry.favorite ? "取消收藏" : "收藏"}
          </button>
        </div>

        <section aria-label="标签">
          <h3>标签</h3>
          <div className="settings-note">
            {(tagsQuery.data?.space ?? []).length + (tagsQuery.data?.personal ?? []).length > 0
              ? [...(tagsQuery.data?.space ?? []), ...(tagsQuery.data?.personal ?? [])]
                  .map((tag) => `#${tag.name}`)
                  .join(" ")
              : "暂无标签"}
          </div>
          {(spaceTagsQuery.data ?? []).length > 0 ? (
            <div>
              <strong>空间标签</strong>
              <div>
                {(spaceTagsQuery.data ?? []).map((tag) => {
                  const active = (tagsQuery.data?.space ?? []).some((item) => item.id === tag.id);
                  return (
                    <button
                      key={tag.id}
                      type="button"
                      className={active ? "button primary compact" : "button secondary compact"}
                      disabled={toggleTagMutation.isPending}
                      onClick={() => toggleTagMutation.mutate({ kind: "space", tagId: tag.id })}
                    >
                      #{tag.name}
                    </button>
                  );
                })}
              </div>
              {canEdit ? (
                <form onSubmit={(event) => submitNewTag("space", event)}>
                  <input
                    aria-label="新建空间标签"
                    placeholder="新建空间标签"
                    value={newTagName}
                    onChange={(event) => setNewTagName(event.target.value)}
                  />
                  <button
                    className="button secondary compact"
                    type="submit"
                    disabled={createTagMutation.isPending || !newTagName.trim()}
                  >
                    添加空间标签
                  </button>
                </form>
              ) : null}
            </div>
          ) : null}
          <div>
            <strong>个人标签</strong>
            <div>
              {(personalTagsQuery.data ?? []).map((tag) => {
                const active = (tagsQuery.data?.personal ?? []).some((item) => item.id === tag.id);
                return (
                  <span key={tag.id}>
                    <button
                      type="button"
                      className={active ? "button primary compact" : "button secondary compact"}
                      disabled={toggleTagMutation.isPending}
                      onClick={() =>
                        toggleTagMutation.mutate({ kind: "personal", tagId: tag.id })
                      }
                    >
                      #{tag.name}
                    </button>
                    <button
                      type="button"
                      className="button ghost compact"
                      aria-label={`删除标签 ${tag.name}`}
                      disabled={deleteTagMutation.isPending}
                      onClick={() => deleteTagMutation.mutate(tag.id)}
                    >
                      ×
                    </button>
                  </span>
                );
              })}
            </div>
            <form onSubmit={(event) => submitNewTag("personal", event)}>
              <input
                aria-label="新建个人标签"
                placeholder="新建个人标签"
                value={newTagName}
                onChange={(event) => setNewTagName(event.target.value)}
              />
              <button
                className="button secondary compact"
                type="submit"
                disabled={createTagMutation.isPending || !newTagName.trim()}
              >
                添加个人标签
              </button>
            </form>
          </div>
        </section>

        <section aria-label="评论">
          <h3>评论</h3>
          {(commentsQuery.data?.items ?? []).length === 0 ? (
            <p className="settings-note">暂无评论</p>
          ) : (
            <div>
              {(commentsQuery.data?.items ?? []).map((comment) => (
                <div key={comment.id}>
                  <div className="settings-note">
                    <strong>{comment.authorName}</strong> · {formatDate(comment.createdAt)}
                    {comment.editedAt ? "（已编辑）" : ""}
                  </div>
                  {editingId === comment.id ? (
                    <form
                      onSubmit={(event) => {
                        event.preventDefault();
                        const body = editingBody.trim();
                        if (!body) return;
                        updateCommentMutation.mutate({ commentId: comment.id, body });
                      }}
                    >
                      <input
                        aria-label="编辑评论"
                        value={editingBody}
                        onChange={(event) => setEditingBody(event.target.value)}
                      />
                      <button
                        className="button primary compact"
                        type="submit"
                        disabled={updateCommentMutation.isPending || !editingBody.trim()}
                      >
                        保存
                      </button>
                      <button
                        className="button ghost compact"
                        type="button"
                        onClick={() => {
                          setEditingId(null);
                          setEditingBody("");
                        }}
                      >
                        取消
                      </button>
                    </form>
                  ) : (
                    <>
                      <p style={{ whiteSpace: "pre-wrap" }}>{comment.body}</p>
                      {comment.authorId === authMe.data?.user.id ? (
                        <button
                          className="button ghost compact"
                          type="button"
                          onClick={() => {
                            setEditingId(comment.id);
                            setEditingBody(comment.body);
                          }}
                        >
                          编辑评论
                        </button>
                      ) : null}
                      {comment.authorId === authMe.data?.user.id || canManageComments ? (
                        <button
                          className="button ghost compact"
                          type="button"
                          disabled={deleteCommentMutation.isPending}
                          onClick={() => deleteCommentMutation.mutate(comment.id)}
                        >
                          删除评论
                        </button>
                      ) : null}
                    </>
                  )}
                </div>
              ))}
            </div>
          )}
          <form onSubmit={submitComment}>
            <textarea
              aria-label="发表评论"
              placeholder="写下评论…"
              value={commentBody}
              rows={2}
              onChange={(event) => setCommentBody(event.target.value)}
            />
            <button
              className="button primary compact"
              type="submit"
              disabled={createCommentMutation.isPending || !commentBody.trim()}
            >
              发表评论
            </button>
          </form>
        </section>

        {!isFolder ? (
          <FileVersionsList fileId={entry.id} canEdit={canEdit} />
        ) : null}

        <div className="details-actions">
          {!isFolder && previewable ? (
            <button className="button secondary" type="button" onClick={onPreview}>
              <Eye size={16} />
              预览
            </button>
          ) : null}
          {!isFolder ? (
            <button
              className="button secondary"
              type="button"
              disabled={downloading}
              onClick={onDownload}
            >
              <Download size={16} />
              下载
            </button>
          ) : null}
          {canEdit ? (
            <>
              {!isFolder ? (
                <button className="button secondary" type="button" onClick={onUploadVersion}>
                  <Copy size={16} />
                  上传新版本
                </button>
              ) : null}
              <button className="button secondary" type="button" onClick={onRename}>
                <Pencil size={16} />
                重命名
              </button>
              <button className="button secondary" type="button" onClick={onCopy}>
                <Copy size={16} />
                复制到…
              </button>
              <button className="button secondary" type="button" onClick={onMove}>
                <FolderInput size={16} />
                移动到…
              </button>
              <button className="button secondary" type="button" onClick={onShare}>
                <Share2 size={16} />
                分享链接
              </button>
              {isFolder ? (
                <button className="button secondary" type="button" onClick={onFileRequest}>
                  <Share2 size={16} />
                  文件请求
                </button>
              ) : null}
              <button className="button danger" type="button" onClick={onDelete}>
                <Trash2 size={16} />
                删除
              </button>
            </>
          ) : (
            <p className="settings-note">当前空间角色为只读，无法执行修改操作。</p>
          )}
        </div>
      </aside>
    </>
  );
}
