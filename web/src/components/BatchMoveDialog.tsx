import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import {ChevronRight, X} from "lucide-react";
import { useState } from "react";

import {
  type EntryDto,
  fetchFolderPath,
  listEntries,
  moveEntry,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { FolderIcon } from "./FolderIcon";

interface BatchMoveDialogProps {
  entries: EntryDto[];
  spaceId: string;
  onClose: () => void;
  onDone: () => void;
}

export function BatchMoveDialog({ entries, spaceId, onClose, onDone }: BatchMoveDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [browsingFolderId, setBrowsingFolderId] = useState<string | null>(null);

  const entriesQuery = useQuery({
    queryKey: ["entries", spaceId, browsingFolderId],
    queryFn: () => listEntries(spaceId, browsingFolderId),
  });
  const pathQuery = useQuery({
    queryKey: ["folder-path", browsingFolderId],
    queryFn: () =>
      browsingFolderId ? fetchFolderPath(browsingFolderId) : Promise.resolve([]),
    enabled: browsingFolderId !== null,
  });

  const mutation = useMutation({
    mutationFn: async () => {
      for (const entry of entries) {
        await moveEntry(entry, browsingFolderId);
      }
    },
    onSuccess: async () => {
      toast.notify(`已移动 ${entries.length} 个项目`, "success");
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["folder-path"] });
      onDone();
      onClose();
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const selectedIds = new Set(entries.map((entry) => entry.id));
  const folders = (entriesQuery.data ?? []).filter(
    (item) => item.kind === "folder" && !selectedIds.has(item.id),
  );
  const path = pathQuery.data ?? [];

  return (
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next && !mutation.isPending) {
          onClose();
        }
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>移动 {entries.length} 个项目</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭">
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <p className="dialog-description">
            选择当前空间内的目标文件夹；所选文件夹自身不会出现在目标列表中，后端仍会校验循环移动与重名冲突。
          </p>

          <nav className="breadcrumbs move-breadcrumbs" aria-label="目标位置">
            <button
              className="crumb"
              type="button"
              onClick={() => setBrowsingFolderId(null)}
            >
              空间根目录
            </button>
            {path.map((folder) => (
              <span className="crumb-wrap" key={folder.id}>
                <ChevronRight size={14} aria-hidden="true" />
                <button
                  className="crumb"
                  type="button"
                  onClick={() => setBrowsingFolderId(folder.id)}
                >
                  {folder.name}
                </button>
              </span>
            ))}
          </nav>

          <div className="move-list" aria-label="目标文件夹列表">
            {entriesQuery.isPending || (browsingFolderId && pathQuery.isPending) ? (
              <p className="workspace-notice">正在加载文件夹…</p>
            ) : entriesQuery.isError ? (
              <p className="form-error">{entriesQuery.error.message}</p>
            ) : folders.length === 0 ? (
              <p className="workspace-notice">此目录下没有可用作目标的子文件夹。</p>
            ) : (
              folders.map((folder) => (
                <button
                  key={folder.id}
                  className="move-folder-row"
                  type="button"
                  onClick={() => setBrowsingFolderId(folder.id)}
                >
                  <FolderIcon size={18} />
                  <span>{folder.name}</span>
                </button>
              ))
            )}
          </div>

          {mutation.isError ? (
            <p className="form-error" role="alert">
              {mutation.error.message}
            </p>
          ) : null}

          <div className="dialog-actions">
            <Dialog.Close asChild>
              <button className="button secondary" type="button" disabled={mutation.isPending}>
                取消
              </button>
            </Dialog.Close>
            <button
              className="button primary"
              type="button"
              disabled={mutation.isPending || entries.length === 0}
              onClick={() => mutation.mutate()}
            >
              {mutation.isPending ? "移动中…" : "移动到此处"}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
