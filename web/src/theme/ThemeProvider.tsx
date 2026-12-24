import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";

export type ThemeName = "fluent" | "material" | "apple";
export type ThemeMode = "light" | "dark" | "system";

const THEME_KEY = "cloudfile.theme";
const MODE_KEY = "cloudfile.mode";
const THEMES: ThemeName[] = ["fluent", "material", "apple"];
const MODES: ThemeMode[] = ["light", "dark", "system"];

interface ThemeContextValue {
  theme: ThemeName;
  mode: ThemeMode;
  resolvedMode: "light" | "dark";
  setTheme: (theme: ThemeName) => void;
  setMode: (mode: ThemeMode) => void;
  cycleMode: () => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

function readStored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  if (typeof window === "undefined") {
    return fallback;
  }
  try {
    const value = window.localStorage.getItem(key);
    return value && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
  } catch {
    return fallback;
  }
}

function systemPrefersDark(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setThemeState] = useState<ThemeName>(() =>
    readStored(THEME_KEY, THEMES, "fluent"),
  );
  const [mode, setModeState] = useState<ThemeMode>(() => readStored(MODE_KEY, MODES, "system"));
  const [systemDark, setSystemDark] = useState(systemPrefersDark);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const handler = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    setSystemDark(media.matches);
    if (typeof media.addEventListener === "function") {
      media.addEventListener("change", handler);
      return () => media.removeEventListener("change", handler);
    }
    return undefined;
  }, []);

  const resolvedMode = mode === "system" ? (systemDark ? "dark" : "light") : mode;

  useEffect(() => {
    if (typeof document === "undefined") {
      return;
    }
    const root = document.documentElement;
    root.dataset.theme = theme;
    root.dataset.mode = resolvedMode;
    root.style.colorScheme = resolvedMode;
    try {
      window.localStorage.setItem(THEME_KEY, theme);
      window.localStorage.setItem(MODE_KEY, mode);
    } catch {
      // Ignore storage failures (private mode / disabled storage).
    }
  }, [theme, mode, resolvedMode]);

  const value = useMemo<ThemeContextValue>(
    () => ({
      theme,
      mode,
      resolvedMode,
      setTheme: (next) => setThemeState(THEMES.includes(next) ? next : "fluent"),
      setMode: (next) => setModeState(MODES.includes(next) ? next : "system"),
      cycleMode: () =>
        setModeState((current) => {
          if (current === "light") return "dark";
          if (current === "dark") return "system";
          return "light";
        }),
    }),
    [theme, mode, resolvedMode],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const context = useContext(ThemeContext);
  if (!context) {
    throw new Error("useTheme must be used within ThemeProvider");
  }
  return context;
}

export const themeLabels: Record<ThemeName, string> = {
  fluent: "Windows Fluent",
  material: "Google Material",
  apple: "Apple HIG",
};

export const modeLabels: Record<ThemeMode, string> = {
  light: "浅色",
  dark: "深色",
  system: "自动",
};
