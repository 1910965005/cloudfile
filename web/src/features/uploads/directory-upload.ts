import { createFolder, listEntries, type EntryDto } from "../../api/workspace";
import type { UploadQueueItem } from "./types";

export interface UploadSourceFile {
  file: File;
  directories: string[];
}

export interface UploadSourceSet {
  files: UploadSourceFile[];
  directories: string[][];
}

export interface PrepareUploadResult {
  items: UploadQueueItem[];
  folderCount: number;
  errors: string[];
}

interface FileSystemEntryLike {
  isFile: boolean;
  isDirectory: boolean;
  name: string;
  file?: (success: (file: File) => void, error: (error: unknown) => void) => void;
  createReader?: () => {
    readEntries: (
      success: (entries: FileSystemEntryLike[]) => void,
      error: (error: unknown) => void,
    ) => void;
  };
}

interface DataTransferItemWithEntry {
  webkitGetAsEntry?: () => FileSystemEntryLike | null;
}

function sortedDirectories(paths: Set<string>): string[][] {
  return Array.from(paths)
    .map((path) => path.split("/").filter(Boolean))
    .sort((left, right) => left.length - right.length || left.join("/").localeCompare(right.join("/")));
}

function addDirectoryPrefixes(paths: Set<string>, directories: string[]): void {
  for (let index = 1; index <= directories.length; index += 1) {
    paths.add(directories.slice(0, index).join("/"));
  }
}

export function collectFileSources(files: File[]): UploadSourceSet {
  const directoryPaths = new Set<string>();
  const sources: UploadSourceFile[] = files.map((file) => {
    const relative =
      typeof (file as File & { webkitRelativePath?: string }).webkitRelativePath === "string"
        ? (file as File & { webkitRelativePath?: string }).webkitRelativePath ?? ""
        : "";
    const segments = relative.split("/").filter(Boolean);
    const directories = segments.slice(0, -1);
    addDirectoryPrefixes(directoryPaths, directories);
    return { file, directories };
  });
  return { files: sources, directories: sortedDirectories(directoryPaths) };
}

function readEntryFile(entry: FileSystemEntryLike): Promise<File> {
  return new Promise((resolve, reject) => {
    if (!entry.file) {
      reject(new Error(`无法读取文件 ${entry.name}`));
      return;
    }
    entry.file(resolve, reject);
  });
}

function readAllEntries(entry: FileSystemEntryLike): Promise<FileSystemEntryLike[]> {
  return new Promise((resolve, reject) => {
    if (!entry.createReader) {
      reject(new Error(`无法读取目录 ${entry.name}`));
      return;
    }
    const reader = entry.createReader();
    const all: FileSystemEntryLike[] = [];
    const readNext = () => {
      reader.readEntries(
        (batch) => {
          if (batch.length === 0) {
            resolve(all);
            return;
          }
          all.push(...batch);
          readNext();
        },
        reject,
      );
    };
    readNext();
  });
}

export async function collectUploadSourcesFromDataTransfer(
  dataTransfer: DataTransfer,
): Promise<UploadSourceSet> {
  const items = Array.from(dataTransfer.items ?? []) as DataTransferItemWithEntry[];
  const entries = items
    .map((item) =>
      typeof item.webkitGetAsEntry === "function" ? item.webkitGetAsEntry() : null,
    )
    .filter((entry): entry is FileSystemEntryLike => Boolean(entry));

  if (entries.length === 0) {
    return collectFileSources(Array.from(dataTransfer.files ?? []));
  }

  const directoryPaths = new Set<string>();
  const files: UploadSourceFile[] = [];

  async function walk(entry: FileSystemEntryLike, directoryPath: string[]): Promise<void> {
    if (entry.isFile) {
      const file = await readEntryFile(entry);
      files.push({ file, directories: directoryPath });
      return;
    }
    if (!entry.isDirectory) return;
    const nextPath = [...directoryPath, entry.name];
    addDirectoryPrefixes(directoryPaths, nextPath);
    const children = await readAllEntries(entry);
    for (const child of children) {
      await walk(child, nextPath);
    }
  }

  for (const entry of entries) {
    await walk(entry, []);
  }
  return { files, directories: sortedDirectories(directoryPaths) };
}

