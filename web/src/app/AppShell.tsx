import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, Outlet, useNavigate, useRouterState } from "@tanstack/react-router";
import {
  Activity,
  Files,
  FolderPlus,
  HardDrive,
  LogOut,
  Menu,
  Moon,
  Search,
  Settings,
  Share2,
  Shield,
  Star,
  Sun,
  Monitor,
  Trash2,
  Upload,
  User,
  Users,
  X,
} from "lucide-react";
import { useCallback, useMemo, useRef, useState } from "react";

import { fetchAuthMe, logout } from "../api/auth";
import { fetchSpaces } from "../api/workspace";
import { connectSyncEvents } from "../api/sync";
import { BrandMark } from "../components/BrandMark";
import { UploadManager } from "../components/UploadManager";
import { UserAvatar, UserStatus } from "../components/UserAvatar";
import { canEditSpace, roleLabel } from "../features/files/permissions";
import { useTheme } from "../theme/ThemeProvider";
import type { UploadQueueItem } from "../features/uploads/types";
import { AppShellActionsContext } from "./AppShellContext";
import { useEffect } from "react";

const methodLabels: Record<string, string> = {
  local_admin: "本地管理员",
  oidc: "OIDC",
  emergency: "应急模式",
  api_token: "API Token",
};

export function AppShell() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const location = useRouterState({ select: (state) => state.location });
  const pathname = location.pathname;
  const { mode, resolvedMode, cycleMode } = useTheme();
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [uploadOpen, setUploadOpen] = useState(false);
  const uploadQueueRef = useRef<((items: UploadQueueItem[]) => void) | null>(null);
  const toggleUpload = useCallback(() => setUploadOpen((current) => !current), []);
  const registerUploadEnqueue = useCallback(
    (handler: ((items: UploadQueueItem[]) => void) | null) => {
      uploadQueueRef.current = handler;
    },
    [],
  );

  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });
  const spacesQuery = useQuery({ queryKey: ["spaces"], queryFn: fetchSpaces });

  const signOut = useMutation({
    mutationFn: logout,
    onSuccess: () => {
      queryClient.setQueryData(["auth-me"], null);
      void queryClient.invalidateQueries({ queryKey: ["auth-config"] });
      void navigate({ to: "/login", replace: true });
    },
  });

  useEffect(() => {
    return connectSyncEvents({
      onChange: (notice) => {
        if (notice.spaceId) {
          void queryClient.invalidateQueries({ queryKey: ["entries", notice.spaceId] });
        } else {
          void queryClient.invalidateQueries({ queryKey: ["entries"] });
        }
        if (notice.resetRequired) {
          void queryClient.invalidateQueries({ queryKey: ["entries"] });
        }
      },
      onAccessChanged: () => {
        void queryClient.invalidateQueries({ queryKey: ["spaces"] });
        void queryClient.invalidateQueries({ queryKey: ["entries"] });
      },
      onResync: () => {
        void queryClient.invalidateQueries({ queryKey: ["spaces"] });
        void queryClient.invalidateQueries({ queryKey: ["entries"] });
      },
    });
  }, [queryClient]);

  useEffect(() => {
    if (authMe.data === null) {
      void navigate({ to: "/login", replace: true });
    }
  }, [authMe.data, navigate]);

  const match = pathname.match(/^\/files\/space\/([^/]+)(?:\/folder\/([^/]+))?/);
  const currentSpaceId = match?.[1] ?? null;
  const currentFolderId = match?.[2] ?? null;
  const spaces = spacesQuery.data ?? [];
  const currentSpace = spaces.find((space) => space.id === currentSpaceId) ?? null;
  const canEdit = currentSpace ? canEditSpace(currentSpace.role) : false;
  const user = authMe.data?.user;
  const isFilesPage = pathname.startsWith("/files");
  const fromShares =
    isFilesPage && new URLSearchParams(location.searchStr ?? "").get("from") === "shares";
  const pageTitle = fromShares
    ? "共享"
    : pathname.startsWith("/settings")
      ? "设置"
      : pathname.startsWith("/admin")
        ? "管理后台"
        : pathname.startsWith("/trash")
          ? "回收站"
          : pathname.startsWith("/shares")
            ? "共享"
            : pathname.startsWith("/search")
              ? "搜索"
              : pathname.startsWith("/activity")
                ? "活动"
                : "文件";

  const modeIcon = useMemo(() => {
    if (mode === "system") return <Monitor size={16} />;
    return resolvedMode === "dark" ? <Moon size={16} /> : <Sun size={16} />;
  }, [mode, resolvedMode]);

  if (authMe.isPending) {
    return (
      <div className="route-loading" aria-live="polite">
        <span className="spinner" aria-hidden="true" />
        正在加载账户…
      </div>
    );
  }

  const uploadProps = {
    spaceId: currentSpaceId,
    parentId: currentFolderId,
    canEdit: canEdit && isFilesPage,
    open: uploadOpen,
    onClose: () => setUploadOpen(false),
    registerEnqueue: registerUploadEnqueue,
  };

  const shellActions = {
    openUpload: () => setUploadOpen(true),
    enqueueFiles: (files: File[]) => {
      const handler = uploadQueueRef.current;
      if (!handler || !currentSpaceId || !isFilesPage || files.length === 0) {
        return false;
      }
      handler(
        files.map((file) => ({
          file,
          spaceId: currentSpaceId,
          parentId: currentFolderId,
        })),
      );
      setUploadOpen(true);
      return true;
    },
    enqueueItems: (items: UploadQueueItem[]) => {
      const handler = uploadQueueRef.current;
      if (!handler || items.length === 0) {
        return false;
      }
      handler(items);
      setUploadOpen(true);
      return true;
    },
  };

  return (
    <AppShellActionsContext.Provider value={shellActions}>
      <div className="app-shell">
        <aside className={`app-sidebar${sidebarOpen ? " open" : ""}`} aria-label="主导航">
          <div className="sidebar-brand">
            <Link className="brand" to="/files" aria-label="cloudfile 首页">
              <BrandMark className="brand-mark" />
              <span>cloudfile</span>
            </Link>
            <button
              className="icon-button sidebar-close"
              type="button"
              aria-label="关闭导航"
              onClick={() => setSidebarOpen(false)}
            >
              <X size={18} />
            </button>
          </div>

          <nav className="sidebar-nav">
            <Link
              className={`side-link${isFilesPage && !fromShares ? " active" : ""}`}
              activeProps={{ className: "" }}
              to="/files"
              onClick={() => setSidebarOpen(false)}
            >
              <Files size={18} />
              <span>文件</span>
            </Link>
            <Link
              className={`side-link${pathname.startsWith("/search") ? " active" : ""}`}
              to="/search"
              onClick={() => setSidebarOpen(false)}
            >
              <Search size={18} />
              <span>搜索</span>
            </Link>
            <Link
              className={`side-link${pathname.startsWith("/favorites") ? " active" : ""}`}
              to="/favorites"
              onClick={() => setSidebarOpen(false)}
            >
              <Star size={18} />
              <span>收藏</span>
            </Link>
            <Link
              className={`side-link${pathname.startsWith("/activity") ? " active" : ""}`}
              to="/activity"
              onClick={() => setSidebarOpen(false)}
            >
              <Activity size={18} />
              <span>活动</span>
            </Link>
            <Link
              className={`side-link${pathname.startsWith("/shares") || fromShares ? " active" : ""}`}
              activeProps={{ className: "" }}
              to="/shares"
              onClick={() => setSidebarOpen(false)}
            >
              <Share2 size={18} />
              <span>共享</span>
            </Link>
            <Link
              className={`side-link${pathname.startsWith("/trash") ? " active" : ""}`}
              to="/trash"
              onClick={() => setSidebarOpen(false)}
            >
              <Trash2 size={18} />
              <span>回收站</span>
            </Link>
          </nav>

          <div className="sidebar-section">
            <div className="sidebar-section-title">
              <HardDrive size={14} />
              空间
            </div>
            <div className="space-list">
              {spacesQuery.isPending ? (
                <div className="sidebar-muted">正在加载空间…</div>
              ) : spacesQuery.isError ? (
                <div className="sidebar-muted">空间加载失败</div>
              ) : spaces.length === 0 ? (
                <div className="sidebar-muted">暂无可用空间</div>
              ) : (
                spaces.map((space) => {
                  const active = space.id === currentSpaceId && !fromShares;
                  return (
                    <Link
                      className={`space-link${active ? " active" : ""}`}
                      key={space.id}
                      to="/files/space/$spaceId"
                      params={{ spaceId: space.id }}
                      onClick={() => setSidebarOpen(false)}
                    >
                      {space.kind === "personal" ? <User size={16} /> : <Users size={16} />}
                      <span className="space-link-text">
                        <span className="space-link-name">{space.name}</span>
                        <span className="space-link-role">
                          {space.kind === "personal" ? "个人空间" : "团队空间"} ·{" "}
                          {roleLabel(space.role)}
                        </span>
                      </span>
                    </Link>
                  );
                })
              )}
            </div>
            {isFilesPage && currentSpace && canEdit ? (
              <button
                className="side-link subtle"
                type="button"
                data-upload-toggle
                aria-expanded={uploadOpen}
                onClick={toggleUpload}
              >
                <FolderPlus size={17} />
                <span>打开上传队列</span>
              </button>
            ) : null}
          </div>

          <div className="sidebar-footer">
            <Link
              className={`side-link${pathname.startsWith("/settings") ? " active" : ""}`}
              to="/settings"
              onClick={() => setSidebarOpen(false)}
            >
              <Settings size={18} />
              <span>设置</span>
            </Link>
            {user?.isPlatformAdmin ? (
              <Link
                className={`side-link${pathname.startsWith("/admin") ? " active" : ""}`}
                to="/admin/overview"
                onClick={() => setSidebarOpen(false)}
              >
                <Shield size={18} />
                <span>管理后台</span>
              </Link>
            ) : null}
            <div className="user-card">
              <UserAvatar
                user={{
                  id: user?.id,
                  displayName: user?.displayName,
                  avatarUrl: user?.avatarUrl,
                }}
                size="md"
              />
              <div className="user-card-text">
                <span className="user-card-name">{user?.displayName ?? "未登录"}</span>
                {user?.statusEmoji || user?.statusText ? (
                  <UserStatus
                    emoji={user.statusEmoji}
                    text={user.statusText}
                    className="user-card-meta"
                  />
                ) : (
                  <span className="user-card-meta">
                    {authMe.data ? methodLabels[authMe.data.method] ?? authMe.data.method : ""}
                  </span>
                )}
              </div>
              <button
                className="icon-button"
                type="button"
                aria-label="退出登录"
                title="退出登录"
                onClick={() => signOut.mutate()}
                disabled={signOut.isPending}
              >
                <LogOut size={17} />
              </button>
            </div>
          </div>
        </aside>

        {sidebarOpen ? (
          <button
            className="sidebar-backdrop"
            type="button"
            aria-label="关闭导航"
            onClick={() => setSidebarOpen(false)}
          />
        ) : null}

        <div className="app-main">
          <header className="app-topbar">
            <div className="topbar-left">
              <button
                className="icon-button mobile-menu"
                type="button"
                aria-label="打开导航"
                onClick={() => setSidebarOpen(true)}
              >
                <Menu size={20} />
              </button>
              <span className="topbar-title">{pageTitle}</span>
              {currentSpace ? (
                <span className="topbar-space">{currentSpace.name}</span>
              ) : null}
            </div>
            <div className="topbar-actions">
              {isFilesPage && currentSpace ? (
                <button
                  className="button primary"
                  type="button"
                  data-upload-toggle
                  aria-expanded={uploadOpen}
                  onClick={toggleUpload}
                  disabled={!canEdit}
                  title={canEdit ? "上传文件" : "当前空间为只读"}
                >
                  <Upload size={16} />
                  上传
                </button>
              ) : null}
              <button
                className="icon-button"
                type="button"
                aria-label="切换主题模式"
                title={`主题模式：${mode}`}
                onClick={cycleMode}
              >
                {modeIcon}
              </button>
            </div>
          </header>

          <main className="app-content">
            <Outlet />
          </main>
        </div>

        <UploadManager {...uploadProps} />
      </div>
    </AppShellActionsContext.Provider>
  );
}
