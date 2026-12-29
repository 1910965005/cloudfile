export interface UploadQueueItem {
  file: File;
  spaceId: string;
  parentId: string | null;
  relativePath?: string;
}
