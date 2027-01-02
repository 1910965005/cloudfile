import { Link, useRouterState } from "@tanstack/react-router";
import {
  Gauge,
  ScrollText,
  ShieldAlert,
  ShieldCheck,
  SlidersHorizontal,
  Webhook,
} from "lucide-react";

const links = [
  { to: "/admin/overview", label: "运维总览", icon: Gauge },
  { to: "/admin/quota", label: "配额管理", icon: SlidersHorizontal },
  { to: "/admin/security", label: "账号安全", icon: ShieldCheck },
  { to: "/admin/emergency", label: "应急模式", icon: ShieldAlert },
  { to: "/admin/webhooks", label: "Webhook", icon: Webhook },
  { to: "/admin/audit", label: "审计日志", icon: ScrollText },
] as const;

export function AdminNav() {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  return (
    <nav className="admin-nav" aria-label="管理后台导航">
      {links.map((link) => {
        const Icon = link.icon;
        const active = pathname === link.to;
        return (
          <Link
            key={link.to}
            to={link.to}
            className={`admin-tab${active ? " active" : ""}`}
          >
            <Icon size={16} />
            {link.label}
          </Link>
        );
      })}
    </nav>
  );
}
