import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { File, Folder, RefreshCw, Star } from "lucide-react";
import { useEffect, useState } from "react";

import {
  type FavoriteDto,
  type FavoriteListResponse,
  listFavorites,
  removeFavorite,
} from "../api/f3";
import { useToast } from "../app/ToastProvider";
import { SectionError } from "../components/AsyncState";
import { FavoriteToggle } from "../components/FavoriteToggle";
import { Pagination } from "../components/Pagination";
import { formatBytes, formatDate } from "../format";

export function FavoritesPage() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const toast = useToast();
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [pendingIds, setPendingIds] = useState<Set<string>>(() => new Set());

  const favoritesQuery = useQuery({
    queryKey: ["favorites", page, pageSize],
    queryFn: () => listFavorites(pageSize, (page - 1) * pageSize),
    placeholderData: (previous) => previous,
  });

  useEffect(() => {
    if (!favoritesQuery.data) return;
    const totalPages = Math.max(1, Math.ceil(favoritesQuery.data.total / pageSize));
    if (page > totalPages) {
      setPage(totalPages);
    }
  }, [favoritesQuery.data, page, pageSize]);

  const removeMutation = useMutation({
    mutationFn: (item: FavoriteDto) => removeFavorite(item.nodeId),
    onMutate: async (item) => {
      const key = ["favorites", page, pageSize] as const;
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<FavoriteListResponse>(key);
      setPendingIds((current) => new Set(current).add(item.nodeId));
      queryClient.setQueryData<FavoriteListResponse>(key, (current) =>
        current
          ? {
              ...current,
              total: Math.max(0, current.total - 1),
              items: current.items.filter((entry) => entry.nodeId !== item.nodeId),
            }
          : current,
      );
      return { previous, key };
    },
    onSuccess: async (_data, item) => {
      toast.notify(`已取消收藏 ${item.name}`, "success");
    },
    onError: (error, _item, context) => {
      if (context?.previous) {
        queryClient.setQueryData(context.key, context.previous);
      }
      toast.notify(error.message, "error");
    },
    onSettled: async (_data, _error, item) => {
      setPendingIds((current) => {
        const next = new Set(current);
        next.delete(item.nodeId);
        return next;
      });
      await queryClient.invalidateQueries({ queryKey: ["favorites"] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
  });

  function openFavorite(item: FavoriteDto) {
    if (item.kind === "folder") {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId: item.spaceId, folderId: item.nodeId },
      });
      return;
    }
    if (item.parentId) {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId: item.spaceId, folderId: item.parentId },
        search: { file: item.nodeId },
      });
    } else {
      void navigate({
        to: "/files/space/$spaceId",
        params: { spaceId: item.spaceId },
        search: { file: item.nodeId },
      });
    }
  }

  const items = favoritesQuery.data?.items ?? [];

  return (
    <section className="page-stack" aria-labelledby="favorites-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Favorites</p>
          <h1 id="favorites-title">我的收藏</h1>
          <p className="page-desc">收藏文件与文件夹；回收站或无权访问的节点会自动隐藏。</p>
        </div>
        <button
          className="button secondary"
          type="button"
          onClick={() => void favoritesQuery.refetch()}
          disabled={favoritesQuery.isFetching}
        >
          <RefreshCw size={16} className={favoritesQuery.isFetching ? "spin" : ""} />
          刷新
        </button>
      </header>

      {favoritesQuery.isPending ? (
        <div className="route-loading" aria-live="polite">
          <span className="spinner" aria-hidden="true" />
          正在加载收藏…
        </div>
      ) : favoritesQuery.isError ? (
        <SectionError
          message={`无法加载收藏：${favoritesQuery.error.message}`}
          onRetry={() => void favoritesQuery.refetch()}
        />
      ) : items.length === 0 ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <Star size={28} />
          </div>
          <h2>暂无收藏</h2>
          <p>在文件列表中点击星标即可收藏。</p>
          <Link className="button primary" to="/files">
            返回文件
          </Link>
        </div>
      ) : (
        <>
          <div className="file-table" role="table" aria-label="收藏列表">
            <div className="file-row favorites-row file-row-head" role="row">
              <span>名称</span>
              <span>类型</span>
              <span>空间</span>
              <span>大小</span>
              <span>收藏时间</span>
              <span className="actions-col">操作</span>
            </div>
            {items.map((item) => {
              const pending = pendingIds.has(item.nodeId);
              return (
                <div
                  className="file-row favorites-row"
                  role="row"
                  key={`${item.kind}-${item.nodeId}`}
                  aria-busy={pending || undefined}
                >
                  <div className="file-name-cell">
                    <span
                      className={`entry-icon ${item.kind === "folder" ? "folder" : "file"}`}
                      aria-hidden="true"
                    >
                      {item.kind === "folder" ? <Folder size={18} /> : <File size={18} />}
                    </span>
                    <button
                      type="button"
                      className="file-name folder-link file-name-button"
                      title={item.name}
                      onClick={() => openFavorite(item)}
                    >
                      {item.name}
                    </button>
                  </div>
                  <span className="file-meta">{item.kind === "folder" ? "文件夹" : "文件"}</span>
                  <span className="file-meta">{item.spaceName}</span>
                  <span className="file-meta">
                    {item.kind === "folder" ? "—" : formatBytes(item.sizeBytes ?? 0)}
                  </span>
                  <span className="file-meta">{formatDate(item.favoritedAt)}</span>
                  <div className="row-actions actions-col">
                    <FavoriteToggle
                      favorite
                      pending={pending}
                      onToggle={() => removeMutation.mutate(item)}
                      label={item.name}
                      compact
                    />
                    <button
                      type="button"
                      className="button secondary compact"
                      disabled={pending}
                      onClick={() => removeMutation.mutate(item)}
                    >
                      {pending ? "处理中…" : "取消收藏"}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
          <Pagination
            total={favoritesQuery.data?.total ?? 0}
            page={page}
            pageSize={pageSize}
            disabled={favoritesQuery.isFetching}
            onPageChange={setPage}
            onPageSizeChange={(nextSize) => {
              setPageSize(nextSize);
              setPage(1);
            }}
          />
        </>
      )}
    </section>
  );
}
