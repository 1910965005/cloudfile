import { Link, useRouterState } from "@tanstack/react-router";
import {
  Gauge,
  ScrollText,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Webhook,
} from "lucide-react";
import { useEffect, useRef } from "react";

const links = [
  { to: "/admin/overview", label: "运维总览", icon: Gauge },
  { to: "/admin/quota", label: "配额管理", icon: SlidersHorizontal },
  { to: "/admin/security", label: "账号安全", icon: ShieldCheck },
  { to: "/admin/emergency", label: "应急模式", icon: ShieldAlert },
  { to: "/admin/webhooks", label: "Webhook", icon: Webhook },
  { to: "/admin/audit", label: "审计日志", icon: ScrollText },
] as const;

export function AdminNav() {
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
    <nav ref={navRef} className="admin-nav" aria-label="管理后台导航">
      {links.map((link) => {
        const Icon = link.icon;
        const active = pathname === link.to;
        return (
          <Link
            key={link.to}
            to={link.to}
            className={`admin-tab${active ? " active" : ""}`}
            aria-current={active ? "page" : undefined}
          >
            <Icon size={16} />
            {link.label}
          </Link>
        );
      })}
    </nav>
  );
}
