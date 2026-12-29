import { describe, expect, it, vi, afterEach } from "vitest";

import {
  collectFileSources,
  prepareUploadSources,
} from "./directory-upload";
import {
  installF4Fetch,
  jsonResponse,
  mockSpace,
  type MockRequest,
} from "../../test/f4";

function mockFile(name: string, relativePath?: string): File {
  const file = new File(["hello"], name, { type: "text/plain" });
  if (relativePath !== undefined) {
    Object.defineProperty(file, "webkitRelativePath", { value: relativePath });
  }
  return file;
}

function folderDto(id: string, name: string, parentId: string | null) {
  return {
    id,
    tenantId: mockSpace.tenantId,
    spaceId: mockSpace.id,
    parentId,
    name,
    createdBy: null,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
  };
}

function entryDto(id: string, name: string, kind: "file" | "folder") {
  return {
    id,
    spaceId: mockSpace.id,
    parentId: null,
    kind,
    name,
    sizeBytes: kind === "file" ? 5 : null,
    contentType: kind === "file" ? "text/plain" : null,
    createdBy: null,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
  };
}

function folderCreates(calls: MockRequest[]) {
  return calls.filter(
    (call) => call.method === "POST" && call.url.pathname === `/api/v1/spaces/${mockSpace.id}/folders`,
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("directory upload", () => {
  it("collects relative folder paths from a folder file input", () => {
    const sources = collectFileSources([
      mockFile("a.txt", "photos/2026/a.txt"),
      mockFile("b.txt", "photos/b.txt"),
      mockFile("root.txt"),
    ]);
    expect(sources.files.map((source) => source.directories)).toEqual([
      ["photos", "2026"],
      ["photos"],
      [],
    ]);
    expect(sources.directories).toEqual([["photos"], ["photos", "2026"]]);
  });

  it("creates nested folders, queues files with their parent ids and reports folder count", async () => {
    const calls = installF4Fetch(({ url, method, body }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/folder-photos/entries`) {
        return jsonResponse([]);
      }
      if (method === "GET" && url.pathname === `/api/v1/folders/folder-sub/entries`) {
        return jsonResponse([]);
      }
      if (method === "POST" && url.pathname === `/api/v1/spaces/${mockSpace.id}/folders`) {
        const input = body as { name: string; parentId: string | null };
        const id =
          input.name === "photos" ? "folder-photos" : input.name === "sub" ? "folder-sub" : "folder-other";
        return jsonResponse(folderDto(id, input.name, input.parentId), 201);
      }
      return undefined;
    });

    const sources = collectFileSources([mockFile("a.txt", "photos/sub/a.txt")]);
    const result = await prepareUploadSources({
      spaceId: mockSpace.id,
      parentId: null,
      ...sources,
    });

    expect(result.folderCount).toBe(2);
    expect(result.errors).toEqual([]);
    expect(result.items).toHaveLength(1);
    expect(result.items[0]).toMatchObject({
      spaceId: mockSpace.id,
      parentId: "folder-sub",
      relativePath: "photos/sub",
    });
    expect(folderCreates(calls).map((call) => call.body)).toEqual([
      { name: "photos", parentId: null },
      { name: "sub", parentId: "folder-photos" },
    ]);
  });

  it("reuses existing folders and rejects an existing file with the same folder name", async () => {
    installF4Fetch(({ url, method }) => {
      if (method === "GET" && url.pathname === `/api/v1/spaces/${mockSpace.id}/entries`) {
        return jsonResponse([
          entryDto("existing-photos", "photos", "folder"),
          entryDto("existing-file", "report", "file"),
        ]);
      }
      if (method === "GET" && url.pathname === "/api/v1/folders/existing-photos/entries") {
        return jsonResponse([]);
      }
      return undefined;
    });

    const reuse = await prepareUploadSources({
      spaceId: mockSpace.id,
      parentId: null,
      files: [
        {
          file: mockFile("a.txt"),
          directories: ["photos"],
        },
      ],
    });
    expect(reuse.folderCount).toBe(0);
    expect(reuse.errors).toEqual([]);
    expect(reuse.items[0]?.parentId).toBe("existing-photos");

    const conflict = await prepareUploadSources({
      spaceId: mockSpace.id,
      parentId: null,
      files: [
        {
          file: mockFile("a.txt"),
          directories: ["report"],
        },
      ],
    });
    expect(conflict.items).toHaveLength(0);
    expect(conflict.errors.join("；")).toContain("已存在同名文件");
  });
});
