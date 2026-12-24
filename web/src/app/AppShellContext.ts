import { createContext, useContext } from "react";

export interface AppShellActions {
  openUpload: () => void;
}

export const AppShellActionsContext = createContext<AppShellActions>({
  openUpload: () => {},
});

export function useAppShellActions(): AppShellActions {
  return useContext(AppShellActionsContext);
}
