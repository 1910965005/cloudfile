import { api } from "./client";

export async function fetchAuthConfig() {
  const { data, response } = await api.GET("/api/v1/auth/config");

  if (!response.ok || !data) {
    throw new Error(`认证配置请求失败（HTTP ${response.status}）`);
  }

  return data;
}

export async function fetchAuthMe() {
  const { data, response } = await api.GET("/api/v1/auth/me");

  // The SPA renders the login form for anonymous visitors.
  if (response.status === 401) {
    return null;
  }
  if (!response.ok || !data) {
    throw new Error(`当前用户请求失败（HTTP ${response.status}）`);
  }

  return data;
}

export async function loginLocalAdmin(username: string, password: string) {
  const { data, error, response } = await api.POST("/api/v1/auth/local/login", {
    body: { username, password },
  });

  if (!response.ok || !data) {
    const message =
      error && "error" in error
        ? error.error.message
        : `登录失败（HTTP ${response.status}）`;
    throw new Error(message);
  }

  return data;
}

export async function logout() {
  const { response } = await api.POST("/api/v1/auth/logout");

  if (!response.ok) {
    throw new Error(`退出登录失败（HTTP ${response.status}）`);
  }
}

export function oidcLoginUrl(slug: string) {
  return `/api/v1/auth/oidc/${encodeURIComponent(slug)}/login`;
}
