export type PlatformRuntime = "web" | "tauri";

export interface PlatformCapabilities {
  localFileAccess: boolean;
  offline: boolean;
  nativeSave: boolean;
  nativeDragDrop: boolean;
  streamingMedia: boolean;
  backgroundSync: boolean;
  notifications: boolean;
  serviceWorker: boolean;
  runtime: PlatformRuntime;
}

export interface PlatformTransport {
  fetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response>;
}

export interface PlatformAuth {
  getAuthConfig(): Promise<unknown>;
  getSession(): Promise<unknown | null>;
  localLogin(username: string, password: string): Promise<unknown>;
  logout(): Promise<void>;
  oidcLoginUrl(slug: string): string;
  lookupDeviceAuthorization(userCode: string): Promise<unknown>;
  approveDeviceAuthorization(userCode: string): Promise<string>;
  denyDeviceAuthorization(userCode: string): Promise<string>;
}

export interface PlatformEnvironment {
  runtime: PlatformRuntime;
  origin(): string;
  baseUrl(): string;
  serviceWorkerEnabled(): boolean;
  registerServiceWorker(): void;
}

export interface PlatformFiles {
  openExternal(url: string): void;
}

export interface PlatformMedia {
  mediaUrl(path: string): string;
  publicShareUrl(token: string): string;
  publicShareDownloadUrl(token: string): string;
}

export interface PlatformProvider {
  transport: PlatformTransport;
  auth: PlatformAuth;
  capabilities: PlatformCapabilities;
  environment: PlatformEnvironment;
  files: PlatformFiles;
  media: PlatformMedia;
}
