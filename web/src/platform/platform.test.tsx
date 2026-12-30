import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  createBrowserPlatform,
  createFakePlatform,
  configurePlatform,
  getPlatform,
  resetPlatform,
} from "./index";
import { PlatformContextProvider, useCapabilities } from "./react";

afterEach(() => {
  resetPlatform();
  vi.restoreAllMocks();
});

describe("PlatformProvider boundary", () => {
  it("provides browser defaults and minimal web capabilities", () => {
    const platform = getPlatform();
    expect(platform.capabilities.runtime).toBe("web");
    expect(platform.capabilities.serviceWorker).toBe(true);
    expect(platform.capabilities.streamingMedia).toBe(true);
    expect(platform.capabilities.localFileAccess).toBe(false);
    expect(platform.environment.origin()).toBe(window.location.origin);
    expect(platform.media.publicShareUrl("tok")).toBe(
      `${window.location.origin}/s/tok`,
    );
    expect(platform.auth.oidcLoginUrl("dex")).toBe(
      "/api/v1/auth/oidc/dex/login",
    );
  });

  it("routes browser transport and auth through global fetch at call time", async () => {
    const fetchSpy = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(new Response(null, { status: 401 }));
    const platform = createBrowserPlatform();
    const response = await platform.transport.fetch("/healthz");
    expect(response.status).toBe(200);
    expect(fetchSpy).toHaveBeenCalledWith("/healthz", undefined);
    expect(await platform.auth.getSession()).toBeNull();
    expect(String(fetchSpy.mock.calls[1]?.[0])).toContain("/api/v1/auth/me");
  });

  it("allows fake provider injection and restoration", () => {
    const fake = createFakePlatform({
      session: { user: { displayName: "Fake" }, method: "local_admin" },
    });
    configurePlatform(fake);
    expect(getPlatform()).toBe(fake);
    function Probe() {
      const capabilities = useCapabilities();
      return <span>{capabilities.runtime}</span>;
    }
    render(
      <PlatformContextProvider provider={fake}>
        <Probe />
      </PlatformContextProvider>,
    );
    expect(screen.getByText("web")).toBeInTheDocument();
    resetPlatform();
    expect(getPlatform()).not.toBe(fake);
  });
});
