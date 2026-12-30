import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

const webRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

function readWebFile(relativePath: string): string {
  return readFileSync(resolve(webRoot, relativePath), "utf8");
}

describe("PWA security invariants", () => {
  it("declares installable manifest icons and start URL", () => {
    const manifest = JSON.parse(readWebFile("public/manifest.webmanifest")) as {
      name: string;
      start_url: string;
      display: string;
      background_color: string;
      theme_color: string;
      icons: Array<{ src: string; sizes: string }>;
    };
    expect(manifest.name).toBe("cloudfile");
    expect(manifest.start_url).toBe("/files");
    expect(manifest.display).toBe("standalone");
    expect(manifest.background_color).toBe("#f3f3f3");
    expect(manifest.theme_color).toBe("#0f6cbd");
    expect(manifest.icons.map((icon) => icon.sizes)).toEqual(["192x192", "512x512"]);

    for (const icon of manifest.icons) {
      const bytes = readFileSync(resolve(webRoot, "public", icon.src.replace(/^\//, "")));
      expect(bytes.subarray(0, 8).toString("hex")).toBe("89504e470d0a1a0a");
    }
  });

  it("never caches API, auth, WebDAV, metrics or health responses", () => {
    const worker = readWebFile("public/sw.js");
    expect(worker).toContain('CACHE_NAME = "cloudfile-shell-v1"');
    expect(worker).toContain('url.pathname.startsWith("/api/")');
    expect(worker).toContain('url.pathname.startsWith("/dav/")');
    expect(worker).toContain('url.pathname.startsWith("/metrics")');
    expect(worker).toContain('url.pathname.startsWith("/healthz")');
    expect(worker).toContain('url.pathname.startsWith("/readyz")');
    expect(worker).toContain('url.pathname.startsWith("/login")');
    expect(worker).toContain('url.pathname.startsWith("/device")');
    expect(worker).toContain("if (request.method !== \"GET\" || isSensitiveRequest(request)) return;");
    expect(worker).toContain('caches.match("/index.html")');
    expect(worker).not.toContain("cloudfile_session");
  });

  it("links the manifest from the SPA shell and registers only in production", () => {
    const html = readWebFile("index.html");
    expect(html).toContain('rel="manifest" href="/manifest.webmanifest"');
    expect(html).toContain('rel="icon" type="image/svg+xml" href="/favicon.svg"');
    expect(html).toContain('name="theme-color"');
    expect(html).toContain("cloudfile.appearance");
    expect(html).not.toContain("cloudfile.theme");
    const main = readWebFile("src/main.tsx");
    expect(main).toContain("configurePlatform(createBrowserPlatform())");
    expect(main).toContain("registerServiceWorker()");
    const browser = readWebFile("src/platform/browser.ts");
    expect(browser).toContain("import.meta.env.PROD");
    expect(browser).toContain('navigator.serviceWorker.register("/sw.js")');
  });
});
