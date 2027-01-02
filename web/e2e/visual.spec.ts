import { expect, test, type Page } from "@playwright/test";

const userId = "019b0000-0000-7000-8000-000000000010";
const tenantId = "019b0000-0000-7000-8000-000000000001";
const spaceId = "019b0000-0000-7000-8000-000000000101";
const folderId = "019b0000-0000-7000-8000-000000000201";
const fileId = "019b0000-0000-7000-8000-000000000202";
const noteId = "019b0000-0000-7000-8000-000000000203";
const tagId = "019b0000-0000-7000-8000-000000000501";
const now = "2026-01-01T00:00:00Z";

const space = {
  id: spaceId,
  tenantId,
  name: "Design Space",
  description: "",
  kind: "personal",
  role: "owner",
  ownerUserId: userId,
  teamId: null,
  createdAt: now,
  updatedAt: now,
};

const entries = [
  {
    id: folderId,
    kind: "folder",
    spaceId,
    parentId: null,
    name: "Projects",
    sizeBytes: null,
    contentType: null,
    createdBy: userId,
    createdAt: now,
    updatedAt: now,
    favorite: false,
    commentCount: 0,
    tags: { space: [], personal: [] },
  },
  {
    id: fileId,
    kind: "file",
    spaceId,
    parentId: null,
    name: "report.txt",
    sizeBytes: 1280,
    contentType: "text/plain",
    createdBy: userId,
    createdAt: now,
    updatedAt: now,
    favorite: true,
    commentCount: 2,
    tags: {
      space: [
        {
          id: tagId,
          tenantId,
          spaceId,
          ownerUserId: null,
          name: "work",
          color: "#0f6cbd",
          createdBy: userId,
          createdAt: now,
          updatedAt: now,
        },
      ],
      personal: [],
    },
  },
  {
    id: noteId,
    kind: "file",
    spaceId,
    parentId: null,
    name: "notes.txt",
    sizeBytes: 512,
    contentType: "text/plain",
    createdBy: userId,
    createdAt: now,
    updatedAt: now,
    favorite: false,
    commentCount: 0,
    tags: { space: [], personal: [] },
  },
];

const comments = [
  {
    id: "019b0000-0000-7000-8000-000000000601",
    nodeId: fileId,
    authorId: userId,
    authorName: "Mock User",
    body: "This is a deterministic comment for visual regression.",
    editedAt: null,
    createdAt: now,
    updatedAt: now,
  },
];

