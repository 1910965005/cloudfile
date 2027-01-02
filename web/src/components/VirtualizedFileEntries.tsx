import { useVirtualizer } from "@tanstack/react-virtual";
import { type ReactNode, useEffect, useRef, useState } from "react";

import type { EntryDto } from "../api/workspace";

export const VIRTUAL_SCROLL_THRESHOLD = 100;

interface VirtualizedFileListProps<T extends EntryDto> {
  entries: T[];
  header: ReactNode;
  renderRow: (entry: T) => ReactNode;
  onClearSelection: () => void;
}

export function VirtualizedFileList<T extends EntryDto>({
  entries,
  header,
  renderRow,
  onClearSelection,
}: VirtualizedFileListProps<T>) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 52,
    overscan: 8,
    initialRect: { width: 1024, height: 600 },
  });

  return (
    <div
      className="file-table"
      role="table"
      aria-label="目录内容"
      data-virtualized="true"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClearSelection();
      }}
    >
      {header}
      <div
        ref={scrollRef}
        className="file-virtual-viewport"
        onClick={(event) => {
          if (event.target === event.currentTarget) onClearSelection();
        }}
      >
        <div
          style={{
            height: `${virtualizer.getTotalSize()}px`,
            position: "relative",
            width: "100%",
          }}
        >
          {virtualizer.getVirtualItems().map((item) => {
            const entry = entries[item.index];
            if (!entry) return null;
            return (
              <div
                key={entry.id}
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  transform: `translateY(${item.start}px)`,
                }}
              >
                {renderRow(entry)}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

interface VirtualizedFileGridProps<T extends EntryDto> {
  entries: T[];
  renderCard: (entry: T) => ReactNode;
  onClearSelection: () => void;
}

export function VirtualizedFileGrid<T extends EntryDto>({
  entries,
  renderCard,
  onClearSelection,
}: VirtualizedFileGridProps<T>) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [containerWidth, setContainerWidth] = useState(1024);

  useEffect(() => {
    const element = scrollRef.current;
    if (!element) {
      return;
    }
    const updateWidth = () => {
      const measured = element.clientWidth;
      if (measured > 0) {
        setContainerWidth(measured);
      }
    };
    updateWidth();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(updateWidth);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const columnCount = Math.max(1, Math.floor((containerWidth + 16) / 212));
  const rowCount = Math.ceil(entries.length / columnCount);

  const virtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 228,
    overscan: 4,
    initialRect: { width: 1024, height: 640 },
  });

  return (
    <div
      ref={scrollRef}
      className="file-virtual-viewport file-virtual-grid-viewport"
      role="listbox"
      aria-label="目录内容"
      data-virtualized="true"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClearSelection();
      }}
    >
      <div
        style={{
          height: `${virtualizer.getTotalSize()}px`,
          position: "relative",
          width: "100%",
        }}
      >
        {virtualizer.getVirtualItems().map((virtualRow) => {
          const startIndex = virtualRow.index * columnCount;
          const rowEntries = entries.slice(startIndex, startIndex + columnCount);
          return (
            <div
              key={virtualRow.index}
              className="file-grid-virtual-row"
              style={{
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                transform: `translateY(${virtualRow.start}px)`,
                gridTemplateColumns: `repeat(${columnCount}, minmax(0, 1fr))`,
              }}
            >
              {rowEntries.map((entry) => renderCard(entry))}
            </div>
          );
        })}
      </div>
    </div>
  );
}
