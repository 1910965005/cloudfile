import { useMutation, useQueryClient } from "@tanstack/react-query";
import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import { type FormEvent, useState } from "react";

import { renameEntry, type EntryDto } from "../api/workspace";
import { useToast } from "../app/ToastProvider";

interface RenameDialogProps {
  entry: EntryDto;
  onClose: () => void;
  onDone: () => void;
}

export function RenameDialog({ entry, onClose, onDone }: RenameDialogProps) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const [name, setName] = useState(entry.name);

  const mutation = useMutation({
    mutationFn: (nextName: string) => renameEntry(entry, nextName),
    onSuccess: async () => {
      toast.notify("已重命名", "success");
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["folder-path"] });
      onDone();
      onClose();
    },
  });

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmed = name.trim();
    if (!trimmed || mutation.isPending) return;
    if (trimmed === entry.name) {
      onClose();
      return;
    }
    mutation.mutate(trimmed);
  }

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
        <Dialog.Content className="dialog-content" aria-describedby={undefined}>
          <div className="dialog-head">
            <Dialog.Title>重命名{entry.kind === "folder" ? "文件夹" : "文件"}</Dialog.Title>
            <Dialog.Close asChild>
              <button className="icon-button" type="button" aria-label="关闭">
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>
          <form className="dialog-form" onSubmit={handleSubmit}>
            <label>
              <span>新名称</span>
              <input
                aria-label="新名称"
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
                {mutation.isPending ? "保存中…" : "保存"}
              </button>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
