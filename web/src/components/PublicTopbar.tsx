import type { ReactNode } from "react";

import { BrandMark } from "./BrandMark";

interface PublicTopbarProps {
  label: string;
  icon?: ReactNode;
}

export function PublicTopbar({ label, icon }: PublicTopbarProps) {
  return (
    <header className="public-share-topbar">
      <div className="brand">
        <BrandMark className="brand-mark" />
        <span>cloudfile</span>
      </div>
      <span className="role-pill">
        {icon}
        {label}
      </span>
    </header>
  );
}
