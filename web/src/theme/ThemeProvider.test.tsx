import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { ThemeProvider, useTheme } from "./ThemeProvider";

function ThemeProbe() {
  const { mode, resolvedMode, setMode } = useTheme();
  return (
    <div>
      <span data-testid="state">{`${mode}:${resolvedMode}`}</span>
      <button type="button" onClick={() => setMode("light")}>
        light
      </button>
      <button type="button" onClick={() => setMode("dark")}>
        dark
      </button>
      <button type="button" onClick={() => setMode("system")}>
        system
      </button>
    </div>
  );
}

function stubMatchMedia(matches: boolean) {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }),
  });
}

afterEach(() => {
  window.localStorage.clear();
  document.documentElement.removeAttribute("data-mode");
  document.documentElement.removeAttribute("data-theme");
  document.querySelector('meta[name="theme-color"]')?.remove();
});

describe("ThemeProvider", () => {
  it("supports only light/dark/system, persists choice and updates theme-color", async () => {
    stubMatchMedia(false);
    const meta = document.createElement("meta");
    meta.setAttribute("name", "theme-color");
    document.head.appendChild(meta);

    render(
      <ThemeProvider>
        <ThemeProbe />
      </ThemeProvider>,
    );
    expect(screen.getByTestId("state")).toHaveTextContent("system:light");
    expect(document.documentElement.dataset.mode).toBe("light");
    expect(document.documentElement.dataset.theme).toBeUndefined();
    expect(meta.getAttribute("content")).toBe("#f3f3f3");

    fireEvent.click(screen.getByRole("button", { name: "dark" }));
    await waitFor(() => {
      expect(document.documentElement.dataset.mode).toBe("dark");
    });
    expect(window.localStorage.getItem("cloudfile.appearance")).toBe("dark");
    expect(window.localStorage.getItem("cloudfile.theme")).toBeNull();
    expect(meta.getAttribute("content")).toBe("#1f1f1f");
    expect(screen.getByTestId("state")).toHaveTextContent("dark:dark");
  });

  it("follows system preference when mode is system", () => {
    stubMatchMedia(true);
    window.localStorage.setItem("cloudfile.appearance", "system");
    render(
      <ThemeProvider>
        <ThemeProbe />
      </ThemeProvider>,
    );
    expect(screen.getByTestId("state")).toHaveTextContent("system:dark");
    expect(document.documentElement.dataset.mode).toBe("dark");
  });
});
