import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Plus, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  type NodeTagsDto,
  type TagDto,
  createPersonalTag,
  createSpaceTag,
  deleteTag,
  getNodeTags,
  listPersonalTags,
  listSpaceTags,
  setNodeTags,
} from "../api/f3";
import { useToast } from "../app/ToastProvider";
import { SectionError, SectionSkeleton } from "./AsyncState";

interface NodeTagsSectionProps {
  nodeId: string;
  spaceId: string;
  canEdit: boolean;
}

interface ToggleTagVariables {
  kind: "space" | "personal";
  tag: TagDto;
  adding: boolean;
  spaceIds?: string[];
  personalIds?: string[];
}

export function NodeTagsSection({ nodeId, spaceId, canEdit }: NodeTagsSectionProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [spaceTagName, setSpaceTagName] = useState("");
  const [personalTagName, setPersonalTagName] = useState("");
  const [pendingTagIds, setPendingTagIds] = useState<Set<string>>(() => new Set());
  const [actionError, setActionError] = useState<string | null>(null);

  const nodeTagsQuery = useQuery({
    queryKey: ["node-tags", nodeId],
    queryFn: () => getNodeTags(nodeId),
  });
  const spaceTagsQuery = useQuery({
    queryKey: ["space-tags", spaceId],
    queryFn: () => listSpaceTags(spaceId),
  });
  const personalTagsQuery = useQuery({
    queryKey: ["personal-tags"],
    queryFn: listPersonalTags,
  });

  const toggleTagMutation = useMutation({
    mutationFn: async (input: ToggleTagVariables) => {
      if (input.kind === "space") {
        return setNodeTags(nodeId, input.spaceIds);
      }
      return setNodeTags(nodeId, undefined, input.personalIds);
    },
    onMutate: async (input) => {
      setActionError(null);
      setPendingTagIds((previous) => new Set(previous).add(input.tag.id));
      const key = ["node-tags", nodeId] as const;
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<NodeTagsDto>(key);
      queryClient.setQueryData<NodeTagsDto>(key, (current) => {
        const base: NodeTagsDto = current ?? { space: [], personal: [] };
        const group = input.kind === "space" ? "space" : "personal";
        const existing = base[group];
        return {
          ...base,
          [group]: input.adding
            ? [...existing, input.tag]
            : existing.filter((tag) => tag.id !== input.tag.id),
        };
      });
      return { previous, key };
    },
    onError: (error, _input, context) => {
      if (context?.previous) {
        queryClient.setQueryData(context.key, context.previous);
      }
      setActionError(error.message);
      toast.notify(error.message, "error");
    },
    onSettled: async (_data, _error, input) => {
      setPendingTagIds((previous) => {
        const next = new Set(previous);
        next.delete(input.tag.id);
        return next;
      });
      await queryClient.invalidateQueries({ queryKey: ["node-tags", nodeId] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
  });

  const createTagMutation = useMutation({
    mutationFn: async (input: { kind: "space" | "personal"; name: string }) =>
      input.kind === "space"
        ? createSpaceTag(spaceId, input.name)
        : createPersonalTag(input.name),
    onMutate: () => setActionError(null),
    onSuccess: async (tag, input) => {
      const key = ["node-tags", nodeId] as const;
      await queryClient.cancelQueries({ queryKey: key });
      const current = queryClient.getQueryData<NodeTagsDto>(key) ?? {
        space: [],
        personal: [],
      };
      const group = input.kind === "space" ? "space" : "personal";
      let applied = true;
      if (!current[group].some((item) => item.id === tag.id)) {
        setPendingTagIds((previous) => new Set(previous).add(tag.id));
        try {
          const nextIds = [...current[group].map((item) => item.id), tag.id];
          const updated = await setNodeTags(
            nodeId,
            input.kind === "space" ? nextIds : undefined,
            input.kind === "personal" ? nextIds : undefined,
          );
          queryClient.setQueryData<NodeTagsDto>(key, updated);
        } catch (error) {
          applied = false;
          setActionError(error instanceof Error ? error.message : "应用新标签失败");
          toast.notify(
            error instanceof Error ? error.message : "应用新标签失败",
            "error",
          );
        } finally {
          setPendingTagIds((previous) => {
            const next = new Set(previous);
            next.delete(tag.id);
            return next;
          });
        }
      }
      if (input.kind === "space") {
        setSpaceTagName("");
        await queryClient.invalidateQueries({ queryKey: ["space-tags", spaceId] });
      } else {
        setPersonalTagName("");
        await queryClient.invalidateQueries({ queryKey: ["personal-tags"] });
      }
      await queryClient.invalidateQueries({ queryKey: ["node-tags", nodeId] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      if (applied) {
        toast.notify(`已创建并应用标签 #${tag.name}`, "success");
      }
    },
    onError: (error) => {
      setActionError(error.message);
      toast.notify(error.message, "error");
    },
  });

  const deleteTagMutation = useMutation({
    mutationFn: (tagId: string) => deleteTag(tagId),
    onMutate: (tagId) => {
      setActionError(null);
      setPendingTagIds((previous) => new Set(previous).add(tagId));
    },
    onSuccess: async () => {
      toast.notify("个人标签已删除", "success");
    },
    onError: (error) => {
      setActionError(error.message);
      toast.notify(error.message, "error");
    },
    onSettled: async (_data, _error, tagId) => {
      setPendingTagIds((previous) => {
        const next = new Set(previous);
        next.delete(tagId);
        return next;
      });
      await queryClient.invalidateQueries({ queryKey: ["personal-tags"] });
      await queryClient.invalidateQueries({ queryKey: ["node-tags", nodeId] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
  });

  function toggleTag(kind: "space" | "personal", tag: TagDto) {
    const current = nodeTagsQuery.data;
    const source = kind === "space" ? (current?.space ?? []) : (current?.personal ?? []);
    const adding = !source.some((item) => item.id === tag.id);
    const nextIds = adding
      ? [...source.map((item) => item.id), tag.id]
      : source.filter((item) => item.id !== tag.id).map((item) => item.id);
    toggleTagMutation.mutate({
      kind,
      tag,
      adding,
      spaceIds: kind === "space" ? nextIds : undefined,
      personalIds: kind === "personal" ? nextIds : undefined,
    });
  }

  function submitTag(kind: "space" | "personal", event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = (kind === "space" ? spaceTagName : personalTagName).trim();
    if (!name || createTagMutation.isPending) return;
    createTagMutation.mutate({ kind, name });
  }

  if (nodeTagsQuery.isPending) {
    return (
      <section aria-label="标签">
        <h3>标签</h3>
        <SectionSkeleton label="正在加载标签" rows={2} />
      </section>
    );
  }
  if (nodeTagsQuery.isError) {
    return (
      <section aria-label="标签">
        <h3>标签</h3>
        <SectionError
          message={nodeTagsQuery.error.message}
          onRetry={() => void nodeTagsQuery.refetch()}
        />
      </section>
    );
  }

  const assignedSpace = nodeTagsQuery.data?.space ?? [];
  const assignedPersonal = nodeTagsQuery.data?.personal ?? [];
  const spaceTags = spaceTagsQuery.data ?? [];
  const personalTags = personalTagsQuery.data ?? [];

  return (
    <section aria-label="标签" aria-busy={toggleTagMutation.isPending || undefined}>
      <h3>标签</h3>
      <strong className="field-label">已应用标签</strong>
      {assignedSpace.length + assignedPersonal.length === 0 ? (
        <p className="settings-note">
          尚未应用标签。可在下方新建并直接应用，或点击已有标签应用到当前文件。
        </p>
      ) : (
        <div className="tag-list" aria-label="当前节点标签">
          {[...assignedSpace, ...assignedPersonal].map((tag) => (
            <span
              key={tag.id}
              className={`tag-chip${tag.ownerUserId ? " personal" : ""}`}
            >
              #{tag.name}
            </span>
          ))}
        </div>
      )}

      {actionError ? <SectionError message={actionError} /> : null}

      <div>
        <strong className="field-label">空间标签</strong>
        <p className="settings-note">点击标签可应用到当前文件；新建后会立即应用。</p>
        {spaceTagsQuery.isPending ? (
          <SectionSkeleton label="正在加载空间标签" rows={1} />
        ) : spaceTagsQuery.isError ? (
          <SectionError
            message={spaceTagsQuery.error.message}
            onRetry={() => void spaceTagsQuery.refetch()}
          />
        ) : (
          <div className="tag-option-list" aria-label="空间标签选项">
            {spaceTags.length === 0 ? <span className="settings-note">暂无空间标签</span> : null}
            {spaceTags.map((tag) => {
              const active = assignedSpace.some((item) => item.id === tag.id);
              const pending = pendingTagIds.has(tag.id);
              return (
                <button
                  key={tag.id}
                  type="button"
                  className="tag-option"
                  aria-pressed={active}
                  aria-busy={pending || undefined}
                  disabled={pending}
                  onClick={() => toggleTag("space", tag)}
                >
                  #{tag.name}
                </button>
              );
            })}
          </div>
        )}
        {canEdit ? (
          <form onSubmit={(event) => submitTag("space", event)}>
            <input
              aria-label="新建空间标签"
              placeholder="新建空间标签"
              value={spaceTagName}
              maxLength={64}
              onChange={(event) => setSpaceTagName(event.target.value)}
              disabled={createTagMutation.isPending}
            />
            <button
              className="button secondary compact"
              type="submit"
              disabled={createTagMutation.isPending || !spaceTagName.trim()}
            >
              <Plus size={14} aria-hidden="true" />
              新建并应用空间标签
            </button>
          </form>
        ) : null}
      </div>

      <div>
        <strong className="field-label">个人标签</strong>
        <p className="settings-note">个人标签仅自己可见；新建后会立即应用到当前文件。</p>
        {personalTagsQuery.isPending ? (
          <SectionSkeleton label="正在加载个人标签" rows={1} />
        ) : personalTagsQuery.isError ? (
          <SectionError
            message={personalTagsQuery.error.message}
            onRetry={() => void personalTagsQuery.refetch()}
          />
        ) : (
          <div className="tag-option-list" aria-label="个人标签选项">
            {personalTags.length === 0 ? <span className="settings-note">暂无个人标签</span> : null}
            {personalTags.map((tag) => {
              const active = assignedPersonal.some((item) => item.id === tag.id);
              const pending = pendingTagIds.has(tag.id);
              return (
                <span key={tag.id} className="tag-option-wrap">
                  <button
                    type="button"
                    className="tag-option"
                    aria-pressed={active}
                    aria-busy={pending || undefined}
                    disabled={pending}
                    onClick={() => toggleTag("personal", tag)}
                  >
                    #{tag.name}
                  </button>
                  <button
                    type="button"
                    className="icon-button compact"
                    aria-label={`删除个人标签 ${tag.name}`}
                    title="删除个人标签"
                    disabled={deleteTagMutation.isPending || pending}
                    onClick={() => deleteTagMutation.mutate(tag.id)}
                  >
                    <X size={13} />
                  </button>
                </span>
              );
            })}
          </div>
        )}
        <form onSubmit={(event) => submitTag("personal", event)}>
          <input
            aria-label="新建个人标签"
            placeholder="新建个人标签"
            value={personalTagName}
            maxLength={64}
            onChange={(event) => setPersonalTagName(event.target.value)}
            disabled={createTagMutation.isPending}
          />
          <button
            className="button secondary compact"
            type="submit"
            disabled={createTagMutation.isPending || !personalTagName.trim()}
          >
            <Plus size={14} aria-hidden="true" />
            新建并应用个人标签
          </button>
        </form>
      </div>
    </section>
  );
}
