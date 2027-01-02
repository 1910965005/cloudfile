import { useQuery } from "@tanstack/react-query";
import { Link, Outlet } from "@tanstack/react-router";
import { ShieldAlert } from "lucide-react";

import { fetchAuthMe } from "../api/auth";
import { AdminNav } from "../components/AdminNav";

export function AdminLayout() {
  const authMe = useQuery({ queryKey: ["auth-me"], queryFn: fetchAuthMe });

  if (authMe.isPending) {
    return (
      <section className="page-stack">
        <p className="settings-note">正在验证权限…</p>
      </section>
    );
  }

  if (!authMe.data?.user.isPlatformAdmin) {
    return (
      <div className="empty-state">
        <div className="empty-icon" aria-hidden="true">
          <ShieldAlert size={30} />
        </div>
        <h2>需要平台管理员权限</h2>
        <p>当前账户无权访问管理后台。</p>
        <Link className="button primary" to="/files">
          返回文件
        </Link>
      </div>
    );
  }

  return (
    <div className="page-stack admin-layout">
      <AdminNav />
      <Outlet />
    </div>
  );
}
