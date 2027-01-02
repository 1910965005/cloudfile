import { useQuery } from "@tanstack/react-query";
import { Download, ExternalLink, Music, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";

import {
  publicShareContentUrl,
  publicSharedFileContentUrl,
} from "../api/share";
import {
  fetchPreviewStatus,
  fetchTrashPreviewStatus,
  fileContentUrl,
  previewContentUrl,
  trashPreviewContentUrl,
} from "../api/workspace";
import { formatBytes } from "../format";
import { getPreviewKind, isPreviewableImage } from "../preview-utils";
import { TextCodePreview } from "./TextCodePreview";

export interface PreviewItem {
  id: string;
  name: string;
  contentType?: string | null;
  sizeBytes?: number | null;
}

export type PreviewStageMode =
  | "authenticated"
  | "trash"
  | "public-file"
  | "public-folder-file";

interface MediaPreviewStageProps {
  item: PreviewItem;
  mode: PreviewStageMode;
  publicToken?: string;
  compact?: boolean;
  onDownload?: () => void;
}

function resolveInlineUrl(
  item: PreviewItem,
  mode: PreviewStageMode,
  publicToken?: string,
): string {
  if (mode === "public-file" && publicToken) {
    return publicShareContentUrl(publicToken, "inline");
  }
  if (mode === "public-folder-file" && publicToken) {
    return publicSharedFileContentUrl(publicToken, item.id, "inline");
  }
  return fileContentUrl(item.id, { disposition: "inline" });
}

export function MediaPreviewStage({
  item,
  mode,
  publicToken,
  compact = false,
  onDownload,
}: MediaPreviewStageProps) {
  const [mediaError, setMediaError] = useState(false);

  useEffect(() => {
    setMediaError(false);
  }, [item.id, mode, publicToken]);

  const kind = getPreviewKind(item.contentType, item.name);
  const useBackendThumbnail =
    (mode === "trash" || mode === "authenticated") &&
    isPreviewableImage(item.contentType, item.name);

  const statusQuery = useQuery({
    queryKey: ["preview", mode === "trash" ? "trash" : "file", item.id, "md"],
    queryFn: () =>
      mode === "trash"
        ? fetchTrashPreviewStatus(item.id, "md")
        : fetchPreviewStatus(item.id, "md"),
    enabled: useBackendThumbnail,
    retry: false,
    refetchInterval: (query) => {
      const status = query.state.data?.status;
      return status === "pending" || status === "generating" ? 1500 : false;
    },
  });

  async function handleRetry() {
    try {
      if (mode === "trash") {
        await fetchTrashPreviewStatus(item.id, "md", true);
      } else {
        await fetchPreviewStatus(item.id, "md", true);
      }
      await statusQuery.refetch();
    } catch {
      // The query error state is rendered below.
    }
  }

  if (mode === "trash" && !useBackendThumbnail) {
    return (
      <div className={`preview-stage${compact ? " compact" : ""}`}>
        <div className="preview-message">
          <p>回收站仅支持图片只读预览。</p>
        </div>
      </div>
    );
  }

  if (useBackendThumbnail) {
    const status = statusQuery.data?.status;
    return (
      <div className={`preview-stage${compact ? " compact" : ""}`}>
        {status === "failed" || status === "stale" || statusQuery.isError ? (
          <div className="preview-message">
            <p className="form-error" role="alert">
              预览生成失败或暂不可用。
            </p>
            <button
              className="button secondary compact"
              type="button"
              onClick={() => void handleRetry()}
            >
              <RefreshCw size={15} />
              重试生成
            </button>
          </div>
        ) : status === "ready" && statusQuery.data ? (
          <img
            className="preview-image"
            src={
              mode === "trash"
                ? trashPreviewContentUrl(item.id, "md", statusQuery.data.updatedAt)
                : previewContentUrl(item.id, "md", statusQuery.data.updatedAt)
            }
            alt={item.name}
          />
        ) : (
          <p className="workspace-notice preview-message">正在生成预览图…</p>
        )}
      </div>
    );
  }

  const inlineUrl = resolveInlineUrl(item, mode, publicToken);

  if (kind === "image") {
    return (
      <div className={`preview-stage${compact ? " compact" : ""}`}>
        {mediaError ? (
          <div className="preview-message">
            <p className="form-error" role="alert">
              图片加载失败，请下载查看。
            </p>
            {onDownload ? (
              <button className="button secondary compact" type="button" onClick={onDownload}>
                <Download size={15} />
                下载
              </button>
            ) : null}
          </div>
        ) : (
          <img
            className="preview-image"
            src={inlineUrl}
            alt={item.name}
            onError={() => setMediaError(true)}
          />
        )}
      </div>
    );
  }

  if (kind === "video") {
    return (
      <div className={`preview-stage${compact ? " compact" : ""}`}>
        {mediaError ? (
          <div className="preview-message">
            <p className="form-error" role="alert">
              浏览器无法播放该视频编码格式，请下载后使用本地播放器观看。
            </p>
            {onDownload ? (
              <button className="button secondary compact" type="button" onClick={onDownload}>
                <Download size={15} />
                下载视频
              </button>
            ) : null}
          </div>
        ) : (
          <video
            className="preview-video"
            controls
            playsInline
            preload="metadata"
            src={inlineUrl}
            aria-label={item.name}
            onError={() => setMediaError(true)}
          />
        )}
      </div>
    );
  }

  if (kind === "audio") {
    return (
      <div className={`preview-stage${compact ? " compact" : ""}`}>
        <div className="preview-audio-card">
          <div className="preview-audio-icon" aria-hidden="true">
            <Music size={34} />
          </div>
          <strong className="preview-audio-name">{item.name}</strong>
          <span className="preview-audio-meta">
            {item.sizeBytes != null ? formatBytes(item.sizeBytes) : "音频文件"}
            {item.contentType ? ` · ${item.contentType}` : ""}
          </span>
          {mediaError ? (
            <div className="preview-message">
              <p className="form-error" role="alert">
                浏览器无法播放该音频格式，请下载后收听。
              </p>
              {onDownload ? (
                <button className="button secondary compact" type="button" onClick={onDownload}>
                  <Download size={15} />
                  下载音频
                </button>
              ) : null}
            </div>
          ) : (
            <audio
              className="preview-audio"
              controls
              preload="metadata"
              src={inlineUrl}
              aria-label={item.name}
              onError={() => setMediaError(true)}
            />
          )}
        </div>
      </div>
    );
  }

  if (kind === "pdf") {
    return (
      <div className={`preview-stage preview-pdf-wrap${compact ? " compact" : ""}`}>
        <div className="preview-pdf-bar">
          <span>PDF 文档在线预览（若移动端未显示内容，请在新窗口打开或下载）</span>
          <div className="preview-text-controls">
            <a
              className="button secondary compact"
              href={inlineUrl}
              target="_blank"
              rel="noopener noreferrer"
            >
              <ExternalLink size={14} />
              新窗口打开
            </a>
            {onDownload ? (
              <button className="button secondary compact" type="button" onClick={onDownload}>
                <Download size={14} />
                下载
              </button>
            ) : null}
          </div>
        </div>
        <iframe className="preview-pdf" src={inlineUrl} title={item.name} />
      </div>
    );
  }

  if (kind === "markdown" || kind === "code" || kind === "text") {
    return (
      <div className={`preview-stage${compact ? " compact" : ""}`}>
        <TextCodePreview
          url={inlineUrl}
          name={item.name}
          contentType={item.contentType}
          sizeBytes={item.sizeBytes}
          kind={kind}
          onDownload={onDownload}
        />
      </div>
    );
  }

  return (
    <div className={`preview-stage${compact ? " compact" : ""}`}>
      <div className="preview-message">
        <p className="form-error" role="alert">
          暂不支持在线预览此文件格式。
        </p>
        {onDownload ? (
          <button className="button secondary compact" type="button" onClick={onDownload}>
            <Download size={15} />
            下载
          </button>
        ) : null}
      </div>
    </div>
  );
}
