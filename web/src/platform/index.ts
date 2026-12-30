import { createBrowserPlatform } from "./browser";
import type { PlatformProvider } from "./types";

export type * from "./types";
export { createBrowserPlatform } from "./browser";
export { createFakePlatform } from "./fake";

let activePlatform: PlatformProvider = createBrowserPlatform();

export function configurePlatform(provider: PlatformProvider): void {
  activePlatform = provider;
}

export function getPlatform(): PlatformProvider {
  return activePlatform;
}

export function resetPlatform(): void {
  activePlatform = createBrowserPlatform();
}
