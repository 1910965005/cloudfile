import { LayoutGrid, List } from "lucide-react";

import type { FileViewMode } from "../features/files/view-mode";

interface FileViewToggleProps {
  value: FileViewMode;
  onChange: (mode: FileViewMode) => void;
}

export function FileViewToggle({ value, onChange }: FileViewToggleProps) {
  return (
    <div className="view-switch" role="group" aria-label="视图切换">
      <button
        type="button"
        className={value === "list" ? "active" : ""}
        aria-label="列表视图"
        aria-pressed={value === "list"}
        title="列表视图"
        onClick={() => onChange("list")}
      >
        <List size={18} aria-hidden="true" />
      </button>
      <button
        type="button"
        className={value === "grid" ? "active" : ""}
        aria-label="网格视图"
        aria-pressed={value === "grid"}
        title="网格视图"
        onClick={() => onChange("grid")}
      >
        <LayoutGrid size={18} aria-hidden="true" />
      </button>
    </div>
  );
}
