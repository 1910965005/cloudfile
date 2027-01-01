import { useQuery } from "@tanstack/react-query";
import { File, Image as ImageIcon, LoaderCircle } from "lucide-react";
import { useEffect, useState } from "react";

import {
  fetchPreviewStatus,
  fetchTrashPreviewStatus,
  previewContentUrl,
  trashPreviewContentUrl,
} from "../api/workspace";
import { isPreviewableImage } from "../preview-utils";

interface FileThumbnailProps {
  fileId: string;
  name: string;
  contentType?: string | null;
  variant?: "sm" | "md";
  trash?: boolean;
}

export function FileThumbnail({
  fileId,
  name,
  contentType,
  variant = "sm",
  trash = false,
}: FileThumbnailProps) {
  const previewable = isPreviewableImage(contentType, name);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [fileId, variant, trash]);

  const statusQuery = useQuery({
    queryKey: ["preview", trash ? "trash" : "file", fileId, variant],
    queryFn: () =>
      trash
        ? fetchTrashPreviewStatus(fileId, variant)
        : fetchPreviewStatus(fileId, variant),
    enabled: previewable,
    retry: false,
    refetchInterval: (query) => {
      const status = query.state.data?.status;
      return status === "pending" || status === "generating" ? 1500 : false;
    },
  });

  if (!previewable) {
    return (
      <span className="entry-icon file" aria-hidden="true">
        <File size={17} />
      </span>
    );
  }

  const status = statusQuery.data?.status;
  const unavailable =
    failed ||
    statusQuery.isError ||
    status === "failed" ||
    status === "stale";

  if (unavailable) {
    return (
      <span className="entry-icon image" aria-hidden="true">
        <ImageIcon size={17} />
      </span>
    );
  }

  if (status === "ready" && statusQuery.data) {
    return (
      <img
        className="entry-thumb"
        src={
          trash
            ? trashPreviewContentUrl(fileId, variant, statusQuery.data.updatedAt)
            : previewContentUrl(fileId, variant, statusQuery.data.updatedAt)
        }
        alt=""
        loading="lazy"
        onError={() => setFailed(true)}
      />
    );
  }

  return (
    <span
      className="entry-icon image entry-thumb-loading"
      aria-label="正在生成缩略图"
    >
      <LoaderCircle size={16} className="spin" aria-hidden="true" />
    </span>
  );
}
