import { Check, ChevronDown, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";

export interface TagOption {
  id: string;
  name: string;
  personal: boolean;
  spaceName: string | null;
}

interface TagMultiSelectProps {
  options: TagOption[];
  selectedIds: string[];
  onChange: (ids: string[]) => void;
  disabled?: boolean;
  loading?: boolean;
}

const MAX_TAGS = 20;

function optionLabel(tag: TagOption) {
  return `${tag.personal ? "个人" : (tag.spaceName ?? "空间")} · ${tag.name}`;
}

export function TagMultiSelect({
  options,
  selectedIds,
  onChange,
  disabled = false,
  loading = false,
}: TagMultiSelectProps) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const rootRef = useRef<HTMLDivElement>(null);
  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (rootRef.current?.contains(target)) return;
      setOpen(false);
      setFilter("");
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setOpen(false);
        setFilter("");
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const filtered = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    if (!needle) return options;
    return options.filter((tag) =>
      `${tag.name} ${tag.personal ? "个人" : (tag.spaceName ?? "空间")}`
        .toLowerCase()
        .includes(needle),
    );
  }, [filter, options]);

  const personalOptions = filtered.filter((tag) => tag.personal);
  const spaceOptions = filtered.filter((tag) => !tag.personal);
  const selectedOptions = selectedIds
    .map((id) => options.find((tag) => tag.id === id))
    .filter((tag): tag is TagOption => Boolean(tag));

  function toggle(id: string) {
    if (selectedSet.has(id)) {
      onChange(selectedIds.filter((item) => item !== id));
      return;
    }
    if (selectedIds.length >= MAX_TAGS) return;
    const nextIds = [...selectedIds, id];
    onChange(
      options
        .filter((option) => nextIds.includes(option.id))
        .map((option) => option.id),
    );
  }

  function renderGroup(label: string, tags: TagOption[]) {
    if (tags.length === 0) return null;
    return (
      <div className="tag-filter-group" role="group" aria-label={label}>
        <span className="tag-filter-group-label">{label}</span>
        {tags.map((tag) => {
          const active = selectedSet.has(tag.id);
          const atLimit = !active && selectedIds.length >= MAX_TAGS;
          return (
            <label
              key={tag.id}
              className={`tag-filter-option${active ? " selected" : ""}${atLimit ? " disabled" : ""}`}
            >
              <input
                type="checkbox"
                checked={active}
                disabled={atLimit}
                onChange={() => toggle(tag.id)}
              />
              <span className="tag-filter-option-check" aria-hidden="true">
                {active ? <Check size={13} /> : null}
              </span>
              <span className="tag-filter-option-label">{optionLabel(tag)}</span>
            </label>
          );
        })}
      </div>
    );
  }

  const triggerText =
    selectedIds.length === 0
      ? loading
        ? "正在加载标签…"
        : "标签不限"
      : selectedIds.length <= 2
        ? selectedOptions.map((tag) => tag.name).join("、")
        : `已选 ${selectedIds.length} 个标签`;

  return (
    <div className="tag-multi-select" ref={rootRef}>
      <button
        className="tag-filter-trigger"
        type="button"
        aria-label="标签筛选"
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => {
          setOpen((current) => !current);
          if (open) setFilter("");
        }}
      >
        <span className="tag-filter-trigger-text">{triggerText}</span>
        <ChevronDown size={15} aria-hidden="true" />
      </button>
      {open ? (
        <div className="tag-filter-popover" role="dialog" aria-label="选择标签">
          <div className="tag-filter-search">
            <Search size={15} aria-hidden="true" />
            <input
              aria-label="搜索标签"
              placeholder="搜索标签名称或空间"
              value={filter}
              maxLength={80}
              autoFocus
              onChange={(event) => setFilter(event.target.value)}
            />
          </div>
          <div className="tag-filter-options" role="listbox" aria-label="标签列表" aria-multiselectable="true">
            {filtered.length === 0 ? (
              <p className="settings-note tag-filter-empty">
                {options.length === 0 ? "暂无可选标签" : "没有匹配的标签"}
              </p>
            ) : (
              <>
                {renderGroup("个人标签", personalOptions)}
                {renderGroup("空间标签", spaceOptions)}
              </>
            )}
          </div>
          <div className="tag-filter-footer">
            <span className="cell-muted">
              已选 {selectedIds.length}/{MAX_TAGS}
            </span>
            <button
              className="text-button"
              type="button"
              disabled={selectedIds.length === 0}
              onClick={() => onChange([])}
            >
              <X size={13} aria-hidden="true" />
              清空标签
            </button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
