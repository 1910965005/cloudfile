import { createContext, useContext, type ReactNode } from "react";

import { getPlatform } from "./index";
import type { PlatformCapabilities, PlatformProvider } from "./types";

const PlatformContext = createContext<PlatformProvider | null>(null);

export function PlatformContextProvider({
  provider,
  children,
}: {
  provider?: PlatformProvider;
  children: ReactNode;
}) {
  return (
    <PlatformContext.Provider value={provider ?? getPlatform()}>
      {children}
    </PlatformContext.Provider>
  );
}

export function usePlatform(): PlatformProvider {
  return useContext(PlatformContext) ?? getPlatform();
}

export function useCapabilities(): PlatformCapabilities {
  return usePlatform().capabilities;
}
