import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { FileRequestDto } from "../api/extras";
import { ToastProvider } from "../app/ToastProvider";
import { FileRequestDialog } from "../components/FileRequestDialog";
import { ShareDialog } from "../components/ShareDialog";
import {
  formatAllowedContentTypes,
  getFileRequestStatus,
  resolveAllowedContentTypes,
} from "../file-request-utils";
import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
  type MockRequest,
} from "../test/f4";

const secondSpace = {
  ...mockSpace,
  id: "019b0000-0000-7000-8000-000000000102",
  name: "Team Space",
  kind: "team",
  role: "admin",
};

const sampleFolder = {
  id: "019b0000-0000-7000-8000-000000000201",
  kind: "folder",
  spaceId: mockSpace.id,
  parentId: null,
  name: "收集箱",
  sizeBytes: null,
  contentType: null,
  createdBy: mockUser.id,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
};

function makeFileRequest(overrides: Partial<FileRequestDto> = {}): FileRequestDto {
  return {
    id: "019b0000-0000-7000-8000-000000000801",
    spaceId: mockSpace.id,
    folderId: sampleFolder.id,
    tokenPrefix: "fr_active_1",
    title: "提交发票",
    description: "请上传 PDF 或图片",
    expiresAt: "2099-01-01T00:00:00Z",
    revokedAt: null,
    maxFiles: 10,
    maxTotalBytes: 100 * 1024 * 1024,
    maxFileBytes: 20 * 1024 * 1024,
    allowedContentTypes: ["application/pdf", "image/*"],
    uploadedFiles: 2,
    uploadedBytes: 10 * 1024 * 1024,
    createdBy: mockUser.id,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
    lastUsedAt: null,
    ...overrides,
  };
}

