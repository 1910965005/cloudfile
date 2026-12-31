import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { CommentDto, EntryWithMeta, NodeTagsDto, TagDto } from "../api/f3";
import { ToastProvider } from "../app/ToastProvider";
import {
  emptyResponse,
  installF4Fetch,
  jsonResponse,
  mockSpace,
  mockUser,
} from "../test/f4";
import { FileDetailsDrawer } from "./FileDetailsDrawer";

const now = "2026-01-01T00:00:00Z";
const nodeId = "node-1";
const spaceTag: TagDto = {
  id: "tag-1",
  tenantId: mockUser.tenantId,
  spaceId: mockSpace.id,
  ownerUserId: null,
  name: "alpha",
  color: "#0f6cbd",
  createdBy: mockUser.id,
  createdAt: now,
  updatedAt: now,
};
const secondSpaceTag: TagDto = {
  ...spaceTag,
  id: "tag-2",
  name: "beta",
};
const personalTag: TagDto = {
  ...spaceTag,
  id: "tag-3",
  spaceId: null,
  ownerUserId: mockUser.id,
  name: "mine",
};

const entry: EntryWithMeta = {
  id: nodeId,
  kind: "file",
  spaceId: mockSpace.id,
  parentId: null,
  name: "note.txt",
  sizeBytes: 12,
  contentType: "text/plain",
  createdBy: mockUser.id,
  createdAt: now,
  updatedAt: now,
  favorite: false,
  commentCount: 2,
};

function commentsFixture(): CommentDto[] {
  return [
    {
      id: "comment-1",
      nodeId,
      authorId: mockUser.id,
      authorName: mockUser.displayName,
      body: "own comment",
      editedAt: null,
      createdAt: "2026-01-03T00:00:00Z",
      updatedAt: "2026-01-03T00:00:00Z",
    },
    {
      id: "comment-2",
      nodeId,
      authorId: "other-user",
      authorName: "Other User",
      body: "other comment",
      editedAt: null,
      createdAt: "2026-01-04T00:00:00Z",
      updatedAt: "2026-01-04T00:00:00Z",
    },
  ];
}

function renderDrawer(overrides?: Partial<Parameters<typeof FileDetailsDrawer>[0]>) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const onClose = vi.fn();
  const props: Parameters<typeof FileDetailsDrawer>[0] = {
    entry,
    spaceName: mockSpace.name,
    path: [],
    canEdit: true,
    canManageComments: false,
    favoritePending: false,
    downloading: false,
    onToggleFavorite: vi.fn(),
    onClose,
    onPreview: vi.fn(),
    onDownload: vi.fn(),
    onRename: vi.fn(),
    onMove: vi.fn(),
    onDelete: vi.fn(),
    onShare: vi.fn(),
    onCopy: vi.fn(),
    onUploadVersion: vi.fn(),
    onFileRequest: vi.fn(),
    ...overrides,
  };
  const view = render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <FileDetailsDrawer {...props} />
      </ToastProvider>
    </QueryClientProvider>,
  );
  return { ...view, onClose, props };
}

