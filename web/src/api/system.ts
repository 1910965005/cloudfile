import { api } from "./client";
import type { components } from "./schema";

export type CapabilitiesResponse = components["schemas"]["CapabilitiesResponse"];

export async function fetchSystemInfo() {
  const { data, response } = await api.GET("/api/v1/system/info");

  if (!response.ok) {
    throw new Error(`API 请求失败（HTTP ${response.status}）`);
  }
  if (!data) {
    throw new Error("API 返回了空响应");
  }

  return data;
}

export async function fetchReadiness() {
  const { data, error, response } = await api.GET("/readyz");
  // A non-ready 503 response still carries the component states.
  const readiness = data ?? error;

  if (!readiness) {
    throw new Error(`就绪检查失败（HTTP ${response.status}）`);
  }

  return readiness;
}

export async function fetchCapabilities(): Promise<CapabilitiesResponse> {
  const { data, response } = await api.GET("/api/v1/system/capabilities");
  if (!response.ok || !data) {
    throw new Error(`能力信息请求失败（HTTP ${response.status}）`);
  }
  return data;
}
