export interface SyncNotice {
  spaceId?: string;
  seq?: number;
  resetRequired?: boolean;
  reason?: string;
}

interface SyncEventHandlers {
  onChange?: (notice: SyncNotice) => void;
  onAccessChanged?: () => void;
  onResync?: () => void;
}

function parseNotice(event: Event): SyncNotice | null {
  try {
    return JSON.parse((event as MessageEvent<string>).data) as SyncNotice;
  } catch {
    return null;
  }
}

/**
 * Subscribe to lightweight SSE sync hints. Notifications are only wake-up
 * hints; components invalidate/refetch queries and the server remains the
 * source of truth. Falls back to no-op when EventSource is unavailable.
 */
export function connectSyncEvents(handlers: SyncEventHandlers): () => void {
  if (typeof EventSource === "undefined") {
    return () => {};
  }
  const source = new EventSource("/api/v1/sync/events");
  const handleChange = (event: Event) => {
    const notice = parseNotice(event);
    if (notice) {
      handlers.onChange?.(notice);
    }
  };
  const handleAccess = () => handlers.onAccessChanged?.();
  const handleResync = () => handlers.onResync?.();
  source.addEventListener("change", handleChange);
  source.addEventListener("access_changed", handleAccess);
  source.addEventListener("resync", handleResync);
  return () => {
    source.removeEventListener("change", handleChange);
    source.removeEventListener("access_changed", handleAccess);
    source.removeEventListener("resync", handleResync);
    source.close();
  };
}