function renderWithProviders(ui: React.ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>{ui}</ToastProvider>
    </QueryClientProvider>,
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("AB-3 file-request-utils", () => {
  it("returns null instead of empty array when no MIME types are configured", () => {
    expect(resolveAllowedContentTypes([], "")).toEqual({ values: null, error: null });
    expect(resolveAllowedContentTypes([], "  , \n ; ")).toEqual({ values: null, error: null });
  });

  it("normalizes, deduplicates, and merges presets with custom MIME patterns", () => {
    const result = resolveAllowedContentTypes(
      ["images", "pdf"],
      "IMAGE/*, application/json\n*/*",
    );
    expect(result).toEqual({
      values: ["image/*", "application/pdf", "application/json", "*"],
      error: null,
    });
  });

  it("rejects invalid MIME patterns", () => {
    const result = resolveAllowedContentTypes([], "image/*, not-a-mime");
    expect(result.values).toBeNull();
    expect(result.error).toContain("not-a-mime");
  });

  it("formats MIME summaries and computes request statuses", () => {
    expect(formatAllowedContentTypes(null)).toBe("不限制");
    expect(formatAllowedContentTypes([])).toBe("不限制");
    expect(formatAllowedContentTypes(["image/*", "application/pdf"])).toBe(
      "image/*、application/pdf",
    );
    expect(
      formatAllowedContentTypes(["a/1", "a/2", "a/3", "a/4"]),
    ).toBe("a/1、a/2、a/3 等 4 项");

    const now = new Date("2027-01-02T00:00:00Z").getTime();
    expect(
      getFileRequestStatus({ revokedAt: null, expiresAt: "2028-01-01T00:00:00Z" }, now),
    ).toBe("active");
    expect(
      getFileRequestStatus({ revokedAt: null, expiresAt: "2026-01-01T00:00:00Z" }, now),
    ).toBe("expired");
    expect(
      getFileRequestStatus(
        { revokedAt: "2026-06-01T00:00:00Z", expiresAt: "2028-01-01T00:00:00Z" },
        now,
      ),
    ).toBe("revoked");
  });
});

describe("AB-3 FileRequestDialog MIME presets and QR code", () => {
  it("omits allowedContentTypes when empty, validates invalid MIME, and opens QR dialog after creation", async () => {
    const calls = installF4Fetch(({ method, url, body }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/file-requests`) {
        return jsonResponse([]);
      }
      if (method === "POST" && url.pathname === `/api/v1/spaces/${mockSpace.id}/file-requests`) {
        const payload = body as Record<string, unknown>;
        return jsonResponse(
          {
            request: makeFileRequest({
              title: String(payload.title ?? ""),
              allowedContentTypes: Array.isArray(payload.allowedContentTypes)
                ? (payload.allowedContentTypes as string[])
                : null,
            }),
            token: "fr_secret_abc",
            path: "/r/fr_secret_abc",
          },
          201,
        );
      }
      return undefined;
    });

    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    const { unmount } = renderWithProviders(
      <FileRequestDialog entry={sampleFolder} spaceId={mockSpace.id} onClose={() => {}} />,
    );

    // Invalid custom MIME shows error and does not POST
    fireEvent.change(screen.getByLabelText("自定义允许的 MIME 类型"), {
      target: { value: "badmime" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建文件请求" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("badmime");
    expect(calls.some((call) => call.method === "POST")).toBe(false);

    // Empty MIME omits allowedContentTypes completely (never sends [])
    fireEvent.change(screen.getByLabelText("自定义允许的 MIME 类型"), {
      target: { value: "" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建文件请求" }));
    expect(await screen.findByTestId("file-request-created")).toBeInTheDocument();
    const firstPost = calls.find((call) => call.method === "POST")!;
    expect(firstPost.body).not.toHaveProperty("allowedContentTypes");

    // Open QR dialog from created view and copy link
    fireEvent.click(screen.getByRole("button", { name: "查看文件请求二维码" }));
    const qrDialog = await screen.findByRole("dialog", { name: "文件请求二维码" });
    expect(within(qrDialog).getByTestId("qr-dialog-url")).toHaveTextContent("/r/fr_secret_abc");
    expect(qrDialog.querySelector("svg")).not.toBeNull();
    fireEvent.click(within(qrDialog).getByRole("button", { name: "复制链接" }));
    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(`${window.location.origin}/r/fr_secret_abc`),
    );

    unmount();

    // Preset + custom MIME sends merged normalized list
    renderWithProviders(
      <FileRequestDialog entry={sampleFolder} spaceId={mockSpace.id} onClose={() => {}} />,
    );
    const presetGroup = screen.getByRole("group", { name: "允许的文件类型预设" });
    fireEvent.click(within(presetGroup).getByLabelText("图片"));
    fireEvent.change(screen.getByLabelText("自定义允许的 MIME 类型"), {
      target: { value: "application/json" },
    });
    fireEvent.click(screen.getByRole("button", { name: "创建文件请求" }));
    expect(await screen.findByTestId("file-request-created")).toBeInTheDocument();
    const posts = calls.filter((call) => call.method === "POST");
    expect(posts[1]?.body).toMatchObject({
      allowedContentTypes: ["image/*", "application/json"],
    });
  });
});

describe("AB-3 /shares?tab=requests File Request Center", () => {
  it("lists requests, switches spaces, revokes with confirmation, and opens creation dialog", async () => {
    let space1Requests = [
      makeFileRequest(),
      makeFileRequest({
        id: "019b0000-0000-7000-8000-000000000802",
        title: "已过期收集",
        tokenPrefix: "fr_expired_2",
        expiresAt: "2020-01-01T00:00:00Z",
        allowedContentTypes: null,
      }),
      makeFileRequest({
        id: "019b0000-0000-7000-8000-000000000803",
        title: "已撤销收集",
        tokenPrefix: "fr_revoked_3",
        revokedAt: "2026-01-02T00:00:00Z",
      }),
    ];
    const space2Requests = [
      makeFileRequest({
        id: "019b0000-0000-7000-8000-000000000804",
        spaceId: secondSpace.id,
        title: "团队资料收集",
        tokenPrefix: "fr_team_4",
      }),
    ];

    const calls = installF4Fetch(({ method, url }: MockRequest) => {
      if (method === "GET" && url.pathname === "/api/v1/spaces") {
        return jsonResponse([mockSpace, secondSpace]);
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/file-requests`) {
        return jsonResponse(space1Requests);
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${secondSpace.id}/file-requests`) {
        return jsonResponse(space2Requests);
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([sampleFolder]);
      }
      if (method === "GET" && url.pathname === `/api/v1/spaces/${secondSpace.id}/entries`) {
        return jsonResponse([{ ...sampleFolder, id: "team-folder-1", spaceId: secondSpace.id, name: "团队目录" }]);
      }
      if (
        method === "DELETE" &&
        url.pathname === "/api/v1/file-requests/019b0000-0000-7000-8000-000000000801"
      ) {
        space1Requests = space1Requests.map((item) =>
          item.id === "019b0000-0000-7000-8000-000000000801"
            ? { ...item, revokedAt: "2027-01-02T00:00:00Z" }
            : item,
        );
        return jsonResponse(space1Requests[0]);
      }
      return undefined;
    });

    renderAppAt("/shares?tab=requests");

    const table = (await screen.findByText("提交发票")).closest("table")!;
    const activeRow = within(table).getByText("提交发票").closest("tr")!;
    const expiredRow = within(table).getByText("已过期收集").closest("tr")!;
    const revokedRow = within(table).getByText("已撤销收集").closest("tr")!;
    expect(within(activeRow).getByText("生效中")).toBeInTheDocument();
    expect(within(activeRow).getByText("application/pdf、image/*")).toBeInTheDocument();
    expect(within(expiredRow).getByText("已过期")).toBeInTheDocument();
    expect(within(expiredRow).getByText("不限制")).toBeInTheDocument();
    expect(within(revokedRow).getByText("已撤销")).toBeInTheDocument();
    expect(within(revokedRow).getByText("application/pdf、image/*")).toBeInTheDocument();

    // Revoke with confirmation
    fireEvent.click(screen.getByRole("button", { name: "撤销文件请求 提交发票" }));
    const confirm = await screen.findByRole("dialog", { name: "撤销文件请求" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确认撤销" }));
    expect(await screen.findByText("文件请求已撤销")).toBeInTheDocument();
    expect(
      calls.some(
        (call) =>
          call.method === "DELETE" &&
          call.url.pathname === "/api/v1/file-requests/019b0000-0000-7000-8000-000000000801",
      ),
    ).toBe(true);

    // Switch space
    fireEvent.change(screen.getByLabelText("选择文件请求空间"), {
      target: { value: secondSpace.id },
    });
    expect(await screen.findByText("团队资料收集")).toBeInTheDocument();

    // Create flow opens folder picker -> FileRequestDialog
    fireEvent.click(screen.getByRole("button", { name: "新建文件请求" }));
    const picker = await screen.findByRole("dialog", { name: "选择接收文件的目标目录" });
    fireEvent.click(await within(picker).findByRole("button", { name: "团队目录" }));
    fireEvent.click(within(picker).getByRole("button", { name: "下一步：配置请求" }));
    expect(await screen.findByRole("dialog", { name: "文件请求“团队目录”" })).toBeInTheDocument();
  });
});

describe("AB-3 QR code integration in PublicLinksManager and ShareDialog", () => {
  it("shows QR button only for public links with plaintext token and opens QrCodeDialog", async () => {
    installF4Fetch(({ method, url }) => {
      if (method === "GET" && url.pathname === "/api/v1/shares/public-links") {
        return jsonResponse([
          {
            id: "link-active",
            kind: "file",
            nodeId: "node-1",
            name: "可扫码文件.txt",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            tokenPrefix: "550e8400-e29",
            token: "550e8400-e29b-41d4-a716-446655440000",
            permission: "read",
            expiresAt: null,
            revokedAt: null,
            createdAt: "2026-01-01T00:00:00Z",
            lastAccessedAt: null,
            passwordProtected: false,
            maxDownloads: null,
            downloadCount: 0,
            maxViews: null,
            viewCount: 0,
            pinnedVersionId: null,
            pinnedVersionNo: null,
          },
          {
            id: "link-legacy",
            kind: "folder",
            nodeId: "node-2",
            name: "旧版文件夹",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            tokenPrefix: "cfsh_legacy",
            token: null,
            permission: "read",
            expiresAt: null,
            revokedAt: null,
            createdAt: "2026-01-01T00:00:00Z",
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
      return undefined;
    });

    renderAppAt("/shares?tab=public");
    expect(await screen.findByText("可扫码文件.txt")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "查看公开链接二维码 旧版文件夹" }),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "查看公开链接二维码 可扫码文件.txt" }));
    const qrDialog = await screen.findByRole("dialog", { name: "公开链接二维码" });
    expect(within(qrDialog).getByTestId("qr-dialog-url")).toHaveTextContent(
      "/s/550e8400-e29b-41d4-a716-446655440000",
    );
    expect(qrDialog.querySelector("svg")).not.toBeNull();
  });

  it("opens QrCodeDialog from ShareDialog after creating a share link", async () => {
    installF4Fetch(({ method, url }) => {
      if (method === "GET" && url.pathname.endsWith("/share-links")) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname.endsWith("/versions")) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname.endsWith("/grants")) {
        return jsonResponse([]);
      }
      if (method === "POST" && url.pathname.endsWith("/share-links")) {
        return jsonResponse(
          {
            id: "share-new-1",
            token: "tok_share_qr_1",
            tokenPrefix: "tok_share_",
          },
          201,
        );
      }
      return undefined;
    });

    renderWithProviders(
      <ShareDialog
        entry={{
          id: "019b0000-0000-7000-8000-000000000301",
          kind: "file",
          spaceId: mockSpace.id,
          parentId: null,
          name: "报告.pdf",
          sizeBytes: 1024,
          contentType: "application/pdf",
          createdBy: mockUser.id,
          createdAt: "2026-01-01T00:00:00Z",
          updatedAt: "2026-01-01T00:00:00Z",
        }}
        onClose={() => {}}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "创建分享链接" }));
    expect(await screen.findByTestId("share-url")).toHaveTextContent("/s/tok_share_qr_1");

    fireEvent.click(screen.getByRole("button", { name: "查看分享二维码" }));
    const qrDialog = await screen.findByRole("dialog", { name: "分享链接二维码" });
    expect(within(qrDialog).getByTestId("qr-dialog-url")).toHaveTextContent("/s/tok_share_qr_1");
    expect(qrDialog.querySelector("svg")).not.toBeNull();
  });
});
