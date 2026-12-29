import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  emptyResponse,
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

const activeLinkId = "019b0000-0000-7000-8000-000000000901";
const legacyLinkId = "019b0000-0000-7000-8000-000000000902";
const nodeId = "019b0000-0000-7000-8000-000000000401";

function publicLink(overrides: Record<string, unknown> = {}) {
  return {
    id: activeLinkId,
    kind: "file",
    nodeId,
    name: "公开文件.txt",
    spaceId: mockSpace.id,
    spaceName: mockSpace.name,
    tokenPrefix: "550e8400-e29",
    token: "550e8400-e29b-41d4-a716-446655440000",
    permission: "read",
    expiresAt: null,
    revokedAt: null,
    createdAt: "2026-01-01T00:00:00Z",
    lastAccessedAt: null,
    passwordProtected: true,
    maxDownloads: 10,
    downloadCount: 2,
    maxViews: 5,
    viewCount: 1,
    pinnedVersionId: "v1",
    pinnedVersionNo: 1,
    ...overrides,
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("v0.9 public link management", () => {
  it("copies the original link, edits inline, revokes and restores", async () => {
    const links = [
      publicLink(),
      publicLink({
        id: legacyLinkId,
        name: "旧链接文件夹",
        kind: "folder",
        tokenPrefix: "cfsh_legacy",
        token: null,
        passwordProtected: false,
        pinnedVersionId: null,
        pinnedVersionNo: null,
        revokedAt: "2026-01-02T00:00:00Z",
      }),
    ];
    const calls = installF4Fetch(({ url, method, body }) => {
      if (method === "GET" && url.pathname === "/api/v1/shares/public-links") {
        return jsonResponse(links.map((item) => ({ ...item })));
      }
      if (method === "GET" && url.pathname === `/api/v1/files/${nodeId}/versions`) {
        return jsonResponse([
          {
            id: "v1",
            fileId: nodeId,
            versionNo: 1,
            blobId: "blob-1",
            sizeBytes: 12,
            contentType: "text/plain",
            checksumAlgorithm: "CRC64NVME",
            checksumValue: "abc",
            createdBy: mockUser.id,
            createdByName: mockUser.displayName,
            createdAt: "2026-01-01T00:00:00Z",
            source: "upload",
            restoredFromVersionId: null,
            isPinned: false,
            isCurrent: true,
            label: null,
          },
        ]);
      }
      if (method === "PUT" && url.pathname === `/api/v1/share-links/${activeLinkId}`) {
        const input = body as Record<string, unknown>;
        const target = links.find((item) => item.id === activeLinkId)!;
        Object.assign(target, {
          maxViews: input.maxViews,
          maxDownloads: input.maxDownloads,
          passwordProtected: Boolean(input.password) || (target.passwordProtected && !input.clearPassword),
          revokedAt: input.revoked ? "2026-01-03T00:00:00Z" : null,
        });
        return jsonResponse(target);
      }
      if (method === "PUT" && url.pathname === `/api/v1/share-links/${legacyLinkId}`) {
        const input = body as Record<string, unknown>;
        const target = links.find((item) => item.id === legacyLinkId)!;
        Object.assign(target, {
          revokedAt: input.revoked ? target.revokedAt : null,
        });
        return jsonResponse(target);
      }
      if (method === "DELETE" && url.pathname === `/api/v1/share-links/${activeLinkId}`) {
        Object.assign(links.find((item) => item.id === activeLinkId)!, {
          revokedAt: "2026-01-04T00:00:00Z",
        });
        return emptyResponse();
      }
      if (method === "POST" && url.pathname === `/api/v1/share-links/${legacyLinkId}/rotate-token`) {
        const target = links.find((item) => item.id === legacyLinkId)!;
        Object.assign(target, {
          token: "11111111-2222-4333-8444-555555555555",
          tokenPrefix: "11111111-222",
        });
        return jsonResponse(target);
      }
      return undefined;
    });

    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderAppAt("/shares?tab=public");
    expect(await screen.findByText("公开文件.txt")).toBeInTheDocument();
    expect(screen.getByText(/旧链接无法恢复原链接/)).toBeInTheDocument();
    expect(screen.getByText("已撤销")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: `复制公开链接 公开文件.txt` }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith(`${window.location.origin}/s/550e8400-e29b-41d4-a716-446655440000`));

    const row = screen.getByText("公开文件.txt").closest("tr")!;
    fireEvent.click(within(row).getByRole("button", { name: "编辑" }));
    await waitFor(() => expect(screen.getByLabelText("固定版本")).toHaveTextContent("v1"));
    fireEvent.change(screen.getByLabelText("最大访问次数"), { target: { value: "8" } });
    fireEvent.change(screen.getByLabelText("编辑链接密码"), { target: { value: "newpass" } });
    fireEvent.click(screen.getByRole("button", { name: "保存修改" }));
    await waitFor(() => {
      const put = calls.find((call: MockRequest) => call.method === "PUT" && call.url.pathname.includes(activeLinkId));
      expect(put?.body).toMatchObject({
        maxViews: 8,
        maxDownloads: 10,
        password: "newpass",
        clearPassword: false,
        pinnedVersionId: "v1",
        revoked: false,
      });
    });
    expect(await screen.findByText("公开链接已更新")).toBeInTheDocument();

    const legacyRow = screen.getByText("旧链接文件夹").closest("tr")!;
    fireEvent.click(within(legacyRow).getByRole("button", { name: "恢复" }));
    await waitFor(() => expect(calls.some((call: MockRequest) => call.method === "PUT" && call.url.pathname.includes(legacyLinkId))).toBe(true));

    const row2 = screen.getByText("公开文件.txt").closest("tr")!;
    fireEvent.click(within(row2).getByRole("button", { name: "撤销" }));
    const confirm = await screen.findByRole("dialog", { name: "撤销分享链接" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确认撤销" }));
    expect(await screen.findByText("分享链接已撤销")).toBeInTheDocument();
    await waitFor(() => expect(screen.getAllByText("已撤销").length).toBeGreaterThan(0));

    const legacyRow2 = screen.getByText("旧链接文件夹").closest("tr")!;
    fireEvent.click(within(legacyRow2).getByRole("button", { name: "重新生成" }));
    const rotateConfirm = await screen.findByRole("dialog", { name: "重新生成公开链接" });
    fireEvent.click(within(rotateConfirm).getByRole("button", { name: "重新生成" }));
    await waitFor(() => expect(calls.some((call: MockRequest) => call.method === "POST" && call.url.pathname.includes("rotate-token"))).toBe(true));
    expect(await screen.findByText(/11111111-2222-4333-8444-555555555555/)).toBeInTheDocument();
  });
});

describe("v0.9 API token management", () => {
  it("edits name/expiry inline and folds/purges revoked tokens", async () => {
    const tokens = [
      {
        id: "token-1",
        name: "backup-cli",
        tokenPrefix: "cf_token_1",
        scopes: ["spaces:read"],
        expiresAt: null,
        revokedAt: null,
        lastUsedAt: null,
        createdAt: "2026-01-01T00:00:00Z",
      },
      {
        id: "token-2",
        name: "expired-token",
        tokenPrefix: "cf_token_2",
        scopes: ["spaces:read"],
        expiresAt: "2020-01-01T00:00:00Z",
        revokedAt: null,
        lastUsedAt: null,
        createdAt: "2026-01-01T00:00:00Z",
      },
      {
        id: "token-3",
        name: "revoked-token",
        tokenPrefix: "cf_token_3",
        scopes: ["spaces:read"],
        expiresAt: null,
        revokedAt: "2026-01-02T00:00:00Z",
        lastUsedAt: null,
        createdAt: "2026-01-01T00:00:00Z",
      },
    ];
    const calls = installF4Fetch(({ url, method, body }) => {
      if (method === "GET" && url.pathname === "/api/v1/auth/api-tokens") {
        return jsonResponse(tokens.map((token) => ({ ...token })));
      }
      if (method === "PATCH" && url.pathname === "/api/v1/auth/api-tokens/token-1") {
        const input = body as { name: string; expiresAt: string | null };
        Object.assign(tokens[0]!, input);
        return jsonResponse(tokens[0]);
      }
      if (method === "DELETE" && url.pathname === "/api/v1/auth/api-tokens/token-3/purge") {
        tokens.splice(2, 1);
        return emptyResponse();
      }
      return undefined;
    });

    renderAppAt("/settings/tokens");
    expect(await screen.findByText("backup-cli")).toBeInTheDocument();
    expect(screen.getByText("expired-token")).toBeInTheDocument();
    expect(screen.queryByText("revoked-token")).not.toBeInTheDocument();

    const row = screen.getByText("backup-cli").closest("tr")!;
    fireEvent.click(within(row).getByRole("button", { name: "编辑" }));
    fireEvent.change(screen.getByLabelText("编辑 Token 名称"), { target: { value: "backup-v2" } });
    fireEvent.change(screen.getByLabelText("编辑 Token 有效期"), {
      target: { value: "2030-01-01T10:00" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() => {
      const patch = calls.find((call: MockRequest) => call.method === "PATCH");
      expect(patch?.body).toMatchObject({ name: "backup-v2" });
      expect((patch?.body as { expiresAt: string }).expiresAt).toContain("2030-01-01");
    });
    expect(await screen.findByText("backup-v2")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /已撤销/ }));
    expect(await screen.findByText("revoked-token")).toBeInTheDocument();
    const revokedRow = screen.getByText("revoked-token").closest("tr")!;
    fireEvent.click(within(revokedRow).getByRole("button", { name: "删除" }));
    const confirm = await screen.findByRole("dialog", { name: "永久删除 API Token" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确认删除" }));
    expect(await screen.findByText("API Token 已删除")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText("revoked-token")).not.toBeInTheDocument());
  });
});

describe("v0.9 profile/status and personal storage", () => {
  it("edits display name and status templates/fallback and removes avatar", async () => {
    const user = {
      ...mockUser,
      avatarUrl: `/api/v1/users/${mockUser.id}/avatar?v=1`,
      avatarUpdatedAt: "2026-01-01T00:00:00Z",
      statusEmoji: null,
      statusText: null,
    };
    const calls = installF4Fetch(({ url, method, body }) => {
      if (method === "GET" && url.pathname === "/api/v1/auth/me") {
        return jsonResponse({
          user,
          method: "local_admin",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      if (method === "PUT" && url.pathname === "/api/v1/auth/me/profile") {
        const input = body as { displayName: string; statusEmoji: string | null; statusText: string | null };
        Object.assign(user, input);
        return jsonResponse({
          user: { ...user },
          method: "local_admin",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      if (method === "DELETE" && url.pathname === "/api/v1/auth/me/avatar") {
        user.avatarUrl = null as unknown as string;
        user.avatarUpdatedAt = null as unknown as string;
        return jsonResponse({
          user: { ...user },
          method: "local_admin",
          sessionId: null,
          emergencyModeId: null,
        });
      }
      return undefined;
    });

    renderAppAt("/settings/account");
    expect(await screen.findByRole("heading", { name: "账户", level: 1 })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("显示名称"), { target: { value: "New Name" } });
    fireEvent.click(screen.getByRole("button", { name: /会议中/ }));
    expect(screen.getByLabelText("状态 emoji")).toHaveValue("📅");
    expect(screen.getByLabelText("状态文字")).toHaveValue("会议中");
    fireEvent.click(screen.getByRole("button", { name: "保存资料" }));
    await waitFor(() => {
      const put = calls.find((call: MockRequest) => call.method === "PUT" && call.url.pathname === "/api/v1/auth/me/profile");
      expect(put?.body).toEqual({
        displayName: "New Name",
        statusEmoji: "📅",
        statusText: "会议中",
      });
    });
    expect(await screen.findByText("个人资料已保存")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "移除头像" }));
    const confirm = await screen.findByRole("dialog", { name: "移除头像" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确认移除" }));
    await waitFor(() => expect(calls.some((call: MockRequest) => call.method === "DELETE" && call.url.pathname === "/api/v1/auth/me/avatar")).toBe(true));
    expect(await screen.findByText(/已移除头像/)).toBeInTheDocument();
  });

  it("shows personal storage usage in settings and files page", async () => {
    const calls = installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/auth/me/storage") {
        return jsonResponse({
          spaceId: mockSpace.id,
          spaceName: mockSpace.name,
          quotaBytes: 1000,
          usedBytes: 250,
          reservedBytes: 50,
          remainingBytes: 700,
          fileCount: 3,
          folderCount: 2,
          updatedAt: "2026-01-01T00:00:00Z",
        });
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt("/settings");
    expect(await screen.findByText("个人空间用量")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("progressbar", { name: "个人空间用量" })).toHaveAttribute("aria-valuenow", "30"));
    expect(screen.getAllByText(/文件 3 个/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/文件夹 2 个/).length).toBeGreaterThan(0);
    expect(calls.some((call: MockRequest) => call.url.pathname === "/api/v1/auth/me/storage")).toBe(true);
  });
});
