import { createContext, useContext } from "react";

export interface AppShellActions {
  openUpload: () => void;
  /** Queue files for the current space/folder; returns false when upload is not allowed. */
  enqueueFiles: (files: File[]) => boolean;
}

export const AppShellActionsContext = createContext<AppShellActions>({
  openUpload: () => {},
  enqueueFiles: () => false,
});

export function useAppShellActions(): AppShellActions {
  return useContext(AppShellActionsContext);
}
