import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import App from "./App";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

const readySystem = {
  name: "cloudfile",
  version: "0.1.0",
  apiVersion: "v1",
  instanceId: "019b0000-0000-7000-8000-000000000001",
};

const readyHealth = { status: "ready", database: "ok", storage: "ok" };

const disabledWebdavCapabilities = {
  webdav: {
    enabled: false,
    mountPath: "/dav",
    endpoints: { me: "/dav/me", spaces: "/dav/spaces/{spaceId}" },
    maxUploadBytes: 5368709120,
    tokenScopes: ["spaces:read", "spaces:write"],
  },
};

const defaultAuthConfig: {
  localAdminEnabled: boolean;
  oidcProviders: Array<{ slug: string; issuer: string }>;
  emergencyModeActive: boolean;
} = {
  localAdminEnabled: true,
  oidcProviders: [],
  emergencyModeActive: false,
};

const anonymousMe = {
  error: { code: "unauthenticated", message: "authentication is required" },
};

const adminUser = {
  id: "019b0000-0000-7000-8000-000000000010",
  tenantId: "019b0000-0000-7000-8000-000000000020",
  displayName: "Root Admin",
  email: "admin@cloudfile.local",
  status: "active",
  isPlatformAdmin: true,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
};

const regularUser = { ...adminUser, displayName: "Dex User", isPlatformAdmin: false };

const now = "2026-12-24T10:00:00Z";

function makeSpace(role = "editor"): {
  id: string;
  tenantId: string;
  name: string;
  description: string;
  kind: string;
  role: string;
  ownerUserId: string;
  teamId: string | null;
  createdAt: string;
  updatedAt: string;
} {
  return {
    id: "019b0000-0000-7000-8000-000000000101",
    tenantId: adminUser.tenantId,
    name: "个人空间",
    description: "",
    kind: "personal",
    role,
    ownerUserId: adminUser.id,
    teamId: null,
    createdAt: now,
    updatedAt: now,
  };
}

const rootEntries = [
  {
    id: "019b0000-0000-7000-8000-000000000201",
    spaceId: "019b0000-0000-7000-8000-000000000101",
    parentId: null,
    kind: "folder",
    name: "项目资料",
    sizeBytes: null,
    contentType: null,
    createdBy: adminUser.id,
    createdAt: now,
    updatedAt: now,
  },
  {
    id: "019b0000-0000-7000-8000-000000000202",
    spaceId: "019b0000-0000-7000-8000-000000000101",
    parentId: null,
    kind: "file",
    name: "说明.txt",
    sizeBytes: 2048,
    contentType: "text/plain",
    createdBy: adminUser.id,
    createdAt: now,
    updatedAt: now,
  },
];

type TestEntry = Omit<(typeof rootEntries)[number], "parentId"> & {
  parentId: string | null;
};

interface ApiOptions {
  user?: typeof adminUser | null;
  role?: string;
  authConfig?: typeof defaultAuthConfig;
  readiness?: { status: string; database: string; storage: string };
  readinessStatus?: number;
  mfaRequired?: boolean;
  totpBound?: boolean;
  entries?: TestEntry[];
  adminSpaces?: Array<{
    spaceId: string;
    tenantId: string;
    name: string;
    kind: string;
    ownerUserId: string | null;
    quotaBytes: number;
    usedBytes: number;
    reservedBytes: number;
    updatedAt: string;
  }>;
  emergencyActive?: boolean;
  shareLinks?: Array<{
    id: string;
    kind: string;
    nodeId: string;
    tokenPrefix: string;
    permission: string;
    expiresAt: string | null;
    revokedAt: string | null;
    createdAt: string;
    lastAccessedAt: string | null;
    passwordProtected?: boolean;
    maxDownloads?: number | null;
    downloadCount?: number;
    maxViews?: number | null;
    viewCount?: number;
    pinnedVersionId?: string | null;
  }>;
  publicShare?: {
    kind: string;
    nodeId: string;
    name: string;
    sizeBytes: number | null;
    contentType: string | null;
    updatedAt: string;
    passwordProtected?: boolean;
  };
  publicEntries?: Array<{
    id: string;
    kind: string;
    name: string;
    sizeBytes: number | null;
    contentType: string | null;
    updatedAt: string;
  }>;
  receivedShares?: Array<{
    kind: string;
    nodeId: string;
    name: string;
    spaceId: string;
    spaceName: string;
    parentId: string | null;
    sizeBytes: number | null;
    contentType: string | null;
    permission: string;
    granteeType: string;
    granteeId: string;
    updatedAt: string;
  }>;
  outgoingShares?: Array<{
    grantId: string;
    kind: string;
    nodeId: string;
    name: string;
    spaceId: string;
    spaceName: string;
    parentId: string | null;
    granteeType: string;
    granteeId: string;
    granteeName: string | null;
    permission: string;
    createdAt: string;
    updatedAt: string;
  }>;
  publicLinks?: Array<{
    id: string;
    kind: string;
    nodeId: string;
    name: string;
    spaceId: string | null;
    spaceName: string | null;
    tokenPrefix: string;
    token?: string | null;
    permission: string;
    expiresAt: string | null;
    revokedAt: string | null;
    createdAt: string;
    lastAccessedAt: string | null;
    passwordProtected?: boolean;
    maxDownloads?: number | null;
    downloadCount?: number;
    maxViews?: number | null;
    viewCount?: number;
    pinnedVersionId?: string | null;
    pinnedVersionNo?: number | null;
  }>;
  trash?: Array<{
    kind: "file" | "folder";
    nodeId: string;
    name: string;
    spaceId: string;
    spaceName: string;
    parentId: string | null;
    sizeBytes: number | null;
    contentType: string | null;
    deletedAt: string;
    purgeAfter: string;
  }>;
  versions?: Record<
    string,
    Array<{
      id: string;
      fileId: string;
      versionNo: number;
      blobId: string | null;
      sizeBytes: number;
      contentType: string | null;
      checksumAlgorithm: string | null;
      checksumValue: string | null;
      createdBy: string | null;
      createdByName: string | null;
      createdAt: string;
      source: string;
      restoredFromVersionId: string | null;
      isPinned: boolean;
      label: string | null;
      isCurrent: boolean;
    }>
  >;
  webdavEnabled?: boolean;
  spaces?: Array<ReturnType<typeof makeSpace>>;
  nodeGrants?: Record<
    string,
    Array<{
      id: string;
      kind: string;
      nodeId: string;
      granteeType: string;
      granteeId: string;
      granteeName: string | null;
      permission: string;
      createdAt: string;
      updatedAt: string;
    }>
  >;
  directoryUsers?: Array<{ id: string; displayName: string; email: string }>;
  directoryTeams?: Array<{ id: string; name: string; role: string }>;
  spaceMembers?: Record<
    string,
    Array<{
      userId: string;
      displayName: string;
      email: string;
      role: string;
      createdAt: string;
    }>
  >;
  operations?: (request: Request) => Response | undefined | Promise<Response | undefined>;
}

