import { Star } from "lucide-react";

interface FavoriteToggleProps {
  favorite: boolean;
  pending?: boolean;
  onToggle: () => void;
  label: string;
  showLabel?: boolean;
  compact?: boolean;
  className?: string;
}

export function FavoriteToggle({
  favorite,
  pending = false,
  onToggle,
  label,
  showLabel = false,
  compact = false,
  className,
}: FavoriteToggleProps) {
  return (
    <button
      className={`favorite-toggle${compact ? " compact" : ""}${className ? ` ${className}` : ""}`}
      type="button"
      aria-pressed={favorite}
      aria-busy={pending || undefined}
      aria-label={favorite ? `取消收藏 ${label}` : `收藏 ${label}`}
      title={favorite ? "取消收藏" : "收藏"}
      disabled={pending}
      onClick={onToggle}
    >
      {!showLabel ? (
        <Star size={compact ? 16 : 17} fill={favorite ? "currentColor" : "none"} />
      ) : (
        <>
          <Star size={16} fill={favorite ? "currentColor" : "none"} aria-hidden="true" />
          <span>{favorite ? "已收藏" : "收藏"}</span>
        </>
      )}
    </button>
  );
}
