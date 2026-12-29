import { api } from "./client";
import type { components } from "./schema";

export type ApiTokenDto = components["schemas"]["ApiTokenDto"];
export type ApiTokenCreatedResponse = components["schemas"]["ApiTokenCreatedResponse"];
export type ApiTokenUpdateRequest = components["schemas"]["ApiTokenUpdateRequest"];
export type ProfileUpdateRequest = components["schemas"]["ProfileUpdateRequest"];
export type AvatarUploadRequest = components["schemas"]["AvatarUploadRequest"];
export type PersonalStorageDto = components["schemas"]["PersonalStorageDto"];
export type UserDto = components["schemas"]["UserDto"];
export type AuthMeResponse = components["schemas"]["AuthMeResponse"];
export type TotpStatusResponse = components["schemas"]["TotpStatusResponse"];
export type TotpSetupResponse = components["schemas"]["TotpSetupResponse"];
export type TotpEnableResponse = components["schemas"]["TotpEnableResponse"];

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

export async function verifyMfa(code: string): Promise<AuthMeResponse> {
  const { data, error, response } = await api.POST("/api/v1/auth/mfa/verify", {
    body: { code },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "二次验证失败"));
  }
  return data;
}

export async function fetchTotpStatus(): Promise<TotpStatusResponse> {
  const { data, error, response } = await api.GET("/api/v1/auth/totp");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "读取 TOTP 状态失败"));
  }
  return data;
}

export async function setupTotp(): Promise<TotpSetupResponse> {
  const { data, error, response } = await api.POST("/api/v1/auth/totp/setup");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "开始设置 TOTP 失败"));
  }
  return data;
}

export async function enableTotp(code: string): Promise<TotpEnableResponse> {
  const { data, error, response } = await api.POST("/api/v1/auth/totp/enable", {
    body: { code },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "启用 TOTP 失败"));
  }
  return data;
}

export async function disableTotp(code: string): Promise<void> {
  const { error, response } = await api.POST("/api/v1/auth/totp/disable", {
    body: { code },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "关闭 TOTP 失败"));
  }
}

export async function resetUserTotp(userId: string, reason: string): Promise<void> {
  const { error, response } = await api.POST(
    "/api/v1/admin/users/{user_id}/totp/reset",
    {
      params: { path: { user_id: userId } },
      body: { reason },
    },
  );
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "重置用户 TOTP 失败"));
  }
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

export async function updateApiToken(
  tokenId: string,
  input: ApiTokenUpdateRequest,
): Promise<ApiTokenDto> {
  const { data, error, response } = await api.PATCH("/api/v1/auth/api-tokens/{token_id}", {
    params: { path: { token_id: tokenId } },
    body: input,
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "更新 API Token 失败"));
  }
  return data;
}

export async function purgeApiToken(tokenId: string): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/auth/api-tokens/{token_id}/purge", {
    params: { path: { token_id: tokenId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "删除 API Token 失败"));
  }
}

export async function updateProfile(input: ProfileUpdateRequest): Promise<AuthMeResponse> {
  const { data, error, response } = await api.PUT("/api/v1/auth/me/profile", {
    body: input,
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "保存个人资料失败"));
  }
  return data;
}

export async function uploadAvatar(input: AvatarUploadRequest): Promise<AuthMeResponse> {
  const { data, error, response } = await api.PUT("/api/v1/auth/me/avatar", {
    body: input,
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "上传头像失败"));
  }
  return data;
}

export async function deleteAvatar(): Promise<AuthMeResponse> {
  const { data, error, response } = await api.DELETE("/api/v1/auth/me/avatar");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "移除头像失败"));
  }
  return data;
}

export async function fetchPersonalStorage(): Promise<PersonalStorageDto> {
  const { data, error, response } = await api.GET("/api/v1/auth/me/storage");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "个人空间用量请求失败"));
  }
  return data;
}

export type DeviceLookupResponse = components["schemas"]["DeviceLookupResponse"];

export async function lookupDeviceAuthorization(
  userCode: string,
): Promise<DeviceLookupResponse> {
  const { data, error, response } = await api.GET("/api/v1/auth/device", {
    params: { query: { user_code: userCode } },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "读取设备授权请求失败"));
  }
  return data;
}

export async function approveDeviceAuthorization(userCode: string): Promise<string> {
  const { data, error, response } = await api.POST("/api/v1/auth/device/approve", {
    body: { userCode },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "批准设备登录失败"));
  }
  return data.status;
}

export async function denyDeviceAuthorization(userCode: string): Promise<string> {
  const { data, error, response } = await api.POST("/api/v1/auth/device/deny", {
    body: { userCode },
  });
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "拒绝设备登录失败"));
  }
  return data.status;
}

export type SessionDto = components["schemas"]["SessionDto"];

export async function fetchSessions(): Promise<SessionDto[]> {
  const { data, error, response } = await api.GET("/api/v1/auth/sessions");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "读取活跃会话失败"));
  }
  return data;
}

export async function revokeSession(sessionId: string): Promise<void> {
  const { error, response } = await api.DELETE("/api/v1/auth/sessions/{session_id}", {
    params: { path: { session_id: sessionId } },
  });
  if (!response.ok) {
    throw new Error(errorMessage(error, response.status, "撤销会话失败"));
  }
}

export async function revokeOtherSessions(): Promise<number> {
  const { data, error, response } = await api.POST("/api/v1/auth/sessions/revoke-others");
  if (!response.ok || !data) {
    throw new Error(errorMessage(error, response.status, "撤销其他会话失败"));
  }
  return data.revokedCount;
}
