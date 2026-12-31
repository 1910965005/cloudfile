import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { ArrowLeft, UserRound } from "lucide-react";

import { fetchUserProfile } from "../api/auth";
import { SectionError, SectionSkeleton } from "../components/AsyncState";
import { UserAvatar, UserStatus } from "../components/UserAvatar";
import { formatDate } from "../format";

export function UserProfilePage() {
  const params = useParams({ strict: false }) as { userId?: string };
  const userId = params.userId ?? "";
  const profileQuery = useQuery({
    queryKey: ["user-profile", userId],
    queryFn: () => fetchUserProfile(userId),
    enabled: Boolean(userId),
    retry: false,
  });

  return (
    <section className="page-stack" aria-labelledby="user-profile-title">
      <div className="settings-nav">
        <Link className="settings-nav-link" to="/shares">
          <ArrowLeft size={15} aria-hidden="true" />
          返回共享
        </Link>
      </div>
      <header className="page-header">
        <div>
          <p className="eyebrow">User Profile</p>
          <h1 id="user-profile-title">共享者资料</h1>
          <p className="page-desc">查看同租户用户的公开资料与当前状态。</p>
        </div>
      </header>

      {profileQuery.isPending ? (
        <article className="settings-card">
          <SectionSkeleton label="正在加载用户资料" rows={2} />
        </article>
      ) : profileQuery.isError ? (
        <article className="settings-card">
          <SectionError
            message={profileQuery.error.message}
            onRetry={() => void profileQuery.refetch()}
          />
        </article>
      ) : (
        <article className="settings-card user-profile-card">
          <div className="profile-hero">
            <UserAvatar
              user={{
                id: profileQuery.data.id,
                displayName: profileQuery.data.displayName,
                avatarUrl: profileQuery.data.avatarUrl,
              }}
              size="xl"
            />
            <div className="profile-hero-info">
              <h2>{profileQuery.data.displayName}</h2>
              <UserStatus
                emoji={profileQuery.data.statusEmoji}
                text={profileQuery.data.statusText}
              />
              <span className="cell-muted">
                <UserRound size={14} aria-hidden="true" /> 用户 ID：{profileQuery.data.id}
              </span>
            </div>
          </div>
          <dl className="detail-list">
            <div>
              <dt>加入时间</dt>
              <dd>{formatDate(profileQuery.data.createdAt)}</dd>
            </div>
            <div>
              <dt>资料范围</dt>
              <dd>仅展示当前租户内可见的公开资料，不含邮箱、令牌等敏感信息。</dd>
            </div>
          </dl>
        </article>
      )}
    </section>
  );
}
