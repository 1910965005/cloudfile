import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { RefreshCw, Star } from "lucide-react";

import { type FavoriteDto, listFavorites, removeFavorite } from "../api/f3";
import { useToast } from "../app/ToastProvider";
import { formatBytes, formatDate } from "../format";

export function FavoritesPage() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const toast = useToast();
  const favoritesQuery = useQuery({
    queryKey: ["favorites"],
    queryFn: () => listFavorites(200, 0),
  });
  const removeMutation = useMutation({
    mutationFn: (nodeId: string) => removeFavorite(nodeId),
    onSuccess: async () => {
      toast.notify("已取消收藏", "success");
      await queryClient.invalidateQueries({ queryKey: ["favorites"] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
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
      </header>

      {favoritesQuery.isPending ? (
        <div className="route-loading">
          <span className="spinner" aria-hidden="true" />
          正在加载收藏…
        </div>
      ) : favoritesQuery.isError ? (
        <div className="empty-state">
          <h2>无法加载收藏</h2>
          <p className="form-error">{favoritesQuery.error.message}</p>
          <button
            className="button secondary"
            type="button"
            onClick={() => favoritesQuery.refetch()}
          >
            <RefreshCw size={16} />
            重试
          </button>
        </div>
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
        <div className="file-table" role="table" aria-label="收藏列表">
          {items.map((item) => (
            <div className="file-row" role="row" key={`${item.kind}-${item.nodeId}`}>
              <div className="file-name-cell">
                <span aria-hidden="true">★</span>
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
              <div className="row-actions">
                <button
                  type="button"
                  className="button secondary compact"
                  disabled={removeMutation.isPending}
                  onClick={() => removeMutation.mutate(item.nodeId)}
                >
                  取消收藏
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
