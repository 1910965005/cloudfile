import { Outlet } from "@tanstack/react-router";

import { SettingsNav } from "../components/SettingsNav";

export function SettingsLayout() {
  return (
    <div className="page-stack settings-layout">
      <SettingsNav />
      <Outlet />
    </div>
  );
}
