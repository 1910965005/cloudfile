import { useEffect, useState } from "react";

const PALETTE = [
  "#0f6cbd",
  "#107c10",
  "#8764b8",
  "#c42b1c",
  "#9d5d00",
  "#038387",
  "#5c2d91",
  "#ca5010",
];

interface UserAvatarProps {
  user: {
    id?: string;
    displayName?: string | null;
    avatarUrl?: string | null;
  };
  size?: "sm" | "md" | "lg" | "xl";
  className?: string;
}

function paletteFor(seed: string): string {
  let hash = 0;
  for (let index = 0; index < seed.length; index += 1) {
    hash = (hash * 31 + seed.charCodeAt(index)) >>> 0;
  }
  return PALETTE[hash % PALETTE.length]!;
}

export function UserAvatar({ user, size = "md", className = "" }: UserAvatarProps) {
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [user.avatarUrl]);
  const displayName = user.displayName?.trim() || "用户";
  const initial = displayName.slice(0, 1).toUpperCase();
  const seed = user.id || displayName;
  const showImage = Boolean(user.avatarUrl) && !failed;
  return (
    <span
      className={`user-avatar user-avatar-${size}${className ? ` ${className}` : ""}`}
      style={showImage ? undefined : { background: paletteFor(seed) }}
      aria-hidden="true"
    >
      {showImage ? (
        <img
          src={user.avatarUrl!}
          alt=""
          onError={() => setFailed(true)}
        />
      ) : (
        <span>{initial}</span>
      )}
    </span>
  );
}

interface UserStatusProps {
  emoji?: string | null;
  text?: string | null;
  className?: string;
}

export function UserStatus({ emoji, text, className = "" }: UserStatusProps) {
  if (!emoji && !text) return null;
  const label = [emoji, text].filter(Boolean).join(" ");
  return (
    <span className={`user-status${className ? ` ${className}` : ""}`} title={label}>
      {emoji ? <span className="user-status-emoji">{emoji}</span> : null}
      {text ? <span className="user-status-text">{text}</span> : null}
    </span>
  );
}
