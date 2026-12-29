import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
  renderAppAt,
} from "../test/f4";

const sharedFolderId = "019b0000-0000-7000-8000-000000000701";

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("share origin navigation", () => {
  it("keeps the Shares sidebar item active when opening a received shared folder", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/shares/received") {
        return jsonResponse([
          {
            kind: "folder",
            nodeId: sharedFolderId,
            name: "共享项目",
            spaceId: mockSpace.id,
            spaceName: mockSpace.name,
            parentId: null,
            sizeBytes: null,
            contentType: null,
            permission: "viewer",
            granteeType: "user",
            granteeId: mockUser.id,
            updatedAt: "2026-01-02T00:00:00Z",
          },
        ]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${sharedFolderId}/entries`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/${sharedFolderId}/path`) {
        return jsonResponse([]);
      }
      return undefined;
    });

    renderAppAt("/shares?tab=received");
    expect(await screen.findByRole("heading", { name: "共享" })).toBeInTheDocument();
    expect(await screen.findByText("共享项目")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("link", { name: "打开" }));
    await waitFor(() => {
      expect(window.location.pathname).toContain(`/folder/${sharedFolderId}`);
      expect(window.location.search).toContain("from=shares");
    });

    const sharesLink = screen.getByRole("link", { name: "共享" });
    const filesLink = screen.getByRole("link", { name: "文件" });
    await waitFor(() => expect(sharesLink).toHaveClass("active"));
    expect(filesLink).not.toHaveClass("active");
    expect(screen.getByText("正在从“共享”页面浏览内容")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "返回共享" })).toBeInTheDocument();
  });
});