function mockApi(options: ApiOptions = {}) {
  const state = {
    loggedIn: options.user !== null,
    user: options.user ?? adminUser,
    totpBound: Boolean(options.totpBound),
    recoveryCodes: [] as string[],
    entries: (options.entries ?? rootEntries).map((entry) => ({ ...entry })),
    tokens: [] as Array<{
      id: string;
      name: string;
      tokenPrefix: string;
      scopes: string[];
      expiresAt: string | null;
      revokedAt: string | null;
      lastUsedAt: string | null;
      createdAt: string;
    }>,
    adminSpaces: (options.adminSpaces ?? []).map((space) => ({ ...space })),
    emergencyActive: Boolean(options.emergencyActive),
    emergencyReason: "test emergency",
    trash: (options.trash ?? []).map((entry) => ({ ...entry })),
    shareLinks: (options.shareLinks ?? []).map((link) => ({ ...link })),
    receivedShares: (options.receivedShares ?? []).map((item) => ({ ...item })),
    outgoingShares: (options.outgoingShares ?? []).map((item) => ({ ...item })),
    publicLinks: (options.publicLinks ?? []).map((item) => ({ ...item })),
    versions: Object.fromEntries(
      Object.entries(options.versions ?? {}).map(([fileId, list]) => [
        fileId,
        list.map((version) => ({ ...version })),
      ]),
    ) as NonNullable<ApiOptions["versions"]>,
    copyJobs: {} as Record<string, Record<string, unknown>>,
    copyJobSeq: 0,
    trashBatches: {} as Record<string, Record<string, unknown>>,
    fileRequests: [] as Array<Record<string, unknown>>,
    lastShareCreate: null as Record<string, unknown> | null,
    nodeGrants: Object.fromEntries(
      Object.entries(options.nodeGrants ?? {}).map(([nodeId, list]) => [
        nodeId,
        list.map((item) => ({ ...item })),
      ]),
    ) as NonNullable<ApiOptions["nodeGrants"]>,
    spaceMembers: Object.fromEntries(
      Object.entries(options.spaceMembers ?? {}).map(([spaceId, list]) => [
        spaceId,
        list.map((item) => ({ ...item })),
      ]),
    ) as NonNullable<ApiOptions["spaceMembers"]>,
  };
  const readiness = options.readiness ?? readyHealth;
  let deviceStatus: "pending" | "approved" | "denied" = "pending";

  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const request =
        input instanceof Request
          ? input
          : new Request(input instanceof URL ? input.href : input, init);
      const custom = await options.operations?.(request);
      if (custom) {
        return custom;
      }
      const url = new URL(request.url);
      const path = url.pathname;

      if (path === "/api/v1/system/info") return jsonResponse(readySystem);
      if (path === "/api/v1/system/capabilities") {
        return jsonResponse({
          webdav: {
            ...disabledWebdavCapabilities.webdav,
            enabled: Boolean(options.webdavEnabled),
          },
          rateLimitBackend: "memory",
          multiInstance: false,
          redisConfigured: false,
          totpEnabled: true,
          totpConfigured: true,
        });
      }
      if (path === "/readyz") return jsonResponse(readiness, options.readinessStatus ?? 200);
      if (path === "/api/v1/auth/config") {
        return jsonResponse(options.authConfig ?? defaultAuthConfig);
      }
      if (path === "/api/v1/auth/me") {
        if (!state.loggedIn) return jsonResponse(anonymousMe, 401);
        return jsonResponse({
          user: state.user,
          method: "local_admin",
          sessionId: "019b0000-0000-7000-8000-000000000030",
          emergencyModeId: null,
        });
      }
      if (path === "/api/v1/auth/local/login" && request.method === "POST") {
        if (options.mfaRequired || state.totpBound) {
          state.loggedIn = false;
          return jsonResponse({ mfaRequired: true, expiresAt: now });
        }
        state.loggedIn = true;
        return jsonResponse({
          user: state.user,
          method: "local_admin",
          sessionId: "019b0000-0000-7000-8000-000000000030",
          emergencyModeId: null,
        });
      }
      if (path === "/api/v1/auth/mfa/verify" && request.method === "POST") {
        const body = (await request.json()) as { code?: string };
        const code = body.code ?? "";
        if (code === "123456" || state.recoveryCodes.includes(code)) {
          state.loggedIn = true;
          return jsonResponse({
            user: state.user,
            method: "local_admin",
            sessionId: "019b0000-0000-7000-8000-000000000030",
            emergencyModeId: null,
          });
        }
        return jsonResponse(
          { error: { code: "invalid_mfa_code", message: "invalid TOTP or recovery code" } },
          401,
        );
      }
      if (path === "/api/v1/auth/totp" && request.method === "GET" && state.loggedIn) {
        return jsonResponse({
          enabled: state.totpBound,
          enabledAt: state.totpBound ? now : null,
          recoveryCodesRemaining: state.recoveryCodes.length,
        });
      }
      if (path === "/api/v1/auth/totp/setup" && request.method === "POST" && state.loggedIn) {
        return jsonResponse({
          secret: "JBSWY3DPEHPK3PXP",
          otpauthUri: "otpauth://totp/cloudfile:admin?secret=JBSWY3DPEHPK3PXP&issuer=cloudfile",
          expiresAt: now,
        });
      }
      if (path === "/api/v1/auth/totp/enable" && request.method === "POST" && state.loggedIn) {
        const body = (await request.json()) as { code?: string };
        if (body.code !== "123456") {
          return jsonResponse(
            { error: { code: "invalid_mfa_code", message: "invalid TOTP or recovery code" } },
            401,
          );
        }
        state.totpBound = true;
        state.recoveryCodes = [
          "AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-GG",
          "HHHH-IIII-JJJJ-KKKK-LLLL-MMMM-NN",
        ];
        return jsonResponse({ enabled: true, recoveryCodes: state.recoveryCodes });
      }
      if (path === "/api/v1/auth/totp/disable" && request.method === "POST" && state.loggedIn) {
        state.totpBound = false;
        state.recoveryCodes = [];
        return new Response(null, { status: 204 });
      }
      const totpResetPath = path.match(/^\/api\/v1\/admin\/users\/([^/]+)\/totp\/reset$/);
      if (totpResetPath && request.method === "POST" && state.loggedIn) {
        return new Response(null, { status: 204 });
      }
      if (path === "/api/v1/auth/device" && request.method === "GET" && state.loggedIn) {
        const code = url.searchParams.get("user_code") ?? "";
        if (code !== "ABCD-EFGH") {
          return jsonResponse(
            { error: { code: "device_request_not_found", message: "设备授权请求不存在" } },
            404,
          );
        }
        return jsonResponse({
          userCode: "ABCD-EFGH",
          clientName: "cloudfile-cli (test-host)",
          scopes: ["spaces:read", "spaces:write"],
          status: deviceStatus,
          expiresAt: "2027-01-01T00:10:00Z",
          decidedAt: deviceStatus === "pending" ? null : now,
        });
      }
      if (path === "/api/v1/auth/device/approve" && request.method === "POST" && state.loggedIn) {
        deviceStatus = "approved";
        return jsonResponse({ status: "approved" });
      }
      if (path === "/api/v1/auth/device/deny" && request.method === "POST" && state.loggedIn) {
        deviceStatus = "denied";
        return jsonResponse({ status: "denied" });
      }
      if (path === "/api/v1/auth/logout" && request.method === "POST") {
        state.loggedIn = false;
        return new Response(null, { status: 204 });
      }
      if (path === "/api/v1/spaces" && state.loggedIn) {
        return jsonResponse(
          options.spaces ?? [makeSpace(options.role ?? "editor")],
        );
      }
      if (path === "/api/v1/spaces/019b0000-0000-7000-8000-000000000101/entries") {
        return jsonResponse(state.entries.filter((entry) => entry.parentId === null));
      }
      const previewStatus = path.match(
        /^\/api\/v1\/files\/([^/]+)\/preview\/(sm|md)\/status$/,
      );
      if (previewStatus) {
        return jsonResponse({
          fileId: previewStatus[1],
          variant: previewStatus[2],
          status: "ready",
          contentType: "image/webp",
          width: 128,
          height: 96,
          byteLength: 512,
          updatedAt: now,
          error: null,
        });
      }
      const filePath = path.match(/^\/api\/v1\/files\/([^/]+)$/);
      if (filePath && state.loggedIn) {
        const entryId = filePath[1];
        if (request.method === "PATCH") {
          const body = (await request.json()) as { name: string };
          const index = state.entries.findIndex((entry) => entry.id === entryId);
          if (index >= 0) {
            state.entries[index] = { ...state.entries[index], name: body.name };
            return jsonResponse(state.entries[index]);
          }
        }
        if (request.method === "DELETE") {
          const target = state.entries.find((entry) => entry.id === entryId);
          if (target) {
            state.entries = state.entries.filter((entry) => entry.id !== entryId);
            state.trash.push({
              kind: target.kind === "folder" ? "folder" : "file",
              nodeId: target.id,
              name: target.name,
              spaceId: target.spaceId,
              spaceName: "个人空间",
              parentId: target.parentId,
              sizeBytes: target.sizeBytes,
              contentType: target.contentType,
              deletedAt: now,
              purgeAfter: "2027-01-23T10:00:00Z",
            });
          }
          return new Response(null, { status: 204 });
        }
      }
      const fileCopy = path.match(/^\/api\/v1\/files\/([^/]+)\/copy$/);
      if (fileCopy && request.method === "POST" && state.loggedIn) {
        const source = state.entries.find((entry) => entry.id === fileCopy[1]);
        if (!source) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        const body = (await request.json()) as {
          targetParentId?: string | null;
          name?: string;
        };
        const copied = {
          ...source,
          id: `019b0000-0000-7000-8000-0000000009${state.entries.length}`,
          name: body.name ?? source.name,
          parentId: body.targetParentId ?? null,
        };
        state.entries.push(copied);
        return jsonResponse(copied, 201);
      }
      const fileMove = path.match(/^\/api\/v1\/files\/([^/]+)\/move$/);
      if (fileMove && request.method === "POST" && state.loggedIn) {
        const entryId = fileMove[1];
        const body = (await request.json()) as { parentId: string | null };
        const index = state.entries.findIndex((entry) => entry.id === entryId);
        if (index >= 0) {
          state.entries[index] = { ...state.entries[index], parentId: body.parentId };
          return jsonResponse(state.entries[index]);
        }
      }
      const resolveFolder = path.match(
        /^\/api\/v1\/spaces\/([^/]+)\/folders\/resolve$/,
      );
      if (resolveFolder && state.loggedIn && request.method === "GET") {
        const requestedPath = url.searchParams.get("path") ?? "";
        if (requestedPath === "/项目资料") {
          return jsonResponse({
            id: "019b0000-0000-7000-8000-000000000201",
            tenantId: adminUser.tenantId,
            spaceId: resolveFolder[1],
            parentId: null,
            name: "项目资料",
            createdBy: adminUser.id,
            createdAt: now,
            updatedAt: now,
          });
        }
        return jsonResponse(
          { error: { code: "not_found", message: "目录不存在或无权访问" } },
          404,
        );
      }
      const folderPathMatch = path.match(/^\/api\/v1\/folders\/([^/]+)\/path$/);
      if (folderPathMatch && state.loggedIn) {
        if (folderPathMatch[1] === "019b0000-0000-7000-8000-000000000201") {
          return jsonResponse([
            {
              id: "019b0000-0000-7000-8000-000000000201",
              tenantId: adminUser.tenantId,
              spaceId: "019b0000-0000-7000-8000-000000000101",
              parentId: null,
              name: "项目资料",
              createdBy: adminUser.id,
              createdAt: now,
              updatedAt: now,
            },
          ]);
        }
        return jsonResponse({ error: { code: "not_found", message: "folder not found" } }, 404);
      }
      if (path === "/api/v1/folders/019b0000-0000-7000-8000-000000000201") {
        return jsonResponse({
          id: "019b0000-0000-7000-8000-000000000201",
          tenantId: adminUser.tenantId,
          spaceId: "019b0000-0000-7000-8000-000000000101",
          parentId: null,
          name: "项目资料",
          createdBy: adminUser.id,
          createdAt: now,
          updatedAt: now,
        });
      }
      if (path === "/api/v1/folders/019b0000-0000-7000-8000-000000000201/entries") {
        return jsonResponse([
          {
            ...rootEntries[1],
            id: "019b0000-0000-7000-8000-000000000203",
            parentId: "019b0000-0000-7000-8000-000000000201",
            name: "方案.txt",
          },
        ]);
      }
      if (path === "/api/v1/auth/api-tokens" && state.loggedIn) {
        if (request.method === "GET") return jsonResponse(state.tokens);
        if (request.method === "POST") {
          const body = (await request.json()) as {
            name: string;
            scopes: string[];
            expiresAt?: string | null;
          };
          const id = `token-${state.tokens.length + 1}`;
          const record = {
            id,
            name: body.name,
            tokenPrefix: "cf_test",
            scopes: body.scopes,
            expiresAt: body.expiresAt ?? null,
            revokedAt: null,
            lastUsedAt: null,
            createdAt: now,
          };
          state.tokens.push(record);
          return jsonResponse({ token: "cf_test_secret_token_value", record }, 201);
        }
      }
      const tokenRevoke = path.match(/^\/api\/v1\/auth\/api-tokens\/([^/]+)$/);
      if (tokenRevoke && request.method === "DELETE" && state.loggedIn) {
        const token = state.tokens.find((item) => item.id === tokenRevoke[1]);
        if (!token) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        token.revokedAt = now;
        return new Response(null, { status: 204 });
      }
      if (path === "/api/v1/admin/spaces" && state.loggedIn) {
        const query = url.searchParams.get("q")?.toLowerCase() ?? "";
        return jsonResponse(
          state.adminSpaces.filter((space) => !query || space.name.toLowerCase().includes(query)),
        );
      }
      const quotaPath = path.match(/^\/api\/v1\/admin\/spaces\/([^/]+)\/quota$/);
      if (quotaPath && state.loggedIn) {
        const space = state.adminSpaces.find((item) => item.spaceId === quotaPath[1]);
        if (!space) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        if (request.method === "PUT") {
          const body = (await request.json()) as { quotaBytes: number };
          if (!Number.isInteger(body.quotaBytes) || body.quotaBytes < 0) {
            return jsonResponse({ error: { code: "invalid_request", message: "bad quota" } }, 400);
          }
          space.quotaBytes = body.quotaBytes;
        }
        return jsonResponse({
          spaceId: space.spaceId,
          tenantId: space.tenantId,
          quotaBytes: space.quotaBytes,
          usedBytes: space.usedBytes,
          reservedBytes: space.reservedBytes,
          updatedAt: now,
        });
      }
      if (path === "/api/v1/admin/emergency-mode" && state.loggedIn) {
        if (request.method === "GET") {
          return jsonResponse({
            active: state.emergencyActive,
            mode: state.emergencyActive
              ? {
                  id: "em-1",
                  tenantId: adminUser.tenantId,
                  activatedBy: adminUser.id,
                  reason: state.emergencyReason,
                  activatedAt: now,
                  expiresAt: "2026-12-24T12:00:00Z",
                  deactivatedAt: null,
                  deactivatedBy: null,
                }
              : null,
          });
        }
        if (request.method === "POST") {
          const body = (await request.json()) as { reason: string; ttlMinutes: number };
          state.emergencyActive = true;
          state.emergencyReason = body.reason;
          return jsonResponse(
            {
              id: "em-1",
              tenantId: adminUser.tenantId,
              activatedBy: adminUser.id,
              reason: body.reason,
              activatedAt: now,
              expiresAt: "2026-12-24T12:00:00Z",
              deactivatedAt: null,
              deactivatedBy: null,
            },
            201,
          );
        }
        if (request.method === "DELETE") {
          state.emergencyActive = false;
          return jsonResponse({
            id: "em-1",
            tenantId: adminUser.tenantId,
            activatedBy: adminUser.id,
            reason: state.emergencyReason,
            activatedAt: now,
            expiresAt: "2026-12-24T12:00:00Z",
            deactivatedAt: now,
            deactivatedBy: adminUser.id,
          });
        }
      }
      const versionListPath = path.match(/^\/api\/v1\/files\/([^/]+)\/versions$/);
      if (versionListPath && state.loggedIn && request.method === "GET") {
        return jsonResponse(state.versions[versionListPath[1]!] ?? []);
      }
      const restoreVersionPath = path.match(
        /^\/api\/v1\/files\/([^/]+)\/versions\/([^/]+)\/restore$/,
      );
      if (restoreVersionPath && state.loggedIn && request.method === "POST") {
        const fileId = restoreVersionPath[1]!;
        const list = state.versions[fileId] ?? [];
        const source = list.find((version) => version.id === restoreVersionPath[2]);
        if (!source) {
          return jsonResponse({ error: { code: "not_found", message: "version not found" } }, 404);
        }
        for (const version of list) version.isCurrent = false;
        const nextNo = Math.max(0, ...list.map((version) => version.versionNo)) + 1;
        list.unshift({
          ...source,
          id: `version-${fileId}-${nextNo}`,
          versionNo: nextNo,
          createdAt: now,
          source: "restore",
          restoredFromVersionId: source.id,
          isCurrent: true,
        });
        const entry = state.entries.find((item) => item.id === fileId);
        return jsonResponse({
          ...(entry ?? rootEntries[1]),
          sizeBytes: source.sizeBytes,
        });
      }
      const deleteVersionPath = path.match(
        /^\/api\/v1\/files\/([^/]+)\/versions\/([^/]+)$/,
      );
      if (deleteVersionPath && state.loggedIn && request.method === "DELETE") {
        const fileId = deleteVersionPath[1]!;
        const list = state.versions[fileId] ?? [];
        const target = list.find((version) => version.id === deleteVersionPath[2]);
        if (!target) {
          return jsonResponse({ error: { code: "not_found", message: "version not found" } }, 404);
        }
        if (target.isCurrent) {
          return jsonResponse(
            { error: { code: "conflict", message: "the current version cannot be deleted" } },
            409,
          );
        }
        state.versions[fileId] = list.filter((version) => version.id !== target.id);
        return new Response(null, { status: 204 });
      }
      if (path === "/api/v1/shares/received" && state.loggedIn && request.method === "GET") {
        return jsonResponse(state.receivedShares);
      }
      if (path === "/api/v1/shares/outgoing" && state.loggedIn && request.method === "GET") {
        return jsonResponse(state.outgoingShares);
      }
      if (path === "/api/v1/shares/public-links" && state.loggedIn && request.method === "GET") {
        return jsonResponse(state.publicLinks);
      }
      if (path === "/api/v1/auth/me/storage" && state.loggedIn && request.method === "GET") {
        return jsonResponse({
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          quotaBytes: 104857600,
          usedBytes: 1024,
          reservedBytes: 0,
          remainingBytes: 104856576,
          fileCount: 2,
          folderCount: 1,
          updatedAt: now,
        });
      }
      const grantAction = path.match(
        /^\/api\/v1\/nodes\/([^/]+)\/grants\/(user|team)\/([^/]+)$/,
      );
      if (grantAction && state.loggedIn && request.method === "DELETE") {
        const nodeId = grantAction[1]!;
        const granteeType = grantAction[2]!;
        const granteeId = grantAction[3]!;
        state.outgoingShares = state.outgoingShares.filter(
          (item) =>
            !(
              item.nodeId === nodeId &&
              item.granteeType === granteeType &&
              item.granteeId === granteeId
            ),
        );
        const grants = state.nodeGrants[nodeId] ?? [];
        state.nodeGrants[nodeId] = grants.filter(
          (item) => !(item.granteeType === granteeType && item.granteeId === granteeId),
        );
        return new Response(null, { status: 204 });
      }
      if (grantAction && state.loggedIn && request.method === "PUT") {
        const nodeId = grantAction[1]!;
        const granteeType = grantAction[2]!;
        const granteeId = grantAction[3]!;
        const body = (await request.json()) as { permission: string };
        const grants = state.nodeGrants[nodeId] ?? [];
        const existing = grants.find(
          (item) => item.granteeType === granteeType && item.granteeId === granteeId,
        );
        if (existing) {
          existing.permission = body.permission;
          existing.updatedAt = now;
        } else {
          grants.push({
            id: `grant-${grants.length + 1}`,
            kind: state.entries.find((entry) => entry.id === nodeId)?.kind ?? "folder",
            nodeId,
            granteeType,
            granteeId,
            granteeName: "测试用户",
            permission: body.permission,
            createdAt: now,
            updatedAt: now,
          });
        }
        state.nodeGrants[nodeId] = grants;
        return new Response(null, { status: 204 });
      }
      const nodeGrantsPath = path.match(/^\/api\/v1\/nodes\/([^/]+)\/grants$/);
      if (nodeGrantsPath && state.loggedIn && request.method === "GET") {
        return jsonResponse(state.nodeGrants[nodeGrantsPath[1]!] ?? []);
      }
      if (path === "/api/v1/directory/users" && state.loggedIn && request.method === "GET") {
        const q = url.searchParams.get("q")?.toLowerCase() ?? "";
        const users =
          options.directoryUsers ??
          [
            { id: adminUser.id, displayName: adminUser.displayName, email: adminUser.email },
            { id: "user-bob", displayName: "Bob", email: "bob@example.test" },
          ];
        return jsonResponse(
          users.filter(
            (user) =>
              user.displayName.toLowerCase().includes(q) ||
              user.email.toLowerCase().includes(q),
          ),
        );
      }
      if (path === "/api/v1/directory/teams" && state.loggedIn && request.method === "GET") {
        const q = url.searchParams.get("q")?.toLowerCase() ?? "";
        return jsonResponse(
          (options.directoryTeams ?? []).filter((team) =>
            team.name.toLowerCase().includes(q),
          ),
        );
      }
      const spaceMembersPath = path.match(/^\/api\/v1\/spaces\/([^/]+)\/members$/);
      if (spaceMembersPath && state.loggedIn) {
        const spaceId = spaceMembersPath[1]!;
        if (request.method === "GET") {
          return jsonResponse(
            state.spaceMembers[spaceId] ?? [
              {
                userId: adminUser.id,
                displayName: adminUser.displayName,
                email: adminUser.email,
                role: "owner",
                createdAt: now,
              },
            ],
          );
        }
      }
      const spaceMemberItem = path.match(
        /^\/api\/v1\/spaces\/([^/]+)\/members\/([^/]+)$/,
      );
      if (spaceMemberItem && state.loggedIn) {
        const spaceId = spaceMemberItem[1]!;
        const userId = spaceMemberItem[2]!;
        if (request.method === "PUT") {
          const body = (await request.json()) as { role: string };
          const list = state.spaceMembers[spaceId] ?? [];
          const existing = list.find((member) => member.userId === userId);
          if (existing) existing.role = body.role;
          else {
            list.push({
              userId,
              displayName: "Bob",
              email: "bob@example.test",
              role: body.role,
              createdAt: now,
            });
          }
          state.spaceMembers[spaceId] = list;
          return new Response(null, { status: 204 });
        }
        if (request.method === "DELETE") {
          state.spaceMembers[spaceId] = (state.spaceMembers[spaceId] ?? []).filter(
            (member) => member.userId !== userId,
          );
          return new Response(null, { status: 204 });
        }
      }
      const fileRequestCreate = path.match(/^\/api\/v1\/spaces\/([^/]+)\/file-requests$/);
      if (fileRequestCreate && state.loggedIn) {
        if (request.method === "GET") {
          return jsonResponse(
            state.fileRequests.filter(
              (item) => item.spaceId === fileRequestCreate[1],
            ),
          );
        }
        if (request.method === "POST") {
          const body = (await request.json()) as {
            folderId: string;
            title: string;
            description?: string;
            expiresAt?: string | null;
            maxFiles?: number;
            maxTotalBytes?: number;
            maxFileBytes?: number;
          };
          const created = {
            id: `fr-${state.fileRequests.length + 1}`,
            spaceId: fileRequestCreate[1]!,
            folderId: body.folderId,
            tokenPrefix: "fr_test",
            title: body.title,
            description: body.description ?? "",
            expiresAt: body.expiresAt ?? null,
            revokedAt: null,
            maxFiles: body.maxFiles ?? 100,
            maxTotalBytes: body.maxTotalBytes ?? 1024,
            maxFileBytes: body.maxFileBytes ?? 100,
            allowedContentTypes: null,
            uploadedFiles: 0,
            uploadedBytes: 0,
            createdBy: adminUser.id,
            createdAt: now,
            updatedAt: now,
            lastUsedAt: null,
          };
          state.fileRequests.push(created);
          return jsonResponse(
            { request: created, token: "fr_test_secret", path: "/r/fr_test_secret" },
            201,
          );
        }
      }
      const fileRequestRevoke = path.match(/^\/api\/v1\/file-requests\/([^/]+)$/);
      if (fileRequestRevoke && state.loggedIn && request.method === "DELETE") {
        const target = state.fileRequests.find((item) => item.id === fileRequestRevoke[1]);
        if (!target) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        target.revokedAt = now;
        return jsonResponse(target);
      }
      const folderCopy = path.match(/^\/api\/v1\/folders\/([^/]+)\/copy$/);
      if (folderCopy && state.loggedIn && request.method === "POST") {
        const body = (await request.json()) as {
          targetParentId?: string | null;
          name?: string | null;
          conflictPolicy?: string | null;
        };
        const source = state.entries.find((entry) => entry.id === folderCopy[1]);
        const id = `copy-job-${++state.copyJobSeq}`;
        const job = {
          id,
          sourceSpaceId: "019b0000-0000-7000-8000-000000000101",
          targetSpaceId: "019b0000-0000-7000-8000-000000000101",
          sourceFolderId: folderCopy[1]!,
          targetParentId: body.targetParentId ?? null,
          targetName: body.name ?? source?.name ?? "复制文件夹",
          conflictPolicy: body.conflictPolicy ?? "fail",
          targetNodeId: null as string | null,
          status: "running",
          totalFiles: 2,
          totalBytes: 128,
          copiedFiles: 0,
          copiedBytes: 0,
          quotaReservedBytes: 128,
          error: null as string | null,
          createdAt: now,
          updatedAt: now,
          startedAt: now,
          finishedAt: null as string | null,
        };
        state.copyJobs[id] = job;
        return jsonResponse(job, 202);
      }
      const copyJobGet = path.match(/^\/api\/v1\/copy-jobs\/([^/]+)$/);
      if (copyJobGet && state.loggedIn && request.method === "GET") {
        const job = state.copyJobs[copyJobGet[1]!];
        if (!job) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        if (job.status === "running") {
          job.status = "succeeded";
          job.copiedFiles = job.totalFiles;
          job.copiedBytes = job.totalBytes;
          job.quotaReservedBytes = 0;
          job.finishedAt = now;
          const targetId = `019b0000-0000-7000-8000-0000000009${state.copyJobSeq}`;
          job.targetNodeId = targetId;
          state.entries.push({
            ...rootEntries[0],
            id: targetId,
            name: String(job.targetName),
            parentId: (job.targetParentId as string | null) ?? null,
          });
        }
        return jsonResponse(job);
      }
      const copyJobCancel = path.match(/^\/api\/v1\/copy-jobs\/([^/]+)\/cancel$/);
      if (copyJobCancel && state.loggedIn && request.method === "POST") {
        const job = state.copyJobs[copyJobCancel[1]!];
        if (!job) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        job.status = "cancelled";
        job.finishedAt = now;
        job.quotaReservedBytes = 0;
        return jsonResponse(job);
      }
      if (path === "/api/v1/trash" && state.loggedIn && request.method === "DELETE") {
        const total = state.trash.length;
        const released = state.trash.reduce((sum, entry) => sum + (entry.sizeBytes ?? 0), 0);
        state.trash = [];
        const batch = {
          id: `batch-clear-${Object.keys(state.trashBatches).length + 1}`,
          kind: "clear",
          status: "succeeded",
          total,
          processed: total,
          succeeded: total,
          failed: 0,
          releasedBytes: released,
          error: null,
          createdAt: now,
          updatedAt: now,
          startedAt: total > 0 ? now : null,
          finishedAt: now,
          items: [],
        };
        state.trashBatches[batch.id] = batch;
        return jsonResponse(batch, 202);
      }
      if (
        (path === "/api/v1/trash/purge" || path === "/api/v1/trash/restore") &&
        state.loggedIn &&
        request.method === "POST"
      ) {
        const kind = path.endsWith("/purge") ? "purge" : "restore";
        const body = (await request.json()) as {
          entries: Array<{ kind: string; nodeId: string }>;
        };
        const items = body.entries.map((entry, position) => {
          const index = state.trash.findIndex(
            (item) => item.kind === entry.kind && item.nodeId === entry.nodeId,
          );
          let released = 0;
          if (index >= 0) {
            released = kind === "purge" ? (state.trash[index]!.sizeBytes ?? 0) : 0;
            const [removed] = state.trash.splice(index, 1);
            if (kind === "restore" && removed?.kind === "file") {
              state.entries.push({
                ...rootEntries[1],
                id: removed.nodeId,
                parentId: removed.parentId,
                name: removed.name,
                sizeBytes: removed.sizeBytes,
                contentType: removed.contentType,
              });
            }
          }
          return {
            position,
            kind: entry.kind,
            nodeId: entry.nodeId,
            status: index >= 0 ? "succeeded" : "failed",
            error: index >= 0 ? null : "not found",
            releasedBytes: released,
            updatedAt: now,
          };
        });
        const succeeded = items.filter((item) => item.status === "succeeded").length;
        const batch = {
          id: `batch-${kind}-${Object.keys(state.trashBatches).length + 1}`,
          kind,
          status: succeeded === items.length ? "succeeded" : "partial",
          total: items.length,
          processed: items.length,
          succeeded,
          failed: items.length - succeeded,
          releasedBytes: items.reduce((sum, item) => sum + item.releasedBytes, 0),
          error: null,
          createdAt: now,
          updatedAt: now,
          startedAt: now,
          finishedAt: now,
          items,
        };
        state.trashBatches[batch.id] = batch;
        return jsonResponse(batch, 202);
      }
      const trashBatchGet = path.match(/^\/api\/v1\/trash\/batches\/([^/]+)$/);
      if (trashBatchGet && state.loggedIn && request.method === "GET") {
        const batch = state.trashBatches[trashBatchGet[1]!];
        if (!batch) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        return jsonResponse(batch);
      }
      if (path === "/api/v1/trash" && state.loggedIn && request.method === "GET") {
        return jsonResponse(state.trash);
      }
      const restoreTrash = path.match(/^\/api\/v1\/trash\/([^/]+)\/restore$/);
      if (restoreTrash && state.loggedIn && request.method === "POST") {
        const index = state.trash.findIndex((entry) => entry.nodeId === restoreTrash[1]);
        if (index < 0) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        const entry = state.trash[index]!;
        state.trash.splice(index, 1);
        if (entry.kind === "file") {
          state.entries.push({
            ...rootEntries[1],
            id: entry.nodeId,
            parentId: entry.parentId,
            name: entry.name,
            sizeBytes: entry.sizeBytes,
            contentType: entry.contentType,
          });
        }
        return new Response(null, { status: 204 });
      }
      const purgeTrash = path.match(/^\/api\/v1\/trash\/([^/]+)$/);
      if (purgeTrash && state.loggedIn && request.method === "DELETE") {
        const index = state.trash.findIndex((entry) => entry.nodeId === purgeTrash[1]);
        if (index < 0) return jsonResponse({ error: { code: "not_found", message: "not found" } }, 404);
        state.trash.splice(index, 1);
        return new Response(null, { status: 204 });
      }
      const shareLinksPath = path.match(/^\/api\/v1\/nodes\/([^/]+)\/share-links$/);
      if (shareLinksPath && state.loggedIn) {
        if (request.method === "GET") return jsonResponse(state.shareLinks);
        if (request.method === "POST") {
          const body = (await request.json()) as {
            expiresAt?: string | null;
            password?: string | null;
            maxDownloads?: number | null;
            maxViews?: number | null;
            pinnedVersionId?: string | null;
          };
          state.lastShareCreate = body;
          const nodeId = shareLinksPath[1]!;
          const link = {
            id: `share-${state.shareLinks.length + 1}`,
            kind: state.entries.find((entry) => entry.id === nodeId)?.kind ?? "file",
            nodeId,
            tokenPrefix: "cfsh_test",
            permission: "read",
            expiresAt: body.expiresAt ?? null,
            revokedAt: null,
            createdAt: now,
            lastAccessedAt: null,
            passwordProtected: Boolean(body.password),
            maxDownloads: body.maxDownloads ?? null,
            downloadCount: 0,
            maxViews: body.maxViews ?? null,
            viewCount: 0,
            pinnedVersionId: body.pinnedVersionId ?? null,
          };
          state.shareLinks.push(link);
          return jsonResponse({ token: "cfsh_test_token_plaintext", link }, 201);
        }
      }
      const revokeShare = path.match(/^\/api\/v1\/share-links\/([^/]+)$/);
      if (revokeShare && state.loggedIn && request.method === "DELETE") {
        const link = state.shareLinks.find((item) => item.id === revokeShare[1]);
        if (link) link.revokedAt = now;
        const publicLink = state.publicLinks.find((item) => item.id === revokeShare[1]);
        if (publicLink) publicLink.revokedAt = now;
        return new Response(null, { status: 204 });
      }
      if (path === "/api/v1/search" && state.loggedIn && request.method === "GET") {
        const q = url.searchParams.get("q")?.toLowerCase() ?? "";
        const all = [
          {
            kind: "folder",
            nodeId: "019b0000-0000-7000-8000-000000000201",
            name: "项目资料",
            spaceId: "019b0000-0000-7000-8000-000000000101",
            spaceName: "个人空间",
            parentId: null,
            sizeBytes: null,
            contentType: null,
            createdBy: adminUser.id,
            createdByName: "Root Admin",
            createdAt: now,
            updatedAt: now,
          },
          {
            kind: "file",
            nodeId: "019b0000-0000-7000-8000-000000000202",
            name: "说明.txt",
            spaceId: "019b0000-0000-7000-8000-000000000101",
            spaceName: "个人空间",
            parentId: null,
            sizeBytes: 2048,
            contentType: "text/plain",
            createdBy: adminUser.id,
            createdByName: "Root Admin",
            createdAt: now,
            updatedAt: now,
          },
        ];
        const items = all.filter((item) => item.name.toLowerCase().includes(q));
        return jsonResponse({ items, total: items.length, limit: 50, offset: 0 });
      }
      if (path === "/api/v1/activity" && state.loggedIn && request.method === "GET") {
        return jsonResponse([
          {
            id: "019b0000-0000-7000-8000-000000000901",
            action: "file.created",
            actorUserId: adminUser.id,
            actorName: "Root Admin",
            targetType: "file",
            targetId: "019b0000-0000-7000-8000-000000000202",
            metadata: { spaceId: "019b0000-0000-7000-8000-000000000101" },
            createdAt: now,
          },
        ]);
      }
      if (
        path === "/api/v1/public/file-requests/test-request" &&
        request.method === "GET"
      ) {
        return jsonResponse({
          title: "收集报告",
          description: "请提交文本文件",
          expiresAt: "2027-01-01T00:00:00Z",
          maxFiles: 2,
          maxTotalBytes: 1024,
          maxFileBytes: 512,
          allowedContentTypes: ["text/plain"],
          uploadedFiles: 0,
          uploadedBytes: 0,
        });
      }
      if (
        path === "/api/v1/public/file-requests/test-request/uploads" &&
        request.method === "POST"
      ) {
        const body = (await request.json()) as { name: string; sizeBytes: number };
        return jsonResponse(
          {
            uploadId: "upload-public-1",
            name: body.name,
            sizeBytes: body.sizeBytes,
            expiresAt: "2026-12-26T00:00:00Z",
          },
          201,
        );
      }
      if (
        path === "/api/v1/public/file-requests/test-request/uploads/upload-public-1/content" &&
        request.method === "PUT"
      ) {
        return jsonResponse({
          fileId: "019b0000-0000-7000-8000-000000000902",
          name: "hello.txt",
          sizeBytes: 5,
          uploadedFiles: 1,
          uploadedBytes: 5,
        });
      }
      if (path === "/api/v1/public/shares/test-token" && request.method === "GET") {
        if (!options.publicShare) {
          return jsonResponse({ error: { code: "not_found", message: "share unavailable" } }, 404);
        }
        return jsonResponse({
          passwordProtected: false,
          ...options.publicShare,
        });
      }
      if (path === "/api/v1/public/shares/test-token/entries" && request.method === "GET") {
        return jsonResponse(options.publicEntries ?? []);
      }
      if (path === "/api/v1/admin/ops/summary") {
        return jsonResponse({
          tasks: { available: 2, leased: 1, completed: 10, dead: 1, cancelled: 0 },
          activeUploadSessions: 3,
          staleUploadSessions: 1,
          deadTasks: [
            {
              id: "019b0000-0000-7000-8000-000000000301",
              kind: "preview.generate",
              queue: "preview",
              referenceId: null,
              referenceType: null,
              attempts: 5,
              maxAttempts: 5,
              lastError: "decode failed",
              completedAt: now,
            },
          ],
          generatedAt: now,
        });
      }
      return new Response(null, { status: 404 });
    }),
  );
  return state;
}

