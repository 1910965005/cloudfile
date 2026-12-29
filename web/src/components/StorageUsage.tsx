import { useQuery } from "@tanstack/react-query";
import { HardDrive, RefreshCw } from "lucide-react";

import { fetchPersonalStorage } from "../api/auth";
import { formatBytes } from "../format";

interface StorageUsageProps {
  compact?: boolean;
}

export function StorageUsage({ compact = false }: StorageUsageProps) {
  const query = useQuery({
    queryKey: ["personal-storage"],
    queryFn: fetchPersonalStorage,
    retry: false,
  });

  if (query.isPending) {
    return (
      <div className={`storage-usage${compact ? " compact" : ""}`} aria-live="polite">
        <span className="cell-muted">正在加载个人空间用量…</span>
      </div>
    );
  }
  if (query.isError) {
    return (
      <div className={`storage-usage${compact ? " compact" : ""}`} role="alert">
        <span className="form-error">{query.error.message}</span>
        <button
          className="button secondary compact"
          type="button"
          onClick={() => void query.refetch()}
        >
          <RefreshCw size={14} aria-hidden="true" />
          重试
        </button>
      </div>
    );
  }
  const data = query.data;
  const occupied = data.usedBytes + data.reservedBytes;
  const percent =
    data.quotaBytes > 0 ? Math.min(100, Math.round((occupied / data.quotaBytes) * 100)) : 0;
  const overQuota = data.quotaBytes > 0 && occupied > data.quotaBytes;
  return (
    <div className={`storage-usage${compact ? " compact" : ""}`}>
      <div className="storage-usage-head">
        <span className="storage-usage-title">
          <HardDrive size={16} aria-hidden="true" />
          {data.spaceName}
        </span>
        <span className={`storage-usage-percent${overQuota ? " over-quota" : ""}`}>{percent}%</span>
      </div>
      <div
        className={`progress-track${overQuota ? " over-quota" : ""}`}
        role="progressbar"
        aria-label="个人空间用量"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
      >
        <span style={{ width: `${percent}%` }} />
      </div>
      <div className="storage-usage-meta">
        <span>
          已用 {formatBytes(data.usedBytes)}
          {data.reservedBytes > 0 ? ` · 预留 ${formatBytes(data.reservedBytes)}` : ""} /{" "}
          {formatBytes(data.quotaBytes)}
        </span>
        <span>剩余 {formatBytes(data.remainingBytes)}</span>
      </div>
      <div className="storage-usage-counts">
        <span>文件 {data.fileCount} 个</span>
        <span>文件夹 {data.folderCount} 个</span>
      </div>
    </div>
  );
}
