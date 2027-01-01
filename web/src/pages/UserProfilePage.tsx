import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { ArrowLeft, AtSign, Mail, ShieldCheck, UserRound } from "lucide-react";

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
              <span className="profile-public-username">
                <AtSign size={14} aria-hidden="true" />
                {profileQuery.data.username
                  ? profileQuery.data.username
                  : "未设置本地用户名（OIDC 或无本地账号）"}
              </span>
              <UserStatus
                emoji={profileQuery.data.statusEmoji}
                text={profileQuery.data.statusText}
              />
              <span className="profile-public-email">
                <Mail size={14} aria-hidden="true" />
                {profileQuery.data.email ?? "未绑定邮箱"}
              </span>
            </div>
          </div>
          <dl className="detail-list user-profile-details">
            <div>
              <dt>显示名称 / 称呼</dt>
              <dd>{profileQuery.data.displayName}</dd>
            </div>
            <div>
              <dt>用户名</dt>
              <dd>{profileQuery.data.username ?? "—"}</dd>
            </div>
            <div>
              <dt>邮箱</dt>
              <dd>{profileQuery.data.email ?? "—"}</dd>
            </div>
            <div>
              <dt>账号状态</dt>
              <dd>
                <span className="role-pill">
                  {profileQuery.data.status === "disabled" ? "已停用" : "活跃"}
                </span>
              </dd>
            </div>
            <div>
              <dt>自定义状态</dt>
              <dd>
                {profileQuery.data.statusEmoji || profileQuery.data.statusText ? (
                  <UserStatus
                    emoji={profileQuery.data.statusEmoji}
                    text={profileQuery.data.statusText}
                  />
                ) : (
                  "未设置"
                )}
              </dd>
            </div>
            <div>
              <dt>加入时间</dt>
              <dd>{formatDate(profileQuery.data.createdAt)}</dd>
            </div>
            <div>
              <dt>用户 ID</dt>
              <dd className="detail-id">
                <UserRound size={14} aria-hidden="true" /> {profileQuery.data.id}
              </dd>
            </div>
            <div>
              <dt>资料范围</dt>
              <dd>
                <span className="profile-scope-note">
                  <ShieldCheck size={14} aria-hidden="true" />
                  仅当前 cloudfile 租户内的登录用户可查看；匿名用户无法访问，不展示令牌等敏感信息。
                </span>
              </dd>
            </div>
          </dl>
        </article>
      )}
    </section>
  );
}
