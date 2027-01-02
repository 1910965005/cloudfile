import { type QueryClient, useQuery } from "@tanstack/react-query";
import {
  Link,
  Navigate,
  Outlet,
  createRootRouteWithContext,
  createRoute,
  createRouter,
  redirect,
  useParams,
} from "@tanstack/react-router";
import { RefreshCw } from "lucide-react";

import { fetchAuthMe } from "../api/auth";
import { fetchSpaces } from "../api/workspace";
import { AccountSettingsPage } from "../pages/AccountSettingsPage";
import { ActivityPage } from "../pages/ActivityPage";
import { DeviceAuthorizationPage } from "../pages/DeviceAuthorizationPage";
import { AdminAuditPage } from "../pages/AdminAuditPage";
import { AdminEmergencyPage } from "../pages/AdminEmergencyPage";
import { AdminPage } from "../pages/AdminPage";
import { AdminQuotaPage } from "../pages/AdminQuotaPage";
import { AdminSecurityPage } from "../pages/AdminSecurityPage";
import { AdminWebhooksPage } from "../pages/AdminWebhooksPage";
import { FavoritesPage } from "../pages/FavoritesPage";
import { FilesPage } from "../pages/FilesPage";
import { LoginPage } from "../pages/LoginPage";
import { MfaPage } from "../pages/MfaPage";
import { PublicFileRequestPage } from "../pages/PublicFileRequestPage";
import { PublicSharePage } from "../pages/PublicSharePage";
import { SearchPage } from "../pages/SearchPage";
import { SecurityPage } from "../pages/SecurityPage";
import { SessionsSettingsPage } from "../pages/SessionsSettingsPage";
import { SettingsPage } from "../pages/SettingsPage";
import { TokensSettingsPage } from "../pages/TokensSettingsPage";
import { UploadSettingsPage } from "../pages/UploadSettingsPage";
import { SharesPage } from "../pages/SharesPage";
import { TrashFolderPage } from "../pages/TrashFolderPage";
import { TrashPage } from "../pages/TrashPage";
import { UserProfilePage } from "../pages/UserProfilePage";
import { WebdavSettingsPage } from "../pages/WebdavSettingsPage";
import { AppShell } from "./AppShell";

function HomeRedirect() {
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe, retry: false });
  if (authMe.isPending) {
    return (
      <div className="route-loading">
        <span className="spinner" aria-hidden="true" />
        正在加载…
      </div>
    );
  }
  return <Navigate to={authMe.data ? "/files" : "/login"} replace />;
}

function FilesIndexPage() {
  const spacesQuery = useQuery({ queryKey: ["spaces"], queryFn: fetchSpaces });
  if (spacesQuery.isPending) {
    return (
      <div className="route-loading">
        <span className="spinner" aria-hidden="true" />
        正在加载空间…
      </div>
    );
  }
  if (spacesQuery.isError) {
    return (
      <div className="empty-state">
        <h2>无法加载空间</h2>
        <p className="form-error">{spacesQuery.error.message}</p>
        <button className="button primary" type="button" onClick={() => spacesQuery.refetch()}>
          <RefreshCw size={16} />
          重试
        </button>
      </div>
    );
  }
  const firstSpace = spacesQuery.data?.[0];
  if (!firstSpace) {
    return (
      <div className="empty-state">
        <h2>暂无可用空间</h2>
        <p>当前账户还没有个人或团队空间。</p>
      </div>
    );
  }
  return <Navigate to="/files/space/$spaceId" params={{ spaceId: firstSpace.id }} replace />;
}

function NotFoundPage() {
  return (
    <div className="route-error">
      <p className="eyebrow">404</p>
      <h1>页面不存在</h1>
      <Link className="button primary" to="/files">
        返回文件
      </Link>
    </div>
  );
}

function RootErrorPage() {
  return (
    <div className="route-error">
      <p className="eyebrow">Connection error</p>
      <h1>无法加载页面</h1>
      <p>请确认 API 服务已启动，然后刷新页面重试。</p>
      <button className="button primary" type="button" onClick={() => window.location.reload()}>
        刷新
      </button>
    </div>
  );
}

const rootRoute = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  component: () => <Outlet />,
  notFoundComponent: NotFoundPage,
  errorComponent: RootErrorPage,
});

const homeRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/",
  component: HomeRedirect,
});

const loginRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "login",
  validateSearch: (search: Record<string, unknown>): { next?: string } => ({
    next: typeof search.next === "string" ? search.next : undefined,
  }),
  component: LoginPage,
});