async function installMockApi(page: Page) {
  await page.addInitScript(() => {
    class NoopEventSource {
      addEventListener() {}
      removeEventListener() {}
      close() {}
    }
    Object.defineProperty(window, "EventSource", {
      configurable: true,
      value: NoopEventSource,
    });
  });
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    const json = (body: unknown, status = 200) =>
      route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
      });
    if (path === "/api/v1/auth/me") {
      return json({
        user: {
          id: userId,
          tenantId,
          displayName: "Mock User",
          email: "mock@example.test",
          status: "active",
          isPlatformAdmin: false,
          createdAt: now,
          updatedAt: now,
          avatarUrl: null,
          avatarUpdatedAt: null,
          statusEmoji: "📅",
          statusText: "会议中",
        },
        method: "api_token",
        sessionId: null,
        emergencyModeId: null,
      });
    }
    if (path === "/api/v1/spaces") return json([space]);
    if (path === `/api/v1/spaces/${spaceId}/entries`) return json(entries);
    if (path === `/api/v1/folders/${folderId}/entries`) return json([]);
    if (path === `/api/v1/folders/${folderId}/path`) return json([]);
    if (path === "/api/v1/search") {
      return json({
        items: [
          {
            kind: "file",
            nodeId: fileId,
            name: "report.txt",
            spaceId,
            spaceName: space.name,
            parentId: null,
            sizeBytes: 1280,
            contentType: "text/plain",
            createdBy: userId,
            createdByName: "Mock User",
            createdAt: now,
            updatedAt: now,
            tags: entries[1]!.tags.space,
            favorite: true,
            commentCount: 2,
            matchedFields: ["name", "comment"],
            commentSnippet: "deterministic comment",
          },
        ],
        total: 1,
        limit: 50,
        offset: 0,
      });
    }
    if (path === "/api/v1/favorites") {
      return json({
        items: [
          {
            kind: "file",
            nodeId: fileId,
            name: "report.txt",
            spaceId,
            spaceName: space.name,
            parentId: null,
            sizeBytes: 1280,
            contentType: "text/plain",
            favoritedAt: now,
            updatedAt: now,
          },
        ],
        total: 1,
        limit: 50,
        offset: 0,
      });
    }
    if (path === "/api/v1/tags/personal") return json([]);
    if (path === `/api/v1/spaces/${spaceId}/tags`) return json(entries[1]!.tags.space);
    if (path === `/api/v1/nodes/${fileId}/tags`) return json(entries[1]!.tags);
    if (path === `/api/v1/nodes/${fileId}/comments`) {
      return json({ items: comments, total: comments.length, limit: 50, offset: 0 });
    }
    if (path === "/api/v1/activity") {
      return json(
        Array.from({ length: 12 }, (_, index) => ({
          id: `019b0000-0000-7000-8000-${String(800 + index).padStart(12, "0")}`,
          action: index % 2 === 0 ? "file.created" : "file.updated",
          actorUserId: userId,
          actorName: "Mock User",
          targetType: "file",
          targetId: fileId,
          metadata: null,
          createdAt: now,
        })),
      );
    }
    if (path === "/api/v1/auth/sessions") return json([]);
    if (path === "/api/v1/auth/me/storage") {
      return json({
        spaceId,
        spaceName: space.name,
        quotaBytes: 10 * 1024 * 1024 * 1024,
        usedBytes: 2 * 1024 * 1024 * 1024,
        reservedBytes: 128 * 1024 * 1024,
        remainingBytes: 8 * 1024 * 1024 * 1024 - 128 * 1024 * 1024,
        fileCount: 128,
        folderCount: 12,
        updatedAt: now,
      });
    }
    if (path === "/api/v1/auth/api-tokens") {
      return json([
        {
          id: "019b0000-0000-7000-8000-000000000911",
          name: "backup-cli",
          tokenPrefix: "cf_backup_1",
          scopes: ["spaces:read", "spaces:write"],
          expiresAt: "2027-06-01T00:00:00Z",
          revokedAt: null,
          lastUsedAt: now,
          createdAt: now,
        },
        {
          id: "019b0000-0000-7000-8000-000000000912",
          name: "old-laptop",
          tokenPrefix: "cf_old_lap",
          scopes: ["spaces:read"],
          expiresAt: null,
          revokedAt: now,
          lastUsedAt: null,
          createdAt: now,
        },
      ]);
    }
    if (path === "/api/v1/shares/public-links") {
      return json([
        {
          id: "019b0000-0000-7000-8000-000000000921",
          kind: "file",
          nodeId: fileId,
          name: "report.txt",
          spaceId,
          spaceName: space.name,
          tokenPrefix: "550e8400-e29",
          token: "550e8400-e29b-41d4-a716-446655440000",
          permission: "read",
          expiresAt: "2026-12-31T00:00:00Z",
          revokedAt: null,
          createdAt: now,
          lastAccessedAt: now,
          passwordProtected: true,
          maxDownloads: 10,
          downloadCount: 2,
          maxViews: 20,
          viewCount: 5,
          pinnedVersionId: null,
          pinnedVersionNo: null,
        },
        {
          id: "019b0000-0000-7000-8000-000000000922",
          kind: "folder",
          nodeId: folderId,
          name: "Projects",
          spaceId,
          spaceName: space.name,
          tokenPrefix: "cfsh_legacy",
          token: null,
          permission: "read",
          expiresAt: null,
          revokedAt: "2026-01-02T00:00:00Z",
          createdAt: now,
          lastAccessedAt: null,
          passwordProtected: false,
          maxDownloads: null,
          downloadCount: 0,
          maxViews: null,
          viewCount: 0,
          pinnedVersionId: null,
          pinnedVersionNo: null,
        },
      ]);
    }
    if (path === `/api/v1/files/${fileId}/versions`) {
      return json([
        {
          id: "019b0000-0000-7000-8000-000000000702",
          fileId,
          versionNo: 2,
          blobId: null,
          sizeBytes: 2048,
          contentType: "text/plain",
          checksumAlgorithm: null,
          checksumValue: null,
          createdBy: userId,
          createdByName: "Mock User",
          createdAt: now,
          source: "upload",
          restoredFromVersionId: null,
          isPinned: false,
          label: null,
          isCurrent: true,
        },
        {
          id: "019b0000-0000-7000-8000-000000000701",
          fileId,
          versionNo: 1,
          blobId: null,
          sizeBytes: 1280,
          contentType: "text/plain",
          checksumAlgorithm: null,
          checksumValue: null,
          createdBy: userId,
          createdByName: "Mock User",
          createdAt: now,
          source: "upload",
          restoredFromVersionId: null,
          isPinned: false,
          label: null,
          isCurrent: false,
        },
      ]);
    }
    if (path === "/api/v1/system/capabilities") {
      return json({
        webdav: { enabled: false },
        rateLimitBackend: "memory",
        multiInstance: false,
        redisConfigured: false,
        totpEnabled: false,
        totpConfigured: false,
      });
    }
    if (path === "/api/v1/system/info") {
      return json({
        name: "cloudfile",
        version: "0.9.0",
        apiVersion: "v1",
        instanceId: "019b0000-0000-7000-8000-000000000900",
      });
    }
    if (path === "/readyz") {
      return json({ status: "ready", database: "ok", storage: "ok" });
    }
    return json({ error: { code: "not_found", message: "resource not found" } }, 404);
  });
}

