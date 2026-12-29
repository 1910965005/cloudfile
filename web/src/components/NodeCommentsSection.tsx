import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useEffect, useState } from "react";

import { fetchAuthMe } from "../api/auth";
import {
  type CommentDto,
  type CommentListResponse,
  createComment,
  deleteComment,
  listComments,
  updateComment,
} from "../api/f3";
import { useToast } from "../app/ToastProvider";
import { SectionError, SectionSkeleton } from "./AsyncState";
import { ConfirmDialog } from "./ConfirmDialog";
import { Pagination } from "./Pagination";
import { UserAvatar, UserStatus } from "./UserAvatar";

interface NodeCommentsSectionProps {
  nodeId: string;
  canManageComments: boolean;
}

function bodyPreview(body: string): string {
  const singleLine = body.replace(/\s+/g, " ").trim();
  return singleLine.length > 120 ? `${singleLine.slice(0, 120)}…` : singleLine;
}

export function NodeCommentsSection({ nodeId, canManageComments }: NodeCommentsSectionProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [commentBody, setCommentBody] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingBody, setEditingBody] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<CommentDto | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [pendingCommentIds, setPendingCommentIds] = useState<Set<string>>(() => new Set());

  const commentsQuery = useQuery({
    queryKey: ["comments", nodeId, page, pageSize],
    queryFn: () => listComments(nodeId, pageSize, (page - 1) * pageSize),
    placeholderData: (previous) => previous,
  });

  useEffect(() => {
    if (!commentsQuery.data) return;
    const totalPages = Math.max(1, Math.ceil(commentsQuery.data.total / pageSize));
    if (page > totalPages) {
      setPage(totalPages);
    }
  }, [commentsQuery.data, page, pageSize]);

  const createCommentMutation = useMutation({
    mutationFn: (body: string) => createComment(nodeId, body),
    onMutate: () => setActionError(null),
    onSuccess: async () => {
      setCommentBody("");
      toast.notify("评论已发表", "success");
      await queryClient.invalidateQueries({ queryKey: ["comments", nodeId] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
    onError: (error) => {
      setActionError(error.message);
      toast.notify(error.message, "error");
    },
  });

  const updateCommentMutation = useMutation({
    mutationFn: (input: { commentId: string; body: string }) =>
      updateComment(input.commentId, input.body),
    onMutate: async (input) => {
      setActionError(null);
      setPendingCommentIds((previous) => new Set(previous).add(input.commentId));
      const key = ["comments", nodeId, page, pageSize] as const;
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<CommentListResponse>(key);
      if (previous) {
        const editedAt = new Date().toISOString();
        queryClient.setQueryData<CommentListResponse>(key, {
          ...previous,
          items: previous.items.map((comment) =>
            comment.id === input.commentId
              ? { ...comment, body: input.body, editedAt, updatedAt: editedAt }
              : comment,
          ),
        });
      }
      return { previous, key };
    },
    onSuccess: async () => {
      setEditingId(null);
      setEditingBody("");
      toast.notify("评论已更新", "success");
      await queryClient.invalidateQueries({ queryKey: ["comments", nodeId] });
    },
    onError: (error, _input, context) => {
      if (context?.previous) {
        queryClient.setQueryData(context.key, context.previous);
      }
      setActionError(error.message);
      toast.notify(error.message, "error");
    },
    onSettled: (_data, _error, input) => {
      setPendingCommentIds((previous) => {
        const next = new Set(previous);
        next.delete(input.commentId);
        return next;
      });
    },
  });

  const deleteCommentMutation = useMutation({
    mutationFn: (commentId: string) => deleteComment(commentId),
    onMutate: async (commentId) => {
      setDeleteError(null);
      setActionError(null);
      setPendingCommentIds((previous) => new Set(previous).add(commentId));
      const key = ["comments", nodeId, page, pageSize] as const;
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<CommentListResponse>(key);
      if (previous) {
        queryClient.setQueryData<CommentListResponse>(key, {
          ...previous,
          total: Math.max(0, previous.total - 1),
          items: previous.items.filter((item) => item.id !== commentId),
        });
      }
      return { previous, key };
    },
    onSuccess: () => {
      setDeleteTarget(null);
      toast.notify("评论已删除", "success");
    },
    onError: (error, _commentId, context) => {
      if (context?.previous) {
        queryClient.setQueryData(context.key, context.previous);
      }
      setDeleteError(error.message);
      toast.notify(error.message, "error");
    },
    onSettled: async (_data, _error, commentId) => {
      setPendingCommentIds((previous) => {
        const next = new Set(previous);
        next.delete(commentId);
        return next;
      });
      await queryClient.invalidateQueries({ queryKey: ["comments", nodeId] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
  });

  function submitComment(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const body = commentBody.trim();
    if (!body || createCommentMutation.isPending) return;
    createCommentMutation.mutate(body);
  }

  function submitEdit(commentId: string, event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const body = editingBody.trim();
    if (!body || updateCommentMutation.isPending) return;
    updateCommentMutation.mutate({ commentId, body });
  }

  const currentUserId = authMe.data?.user.id;
  const isPlatformAdmin = Boolean(authMe.data?.user.isPlatformAdmin);

  return (
    <section aria-label="评论" aria-busy={deleteCommentMutation.isPending || undefined}>
      <h3>评论</h3>
      {commentsQuery.isPending ? (
        <SectionSkeleton label="正在加载评论" rows={3} />
      ) : commentsQuery.isError ? (
        <SectionError
          message={commentsQuery.error.message}
          onRetry={() => void commentsQuery.refetch()}
        />
      ) : !commentsQuery.data || commentsQuery.data.total === 0 ? (
        <p className="settings-note">暂无评论</p>
      ) : (
        <>
          <ul className="comment-list" aria-label="评论列表">
            {commentsQuery.data.items.map((comment) => {
              const isAuthor = comment.authorId === currentUserId;
              const canDelete = isAuthor || canManageComments || isPlatformAdmin;
              const pending = pendingCommentIds.has(comment.id);
              return (
                <li key={comment.id} className="comment-item">
                  <div className="comment-meta">
                    <UserAvatar
                      user={{
                        id: comment.authorId,
                        displayName: comment.authorName,
                        avatarUrl: comment.authorAvatarUrl,
                      }}
                      size="sm"
                    />
                    <div className="comment-meta-text">
                      <span>
                        <strong>{comment.authorName}</strong>
                        {" · "}
                        {new Date(comment.createdAt).toLocaleString("zh-CN")}
                        {comment.editedAt ? "（已编辑）" : ""}
                      </span>
                      <UserStatus
                        emoji={comment.authorStatusEmoji}
                        text={comment.authorStatusText}
                      />
                    </div>
                  </div>
                  {editingId === comment.id ? (
                    <form onSubmit={(event) => submitEdit(comment.id, event)}>
                      <textarea
                        aria-label="编辑评论"
                        value={editingBody}
                        rows={2}
                        maxLength={4000}
                        disabled={pending}
                        onChange={(event) => setEditingBody(event.target.value)}
                      />
                      <div className="comment-actions">
                        <button
                          className="button primary compact"
                          type="submit"
                          disabled={pending || !editingBody.trim()}
                        >
                          {pending ? "保存中…" : "保存"}
                        </button>
                        <button
                          className="button ghost compact"
                          type="button"
                          disabled={pending}
                          onClick={() => {
                            setEditingId(null);
                            setEditingBody("");
                          }}
                        >
                          取消
                        </button>
                      </div>
                    </form>
                  ) : (
                    <>
                      <p className="comment-body">{comment.body}</p>
                      <div className="comment-actions">
                        {isAuthor ? (
                          <button
                            className="button ghost compact"
                            type="button"
                            disabled={pending}
                            onClick={() => {
                              setEditingId(comment.id);
                              setEditingBody(comment.body);
                            }}
                          >
                            编辑评论
                          </button>
                        ) : null}
                        {canDelete ? (
                          <button
                            className="button ghost compact danger-text"
                            type="button"
                            disabled={pending}
                            onClick={() => {
                              setDeleteError(null);
                              setDeleteTarget(comment);
                            }}
                          >
                            删除评论
                          </button>
                        ) : null}
                      </div>
                    </>
                  )}
                </li>
              );
            })}
          </ul>
          {commentsQuery.data.total > 0 ? (
            <Pagination
              compact
              total={commentsQuery.data.total}
              page={page}
              pageSize={pageSize}
              disabled={commentsQuery.isFetching}
              onPageChange={setPage}
              onPageSizeChange={(nextSize) => {
                setPageSize(nextSize);
                setPage(1);
              }}
            />
          ) : null}
        </>
      )}

      {actionError ? <SectionError message={actionError} /> : null}

      <form onSubmit={submitComment}>
        <textarea
          aria-label="发表评论"
          placeholder="写下评论…"
          value={commentBody}
          rows={2}
          maxLength={4000}
          disabled={createCommentMutation.isPending}
          onChange={(event) => setCommentBody(event.target.value)}
        />
        <button
          className="button primary compact"
          type="submit"
          disabled={createCommentMutation.isPending || !commentBody.trim()}
        >
          {createCommentMutation.isPending ? "发表中…" : "发表评论"}
        </button>
      </form>

      <ConfirmDialog
        open={deleteTarget !== null}
        title="删除评论"
        description={
          deleteTarget ? (
            <div className="cell-stack">
              <span>
                作者：{deleteTarget.authorName}
              </span>
              <span>“{bodyPreview(deleteTarget.body)}”</span>
              <span>评论将被永久删除且不可恢复。</span>
            </div>
          ) : null
        }
        confirmLabel="永久删除"
        tone="danger"
        pending={deleteCommentMutation.isPending}
        error={deleteError}
        onConfirm={() => {
          if (deleteTarget) deleteCommentMutation.mutate(deleteTarget.id);
        }}
        onClose={() => {
          setDeleteTarget(null);
          setDeleteError(null);
        }}
      />
    </section>
  );
}
