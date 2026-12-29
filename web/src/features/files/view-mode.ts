import { useEffect, useState } from "react";

export type FileViewMode = "list" | "grid";

export const FILE_VIEW_PREFERENCE_KEY = "cloudfile.files.view";

export function readFileViewMode(): FileViewMode {
  try {
    return window.localStorage.getItem(FILE_VIEW_PREFERENCE_KEY) === "grid"
      ? "grid"
      : "list";
  } catch {
    return "list";
  }
}

export function writeFileViewMode(mode: FileViewMode): void {
  try {
    window.localStorage.setItem(FILE_VIEW_PREFERENCE_KEY, mode);
  } catch {
    // Ignore storage failures.
  }
}

export function useFileViewMode(): [FileViewMode, (mode: FileViewMode) => void] {
  const [mode, setModeState] = useState<FileViewMode>(readFileViewMode);

  function setMode(next: FileViewMode) {
    setModeState(next);
    writeFileViewMode(next);
  }

  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === FILE_VIEW_PREFERENCE_KEY) {
        setModeState(readFileViewMode());
      }
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);

  return [mode, setMode];
}