test.beforeEach(async ({ page }) => {
  await installMockApi(page);
});

test("files page light desktop", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await expect(page.getByText("report.txt")).toBeVisible();
  await expect(page.locator(".upload-drawer")).toBeHidden();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("files-light.png", { fullPage: true });
});

test("files page dark desktop", async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem("cloudfile.appearance", "dark"));
  await page.goto(`/files/space/${spaceId}`);
  await expect(page.getByText("report.txt")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("files-dark.png", { fullPage: true });
});

test("files page tablet 768", async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 1024 });
  await page.goto(`/files/space/${spaceId}`);
  await expect(page.getByText("report.txt")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("files-tablet.png", { fullPage: true });
});

test("search page light desktop", async ({ page }) => {
  await page.goto("/search?q=report");
  await expect(page.getByText("report.txt")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("search-light.png", { fullPage: true });
});

test("favorites page light mobile 390", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/favorites");
  await expect(page.getByText("report.txt")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("favorites-mobile.png", { fullPage: true });
});

test("search page grid desktop", async ({ page }) => {
  await page.goto("/search?q=report");
  await expect(page.getByText("report.txt")).toBeVisible();
  await page.getByRole("button", { name: "网格视图" }).click();
  await expect(page.getByLabel("搜索结果")).toHaveClass(/file-grid/);
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("search-grid-light.png", { fullPage: true });
});

test("activity page light desktop", async ({ page }) => {
  await page.goto("/activity");
  await expect(page.locator(".activity-item").first()).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("activity-light.png", { fullPage: true });
});

test("settings overview light desktop", async ({ page }) => {
  await page.goto("/settings");
  await expect(page.getByRole("heading", { name: "设置" })).toBeVisible();
  await expect(page.getByRole("progressbar", { name: "个人空间用量" })).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("settings-light.png", { fullPage: true });
});

test("details drawer light desktop", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await page.getByRole("button", { name: "更多操作 report.txt" }).click();
  await page.getByRole("menuitem", { name: "详情" }).click();
  const dialog = page.getByRole("dialog", { name: "文件详情" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("tab", { name: "评论" }).click();
  await expect(dialog.getByText("deterministic comment")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("details-light.png", { fullPage: true });
});

test("details versions tab light desktop", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await page.getByRole("button", { name: "更多操作 report.txt" }).click();
  await page.getByRole("menuitem", { name: "详情" }).click();
  const dialog = page.getByRole("dialog", { name: "文件详情" });
  await dialog.getByRole("tab", { name: "版本历史" }).click();
  await expect(dialog.getByText("当前 v2")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("details-versions-light.png", { fullPage: true });
});

test("public links management desktop", async ({ page }) => {
  await page.goto("/shares?tab=public");
  await expect(page.getByText("550e8400-e29b-41d4-a716-446655440000")).toBeVisible();
  await page.getByRole("button", { name: "编辑" }).first().click();
  await expect(page.getByRole("form", { name: "编辑公开链接 report.txt" })).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("public-links-light.png", { fullPage: true });
});

test("api tokens management desktop", async ({ page }) => {
  await page.goto("/settings/tokens");
  await expect(page.getByText("backup-cli")).toBeVisible();
  await page.getByRole("button", { name: /已撤销/ }).click();
  await expect(page.getByText("old-laptop")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("tokens-light.png", { fullPage: true });
});

test("account profile and status desktop", async ({ page }) => {
  await page.goto("/settings/account");
  await expect(page.getByRole("heading", { name: "账户", level: 1 })).toBeVisible();
  await expect(page.getByLabel("显示名称")).toHaveValue("Mock User");
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("account-profile-light.png", { fullPage: true });
});

test("files page grid desktop", async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem("cloudfile.files.view", "grid"));
  await page.goto(`/files/space/${spaceId}`);
  await expect(page.getByText("report.txt")).toBeVisible();
  await page.locator(".file-card").first().hover();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("files-grid-light.png", { fullPage: true });
});

test("settings navigation tabs do not shift when the active page changes", async ({ page }) => {
  await page.goto("/settings");
  await expect(page.getByRole("heading", { name: "设置" })).toBeVisible();
  const nav = page.getByRole("navigation", { name: "设置分类" });
  const labels = ["概览", "账户", "账号安全", "活跃会话", "API Token", "WebDAV", "上传偏好"];
  const readX = async () =>
    Promise.all(
      labels.map(async (label) => {
        const box = await nav.getByRole("link", { name: label }).boundingBox();
        expect(box).not.toBeNull();
        return box!.x;
      }),
    );
  const before = await readX();
  await nav.getByRole("link", { name: "API Token" }).click();
  await expect(page.getByRole("heading", { name: "API Token", level: 1 })).toBeVisible();
  const after = await readX();
  before.forEach((x, index) => {
    expect(Math.abs(after[index]! - x)).toBeLessThan(0.5);
  });
});

test("selecting a file keeps the file list from jumping", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await expect(page.getByText("report.txt")).toBeVisible();
  const table = page.getByRole("table", { name: "目录内容" });
  const before = await table.boundingBox();
  expect(before).not.toBeNull();
  await page.locator(".file-row", { hasText: "report.txt" }).click();
  await expect(page.locator(".files-commandbar")).toHaveClass(/selection-mode/);
  const after = await table.boundingBox();
  expect(after).not.toBeNull();
  expect(Math.abs(after!.y - before!.y)).toBeLessThan(0.5);
});

test("upload queue toggles and closes on outside click", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await expect(page.getByText("report.txt")).toBeVisible();
  const drawer = page.locator(".upload-drawer");
  const topUpload = page.getByRole("button", { name: /^上传$/ });
  await topUpload.click();
  await expect(drawer).toBeVisible();
  await topUpload.click();
  await expect(drawer).toBeHidden();
  await page.getByRole("button", { name: "打开上传队列" }).click();
  await expect(drawer).toBeVisible();
  await page.locator(".app-content").click({ position: { x: 8, y: 8 } });
  await expect(drawer).toBeHidden();
});

