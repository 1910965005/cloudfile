import { api } from "./client";
import type { components } from "./schema";

export type ApiTokenDto = components["schemas"]["ApiTokenDto"];
export type ApiTokenCreatedResponse = components["schemas"]["ApiTokenCreatedResponse"];

function errorMessage(error: unknown, status: number, prefix: string): string {
  if (typeof error === "object" && error !== null && "error" in error) {
    const detail = (error as { error?: { message?: string } }).error;
    if (detail?.message) {
      return detail.message;
    }
  }
  return `${prefix}（HTTP ${status}）`;
}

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


export async function fetchApiTokens(): Promise<ApiTokenDto[]> {
  const { data, error, response } = await api.GET("/api/v1/auth/api-tokens");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "API Token 列表请求失败"));
  }
  return data;
}

export async function createApiToken(input: {
  name: string;
  scopes: string[];
  expiresAt: string | null;
}): Promise<ApiTokenCreatedResponse> {
  const { data, error, response } = await api.POST("/api/v1/auth/api-tokens", {
    body: {
      name: input.name,
      scopes: input.scopes,
      expiresAt: input.expiresAt,
    },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "创建 API Token 失败"));
  }
  return data;
}

export async function revokeApiToken(tokenId: string): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/auth/api-tokens/{token_id}", {
    params: { path: { token_id: tokenId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "撤销 API Token 失败"));
  }
}
