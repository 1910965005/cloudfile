import { getPlatform } from "../platform";

export class ApiRequestError extends Error {
  status: number;
  code: string | null;

  constructor(message: string, status: number, code: string | null = null) {
    super(message);
    this.name = "ApiRequestError";
    this.status = status;
    this.code = code;
  }
}

export function apiUrl(path: string): string {
  // jsdom Request construction requires an absolute URL; browsers work with
  // either, so resolve against the active platform origin.
  return getPlatform().media.mediaUrl(path);
}

export function messageFromPayload(payload: unknown, status: number, prefix: string): string {
  if (typeof payload === "object" && payload !== null && "error" in payload) {
    const detail = (payload as { error?: { message?: string } }).error;
    if (detail?.message) return detail.message;
  }
  return `${prefix}（HTTP ${status}）`;
}

export function errorCodeFromPayload(payload: unknown): string | null {
  if (typeof payload === "object" && payload !== null && "error" in payload) {
    const detail = (payload as { error?: { code?: string } }).error;
    return detail?.code ?? null;
  }
  return null;
}

export async function parseJsonResponse(response: Response): Promise<unknown> {
  const text = await response.text();
  if (!text) return null;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}

export async function requestJson<T>(
  path: string,
  init: RequestInit | undefined,
  prefix: string,
): Promise<T> {
  const response = await getPlatform().transport.fetch(apiUrl(path), init);
  const payload = await parseJsonResponse(response);
  if (!response.ok) {
    throw new ApiRequestError(
      messageFromPayload(payload, response.status, prefix),
      response.status,
      errorCodeFromPayload(payload),
    );
  }
  return payload as T;
}

export async function requestVoid(
  path: string,
  init: RequestInit | undefined,
  prefix: string,
  allowStatuses: number[] = [],
): Promise<void> {
  const response = await getPlatform().transport.fetch(apiUrl(path), init);
  if (response.ok || allowStatuses.includes(response.status)) {
    return;
  }
  const payload = await parseJsonResponse(response);
  throw new ApiRequestError(
    messageFromPayload(payload, response.status, prefix),
    response.status,
    errorCodeFromPayload(payload),
  );
}
