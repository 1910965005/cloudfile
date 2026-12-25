import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import {
  Copy,
  Download,
  Eye,
  FolderInput,
  Info,
  MoreVertical,
  Pencil,
  Trash2,
} from "lucide-react";

import type { EntryDto } from "../api/workspace";

interface FileActionMenuProps {
  entry: EntryDto;
  canEdit: boolean;
  previewable: boolean;
  downloading: boolean;
  onPreview: () => void;
  onDetails: () => void;
  onDownload: () => void;
  onRename: () => void;
  onMove: () => void;
  onCopy: () => void;
  onDelete: () => void;
}

export function FileActionMenu({
  entry,
  canEdit,
  previewable,
  downloading,
  onPreview,
  onDetails,
  onDownload,
  onRename,
  onMove,
  onCopy,
  onDelete,
}: FileActionMenuProps) {
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button
          className="icon-button"
          type="button"
          aria-label={`更多操作 ${entry.name}`}
          title="更多操作"
        >
          <MoreVertical size={17} />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content className="menu-content" align="end" sideOffset={4}>
          {entry.kind === "file" && previewable ? (
            <DropdownMenu.Item className="menu-item" onSelect={onPreview}>
              <Eye size={16} />
              预览
            </DropdownMenu.Item>
          ) : null}
          {entry.kind === "file" ? (
            <DropdownMenu.Item className="menu-item" disabled={downloading} onSelect={onDownload}>
              <Download size={16} />
              下载
            </DropdownMenu.Item>
          ) : null}
          <DropdownMenu.Item className="menu-item" onSelect={onDetails}>
            <Info size={16} />
            详情
          </DropdownMenu.Item>
          {canEdit ? (
            <>
              <DropdownMenu.Separator className="menu-separator" />
              <DropdownMenu.Item className="menu-item" onSelect={onRename}>
                <Pencil size={16} />
                重命名
              </DropdownMenu.Item>
              <DropdownMenu.Item className="menu-item" onSelect={onMove}>
                <FolderInput size={16} />
                移动到…
              </DropdownMenu.Item>
              <DropdownMenu.Item className="menu-item" onSelect={onCopy}>
                <Copy size={16} />
                复制到…
              </DropdownMenu.Item>
              <DropdownMenu.Item className="menu-item danger" onSelect={onDelete}>
                <Trash2 size={16} />
                删除
              </DropdownMenu.Item>
            </>
          ) : null}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