test("webdav settings page has no horizontal overflow on 390px mobile", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route("**/api/v1/system/capabilities", (route) =>
    route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        webdav: {
          enabled: true,
          mountPath: "/dav",
          maxUploadBytes: 5368709120,
          tokenScopes: ["spaces:read", "spaces:write"],
          endpoints: {
            me: "/dav/me",
            spaces: "/dav/spaces/{spaceId}",
          },
        },
        rateLimitBackend: "memory",
        multiInstance: false,
        redisConfigured: false,
        totpEnabled: false,
        totpConfigured: false,
      }),
    }),
  );
  await page.goto("/settings/webdav");
  await expect(page.getByRole("heading", { name: "WebDAV 连接", level: 1 })).toBeVisible();
  await expect(page.getByTestId("webdav-me-url")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
});

test("settings nav preserves scroll position on 390px mobile when switching tabs", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/settings");
  const nav = page.getByRole("navigation", { name: "设置分类" });
  await expect(nav).toBeVisible();
  await nav.evaluate((el) => {
    el.scrollLeft = el.scrollWidth;
  });
  const scrolledBefore = await nav.evaluate((el) => el.scrollLeft);
  expect(scrolledBefore).toBeGreaterThan(0);

  const webdavLink = nav.getByRole("link", { name: "WebDAV" });
  await webdavLink.click();
  await expect(page.getByRole("heading", { name: "WebDAV 连接", level: 1 })).toBeVisible();
  await expect(page.getByTestId("webdav-disabled")).toBeVisible();
  await expect(webdavLink).toHaveAttribute("aria-current", "page");

  const metrics = await nav.evaluate((navEl) => {
    const activeEl = navEl.querySelector('[aria-current="page"]')!;
    const navRect = navEl.getBoundingClientRect();
    const activeRect = activeEl.getBoundingClientRect();
    return {
      scrollLeft: navEl.scrollLeft,
      activeLeft: activeRect.left,
      activeRight: activeRect.right,
      navLeft: navRect.left,
      navRight: navRect.right,
    };
  });
  expect(metrics.scrollLeft).toBeGreaterThan(0);
  expect(metrics.activeLeft).toBeGreaterThanOrEqual(metrics.navLeft - 1);
  expect(metrics.activeRight).toBeLessThanOrEqual(metrics.navRight + 1);
});
