import { createContext, useContext } from "react";

import type { UploadQueueItem } from "../features/uploads/types";

export interface AppShellActions {
  openUpload: () => void;
  /** Queue files for the current space/folder; returns false when upload is not allowed. */
  enqueueFiles: (files: File[]) => boolean;
  /** Queue prepared files (including directory uploads) with explicit parents. */
  enqueueItems: (items: UploadQueueItem[]) => boolean;
}

export const AppShellActionsContext = createContext<AppShellActions>({
  openUpload: () => {},
  enqueueFiles: () => false,
  enqueueItems: () => false,
});

export function useAppShellActions(): AppShellActions {
  return useContext(AppShellActionsContext);
}