function renderAppAt(path: string) {
  window.history.replaceState({}, "", path);
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <App />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.removeAttribute("data-mode");
  window.history.replaceState({}, "", "/");
});

describe("App shell and routes", () => {
  it("redirects anonymous visitors to login and shows OIDC providers plus readiness", async () => {
    mockApi({
      user: null,
      authConfig: {
        localAdminEnabled: true,
        oidcProviders: [{ slug: "dex", issuer: "http://127.0.0.1:5556/dex" }],
        emergencyModeActive: false,
      },
    });

    renderAppAt("/");

    const oidcLink = await screen.findByRole("link", { name: "使用 dex 登录" });
    expect(oidcLink).toHaveAttribute("href", "/api/v1/auth/oidc/dex/login");
    expect(await screen.findByText("控制面就绪")).toBeInTheDocument();
    expect(window.location.pathname).toBe("/login");
  });

  it("reports unavailable database and storage on the login page", async () => {
    mockApi({
      user: null,
      readiness: { status: "not_ready", database: "unavailable", storage: "unavailable" },
      readinessStatus: 503,
    });

    renderAppAt("/login");

    expect(await screen.findByText("对象存储未就绪")).toBeInTheDocument();
    expect(screen.getByText("控制面未就绪")).toBeInTheDocument();
  });

  it("logs in and redirects to the default space with the original next path", async () => {
    let submitted: unknown = null;
    mockApi({
      user: null,
      operations: async (request) => {
        if (
          new URL(request.url).pathname === "/api/v1/auth/local/login" &&
          request.method === "POST"
        ) {
          submitted = await request.json();
        }
        return undefined;
      },
    });

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101/folder/019b0000-0000-7000-8000-000000000201");

    fireEvent.change(await screen.findByLabelText("用户名"), { target: { value: "admin" } });
    fireEvent.change(screen.getByLabelText("密码"), { target: { value: "secret" } });
    fireEvent.click(screen.getByRole("button", { name: "登录" }));

    expect(await screen.findByText("方案.txt")).toBeInTheDocument();
    expect(screen.getByText("项目资料")).toBeInTheDocument();
    expect(submitted).toEqual({ username: "admin", password: "secret" });
  });

  it("lists root entries, filters locally, switches views and respects viewer permissions", async () => {
    mockApi({ user: regularUser, role: "viewer" });

    renderAppAt("/files");

    expect(await screen.findByText("说明.txt")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "项目资料" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "上传" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "新建文件夹" })).toBeDisabled();

    fireEvent.change(screen.getByLabelText("搜索当前目录"), { target: { value: "项目" } });
    expect(screen.getByRole("button", { name: "项目资料" })).toBeInTheDocument();
    expect(screen.queryByText("说明.txt")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
    expect(window.location.search).toContain("view=grid");
    expect(window.localStorage.getItem("cloudfile.files.view")).toBe("grid");
  });

  it("restores a deep folder URL and renders the full breadcrumb", async () => {
    mockApi();

    renderAppAt(
      "/files/space/019b0000-0000-7000-8000-000000000101/folder/019b0000-0000-7000-8000-000000000201",
    );

    expect(await screen.findByText("方案.txt")).toBeInTheDocument();
    expect(await screen.findByRole("link", { name: "项目资料" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "目录路径" })).toHaveTextContent("个人空间");
  });

  it("switches display mode with persistence", async () => {
    mockApi();

    renderAppAt("/settings");

    expect(await screen.findByRole("heading", { name: "设置" })).toBeInTheDocument();
    expect(document.documentElement.dataset.mode).toBe("light");
    expect(document.documentElement.dataset.theme).toBeUndefined();
    expect(screen.queryByRole("radio", { name: /Apple HIG/ })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("radio", { name: /深色/ }));
    await waitFor(() => {
      expect(document.documentElement.dataset.mode).toBe("dark");
    });
    expect(window.localStorage.getItem("cloudfile.appearance")).toBe("dark");
    expect(window.localStorage.getItem("cloudfile.theme")).toBeNull();

    fireEvent.click(screen.getByRole("radio", { name: /跟随系统/ }));
    await waitFor(() => {
      expect(window.localStorage.getItem("cloudfile.appearance")).toBe("system");
    });
  });

  it("shows the admin overview to platform administrators and signs out", async () => {
    const state = mockApi();

    renderAppAt("/admin/overview");

    expect(await screen.findByRole("heading", { name: "运维总览" })).toBeInTheDocument();
    expect(await screen.findByText("preview.generate")).toBeInTheDocument();
    expect(screen.getByText("decode failed")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "管理后台" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "退出登录" }));

    expect(await screen.findByRole("button", { name: "登录" })).toBeInTheDocument();
    expect(state.loggedIn).toBe(false);
    expect(window.location.pathname).toBe("/login");
  });

  it("hides admin navigation and denies the admin page to regular users", async () => {
    mockApi({ user: regularUser });

    renderAppAt("/admin/overview");

    expect(await screen.findByText("需要平台管理员权限")).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "管理后台" })).not.toBeInTheDocument();
  });

  it("renames a file from the details drawer and shows a toast", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");

    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    expect(await screen.findByRole("heading", { name: "详情" })).toBeInTheDocument();
    expect(screen.getAllByText("个人空间").length).toBeGreaterThan(0);

    fireEvent.click(screen.getByRole("button", { name: "重命名" }));
    const input = await screen.findByLabelText("新名称");
    fireEvent.change(input, { target: { value: "新说明.txt" } });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    expect(await screen.findByText("已重命名")).toBeInTheDocument();
    expect(
      await screen.findByRole("button", { name: "新说明.txt" }),
    ).toBeInTheDocument();
  });

  it("confirms and deletes a file", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");

    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "删除" }));

    expect(await screen.findByRole("heading", { name: "移入回收站" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "移入回收站" }));

    expect(await screen.findByText("已将 说明.txt 移入回收站")).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "说明.txt" })).not.toBeInTheDocument();
    });
  });

  it("moves a file into a subfolder using the folder browser", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");

    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "移动到…" }));

    const moveDialog = await screen.findByRole("dialog", { name: /移动/ });
    const folderButton = within(moveDialog).getByRole("button", { name: "项目资料" });
    fireEvent.click(folderButton);
    const moveButton = await screen.findByRole("button", { name: "移动到此目录" });
    await waitFor(() => expect(moveButton).not.toBeDisabled());
    fireEvent.click(moveButton);

    expect(await screen.findByText("已移动")).toBeInTheDocument();
  });

  it("navigates previewable images in the lightbox with buttons and keyboard", async () => {
    const imageEntries: TestEntry[] = [
      {
        ...rootEntries[1],
        id: "019b0000-0000-7000-8000-000000000401",
        name: "a.png",
        contentType: "image/png",
        sizeBytes: 1000,
      },
      {
        ...rootEntries[1],
        id: "019b0000-0000-7000-8000-000000000402",
        name: "b.png",
        contentType: "image/png",
        sizeBytes: 2000,
      },
    ];
    mockApi({ entries: imageEntries });

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");

    fireEvent.click(await screen.findByRole("button", { name: "预览 a.png" }));
    const dialog = await screen.findByRole("dialog", { name: "a.png 预览" });
    expect(dialog).toHaveTextContent("1 / 2");

    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    expect(await screen.findByRole("dialog", { name: "b.png 预览" })).toHaveTextContent(
      "2 / 2",
    );
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    expect(await screen.findByRole("dialog", { name: "a.png 预览" })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: "a.png 预览" })).not.toBeInTheDocument();
    });
  });

  it("hides write actions in the details drawer for viewers", async () => {
    mockApi({ user: regularUser, role: "viewer" });

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");

    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    expect(await screen.findByRole("heading", { name: "详情" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重命名" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "删除" })).not.toBeInTheDocument();
  });

  it("shows a main-area drag overlay for editors", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    await screen.findByRole("button", { name: "说明.txt" });

    const section = document.querySelector(".files-page");
    expect(section).not.toBeNull();
    fireEvent.dragEnter(section!, {
      dataTransfer: { types: ["Files"], files: [] },
    });
    expect(await screen.findByText("释放以上传到当前目录")).toBeInTheDocument();
  });


  it("creates an API token with one-time plaintext and revokes it", async () => {
    mockApi();

    renderAppAt("/settings/tokens");

    expect(await screen.findByText("尚未创建 API Token。")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Token 名称"), { target: { value: "backup-cli" } });
    fireEvent.click(screen.getByRole("button", { name: "创建 Token" }));

    expect(
      await screen.findByRole("heading", { name: "API Token 已创建" }),
    ).toBeInTheDocument();
    expect(screen.getByText("cf_test_secret_token_value")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "我已保存" }));
    await waitFor(() => {
      expect(
        screen.queryByRole("heading", { name: "API Token 已创建" }),
      ).not.toBeInTheDocument();
    });

    expect(await screen.findByText("backup-cli")).toBeInTheDocument();
    expect(screen.getByText("cf_test…")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "撤销" }));
    expect(await screen.findByText("撤销 API Token")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认撤销" }));

    expect(await screen.findByText("API Token 已撤销")).toBeInTheDocument();
    expect(await screen.findByText("已撤销")).toBeInTheDocument();
  });

  it("saves local upload preferences", async () => {
    mockApi();

    renderAppAt("/settings/uploads");
    await screen.findByRole("heading", { name: "上传偏好" });

    fireEvent.change(screen.getByLabelText("默认上传方式"), { target: { value: "proxy" } });
    fireEvent.change(screen.getByLabelText("分片并发数"), { target: { value: "6" } });
    fireEvent.click(screen.getByRole("button", { name: "保存偏好" }));

    expect(await screen.findByText("上传偏好已保存")).toBeInTheDocument();
    expect(window.localStorage.getItem("cloudfile.upload.preferences")).toBe(
      JSON.stringify({ mode: "proxy", concurrency: 6 }),
    );
  });

  it("lists admin spaces and updates a quota", async () => {
    const state = mockApi({
      adminSpaces: [
        {
          spaceId: "019b0000-0000-7000-8000-000000000501",
          tenantId: adminUser.tenantId,
          name: "测试空间",
          kind: "personal",
          ownerUserId: adminUser.id,
          quotaBytes: 1024,
          usedBytes: 512,
          reservedBytes: 0,
          updatedAt: now,
        },
      ],
    });

    renderAppAt("/admin/quota");

    expect(await screen.findByRole("heading", { name: "配额管理" })).toBeInTheDocument();
    expect(await screen.findByText("测试空间")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "调整配额 测试空间" }));

    fireEvent.change(screen.getByLabelText("配额单位"), { target: { value: "B" } });
    const input = await screen.findByLabelText("新配额");
    fireEvent.change(input, { target: { value: "2048" } });
    fireEvent.click(screen.getByRole("button", { name: "保存配额" }));

    expect(await screen.findByText("空间配额已更新")).toBeInTheDocument();
    await waitFor(() => {
      expect(state.adminSpaces[0]?.quotaBytes).toBe(2048);
    });
  });

  it("activates and deactivates emergency mode from the admin page", async () => {
    const state = mockApi();

    renderAppAt("/admin/emergency");

    expect(await screen.findByText("应急模式未激活")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("激活原因"), {
      target: { value: "OIDC provider down" },
    });
    fireEvent.click(screen.getByRole("button", { name: "激活应急模式" }));
    expect(await screen.findByText("激活应急模式", { selector: "h2" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认激活" }));

    expect(await screen.findByText("应急模式已激活")).toBeInTheDocument();
    expect(await screen.findByText("应急模式当前已激活")).toBeInTheDocument();
    expect(screen.getByText("OIDC provider down")).toBeInTheDocument();
    expect(state.emergencyActive).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "解除应急模式" }));
    fireEvent.click(await screen.findByRole("button", { name: "确认解除" }));
    expect(await screen.findByText("应急模式已解除")).toBeInTheDocument();
    expect(await screen.findByText("应急模式未激活")).toBeInTheDocument();
  });

  it("denies quota and emergency admin routes to regular users", async () => {
    mockApi({ user: regularUser });

    renderAppAt("/admin/quota");

    expect(await screen.findByText("需要平台管理员权限")).toBeInTheDocument();
  });


  it("lists, restores and permanently deletes recycle-bin entries", async () => {
    mockApi({
      trash: [
        {
          kind: "file",
          nodeId: "019b0000-0000-7000-8000-000000000601",
          name: "旧报告.txt",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          parentId: null,
          sizeBytes: 4096,
          contentType: "text/plain",
          deletedAt: now,
          purgeAfter: "2027-01-23T10:00:00Z",
        },
      ],
    });

    renderAppAt("/trash");

    expect(await screen.findByRole("heading", { name: "回收站" })).toBeInTheDocument();
    expect(await screen.findByText("旧报告.txt")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "回收站" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "恢复 旧报告.txt" }));
    expect(await screen.findByText("已恢复 旧报告.txt")).toBeInTheDocument();
    expect(await screen.findByText("回收站为空")).toBeInTheDocument();
  });

  it("requires confirmation before permanently deleting a trashed file", async () => {
    const state = mockApi({
      trash: [
        {
          kind: "file",
          nodeId: "019b0000-0000-7000-8000-000000000602",
          name: "废弃.txt",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          parentId: null,
          sizeBytes: 10,
          contentType: "text/plain",
          deletedAt: now,
          purgeAfter: "2027-01-23T10:00:00Z",
        },
      ],
    });

    renderAppAt("/trash");
    await screen.findByText("废弃.txt");

    fireEvent.click(screen.getByRole("button", { name: "永久删除 废弃.txt" }));
    expect(await screen.findByRole("heading", { name: "永久删除" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "永久删除" }));

    expect(await screen.findByText("已永久删除 废弃.txt")).toBeInTheDocument();
    expect(await screen.findByText("回收站为空")).toBeInTheDocument();
    expect(state.trash).toHaveLength(0);
  });


  it("creates a public share link from the file details drawer", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "分享链接" }));

    expect(await screen.findByRole("heading", { name: "分享“说明.txt”" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "创建分享链接" }));

    expect(await screen.findByText("分享链接已创建")).toBeInTheDocument();
    const url = await screen.findByTestId("share-url");
    expect(url).toHaveTextContent("/s/cfsh_test_token_plaintext");
    expect(await screen.findByTestId("share-download-url")).toHaveTextContent(
      "/s/cfsh_test_token_plaintext/download",
    );
    expect(await screen.findByText("cfsh_test…", { exact: false })).toBeInTheDocument();
  });

  it("creates a password-protected fixed-version share with limits", async () => {
    const fileId = "019b0000-0000-7000-8000-000000000202";
    const state = mockApi({
      versions: {
        [fileId]: [
          {
            id: "v2",
            fileId,
            versionNo: 2,
            blobId: "blob-2",
            sizeBytes: 4096,
            contentType: "text/plain",
            checksumAlgorithm: null,
            checksumValue: null,
            createdBy: adminUser.id,
            createdByName: "Root Admin",
            createdAt: now,
            source: "upload",
            restoredFromVersionId: null,
            isPinned: false,
            label: null,
            isCurrent: true,
          },
          {
            id: "v1",
            fileId,
            versionNo: 1,
            blobId: "blob-1",
            sizeBytes: 2048,
            contentType: "text/plain",
            checksumAlgorithm: null,
            checksumValue: null,
            createdBy: adminUser.id,
            createdByName: "Root Admin",
            createdAt: now,
            source: "upload",
            restoredFromVersionId: null,
            isPinned: false,
            label: null,
            isCurrent: false,
          },
        ],
      },
    });

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "分享链接" }));
    await screen.findByRole("heading", { name: "分享“说明.txt”" });

    await waitFor(() => {
      expect(screen.getByLabelText("固定版本")).toHaveTextContent("版本 v1");
    });
    fireEvent.change(screen.getByLabelText("分享访问密码"), {
      target: { value: "share-secret" },
    });
    fireEvent.change(screen.getByLabelText("最大访问次数"), {
      target: { value: "5" },
    });
    fireEvent.change(screen.getByLabelText("最大下载次数"), {
      target: { value: "2" },
    });
    fireEvent.change(screen.getByLabelText("固定版本"), {
      target: { value: "v1" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建分享链接" }));

    expect(await screen.findByText("分享链接已创建")).toBeInTheDocument();
    expect(state.lastShareCreate).toMatchObject({
      password: "share-secret",
      maxViews: 5,
      maxDownloads: 2,
      pinnedVersionId: "v1",
    });
    expect(screen.getByText(/密码保护/)).toBeInTheDocument();
    expect(screen.getByText(/访问 0\/5/)).toBeInTheDocument();
    expect(screen.getByText(/下载 0\/2/)).toBeInTheDocument();
  });

  it("unlocks a password-protected public share page", async () => {
    let unlocked = false;
    const publicShare = {
      kind: "file",
      nodeId: "019b0000-0000-7000-8000-000000000701",
      name: "机密文件.txt",
      sizeBytes: 1234,
      contentType: "text/plain",
      updatedAt: now,
      passwordProtected: true,
    };
    mockApi({
      publicShare,
      operations: async (request) => {
        const url = new URL(request.url);
        if (url.pathname === "/api/v1/public/shares/test-token" && request.method === "GET") {
          if (!unlocked) {
            return jsonResponse(
              {
                error: {
                  code: "share_password_required",
                  message: "share password is required",
                },
              },
              401,
            );
          }
          return jsonResponse(publicShare);
        }
        if (
          url.pathname === "/api/v1/public/shares/test-token/unlock" &&
          request.method === "POST"
        ) {
          const body = (await request.json()) as { password: string };
          if (body.password !== "secret-pass") {
            return jsonResponse(
              {
                error: {
                  code: "invalid_share_password",
                  message: "invalid share password",
                },
              },
              401,
            );
          }
          unlocked = true;
          return jsonResponse({
            accessToken: "cfss_test_access",
            expiresAt: "2026-12-26T12:00:00Z",
          });
        }
        return undefined;
      },
    });

    renderAppAt("/s/test-token");
    expect(await screen.findByText("此分享已设置访问密码")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("访问密码"), {
      target: { value: "wrong" },
    });
    fireEvent.click(screen.getByRole("button", { name: "解锁分享" }));
    expect(await screen.findByText("密码错误，请重试。")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("访问密码"), {
      target: { value: "secret-pass" },
    });
    fireEvent.click(screen.getByRole("button", { name: "解锁分享" }));
    expect(await screen.findByRole("heading", { name: "机密文件.txt" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "下载文件" })).toHaveAttribute(
      "href",
      "/s/test-token/download",
    );
  });

  it("adds internal node grants and manages team space members from shares page", async () => {
    const teamSpace = {
      ...makeSpace("owner"),
      id: "019b0000-0000-7000-8000-000000000102",
      name: "研发团队空间",
      kind: "team",
      teamId: "019b0000-0000-7000-8000-000000000103",
    };
    const state = mockApi({
      spaces: [makeSpace("owner"), teamSpace],
      directoryTeams: [{ id: "team-1", name: "研发团队", role: "owner" }],
      directoryUsers: [
        { id: "user-bob", displayName: "Bob", email: "bob@example.test" },
      ],
    });

    renderAppAt("/shares?tab=outgoing");
    expect(await screen.findByRole("heading", { name: "我共享出去的授权" })).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("授权节点 ID"), {
      target: { value: "019b0000-0000-7000-8000-000000000201" },
    });
    const pickers = screen.getAllByLabelText("查找用户或团队");
    fireEvent.change(pickers[0]!, { target: { value: "Bob" } });
    fireEvent.click(screen.getAllByRole("button", { name: "查找" })[0]!);
    fireEvent.change(await screen.findByLabelText("选择被授权者或成员"), {
      target: { value: "user-bob" },
    });
    fireEvent.change(screen.getByLabelText("授权权限"), {
      target: { value: "editor" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加授权" }));

    expect(await screen.findByText("已添加节点授权")).toBeInTheDocument();
    expect(state.nodeGrants["019b0000-0000-7000-8000-000000000201"]).toHaveLength(1);
    expect(state.nodeGrants["019b0000-0000-7000-8000-000000000201"]?.[0]?.permission).toBe(
      "editor",
    );

    // Team space is selected automatically; add Bob as an editor member.
    await waitFor(() => {
      expect(screen.getByLabelText("选择团队空间")).toHaveValue(teamSpace.id);
    });
    fireEvent.change(screen.getByLabelText("查找空间成员"), {
      target: { value: "Bob" },
    });
    fireEvent.click(screen.getByRole("button", { name: "搜索空间成员" }));
    fireEvent.change(await screen.findByLabelText("选择空间成员"), {
      target: { value: "user-bob" },
    });
    fireEvent.click(screen.getByRole("button", { name: "添加成员" }));

    await waitFor(() => {
      expect(
        state.spaceMembers[teamSpace.id]?.some((member) => member.userId === "user-bob"),
      ).toBe(true);
    });
    expect(await screen.findByText("已更新空间成员")).toBeInTheDocument();
    expect(await screen.findByText("bob@example.test")).toBeInTheDocument();
  });

  it("renders a public read-only file share page", async () => {
    mockApi({
      publicShare: {
        kind: "file",
        nodeId: "019b0000-0000-7000-8000-000000000701",
        name: "共享文件.txt",
        sizeBytes: 1234,
        contentType: "text/plain",
        updatedAt: now,
      },
    });

    renderAppAt("/s/test-token");

    expect(await screen.findByRole("heading", { name: "共享文件.txt" })).toBeInTheDocument();
    expect(screen.getByText("公开只读分享")).toBeInTheDocument();
    const download = screen.getByRole("link", { name: "下载文件" });
    expect(download).toHaveAttribute("href", "/s/test-token/download");
  });

  it("shows an unavailable state for expired or unknown public shares", async () => {
    mockApi();

    renderAppAt("/s/test-token");

    expect(await screen.findByText("分享链接不可用")).toBeInTheDocument();
  });


  it("copies a file with a new name from the details drawer", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "复制到…" }));

    const nameInput = await screen.findByLabelText("新文件名称");
    fireEvent.change(nameInput, { target: { value: "副本.txt" } });
    fireEvent.click(screen.getByRole("button", { name: "复制到此目录" }));

    expect(await screen.findByText("已复制")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "副本.txt" })).toBeInTheDocument();
  });


  it("lists received internal shares and links to the shared folder", async () => {
    mockApi({
      receivedShares: [
        {
          kind: "folder",
          nodeId: "019b0000-0000-7000-8000-000000000801",
          name: "协作文档",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "Alice 的空间",
          parentId: "019b0000-0000-7000-8000-000000000800",
          sizeBytes: null,
          contentType: null,
          permission: "viewer",
          granteeType: "user",
          granteeId: adminUser.id,
          updatedAt: now,
        },
      ],
    });

    renderAppAt("/shares");

    expect(await screen.findByRole("heading", { name: "共享" })).toBeInTheDocument();
    expect(await screen.findByText("协作文档")).toBeInTheDocument();
    expect(screen.getByText("Alice 的空间")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "打开" })).toHaveAttribute(
      "href",
      "/files/space/019b0000-0000-7000-8000-000000000101/folder/019b0000-0000-7000-8000-000000000801?from=shares",
    );
    expect(screen.getByRole("link", { name: "共享" })).toBeInTheDocument();
  });

  it("revokes an outgoing internal share grant from the shares page", async () => {
    mockApi({
      outgoingShares: [
        {
          grantId: "grant-1",
          kind: "folder",
          nodeId: "019b0000-0000-7000-8000-000000000801",
          name: "协作文档",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          parentId: null,
          granteeType: "user",
          granteeId: "019b0000-0000-7000-8000-000000000099",
          granteeName: "Bob",
          permission: "viewer",
          createdAt: now,
          updatedAt: now,
        },
      ],
    });

    renderAppAt("/shares");
    await screen.findByRole("heading", { name: "共享" });
    fireEvent.click(screen.getByRole("tab", { name: "我共享的" }));

    expect(await screen.findByText("协作文档")).toBeInTheDocument();
    expect(screen.getByText(/Bob/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "撤销" }));
    expect(await screen.findByRole("heading", { name: "撤销共享授权" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认撤销" }));

    expect(await screen.findByText("已撤销共享授权")).toBeInTheDocument();
    expect(await screen.findByText("尚未向其他用户或团队授权节点。")).toBeInTheDocument();
  });

  it("lists and revokes public share links from the shares page", async () => {
    mockApi({
      publicLinks: [
        {
          id: "link-1",
          kind: "file",
          nodeId: "019b0000-0000-7000-8000-000000000801",
          name: "公开文件.txt",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          tokenPrefix: "550e8400-e29",
          token: "550e8400-e29b-41d4-a716-446655440000",
          permission: "read",
          expiresAt: null,
          revokedAt: null,
          createdAt: now,
          lastAccessedAt: null,
          passwordProtected: true,
          maxDownloads: 10,
          downloadCount: 2,
          maxViews: 5,
          viewCount: 1,
          pinnedVersionId: "v1",
          pinnedVersionNo: 1,
        },
      ],
    });

    renderAppAt("/shares");
    await screen.findByRole("heading", { name: "共享" });
    fireEvent.click(screen.getByRole("tab", { name: "公开链接" }));

    expect(await screen.findByText("公开文件.txt")).toBeInTheDocument();
    expect(screen.getByText("有效")).toBeInTheDocument();
    expect(screen.getByText("密码保护")).toBeInTheDocument();
    expect(screen.getByText("访问 1/5")).toBeInTheDocument();
    expect(screen.getByText("下载 2/10")).toBeInTheDocument();
    expect(screen.getByText("固定 v1")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "撤销" }));
    expect(await screen.findByRole("heading", { name: "撤销分享链接" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认撤销" }));

    expect(await screen.findByText("分享链接已撤销")).toBeInTheDocument();
    expect(await screen.findByText("已撤销")).toBeInTheDocument();
    expect(screen.queryByText("尚未创建公开分享链接。")).not.toBeInTheDocument();
  });


  it("lists, restores and deletes historical file versions from the details drawer", async () => {
    const fileId = "019b0000-0000-7000-8000-000000000202";
    const state = mockApi({
      versions: {
        [fileId]: [
          {
            id: "v2",
            fileId,
            versionNo: 2,
            blobId: "blob-2",
            sizeBytes: 4096,
            contentType: "text/plain",
            checksumAlgorithm: "CRC64NVME",
            checksumValue: "abc",
            createdBy: adminUser.id,
            createdByName: "Root Admin",
            createdAt: now,
            source: "upload",
            restoredFromVersionId: null,
            isPinned: false,
            label: null,
            isCurrent: true,
          },
          {
            id: "v1",
            fileId,
            versionNo: 1,
            blobId: "blob-1",
            sizeBytes: 2048,
            contentType: "text/plain",
            checksumAlgorithm: "CRC64NVME",
            checksumValue: "def",
            createdBy: adminUser.id,
            createdByName: "Root Admin",
            createdAt: now,
            source: "upload",
            restoredFromVersionId: null,
            isPinned: false,
            label: null,
            isCurrent: false,
          },
        ],
      },
    });

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));

    fireEvent.click(await screen.findByRole("tab", { name: "版本历史" }));
    expect(await screen.findByText("当前 v2")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "下载版本 v1" })).toHaveAttribute(
      "href",
      `/api/v1/files/${fileId}/versions/v1/download`,
    );

    fireEvent.click(screen.getByRole("button", { name: "恢复版本 v1" }));
    expect(await screen.findByRole("heading", { name: "恢复历史版本" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认恢复" }));
    expect(await screen.findByText("已恢复为新的当前版本")).toBeInTheDocument();
    expect(await screen.findByText("当前 v3")).toBeInTheDocument();
    expect(state.versions[fileId]?.length).toBe(3);

    fireEvent.click(await screen.findByRole("button", { name: "删除版本 v2" }));
    expect(await screen.findByRole("heading", { name: "删除历史版本" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认删除" }));
    expect(await screen.findByText("已删除历史版本")).toBeInTheDocument();
    expect(state.versions[fileId]?.some((version) => version.id === "v2")).toBe(false);
  });

  it("opens the upload-new-version dialog from file details", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "上传新版本" }));

    expect(
      await screen.findByRole("heading", { name: /上传新版本/ }),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("新版本文件")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "上传新版本" })).toBeDisabled();
  });


  it("shows the real disabled state on the WebDAV settings page", async () => {
    mockApi();

    renderAppAt("/settings/webdav");

    expect(await screen.findByText("当前部署未启用 WebDAV 网关")).toBeInTheDocument();
    expect(screen.queryByTestId("webdav-me-url")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "创建 WebDAV Token" })).not.toBeInTheDocument();
  });

  it("guides WebDAV setup, creates a token and runs a real connection check", async () => {
    mockApi({
      webdavEnabled: true,
      operations: (request) => {
        const url = new URL(request.url);
        if (url.pathname === "/dav/me/" && request.method === "PROPFIND") {
          expect(request.headers.get("authorization")).toBe(
            "Bearer cf_test_secret_token_value",
          );
          return new Response(
            '<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/dav/me/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response></d:multistatus>',
            { status: 207, headers: { "content-type": "application/xml" } },
          );
        }
        return undefined;
      },
    });

    renderAppAt("/settings/webdav");

    expect(await screen.findByRole("heading", { name: "连接地址" })).toBeInTheDocument();
    expect(await screen.findByTestId("webdav-me-url")).toHaveTextContent(
      `${window.location.origin}/dav/me`,
    );
    expect(screen.getByTestId("webdav-spaces-template")).toHaveTextContent(
      `${window.location.origin}/dav/spaces/{spaceId}`,
    );

    fireEvent.change(screen.getByLabelText("Token 名称"), {
      target: { value: "webdav-laptop" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建 WebDAV Token" }));

    expect(await screen.findByText("cf_test_secret_token_value")).toBeInTheDocument();
    expect(screen.getByLabelText("用于检查的 API Token")).toHaveValue(
      "cf_test_secret_token_value",
    );

    fireEvent.click(screen.getByRole("button", { name: "检查连接" }));
    expect(
      await screen.findByText(/连接成功：已通过 WebDAV 网关认证/),
    ).toBeInTheDocument();
  });

  it("reports an explicit authentication failure during the WebDAV connection check", async () => {
    mockApi({
      webdavEnabled: true,
      operations: (request) => {
        const url = new URL(request.url);
        if (url.pathname === "/dav/me/") {
          return new Response("", { status: 401 });
        }
        return undefined;
      },
    });

    renderAppAt("/settings/webdav");
    await screen.findByTestId("webdav-me-url");
    fireEvent.change(screen.getByLabelText("用于检查的 API Token"), {
      target: { value: "revoked-token" },
    });
    fireEvent.click(screen.getByRole("button", { name: "检查连接" }));
    expect(
      await screen.findByText(/认证失败（401）：Token 无效、已撤销或已过期/),
    ).toBeInTheDocument();
  });


  it("starts an async folder copy job and polls until completion", async () => {
    const state = mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 项目资料" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "复制到…" }));

    expect(await screen.findByLabelText("新文件夹名称")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("新文件夹名称"), {
      target: { value: "项目副本" },
    });
    fireEvent.click(screen.getByRole("button", { name: "开始复制" }));

    expect(await screen.findByText(/文件夹“项目副本”复制完成/)).toBeInTheDocument();
    expect(state.entries.some((entry) => entry.name === "项目副本")).toBe(true);
  });

  it("clears all recycle-bin entries asynchronously", async () => {
    const state = mockApi({
      trash: [
        {
          kind: "file",
          nodeId: "019b0000-0000-7000-8000-000000000603",
          name: "批量旧文件.txt",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          parentId: null,
          sizeBytes: 2048,
          contentType: "text/plain",
          deletedAt: now,
          purgeAfter: "2027-01-23T10:00:00Z",
        },
      ],
    });

    renderAppAt("/trash");
    await screen.findByText("批量旧文件.txt");
    fireEvent.click(screen.getByRole("button", { name: "清空回收站" }));
    expect(await screen.findByRole("heading", { name: "清空回收站" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认清空" }));

    expect(await screen.findByText("回收站清空完成")).toBeInTheDocument();
    expect(await screen.findByText("回收站为空")).toBeInTheDocument();
    expect(state.trash).toHaveLength(0);
  });

  it("batch restores selected recycle-bin entries", async () => {
    const state = mockApi({
      trash: [
        {
          kind: "file",
          nodeId: "019b0000-0000-7000-8000-000000000604",
          name: "恢复A.txt",
          spaceId: "019b0000-0000-7000-8000-000000000101",
          spaceName: "个人空间",
          parentId: null,
          sizeBytes: 12,
          contentType: "text/plain",
          deletedAt: now,
          purgeAfter: "2027-01-23T10:00:00Z",
        },
      ],
    });

    renderAppAt("/trash");
    await screen.findByText("恢复A.txt");
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 恢复A.txt" }));
    fireEvent.click(screen.getByRole("button", { name: "恢复所选" }));

    expect(await screen.findByText("批量恢复完成")).toBeInTheDocument();
    expect(state.trash).toHaveLength(0);
  });


  it("searches files globally from the search page", async () => {
    mockApi();

    renderAppAt("/search");
    fireEvent.change(await screen.findByLabelText("搜索文件或文件夹"), {
      target: { value: "说明" },
    });
    fireEvent.click(screen.getByRole("button", { name: "搜索" }));

    expect(await screen.findByText("说明.txt")).toBeInTheDocument();
    expect(screen.queryByText("项目资料")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "查看文件详情 说明.txt" }));
    expect(await screen.findByLabelText("文件详情")).toBeInTheDocument();
  });

  it("renders the activity timeline", async () => {
    mockApi();

    renderAppAt("/activity");

    expect(await screen.findByText("创建文件")).toBeInTheDocument();
    expect(screen.getByText("file.created")).toBeInTheDocument();
    expect(screen.getByText("操作人：Root Admin")).toBeInTheDocument();
  });

  it("submits a file through a public file request page", async () => {
    mockApi();

    renderAppAt("/r/test-request");
    expect(await screen.findByRole("heading", { name: "收集报告" })).toBeInTheDocument();
    const input = screen.getByLabelText("选择要提交的文件");
    // jsdom/Vitest cannot read bytes from a jsdom Blob when constructing a
    // Request; a string-backed File-like object exercises the same UI flow.
    const file = Object.assign("hello", {
      name: "hello.txt",
      size: 5,
      type: "text/plain",
    }) as unknown as File;
    fireEvent.change(input, { target: { files: [file] } });
    fireEvent.click(screen.getByRole("button", { name: "提交文件" }));

    expect(await screen.findByText(/已提交 hello.txt/)).toBeInTheDocument();
  });


  it("creates a folder file request link from folder details", async () => {
    const state = mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 项目资料" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));
    fireEvent.click(await screen.findByRole("button", { name: "文件请求" }));
    fireEvent.click(await screen.findByRole("button", { name: "创建文件请求" }));

    const created = await screen.findByTestId("file-request-created");
    expect(created).toHaveTextContent("/r/fr_test_secret");
    expect(state.fileRequests).toHaveLength(1);
  });


  it("shows the current location and jumps by manual path input", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    expect(await screen.findByText("当前位于")).toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "编辑路径" }));
    expect(screen.getByLabelText("输入目录路径")).toHaveValue("/");
    fireEvent.change(screen.getByLabelText("输入目录路径"), {
      target: { value: "/项目资料" },
    });
    fireEvent.click(screen.getByRole("button", { name: "跳转" }));

    expect(await screen.findByText("方案.txt")).toBeInTheDocument();
    expect(
      await screen.findByRole("link", { name: "项目资料" }),
    ).toBeInTheDocument();
  });

  it("shows friendly file type, parent path and file ID in details", async () => {
    mockApi();

    renderAppAt("/files/space/019b0000-0000-7000-8000-000000000101");
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "更多操作 说明.txt" }),
      { button: 0, ctrlKey: false, pointerType: "mouse" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "详情" }));

    expect(await screen.findByText("文本")).toBeInTheDocument();
    expect(screen.getByText("文件 ID")).toBeInTheDocument();
    expect(screen.getAllByText("/").length).toBeGreaterThanOrEqual(1);
  });

  it("approves a CLI device authorization request from the web page", async () => {
    mockApi();
    renderAppAt("/device?user_code=ABCD-EFGH");

    expect(await screen.findByText("cloudfile-cli (test-host)")).toBeInTheDocument();
    expect(screen.getByText("spaces:read")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "批准登录" }));
    expect(
      await screen.findByText("已批准，请返回终端查看登录结果。"),
    ).toBeInTheDocument();
  });

  it("redirects anonymous device authorization requests to login with next", async () => {
    mockApi({ user: null });
    renderAppAt("/device?user_code=ABCD-EFGH");

    await waitFor(() => expect(window.location.pathname).toBe("/login"));
    expect(window.location.search).toContain("next=");
    expect(decodeURIComponent(window.location.search)).toContain("/device?user_code=ABCD-EFGH");
  });

  it("shows quota percentage above 100% when usage exceeds the limit", async () => {
    mockApi({
      adminSpaces: [
        {
          spaceId: "019b0000-0000-7000-8000-000000000502",
          tenantId: adminUser.tenantId,
          name: "超额空间",
          kind: "personal",
          ownerUserId: adminUser.id,
          quotaBytes: 5 * 1024 * 1024,
          usedBytes: 10 * 1024 * 1024,
          reservedBytes: 0,
          updatedAt: now,
        },
      ],
    });

    renderAppAt("/admin/quota");
    expect(await screen.findByText(/200%/)).toBeInTheDocument();
  });

  it("routes password login through /mfa and completes verification", async () => {
    mockApi({ user: null, mfaRequired: true });
    renderAppAt("/login");
    fireEvent.change(await screen.findByLabelText("用户名"), { target: { value: "admin" } });
    fireEvent.change(screen.getByLabelText("密码"), { target: { value: "secret" } });
    fireEvent.click(screen.getByRole("button", { name: "登录" }));

    expect(await screen.findByRole("heading", { name: "二次验证" })).toBeInTheDocument();
    expect(window.location.pathname).toBe("/mfa");
    fireEvent.change(screen.getByLabelText("验证码或恢复码"), { target: { value: "123456" } });
    fireEvent.click(screen.getByRole("button", { name: "完成验证" }));

    expect(await screen.findByText("说明.txt")).toBeInTheDocument();
    expect(window.location.pathname).toMatch(/^\/files/);
  });

  it("enables TOTP from the security center and shows recovery codes once", async () => {
    mockApi();
    renderAppAt("/settings/security");

    expect(await screen.findByRole("heading", { name: "两步验证（TOTP）" })).toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "开始设置 TOTP" }));
    expect(await screen.findByText("JBSWY3DPEHPK3PXP")).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("启用 TOTP 验证码"), { target: { value: "123456" } });
    fireEvent.click(screen.getByRole("button", { name: "验证并启用" }));

    expect(await screen.findByRole("heading", { name: "请保存恢复码" })).toBeInTheDocument();
    expect(screen.getAllByText(/AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-GG/)).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "我已保存恢复码" }));
    await waitFor(() => {
      expect(screen.queryByRole("heading", { name: "请保存恢复码" })).not.toBeInTheDocument();
    });
    expect(await screen.findByText(/已启用两步验证/)).toBeInTheDocument();
  });

  it("denies the admin TOTP reset page to regular users", async () => {
    mockApi({ user: regularUser });
    renderAppAt("/admin/security");
    expect(await screen.findByText("需要平台管理员权限")).toBeInTheDocument();
    expect(screen.queryByText("重置用户 TOTP")).not.toBeInTheDocument();
  });

  it("lets platform admins reset a user's TOTP with a reason", async () => {
    let resetBody: unknown = null;
    mockApi({
      operations: async (request) => {
        if (
          new URL(request.url).pathname.endsWith("/totp/reset") &&
          request.method === "POST"
        ) {
          resetBody = await request.json();
        }
        return undefined;
      },
    });
    renderAppAt("/admin/security");

    expect(await screen.findByRole("heading", { name: "账号安全" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("搜索用户"), { target: { value: "root" } });
    fireEvent.click(await screen.findByRole("button", { name: "选择" }));
    fireEvent.change(screen.getByLabelText("重置原因"), { target: { value: "lost device" } });
    fireEvent.click(screen.getByRole("button", { name: "重置该用户 TOTP" }));
    expect(await screen.findByRole("heading", { name: "确认重置用户 TOTP" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认重置" }));

    expect(await screen.findByText("已重置用户的 TOTP")).toBeInTheDocument();
    expect(resetBody).toEqual({ reason: "lost device" });
  });

});