export async function prepareUploadSources(input: {
  spaceId: string;
  parentId: string | null;
  files: UploadSourceFile[];
  directories?: string[][];
}): Promise<PrepareUploadResult> {
  const { spaceId, parentId, files } = input;
  const directoryPaths = new Set<string>();
  for (const directory of input.directories ?? []) {
    addDirectoryPrefixes(directoryPaths, directory);
  }
  for (const source of files) {
    addDirectoryPrefixes(directoryPaths, source.directories);
  }

  const folderIds = new Map<string, string | null>();
  folderIds.set("", parentId);
  const children = new Map<string, EntryDto[]>();
  const errors: string[] = [];
  let folderCount = 0;

  async function listChildren(folderId: string | null): Promise<EntryDto[]> {
    const key = folderId ?? "";
    const cached = children.get(key);
    if (cached) return cached;
    const loaded = await listEntries(spaceId, folderId);
    children.set(key, loaded);
    return loaded;
  }

  for (const directory of sortedDirectories(directoryPaths)) {
    const path = directory.join("/");
    const parentPath = directory.slice(0, -1).join("/");
    const folderName = directory[directory.length - 1]!;
    const targetParentId = folderIds.get(parentPath);
    if (targetParentId === undefined) {
      errors.push(`无法创建文件夹“${path}”：上级目录创建失败`);
      continue;
    }
    try {
      const siblings = await listChildren(targetParentId);
      const existing = siblings.find((entry) => entry.name === folderName);
      if (existing) {
        if (existing.kind === "folder") {
          folderIds.set(path, existing.id);
          continue;
        }
        throw new Error(`已存在同名文件“${folderName}”`);
      }
      const created = await createFolder(spaceId, targetParentId, folderName);
      folderIds.set(path, created.id);
      siblings.push({
        id: created.id,
        spaceId: created.spaceId,
        parentId: created.parentId ?? targetParentId,
        kind: "folder",
        name: created.name,
        sizeBytes: null,
        contentType: null,
        createdBy: created.createdBy ?? null,
        createdAt: created.createdAt,
        updatedAt: created.updatedAt,
      });
      folderCount += 1;
    } catch (error) {
      const message = error instanceof Error ? error.message : "创建失败";
      // Another request may have created the folder in the meantime; reuse it.
      try {
        const refreshed = await listEntries(spaceId, targetParentId);
        children.set(targetParentId ?? "", refreshed);
        const existing = refreshed.find(
          (entry) => entry.name === folderName && entry.kind === "folder",
        );
        if (existing) {
          folderIds.set(path, existing.id);
          continue;
        }
      } catch {
        // Fall through to report the original error.
      }
      errors.push(`无法创建文件夹“${path}”：${message}`);
    }
  }

  const items: UploadQueueItem[] = [];
  for (const source of files) {
    const directoryPath = source.directories.join("/");
    const targetParentId = folderIds.get(directoryPath);
    if (targetParentId === undefined) {
      errors.push(`无法上传文件“${source.file.name}”：目标目录创建失败`);
      continue;
    }
    items.push({
      file: source.file,
      spaceId,
      parentId: targetParentId,
      relativePath: directoryPath || undefined,
    });
  }

  return { items, folderCount, errors };
}

export async function prepareUploadFiles(
  spaceId: string,
  parentId: string | null,
  files: File[],
): Promise<PrepareUploadResult> {
  const sources = collectFileSources(files);
  return prepareUploadSources({ spaceId, parentId, ...sources });
}

export async function prepareUploadDataTransfer(
  spaceId: string,
  parentId: string | null,
  dataTransfer: DataTransfer,
): Promise<PrepareUploadResult> {
  const sources = await collectUploadSourcesFromDataTransfer(dataTransfer);
  return prepareUploadSources({ spaceId, parentId, ...sources });
}
