import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installF4Fetch,
  jsonResponse,
  renderAppAt,
} from "../test/f4";

afterEach(() => {
  vi.unstubAllGlobals();
  window.localStorage.clear();
  window.history.replaceState({}, "", "/");
});

describe("settings navigation and subpages", () => {
  it("moves dynamic sections to subpages and keeps overview cards aligned", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === "/api/v1/auth/api-tokens") {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/auth/sessions") {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === "/api/v1/auth/me/storage") {
        return jsonResponse({
          spaceId: "space-1",
          spaceName: "个人空间",
          quotaBytes: 1000,
          usedBytes: 100,
          reservedBytes: 0,
          remainingBytes: 900,
          fileCount: 1,
          folderCount: 1,
          updatedAt: "2026-01-01T00:00:00Z",
        });
      }
      return undefined;
    });

    renderAppAt("/settings");
    expect(await screen.findByRole("heading", { name: "设置" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "设置分类" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "个人空间用量" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "创建 Token" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "保存偏好" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("link", { name: "管理 API Token" }));
    await waitFor(() => expect(window.location.pathname).toBe("/settings/tokens"));
    expect(
      await screen.findByRole("heading", { name: "API Token", level: 1 }),
    ).toBeInTheDocument();
    await waitFor(() => {
      const nav = screen.getByRole("navigation", { name: "设置分类" });
      const active = within(nav)
        .getAllByRole("link")
        .filter((link) => link.getAttribute("aria-current") === "page");
      expect(active).toHaveLength(1);
      expect(active[0]).toHaveAccessibleName("API Token");
      expect(within(nav).getByRole("link", { name: "概览" })).not.toHaveAttribute(
        "aria-current",
      );
    });
    expect(screen.getByRole("button", { name: "创建 Token" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("link", { name: "活跃会话" }));
    await waitFor(() => expect(window.location.pathname).toBe("/settings/sessions"));
    expect(
      await screen.findByRole("heading", { name: "活跃会话", level: 1 }),
    ).toBeInTheDocument();
    expect(screen.getByText("撤销其他会话")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("link", { name: "上传偏好" }));
    await waitFor(() => expect(window.location.pathname).toBe("/settings/uploads"));
    expect(
      await screen.findByRole("heading", { name: "上传偏好", level: 1 }),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("默认上传方式")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("link", { name: "账户" }));
    await waitFor(() => expect(window.location.pathname).toBe("/settings/account"));
    expect(
      await screen.findByRole("heading", { name: "账户", level: 1 }),
    ).toBeInTheDocument();
    expect(screen.getAllByText("Mock User").length).toBeGreaterThan(0);
    const nav = screen.getByRole("navigation", { name: "设置分类" });
    const active = within(nav)
      .getAllByRole("link")
      .filter((link) => link.getAttribute("aria-current") === "page");
    expect(active).toHaveLength(1);
    expect(active[0]).toHaveAccessibleName("账户");
    expect(within(nav).getByRole("link", { name: "概览" })).not.toHaveAttribute(
      "aria-current",
    );
  });
});