function installDrawerApi(options?: {
  failPersonalTag?: () => boolean;
  failCreateComment?: boolean;
}) {
  let nodeTags: NodeTagsDto = { space: [spaceTag], personal: [] };
  let comments = commentsFixture();
  let failPersonal = false;
  const extraTags: TagDto[] = [];
  const calls = installF4Fetch(({ url, method, body }) => {
    const path = url.pathname;
    if (method === "GET" && path === `/api/v1/nodes/${nodeId}/tags`) {
      return jsonResponse(nodeTags);
    }
    if (method === "GET" && path === `/api/v1/spaces/${mockSpace.id}/tags`) {
      return jsonResponse([spaceTag, secondSpaceTag, ...extraTags.filter((tag) => !tag.ownerUserId)]);
    }
    if (method === "GET" && path === "/api/v1/tags/personal") {
      return jsonResponse([personalTag, ...extraTags.filter((tag) => Boolean(tag.ownerUserId))]);
    }
    if (method === "POST" && path === `/api/v1/spaces/${mockSpace.id}/tags`) {
      const name = (body as { name: string }).name;
      const tag: TagDto = { ...spaceTag, id: `tag-created-${extraTags.length + 1}`, name };
      extraTags.push(tag);
      return jsonResponse(tag, 201);
    }
    if (method === "POST" && path === "/api/v1/tags/personal") {
      const name = (body as { name: string }).name;
      const tag: TagDto = { ...personalTag, id: `tag-created-${extraTags.length + 1}`, name };
      extraTags.push(tag);
      return jsonResponse(tag, 201);
    }
    if (method === "GET" && path === `/api/v1/nodes/${nodeId}/comments`) {
      const limit = Number(url.searchParams.get("limit") ?? "50");
      const offset = Number(url.searchParams.get("offset") ?? "0");
      return jsonResponse({
        items: comments.slice(offset, offset + limit),
        total: comments.length,
        limit,
        offset,
      });
    }
    if (method === "GET" && path === `/api/v1/files/${nodeId}/versions`) {
      return jsonResponse([]);
    }
    if (method === "PUT" && path === `/api/v1/nodes/${nodeId}/tags`) {
      const update = body as { spaceTagIds?: string[]; personalTagIds?: string[] };
      if (
        update.personalTagIds &&
        (options?.failPersonalTag?.() ?? failPersonal)
      ) {
        return jsonResponse(
          { error: { code: "internal_error", message: "update failed" } },
          500,
        );
      }
      const allTags = [spaceTag, secondSpaceTag, personalTag, ...extraTags];
      if (update.spaceTagIds) {
        nodeTags = {
          ...nodeTags,
          space: update.spaceTagIds.map((id) => allTags.find((tag) => tag.id === id)!),
        };
      }
      if (update.personalTagIds) {
        nodeTags = {
          ...nodeTags,
          personal: update.personalTagIds.map(
            (id) => allTags.find((tag) => tag.id === id)!,
          ),
        };
      }
      return jsonResponse(nodeTags);
    }
    if (method === "POST" && path === `/api/v1/nodes/${nodeId}/comments`) {
      if (options?.failCreateComment) {
        return jsonResponse(
          { error: { code: "internal_error", message: "comment failed" } },
          500,
        );
      }
      const comment: CommentDto = {
        id: "comment-3",
        nodeId,
        authorId: mockUser.id,
        authorName: mockUser.displayName,
        body: (body as { body: string }).body,
        editedAt: null,
        createdAt: "2026-01-05T00:00:00Z",
        updatedAt: "2026-01-05T00:00:00Z",
      };
      comments = [...comments, comment];
      return jsonResponse(comment, 201);
    }
    if (method === "PATCH" && path === "/api/v1/comments/comment-1") {
      const update = body as { body: string };
      comments = comments.map((comment) =>
        comment.id === "comment-1"
          ? {
              ...comment,
              body: update.body,
              editedAt: "2026-01-06T00:00:00Z",
              updatedAt: "2026-01-06T00:00:00Z",
            }
          : comment,
      );
      return jsonResponse(comments.find((comment) => comment.id === "comment-1"));
    }
    if (method === "DELETE" && path === "/api/v1/comments/comment-1") {
      comments = comments.filter((comment) => comment.id !== "comment-1");
      return emptyResponse();
    }
    return undefined;
  });
  return {
    calls,
    setFailPersonal: (value: boolean) => {
      failPersonal = value;
    },
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.style.overflow = "";
});

