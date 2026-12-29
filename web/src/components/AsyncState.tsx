import { AlertCircle, RefreshCw } from "lucide-react";
import type { ReactNode } from "react";

interface SectionErrorProps {
  message: string;
  onRetry?: () => void;
  retryLabel?: string;
}

export function SectionError({
  message,
  onRetry,
  retryLabel = "重试",
}: SectionErrorProps) {
  return (
    <div className="async-error" role="alert">
      <span>
        <AlertCircle size={15} aria-hidden="true" /> {message}
      </span>
      {onRetry ? (
        <button className="button secondary compact" type="button" onClick={onRetry}>
          <RefreshCw size={14} aria-hidden="true" />
          {retryLabel}
        </button>
      ) : null}
    </div>
  );
}

export function SectionSkeleton({ label = "正在加载", rows = 3 }: { label?: string; rows?: number }) {
  return (
    <div className="section-skeleton" role="status" aria-label={label} aria-busy="true">
      {Array.from({ length: rows }, (_, index) => (
        <span key={index} />
      ))}
    </div>
  );
}

export function SectionEmpty({ children }: { children: ReactNode }) {
  return <p className="compact-empty">{children}</p>;
}
