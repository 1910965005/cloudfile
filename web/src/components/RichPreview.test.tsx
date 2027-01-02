import type { ReactElement } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { PreviewDialog } from "./PreviewDialog";
import { PublicSharePage } from "../pages/PublicSharePage";
import { MAX_TEXT_PREVIEW_BYTES } from "../preview-utils";

function renderWithQuery(ui: ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>{ui}</QueryClientProvider>,
  );
}

describe("AB-2 rich multi-format preview", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("renders video inline stream and shows encoding fallback with download button on error", () => {
    const onDownload = vi.fn();
    renderWithQuery(
      <PreviewDialog
        entries={[
          {
            id: "vid-1",
            name: "demo.mp4",
            contentType: "video/mp4",
            sizeBytes: 2048,
          },
        ]}
        index={0}
        onIndexChange={() => {}}
        onClose={() => {}}
        onDownload={onDownload}
      />,
    );

    const video = screen.getByLabelText("demo.mp4") as HTMLVideoElement;
    expect(video.tagName).toBe("VIDEO");
    expect(video.getAttribute("src")).toContain(
      "/api/v1/files/vid-1/content?disposition=inline",
    );

    fireEvent.error(video);
    expect(
      screen.getByText("浏览器无法播放该视频编码格式，请下载后使用本地播放器观看。"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "下载视频" }));
    expect(onDownload).toHaveBeenCalledTimes(1);
  });

  it("renders PDF iframe with inline URL and open-in-new-tab fallback", () => {
    renderWithQuery(
      <PreviewDialog
        entries={[
          {
            id: "pdf-1",
            name: "manual.pdf",
            contentType: "application/pdf",
            sizeBytes: 4096,
          },
        ]}
        index={0}
        onIndexChange={() => {}}
        onClose={() => {}}
      />,
    );

    const iframe = screen.getByTitle("manual.pdf") as HTMLIFrameElement;
    expect(iframe.getAttribute("src")).toContain(
      "/api/v1/files/pdf-1/content?disposition=inline",
    );
    const link = screen.getByRole("link", { name: "新窗口打开" });
    expect(link).toHaveAttribute("target", "_blank");
    expect(link).toHaveAttribute("rel", "noopener noreferrer");
  });

  it("fetches text/code with 1 MiB Range, displays truncation banner and toggles wrap", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockResolvedValueOnce(
      new Response("line-1\nline-2", {
        status: 206,
        headers: {
          "Content-Type": "text/plain",
          "Content-Range": `bytes 0-${MAX_TEXT_PREVIEW_BYTES - 1}/2097152`,
        },
      }),
    );

    const onDownload = vi.fn();
    renderWithQuery(
      <PreviewDialog
        entries={[
          {
            id: "log-1",
            name: "server.log",
            contentType: "text/plain",
            sizeBytes: 2_097_152,
          },
        ]}
        index={0}
        onIndexChange={() => {}}
        onClose={() => {}}
        onDownload={onDownload}
      />,
    );

    expect(await screen.findByText("line-1")).toBeInTheDocument();
    expect(screen.getByText("line-2")).toBeInTheDocument();
    expect(screen.getByText(/仅预览前 1 MiB/)).toBeInTheDocument();

    const [, init] = fetchSpy.mock.calls[0];
    const headers = new Headers(init?.headers);
    expect(headers.get("Range")).toBe(`bytes=0-${MAX_TEXT_PREVIEW_BYTES - 1}`);

    const wrapButton = screen.getByRole("button", { name: "自动换行" });
    expect(wrapButton).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(wrapButton);
    expect(wrapButton).toHaveAttribute("aria-pressed", "false");

    fireEvent.click(screen.getByRole("button", { name: "下载完整文件" }));
    expect(onDownload).toHaveBeenCalledTimes(1);
  });

  it("renders empty 0-byte text files without requesting Range", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    renderWithQuery(
      <PreviewDialog
        entries={[
          {
            id: "empty-1",
            name: "empty.txt",
            contentType: "text/plain",
            sizeBytes: 0,
          },
        ]}
        index={0}
        onIndexChange={() => {}}
        onClose={() => {}}
      />,
    );

    expect(await screen.findByText("（空文件）")).toBeInTheDocument();
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it("renders HTML/SVG as escaped source text and neutralizes XSS in Markdown", async () => {
    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response("<script>window.__xss = true</script>", { status: 200 }),
      )
      .mockResolvedValueOnce(
        new Response(
          "# Title\n\n[bad](javascript:alert(1))\n\n[ok](https://example.com)\n\n<script>boom()</script>",
          { status: 200 },
        ),
      );

    const { unmount } = renderWithQuery(
      <PreviewDialog
        entries={[
          {
            id: "html-1",
            name: "evil.html",
            contentType: "text/html",
            sizeBytes: 34,
          },
        ]}
        index={0}
        onIndexChange={() => {}}
        onClose={() => {}}
      />,
    );

    expect(await screen.findByText("HTML (源码)")).toBeInTheDocument();
    expect(await screen.findByText("<script>window.__xss = true</script>")).toBeInTheDocument();
    expect(document.querySelector(".preview-text-wrap script")).toBeNull();
    unmount();

    renderWithQuery(
      <PreviewDialog
        entries={[
          {
            id: "md-1",
            name: "doc.md",
            contentType: "text/markdown",
            sizeBytes: 90,
          },
        ]}
        index={0}
        onIndexChange={() => {}}
        onClose={() => {}}
      />,
    );

    expect(await screen.findByRole("heading", { name: "Title" })).toBeInTheDocument();
    const okLink = screen.getByRole("link", { name: "ok" });
    expect(okLink).toHaveAttribute("href", "https://example.com");
    expect(screen.queryByRole("link", { name: "bad" })).not.toBeInTheDocument();
    expect(screen.getByText("bad")).toBeInTheDocument();
    expect(document.querySelector(".preview-markdown script")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "源码" }));
    expect(await screen.findByText("# Title")).toBeInTheDocument();
  });

  it("ignores ArrowRight inside video element but still closes on Escape", () => {
    const onIndexChange = vi.fn();
    const onClose = vi.fn();
    renderWithQuery(
      <PreviewDialog
        entries={[
          { id: "v1", name: "a.mp4", contentType: "video/mp4", sizeBytes: 10 },
          { id: "v2", name: "b.mp4", contentType: "video/mp4", sizeBytes: 10 },
        ]}
        index={0}
        onIndexChange={onIndexChange}
        onClose={onClose}
      />,
    );

    const video = screen.getByLabelText("a.mp4");
    fireEvent.keyDown(video, { key: "ArrowRight" });
    expect(onIndexChange).not.toHaveBeenCalled();

    fireEvent.keyDown(video, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("supports inline preview in PublicSharePage single-file and folder shares", async () => {
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const url = input instanceof Request ? input.url : String(input);
      if (url.endsWith("/api/v1/public/shares/folder-tok")) {
        return new Response(
          JSON.stringify({
            kind: "folder",
            nodeId: "f-root",
            name: "Docs",
            sizeBytes: null,
            contentType: null,
            updatedAt: "2027-01-02T00:00:00Z",
            passwordProtected: false,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (url.includes("/api/v1/public/shares/folder-tok/entries")) {
        if (url.includes("/content")) {
          return new Response("public text body", { status: 200 });
        }
        return new Response(
          JSON.stringify([
            {
              id: "entry-txt",
              kind: "file",
              name: "readme.txt",
              sizeBytes: 16,
              contentType: "text/plain",
              updatedAt: "2027-01-02T00:00:00Z",
            },
          ]),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      return new Response("not found", { status: 404 });
    });

    renderWithQuery(<PublicSharePage token="folder-tok" />);
    const previewButton = await screen.findByRole("button", { name: "预览 readme.txt" });
    fireEvent.click(previewButton);

    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "readme.txt 预览" })).toBeInTheDocument();
    });
    expect(await screen.findByText("public text body")).toBeInTheDocument();
  });
});
