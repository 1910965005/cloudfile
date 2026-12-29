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
    if (path === "/api/v1/auth/api-tokens") return json([]);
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
        version: "0.8.1",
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
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("settings-light.png", { fullPage: true });
});

test("details drawer light desktop", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await page.getByRole("button", { name: "report.txt", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "文件详情" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("tab", { name: "评论" }).click();
  await expect(dialog.getByText("deterministic comment")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("details-light.png", { fullPage: true });
});

test("details versions tab light desktop", async ({ page }) => {
  await page.goto(`/files/space/${spaceId}`);
  await page.getByRole("button", { name: "report.txt", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "文件详情" });
  await dialog.getByRole("tab", { name: "版本历史" }).click();
  await expect(dialog.getByText("当前 v2")).toBeVisible();
  await page.evaluate(() => document.fonts?.ready);
  await expect(page).toHaveScreenshot("details-versions-light.png", { fullPage: true });
});
