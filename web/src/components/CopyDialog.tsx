import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { ChevronRight, Copy, Folder, X } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  copyFile,
  type EntryDto,
  fetchFolderPath,
  listEntries,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";

interface CopyDialogProps {
  entry: EntryDto;
  spaceId: string;
  onClose: () => void;
  onDone: () => void;
}

export function CopyDialog({ entry, spaceId, onClose, onDone }: CopyDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [browsingFolderId, setBrowsingFolderId] = useState<string | null>(null);
  const [name, setName] = useState(entry.name);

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
    mutationFn: () => copyFile(entry.id, browsingFolderId, name),
    onSuccess: async () => {
      toast.notify("已复制", "success");
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
      onDone();
      onClose();
    },
  });

  const folders = (entriesQuery.data ?? []).filter((item) => item.kind === "folder");
  const path = pathQuery.data ?? [];

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!name.trim() || mutation.isPending) return;
    mutation.mutate();
  }

  return (
    <Dialog.Root
      open
      onOpenChange={(next) => {
        if (!next && !mutation.isPending) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content dialog-wide" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>复制“{entry.name}”</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭">
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <p className="dialog-description">
            复制会在目标目录创建一个新文件并复制内容，同时计入目标空间配额。
          </p>

          <nav className="breadcrumbs move-breadcrumbs" aria-label="复制目标位置">
            <button className="crumb" type="button" onClick={() => setBrowsingFolderId(null)}>
              空间根目录
            </button>
            {path.map((folder) => (
              <span className="crumb-wrap" key={folder.id}>
                <ChevronRight size={14} aria-hidden="true" />
                <button className="crumb" type="button" onClick={() => setBrowsingFolderId(folder.id)}>
                  {folder.name}
                </button>
              </span>
            ))}
          </nav>

          <div className="move-list" aria-label="复制目标文件夹列表">
            {entriesQuery.isPending || (browsingFolderId && pathQuery.isPending) ? (
              <p className="workspace-notice">正在加载文件夹…</p>
            ) : entriesQuery.isError ? (
              <p className="form-error">{entriesQuery.error.message}</p>
            ) : folders.length === 0 ? (
              <p className="workspace-notice">此目录下没有子文件夹。</p>
            ) : (
              folders.map((folder) => (
                <button
                  key={folder.id}
                  className="move-folder-row"
                  type="button"
                  onClick={() => setBrowsingFolderId(folder.id)}
                >
                  <Folder size={17} />
                  <span>{folder.name}</span>
                </button>
              ))
            )}
          </div>

          <form className="dialog-form" onSubmit={handleSubmit}>
            <label>
              <span>新文件名称</span>
              <input
                aria-label="新文件名称"
                value={name}
                maxLength={255}
                onChange={(event) => setName(event.target.value)}
                autoFocus
              />
            </label>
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
                type="submit"
                disabled={mutation.isPending || !name.trim()}
              >
                <Copy size={16} />
                {mutation.isPending ? "复制中…" : "复制到此目录"}
              </button>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
