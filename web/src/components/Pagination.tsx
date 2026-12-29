export const PAGE_SIZE_OPTIONS = [20, 50, 100, 200] as const;

interface PaginationProps {
  total: number;
  page: number;
  pageSize: number;
  onPageChange: (page: number) => void;
  onPageSizeChange: (pageSize: number) => void;
  disabled?: boolean;
  compact?: boolean;
}

function pageNumbers(current: number, totalPages: number): Array<number | "gap"> {
  if (totalPages <= 7) {
    return Array.from({ length: totalPages }, (_, index) => index + 1);
  }
  const pages: Array<number | "gap"> = [1];
  const start = Math.max(2, current - 1);
  const end = Math.min(totalPages - 1, current + 1);
  if (start > 2) pages.push("gap");
  for (let value = start; value <= end; value += 1) pages.push(value);
  if (end < totalPages - 1) pages.push("gap");
  pages.push(totalPages);
  return pages;
}

export function Pagination({
  total,
  page,
  pageSize,
  onPageChange,
  onPageSizeChange,
  disabled = false,
  compact = false,
}: PaginationProps) {
  const totalPages = Math.max(1, Math.ceil(total / pageSize));
  const safePage = Math.min(Math.max(1, page), totalPages);
  const start = total === 0 ? 0 : (safePage - 1) * pageSize + 1;
  const end = Math.min(total, safePage * pageSize);
  const pages = pageNumbers(safePage, totalPages);

  return (
    <nav
      className={`pagination${compact ? " compact" : ""}`}
      aria-label="分页导航"
      aria-busy={disabled || undefined}
    >
      <span className="pagination-summary">
        {total === 0 ? "第 0 条，共 0 条" : `第 ${start}-${end} 条，共 ${total} 条`}
      </span>
      <div className="pagination-controls">
        <label className="pagination-size">
          <span>每页</span>
          <select
            aria-label="每页数量"
            value={pageSize}
            disabled={disabled}
            onChange={(event) => onPageSizeChange(Number(event.target.value))}
          >
            {PAGE_SIZE_OPTIONS.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </select>
        </label>
        <div className="pagination-pages">
          <button
            className="pagination-page"
            type="button"
            aria-label="上一页"
            disabled={disabled || safePage <= 1}
            onClick={() => onPageChange(safePage - 1)}
          >
            上一页
          </button>
          {pages.map((value, index) =>
            value === "gap" ? (
              <span key={`gap-${index}`} aria-hidden="true">
                …
              </span>
            ) : (
              <button
                key={value}
                className="pagination-page"
                type="button"
                aria-label={`第 ${value} 页`}
                aria-current={value === safePage ? "page" : undefined}
                disabled={disabled || value === safePage}
                onClick={() => onPageChange(value)}
              >
                {value}
              </button>
            ),
          )}
          <button
            className="pagination-page"
            type="button"
            aria-label="下一页"
            disabled={disabled || safePage >= totalPages}
            onClick={() => onPageChange(safePage + 1)}
          >
            下一页
          </button>
        </div>
      </div>
    </nav>
  );
}
