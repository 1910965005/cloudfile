import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { Search, Star, X } from "lucide-react";
import { type FormEvent, useEffect, useRef, useState } from "react";

import { listPersonalTags, listSpaceTags } from "../api/f3";
import { searchFiles, type SearchHit } from "../api/extras";
import { fetchSpaces, performDownload, requestDownload } from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { SectionError } from "../components/AsyncState";
import { FileThumbnail } from "../components/FileThumbnail";
import { FolderIcon } from "../components/FolderIcon";
import { PreviewDialog } from "../components/PreviewDialog";
import type { PreviewItem } from "../components/MediaPreviewStage";
import { TagMultiSelect, type TagOption } from "../components/TagMultiSelect";
import { FileViewToggle } from "../components/FileViewToggle";
import { Pagination } from "../components/Pagination";
import { useFileViewMode } from "../features/files/view-mode";
import { describeEntryType, formatBytes, formatDate } from "../format";
import { isPreviewableFile } from "../preview-utils";

type SearchKind = "all" | "file" | "folder";
type SearchScope = "all" | "id" | "name" | "tag" | "comment" | "favorite";
type FavoriteFilter = "any" | "true" | "false";

interface SearchFilterState {
  q: string;
  kind: SearchKind;
  scope: SearchScope;
  favorite: FavoriteFilter;
  hasCommentsOnly: boolean;
  tagIds: string[];
}

function readInitialFilters(): SearchFilterState {
  const params =
    typeof window === "undefined"
      ? new URLSearchParams()
      : new URLSearchParams(window.location.search);
  const kindParam = params.get("kind");
  const scopeParam = params.get("scope");
  const favoriteParam = params.get("favorite");
  const hasCommentsParam = params.get("hasComments");
  const tagIdsParam = params.get("tagIds");
  const legacyTagId = params.get("tagId");
  return {
    q: params.get("q") ?? "",
    kind: kindParam === "file" || kindParam === "folder" ? kindParam : "all",
    scope:
      scopeParam === "id" ||
      scopeParam === "name" ||
      scopeParam === "tag" ||
      scopeParam === "comment" ||
      scopeParam === "favorite"
        ? scopeParam
        : "all",
    favorite:
      favoriteParam === "true" || favoriteParam === "false" ? favoriteParam : "any",
    hasCommentsOnly: hasCommentsParam === "true",
    tagIds: tagIdsParam
      ? tagIdsParam.split(",").map((id) => id.trim()).filter(Boolean)
      : legacyTagId
        ? [legacyTagId]
        : [],
  };
}

const matchedFieldLabels: Record<string, string> = {
  id: "节点 ID",
  name: "名称",
  spaceTag: "空间标签",
  personalTag: "个人标签",
  comment: "评论",
};