describe("FileDetailsDrawer F4", () => {
  it("uses dialog semantics, traps focus, closes on Escape and restores focus", async () => {
    installDrawerApi();
    const trigger = document.createElement("button");
    trigger.textContent = "open";
    document.body.appendChild(trigger);
    trigger.focus();

    const { unmount, onClose } = renderDrawer();
    const dialog = await screen.findByRole("dialog", { name: "文件详情" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(document.body.style.overflow).toBe("hidden");

    const closeButton = within(dialog).getByRole("button", { name: "关闭文件详情" });
    await waitFor(() => expect(document.activeElement).toBe(closeButton));

    // Open the tags tab lazily so section content and focusable controls exist.
    fireEvent.click(within(dialog).getByRole("tab", { name: "标签" }));
    await within(dialog).findByRole("button", { name: "#beta" });
    const focusable = Array.from(
      dialog.querySelectorAll<HTMLElement>(
        'button:not([disabled]), a[href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
      ),
    );
    const last = focusable.at(-1)!;
    last.focus();
    fireEvent.keyDown(document, { key: "Tab" });
    expect(document.activeElement).toBe(focusable[0]);
    fireEvent.keyDown(document, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(last);

    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);

    unmount();
    expect(document.activeElement).toBe(trigger);
    expect(document.body.style.overflow).toBe("");
    trigger.remove();
  });

  it("optimistically toggles tags, sends group replacement and rolls back failures", async () => {
    const api = installDrawerApi();
    renderDrawer();
    fireEvent.click(screen.getByRole("tab", { name: "标签" }));
    const betaButton = await screen.findByRole("button", { name: "#beta" });
    expect(betaButton).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(betaButton);
    await waitFor(() => expect(betaButton).toHaveAttribute("aria-pressed", "true"));
    await waitFor(() => {
      const put = api.calls.find(
        (call) => call.method === "PUT" && call.url.pathname === `/api/v1/nodes/${nodeId}/tags`,
      );
      expect(put?.body).toEqual({ spaceTagIds: ["tag-1", "tag-2"] });
    });
    await waitFor(() => expect(betaButton).not.toBeDisabled());
    expect(betaButton).toHaveAttribute("aria-pressed", "true");

    // Failure path: optimistic pressed state rolls back and shows the error.
    api.setFailPersonal(true);
    const mineButton = await screen.findByRole("button", { name: "#mine" });
    expect(mineButton).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(mineButton);
    expect((await screen.findAllByText("update failed")).length).toBeGreaterThan(0);
    await waitFor(() => expect(mineButton).not.toBeDisabled());
    expect(mineButton).toHaveAttribute("aria-pressed", "false");
  });

  it("creates a space or personal tag and applies it to the current node immediately", async () => {
    const api = installDrawerApi();
    renderDrawer();
    fireEvent.click(screen.getByRole("tab", { name: "标签" }));
    const input = await screen.findByLabelText("新建空间标签");
    fireEvent.change(input, { target: { value: "gamma" } });
    fireEvent.submit(input.closest("form")!);
    const created = await screen.findByRole("button", { name: "#gamma" });
    await waitFor(() => expect(created).toHaveAttribute("aria-pressed", "true"));
    await waitFor(() => {
      const put = api.calls.find(
        (call) =>
          call.method === "PUT" &&
          call.url.pathname === `/api/v1/nodes/${nodeId}/tags`,
      );
      expect(put?.body).toEqual({ spaceTagIds: ["tag-1", "tag-created-1"] });
    });
    expect(await screen.findByText("已创建并应用标签 #gamma")).toBeInTheDocument();
    expect(screen.getByLabelText("当前节点标签")).toHaveTextContent("#gamma");

    const personalInput = screen.getByLabelText("新建个人标签");
    fireEvent.change(personalInput, { target: { value: "mine-new" } });
    fireEvent.submit(personalInput.closest("form")!);
    await waitFor(() => {
      const puts = api.calls.filter(
        (call) =>
          call.method === "PUT" &&
          call.url.pathname === `/api/v1/nodes/${nodeId}/tags`,
      );
      expect(puts.at(-1)?.body).toEqual({
        personalTagIds: ["tag-3", "tag-created-2"],
      });
    });
    const createdPersonal = await screen.findByRole("button", { name: "#mine-new" });
    await waitFor(() => expect(createdPersonal).toHaveAttribute("aria-pressed", "true"));
  });

  it("paginates comments, edits/deletes with confirmation and preserves failed drafts", async () => {
    const api = installDrawerApi({ failCreateComment: true });
    renderDrawer();
    fireEvent.click(screen.getByRole("tab", { name: "评论" }));
    expect(await screen.findByText("own comment")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "删除评论" })).toBeInTheDocument();

    const commentsGet = api.calls.find(
      (call) =>
        call.method === "GET" && call.url.pathname === `/api/v1/nodes/${nodeId}/comments`,
    );
    expect(commentsGet?.url.searchParams.get("limit")).toBe("50");
    expect(commentsGet?.url.searchParams.get("offset")).toBe("0");

    const sizeSelect = screen.getByLabelText("每页数量");
    expect(Array.from((sizeSelect as HTMLSelectElement).options).map((option) => option.value)).toEqual([
      "20",
      "50",
      "100",
      "200",
    ]);
    fireEvent.change(sizeSelect, { target: { value: "100" } });
    await waitFor(() => {
      const last = api.calls
        .filter(
          (call) =>
            call.method === "GET" &&
            call.url.pathname === `/api/v1/nodes/${nodeId}/comments`,
        )
        .at(-1)!;
      expect(last.url.searchParams.get("limit")).toBe("100");
    });

    // Edit own comment.
    fireEvent.click(screen.getByRole("button", { name: "编辑评论" }));
    const editBox = screen.getByRole("textbox", { name: "编辑评论" });
    fireEvent.change(editBox, { target: { value: "edited own comment" } });
    fireEvent.submit(editBox.closest("form")!);
    await waitFor(() => {
      const patch = api.calls.find((call) => call.method === "PATCH");
      expect(patch?.body).toEqual({ body: "edited own comment" });
    });
    expect(await screen.findByText("edited own comment")).toBeInTheDocument();

    // Hard-delete requires confirmation.
    fireEvent.click(screen.getByRole("button", { name: "删除评论" }));
    const confirm = await screen.findByRole("dialog", { name: "删除评论" });
    expect(within(confirm).getByText(/永久删除且不可恢复/)).toBeInTheDocument();
    expect(within(confirm).getByText(/edited own comment/)).toBeInTheDocument();
    fireEvent.click(within(confirm).getByRole("button", { name: "永久删除" }));
    await waitFor(() => {
      expect(screen.queryByText("edited own comment")).not.toBeInTheDocument();
    });
    expect(
      api.calls.some(
        (call) =>
          call.method === "DELETE" && call.url.pathname === "/api/v1/comments/comment-1",
      ),
    ).toBe(true);

    // Failed comment creation keeps the draft and shows the error.
    const box = screen.getByRole("textbox", { name: "发表评论" });
    fireEvent.change(box, { target: { value: "draft text" } });
    fireEvent.submit(box.closest("form")!);
    expect((await screen.findAllByText("comment failed")).length).toBeGreaterThan(0);
    expect(box).toHaveValue("draft text");
  });

  it("shows tabs, mounts sections lazily and supports keyboard tab navigation", async () => {
    const api = installDrawerApi();
    renderDrawer();
    const dialog = await screen.findByRole("dialog", { name: "文件详情" });
    const overviewTab = within(dialog).getByRole("tab", { name: "概览" });
    const tagsTab = within(dialog).getByRole("tab", { name: "标签" });
    const commentsTab = within(dialog).getByRole("tab", { name: "评论" });
    const versionsTab = within(dialog).getByRole("tab", { name: "版本历史" });

    expect(overviewTab).toHaveAttribute("aria-selected", "true");
    expect(tagsTab).toHaveAttribute("aria-selected", "false");
    expect(
      api.calls.some(
        (call) =>
          call.method === "GET" &&
          (call.url.pathname.endsWith("/tags") || call.url.pathname.endsWith("/comments")),
      ),
    ).toBe(false);

    tagsTab.focus();
    fireEvent.keyDown(tagsTab, { key: "ArrowRight" });
    await waitFor(() => expect(commentsTab).toHaveAttribute("aria-selected", "true"));
    expect(document.activeElement).toBe(commentsTab);
    await waitFor(() =>
      expect(
        api.calls.some(
          (call) => call.method === "GET" && call.url.pathname.endsWith("/comments"),
        ),
      ).toBe(true),
    );

    commentsTab.focus();
    fireEvent.keyDown(commentsTab, { key: "End" });
    await waitFor(() => expect(versionsTab).toHaveAttribute("aria-selected", "true"));
    await waitFor(() =>
      expect(
        api.calls.some(
          (call) => call.method === "GET" && call.url.pathname.endsWith("/versions"),
        ),
      ).toBe(true),
    );

    fireEvent.click(overviewTab);
    await waitFor(() => expect(overviewTab).toHaveAttribute("aria-selected", "true"));
    expect(within(dialog).getByRole("button", { name: "重命名" })).toBeInTheDocument();
  });
});
