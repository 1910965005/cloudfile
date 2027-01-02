import { Link, useRouterState } from "@tanstack/react-router";
import { useEffect, useRef } from "react";

const links = [
  { to: "/settings", label: "概览", exact: true },
  { to: "/settings/account", label: "账户" },
  { to: "/settings/security", label: "账号安全" },
  { to: "/settings/sessions", label: "活跃会话" },
  { to: "/settings/tokens", label: "API Token" },
  { to: "/settings/webdav", label: "WebDAV" },
  { to: "/settings/uploads", label: "上传偏好" },
] as const;

export function SettingsNav() {
  const navRef = useRef<HTMLElement>(null);
  const rawPathname = useRouterState({ select: (state) => state.location.pathname });
  const pathname =
    rawPathname.length > 1 ? rawPathname.replace(/\/+$/, "") : rawPathname;

  useEffect(() => {
    const activeEl = navRef.current?.querySelector<HTMLElement>(
      '[aria-current="page"], .active',
    );
    if (activeEl && typeof activeEl.scrollIntoView === "function") {
      activeEl.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  }, [pathname]);

  return (
    <nav ref={navRef} className="settings-nav" aria-label="设置分类">
      {links.map((link) => {
        const active =
          "exact" in link && link.exact
            ? pathname === link.to
            : pathname === link.to || pathname.startsWith(`${link.to}/`);
        return (
          <Link
            key={link.to}
            to={link.to}
            activeOptions={{ exact: "exact" in link && link.exact === true }}
            className={`settings-nav-link${active ? " active" : ""}`}
            aria-current={active ? "page" : undefined}
          >
            {link.label}
          </Link>
        );
      })}
    </nav>
  );
}