function PublicShareRoutePage() {
  const { token } = useParams({ from: "/s/$token" });
  return <PublicSharePage token={token} />;
}

const mfaRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "mfa",
  component: MfaPage,
});

const deviceRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "device",
  validateSearch: (search: Record<string, unknown>): { user_code?: string } => ({
    user_code: typeof search.user_code === "string" ? search.user_code : undefined,
  }),
  component: DeviceAuthorizationPage,
});

const publicShareRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "s/$token",
  component: PublicShareRoutePage,
});

function PublicFileRequestRoutePage() {
  const { token } = useParams({ from: "/r/$token" });
  return <PublicFileRequestPage token={token} />;
}

const publicFileRequestRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "r/$token",
  component: PublicFileRequestRoutePage,
});

const appLayoutRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "app",
  beforeLoad: async ({ context, location }) => {
    const me = await context.queryClient.ensureQueryData({
      queryKey: ["auth-me"],
      queryFn: fetchAuthMe,
    });
    if (!me) {
      const next = `${location.pathname}${location.searchStr}`;
      throw redirect({
        to: "/login",
        search: next && next !== "/" ? { next } : {},
      });
    }
  },
  component: AppShell,
});

const filesIndexRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "files",
  component: FilesIndexPage,
});

const spaceRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "files/space/$spaceId",
  component: FilesPage,
});

const folderRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "files/space/$spaceId/folder/$folderId",
  component: FilesPage,
});

const settingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings",
  component: SettingsPage,
});

const securitySettingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings/security",
  component: SecurityPage,
});

const webdavSettingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings/webdav",
  component: WebdavSettingsPage,
});

const accountSettingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings/account",
  component: AccountSettingsPage,
});

const sessionsSettingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings/sessions",
  component: SessionsSettingsPage,
});

const tokensSettingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings/tokens",
  component: TokensSettingsPage,
});

const uploadsSettingsRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "settings/uploads",
  component: UploadSettingsPage,
});

const searchRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "search",
  component: SearchPage,
});

const favoritesRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "favorites",
  component: FavoritesPage,
});

const activityRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "activity",
  component: ActivityPage,
});

const sharesRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "shares",
  validateSearch: (
    search: Record<string, unknown>,
  ): { tab?: "received" | "outgoing" | "public" | "requests" } => ({
    tab:
      search.tab === "outgoing" ||
      search.tab === "public" ||
      search.tab === "received" ||
      search.tab === "requests"
        ? search.tab
        : undefined,
  }),
  component: SharesPage,
});

const trashRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "trash",
  component: TrashPage,
});

const trashFolderRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "trash/folder/$nodeId",
  component: TrashFolderPage,
});

const userProfileRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "users/$userId",
  component: UserProfilePage,
});

const adminRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin",
  component: () => <Navigate to="/admin/overview" replace />,
});

const adminOverviewRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin/overview",
  component: AdminPage,
});

const adminQuotaRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin/quota",
  component: AdminQuotaPage,
});

const adminSecurityRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin/security",
  component: AdminSecurityPage,
});

const adminEmergencyRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin/emergency",
  component: AdminEmergencyPage,
});

const adminWebhooksRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin/webhooks",
  component: AdminWebhooksPage,
});

const adminAuditRoute = createRoute({
  getParentRoute: () => appLayoutRoute,
  path: "admin/audit",
  component: AdminAuditPage,
});

const routeTree = rootRoute.addChildren([
  homeRoute,
  loginRoute,
  mfaRoute,
  deviceRoute,
  publicShareRoute,
  publicFileRequestRoute,
  appLayoutRoute.addChildren([
    filesIndexRoute,
    spaceRoute,
    folderRoute,
    settingsRoute,
    securitySettingsRoute,
    webdavSettingsRoute,
    accountSettingsRoute,
    sessionsSettingsRoute,
    tokensSettingsRoute,
    uploadsSettingsRoute,
    searchRoute,
    favoritesRoute,
    activityRoute,
    sharesRoute,
    trashRoute,
    trashFolderRoute,
    userProfileRoute,
    adminRoute,
    adminOverviewRoute,
    adminQuotaRoute,
    adminSecurityRoute,
    adminEmergencyRoute,
    adminWebhooksRoute,
    adminAuditRoute,
  ]),
]);

export function createAppRouter(queryClient: QueryClient) {
  return createRouter({
    routeTree,
    context: { queryClient },
    defaultPreload: false,
  });
}

export type AppRouter = ReturnType<typeof createAppRouter>;

declare module "@tanstack/react-router" {
  interface Register {
    router: AppRouter;
  }
}