export function SearchPage() {
  const navigate = useNavigate();
  const routeSearch = useSearch({ strict: false }) as { q?: string };
  const lastRouteQ = useRef(routeSearch.q);
  const toast = useToast();
  const initial = readInitialFilters();
  const [previewId, setPreviewId] = useState<string | null>(null);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [draft, setDraft] = useState(initial.q);
  const [query, setQuery] = useState(initial.q);
  const [kind, setKind] = useState<SearchKind>(initial.kind);
  const [scope, setScope] = useState<SearchScope>(initial.scope);
  const [favorite, setFavorite] = useState<FavoriteFilter>(initial.favorite);
  const [hasCommentsOnly, setHasCommentsOnly] = useState(initial.hasCommentsOnly);
  const [tagIds, setTagIds] = useState<string[]>(initial.tagIds);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [view, setView] = useFileViewMode();

  useEffect(() => {
    if (routeSearch.q !== lastRouteQ.current) {
      lastRouteQ.current = routeSearch.q;
      const nextQ = routeSearch.q ?? "";
      setDraft(nextQ);
      setQuery(nextQ);
      setPage(1);
    }
  }, [routeSearch.q]);

  useEffect(() => {
    const params = new URLSearchParams();
    if (query.trim()) params.set("q", query.trim());
    if (kind !== "all") params.set("kind", kind);
    if (scope !== "all") params.set("scope", scope);
    if (favorite !== "any") params.set("favorite", favorite);
    if (hasCommentsOnly) params.set("hasComments", "true");
    if (tagIds.length > 0) params.set("tagIds", tagIds.join(","));
    const suffix = params.toString();
    const next = `${window.location.pathname}${suffix ? `?${suffix}` : ""}`;
    window.history.replaceState(window.history.state, "", next);
  }, [query, kind, scope, favorite, hasCommentsOnly, tagIds]);

  const tagsQuery = useQuery({
    queryKey: ["search-tags"],
    queryFn: async () => {
      const [spaces, personalTags] = await Promise.all([fetchSpaces(), listPersonalTags()]);
      const spaceLists = await Promise.all(
        spaces.map(async (space) => {
          const tags = await listSpaceTags(space.id);
          return tags.map((tag) => ({ ...tag, spaceName: space.name }));
        }),
      );
      const byId = new Map<
        string,
        { id: string; name: string; personal: boolean; spaceName: string | null }
      >();
      for (const tag of personalTags) {
        byId.set(tag.id, {
          id: tag.id,
          name: tag.name,
          personal: true,
          spaceName: null,
        });
      }
      for (const list of spaceLists) {
        for (const tag of list) {
          byId.set(tag.id, {
            id: tag.id,
            name: tag.name,
            personal: false,
            spaceName: tag.spaceName,
          });
        }
      }
      return Array.from(byId.values());
    },
  });

  const resultsQuery = useQuery({
    queryKey: ["search", query, kind, scope, favorite, hasCommentsOnly, tagIds.join(","), page, pageSize],
    queryFn: () =>
      searchFiles({
        q: query,
        kind: kind === "all" ? null : kind,
        scope: scope === "all" ? null : scope,
        favorite: favorite === "any" ? null : favorite === "true",
        hasComments: hasCommentsOnly ? true : null,
        tagIds: tagIds.length > 0 ? tagIds : null,
        limit: pageSize,
        offset: (page - 1) * pageSize,
      }),
    enabled: query.trim().length > 0,
    placeholderData: (previous) => previous,
    retry: false,
  });

  useEffect(() => {
    if (!resultsQuery.data) return;
    const totalPages = Math.max(1, Math.ceil(resultsQuery.data.total / pageSize));
    if (page > totalPages) {
      setPage(totalPages);
    }
  }, [resultsQuery.data, page, pageSize]);

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setQuery(draft.trim());
    setPage(1);
  }

  function clearFilters() {
    setDraft("");
    setQuery("");
    setKind("all");
    setScope("all");
    setFavorite("any");
    setHasCommentsOnly(false);
    setTagIds([]);
    setPage(1);
  }

  function openHit(hit: SearchHit) {
    if (hit.kind === "folder") {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId: hit.spaceId, folderId: hit.nodeId },
      });
    } else if (hit.parentId) {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId: hit.spaceId, folderId: hit.parentId },
        search: { file: hit.nodeId },
      });
    } else {
      void navigate({
        to: "/files/space/$spaceId",
        params: { spaceId: hit.spaceId },
        search: { file: hit.nodeId },
      });
    }
  }

  function hitTypeLabel(hit: SearchHit) {
    return describeEntryType({
      kind: hit.kind,
      name: hit.name,
      contentType: hit.contentType,
    });
  }

  const items = resultsQuery.data?.items ?? [];
  const previewItems: PreviewItem[] = items
    .filter((hit) => hit.kind === "file" && isPreviewableFile(hit.contentType, hit.name))
    .map((hit) => ({
      id: hit.nodeId,
      name: hit.name,
      contentType: hit.contentType,
      sizeBytes: hit.sizeBytes,
    }));
  const previewIndex = previewId
    ? previewItems.findIndex((item) => item.id === previewId)
    : -1;

  function openPreviewForHit(hit: SearchHit) {
    if (hit.kind === "file" && isPreviewableFile(hit.contentType, hit.name)) {
      setPreviewId(hit.nodeId);
    }
  }

  async function handlePreviewDownload(item: PreviewItem) {
    try {
      const ticket = await requestDownload(item.id, "direct", true);
      await performDownload(ticket);
    } catch (error) {
      toast.notify(error instanceof Error ? error.message : "下载失败", "error");
    }
  }
  const hasActiveFilters =
    query.trim() !== "" ||
    kind !== "all" ||
    scope !== "all" ||
    favorite !== "any" ||
    hasCommentsOnly ||
    tagIds.length > 0;

  return (
    <section className="page-stack" aria-labelledby="search-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Search</p>
          <h1 id="search-title">全局搜索</h1>
          <p className="page-desc">
            跨你有权访问的空间按名称、节点 ID（UUID）、标签、评论与收藏检索；不做文件内容全文检索。
          </p>
        </div>
      </header>

      <form className="search-page-form" onSubmit={handleSubmit}>
        <label className="search-page-input">
          <Search size={18} aria-hidden="true" />
          <input
            aria-label="搜索文件或文件夹"
            type="search"
            placeholder="输入关键词或文件 / 目录 ID（UUID）"
            value={draft}
            maxLength={200}
            onChange={(event) => setDraft(event.target.value)}
            autoFocus
          />
        </label>
        <select
          aria-label="搜索类型"
          value={kind}
          onChange={(event) => {
            setKind(event.target.value as SearchKind);
            setPage(1);
          }}
        >
          <option value="all">全部类型</option>
          <option value="file">仅文件</option>
          <option value="folder">仅文件夹</option>
        </select>
        <select
          aria-label="匹配范围"
          value={scope}
          onChange={(event) => {
            setScope(event.target.value as SearchScope);
            setPage(1);
          }}
        >
          <option value="all">全部字段</option>
          <option value="id">仅节点 ID</option>
          <option value="name">仅名称</option>
          <option value="tag">仅标签</option>
          <option value="comment">仅评论</option>
          <option value="favorite">仅收藏</option>
        </select>
        <select
          aria-label="收藏筛选"
          value={favorite}
          onChange={(event) => {
            setFavorite(event.target.value as FavoriteFilter);
            setPage(1);
          }}
        >
          <option value="any">收藏不限</option>
          <option value="true">仅已收藏</option>
          <option value="false">仅未收藏</option>
        </select>
        <TagMultiSelect
          options={(tagsQuery.data ?? []) as TagOption[]}
          selectedIds={tagIds}
          loading={tagsQuery.isPending}
          disabled={tagsQuery.isPending}
          onChange={(next) => {
            setTagIds(next);
            setPage(1);
          }}
        />
        <label className="search-page-input compact-check">
          <input
            aria-label="仅显示有评论"
            type="checkbox"
            checked={hasCommentsOnly}
            onChange={(event) => {
              setHasCommentsOnly(event.target.checked);
              setPage(1);
            }}
          />
          <span>仅有评论</span>
        </label>
        {hasActiveFilters ? (
          <button className="button ghost" type="button" onClick={clearFilters}>
            <X size={15} aria-hidden="true" />
            清空筛选
          </button>
        ) : null}
        <button className="button primary" type="submit" disabled={!draft.trim()}>
          <Search size={16} aria-hidden="true" />
          搜索
        </button>
      </form>

      {tagIds.length > 0 ? (
        <div className="search-selected-tags" aria-label="已选标签">
          {tagsQuery.data
            ?.filter((tag) => tagIds.includes(tag.id))
            .map((tag) => (
              <span key={tag.id} className="tag-chip">
                #{tag.name}
                <button
                  type="button"
                  className="tag-chip-remove"
                  aria-label={`移除标签 ${tag.name}`}
                  onClick={() => {
                    setTagIds((current) => current.filter((id) => id !== tag.id));
                    setPage(1);
                  }}
                >
                  <X size={12} aria-hidden="true" />
                </button>
              </span>
            ))}
        </div>
      ) : null}

      {tagsQuery.isError ? (
        <SectionError
          message={`标签筛选加载失败：${tagsQuery.error.message}`}
          onRetry={() => void tagsQuery.refetch()}
        />
      ) : null}

      {query.trim() === "" ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <Search size={28} />
          </div>
          <h2>开始搜索</h2>
          <p>输入名称、标签或评论关键词，跨空间查找内容。</p>
        </div>
      ) : resultsQuery.isPending ? (
        <div className="route-loading" aria-live="polite">
          <span className="spinner" aria-hidden="true" />
          正在搜索…
        </div>
      ) : resultsQuery.isError ? (
        <SectionError
          message={`搜索失败：${resultsQuery.error.message}`}
          onRetry={() => void resultsQuery.refetch()}
        />
      ) : items.length === 0 ? (
        <div className="empty-state">
          <h2>没有匹配结果</h2>
          <p>尝试更换关键词或清空筛选条件。</p>
          {hasActiveFilters ? (
            <button className="button secondary" type="button" onClick={clearFilters}>
              清空筛选
            </button>
          ) : null}
        </div>
      ) : (
        <>
          <div className="collection-toolbar">
            <div className="search-result-summary cell-muted" role="status">
              找到 {resultsQuery.data?.total ?? items.length} 个结果
            </div>
            <FileViewToggle value={view} onChange={setView} />
          </div>
          {view === "list" ? (
            <div
              className="file-table"
              role="table"
              aria-label="搜索结果"
              onClick={(event) => {
                if (event.target === event.currentTarget) setSelectedKey(null);
              }}
            >
              <div className="file-row search-hit-row file-row-head" role="row">
                <span>名称</span>
                <span>匹配与信息</span>
                <span>空间</span>
                <span>大小</span>
                <span>更新时间</span>
                <span className="actions-col">操作</span>
              </div>
              {items.map((hit) => {
                const key = `${hit.kind}-${hit.nodeId}`;
                const selected = selectedKey === key;
                return (
                <div
                  className={`file-row search-hit-row${selected ? " selected" : ""}`}
                  role="row"
                  aria-selected={selected}
                  tabIndex={0}
                  key={key}
                  onClick={(event) => {
                    if (
                      event.target instanceof Element &&
                      event.target.closest("button, input, a, label")
                    ) {
                      return;
                    }
                    setSelectedKey(key);
                  }}
                  onDoubleClick={(event) => {
                    if (
                      event.target instanceof Element &&
                      event.target.closest("button, input, a, label")
                    ) {
                      return;
                    }
                    if (hit.kind === "folder") openHit(hit);
                    else openPreviewForHit(hit);
                  }}
                >
                  <div className="file-name-cell">
                    {hit.kind === "folder" ? (
                      <FolderIcon size={21} />
                    ) : (
                      <FileThumbnail
                        fileId={hit.nodeId}
                        name={hit.name}
                        contentType={hit.contentType}
                      />
                    )}
                    <button
                      type="button"
                      className="file-name folder-link file-name-button"
                      title={hit.name}
                      onClick={() => openHit(hit)}
                    >
                      {hit.name}
                    </button>
                    {hit.favorite ? (
                      <Star size={14} fill="currentColor" aria-label="已收藏" />
                    ) : null}
                    {hit.tags && hit.tags.length > 0 ? (
                      <span className="tag-list">
                        {hit.tags.map((tag) => (
                          <span
                            key={tag.id}
                            className={`tag-chip${tag.ownerUserId ? " personal" : ""}`}
                          >
                            #{tag.name}
                          </span>
                        ))}
                      </span>
                    ) : null}
                    {hit.commentSnippet ? (
                      <span className="file-meta">评论匹配：{hit.commentSnippet}</span>
                    ) : null}
                  </div>
                  <span className="file-meta">
                    {hitTypeLabel(hit)}
                    {hit.matchedFields && hit.matchedFields.length > 0
                      ? ` · ${hit.matchedFields
                          .map((field) => matchedFieldLabels[field] ?? field)
                          .join("/")}`
                      : ""}
                    {(hit.commentCount ?? 0) > 0 ? ` · ${hit.commentCount} 条评论` : ""}
                  </span>
                  <span className="file-meta">{hit.spaceName}</span>
                  <span className="file-meta">
                    {hit.kind === "folder" ? "—" : formatBytes(hit.sizeBytes ?? 0)}
                  </span>
                  <span className="file-meta">{formatDate(hit.updatedAt)}</span>
                  <div className="search-hit-actions">
                    <button
                      type="button"
                      className="button secondary compact"
                      aria-label={
                        hit.kind === "folder"
                          ? `进入目录 ${hit.name}`
                          : `查看文件详情 ${hit.name}`
                      }
                      onClick={() => openHit(hit)}
                    >
                      {hit.kind === "folder" ? "进入" : "详情"}
                    </button>
                  </div>
                </div>
                );
              })}
            </div>
          ) : (
            <div
              className="file-grid search-grid"
              aria-label="搜索结果"
              onClick={(event) => {
                if (event.target === event.currentTarget) setSelectedKey(null);
              }}
            >
              {items.map((hit) => {
                const key = `${hit.kind}-${hit.nodeId}`;
                const selected = selectedKey === key;
                return (
                <article
                  className={`file-card search-card${selected ? " selected" : ""}`}
                  aria-selected={selected}
                  tabIndex={0}
                  key={key}
                  onClick={(event) => {
                    if (
                      event.target instanceof Element &&
                      event.target.closest("button, input, a, label")
                    ) {
                      return;
                    }
                    setSelectedKey(key);
                  }}
                  onDoubleClick={(event) => {
                    if (
                      event.target instanceof Element &&
                      event.target.closest("button, input, a, label")
                    ) {
                      return;
                    }
                    if (hit.kind === "folder") openHit(hit);
                    else openPreviewForHit(hit);
                  }}
                >
                  <div className="file-card-preview">
                    {hit.kind === "folder" ? (
                      <FolderIcon size={76} className="file-card-folder-icon" />
                    ) : (
                      <FileThumbnail
                        fileId={hit.nodeId}
                        name={hit.name}
                        contentType={hit.contentType}
                        variant="md"
                      />
                    )}
                  </div>
                  <div className="file-card-name">
                    <button
                      type="button"
                      className="folder-link file-name-button"
                      title={hit.name}
                      onClick={() => openHit(hit)}
                    >
                      {hit.name}
                    </button>
                    {hit.favorite ? (
                      <Star
                        size={14}
                        fill="currentColor"
                        aria-label="已收藏"
                        className="search-card-star"
                      />
                    ) : null}
                  </div>
                  <div className="file-card-meta">
                    {hitTypeLabel(hit)} · {hit.spaceName}
                  </div>
                  <div className="file-card-meta">
                    {hit.kind === "folder" ? "—" : formatBytes(hit.sizeBytes ?? 0)} ·{" "}
                    {formatDate(hit.updatedAt)}
                  </div>
                  {hit.matchedFields && hit.matchedFields.length > 0 ? (
                    <div className="file-card-meta">
                      匹配：
                      {hit.matchedFields
                        .map((field) => matchedFieldLabels[field] ?? field)
                        .join("/")}
                      {(hit.commentCount ?? 0) > 0 ? ` · ${hit.commentCount} 条评论` : ""}
                    </div>
                  ) : null}
                  {hit.tags && hit.tags.length > 0 ? (
                    <div className="tag-list file-card-tags">
                      {hit.tags.map((tag) => (
                        <span
                          key={tag.id}
                          className={`tag-chip${tag.ownerUserId ? " personal" : ""}`}
                        >
                          #{tag.name}
                        </span>
                      ))}
                    </div>
                  ) : null}
                  {hit.commentSnippet ? (
                    <div className="file-card-snippet">评论匹配：{hit.commentSnippet}</div>
                  ) : null}
                  <div className="file-card-actions">
                    <button
                      type="button"
                      className="button secondary compact"
                      aria-label={
                        hit.kind === "folder"
                          ? `进入目录 ${hit.name}`
                          : `查看文件详情 ${hit.name}`
                      }
                      onClick={() => openHit(hit)}
                    >
                      {hit.kind === "folder" ? "进入" : "详情"}
                    </button>
                  </div>
                </article>
                );
              })}
            </div>
          )}
          <Pagination
            total={resultsQuery.data?.total ?? 0}
            page={page}
            pageSize={pageSize}
            disabled={resultsQuery.isFetching}
            onPageChange={setPage}
            onPageSizeChange={(nextSize) => {
              setPageSize(nextSize);
              setPage(1);
            }}
          />
          <div className="workspace-notice">
            需要进入所在目录查看完整路径与版本？<Link to="/files">返回文件页</Link>
          </div>
        </>
      )}
      {previewId && previewIndex >= 0 ? (
        <PreviewDialog
          entries={previewItems}
          index={previewIndex}
          onIndexChange={(nextIndex) => {
            const next = previewItems[nextIndex];
            if (next) setPreviewId(next.id);
          }}
          onClose={() => setPreviewId(null)}
          onDownload={(item) => void handlePreviewDownload(item)}
        />
      ) : null}
    </section>
  );
}
