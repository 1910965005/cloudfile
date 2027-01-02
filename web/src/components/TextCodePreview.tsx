import { useQuery } from "@tanstack/react-query";
import { Check, Copy, Download, WrapText } from "lucide-react";
import { useState } from "react";

import { formatBytes } from "../format";
import { getPlatform } from "../platform";
import {
  getCodeLanguageLabel,
  MAX_TEXT_PREVIEW_BYTES,
  parseContentRangeTotal,
} from "../preview-utils";
import { MarkdownPreview } from "./MarkdownPreview";

interface TextPreviewResult {
  text: string;
  truncated: boolean;
  totalBytes: number | null;
}

interface TextCodePreviewProps {
  url: string;
  name: string;
  contentType?: string | null;
  sizeBytes?: number | null;
  kind: "markdown" | "code" | "text";
  onDownload?: () => void;
}

export function TextCodePreview({
  url,
  name,
  contentType,
  sizeBytes,
  kind,
  onDownload,
}: TextCodePreviewProps) {
  const [markdownMode, setMarkdownMode] = useState<"rendered" | "source">("rendered");
  const [wrapLines, setWrapLines] = useState(true);
  const [copied, setCopied] = useState(false);

  const query = useQuery<TextPreviewResult>({
    queryKey: ["text-preview", url, sizeBytes ?? null],
    retry: false,
    staleTime: 60_000,
    queryFn: async ({ signal }) => {
      if (sizeBytes === 0) {
        return { text: "", truncated: false, totalBytes: 0 };
      }
      const response = await getPlatform().transport.fetch(url, {
        headers: { Range: `bytes=0-${MAX_TEXT_PREVIEW_BYTES - 1}` },
        credentials: "same-origin",
        signal,
      });
      if (response.status === 416) {
        return { text: "", truncated: false, totalBytes: 0 };
      }
      if (!response.ok) {
        throw new Error(`无法读取文件内容（HTTP ${response.status}）`);
      }
      const totalBytes =
        parseContentRangeTotal(response.headers.get("content-range")) ?? sizeBytes ?? null;
      const rawText = await response.text();
      let text = rawText;
      let truncated = false;
      if (rawText.length > MAX_TEXT_PREVIEW_BYTES) {
        text = rawText.slice(0, MAX_TEXT_PREVIEW_BYTES);
        truncated = true;
      }
      if (totalBytes !== null && totalBytes > MAX_TEXT_PREVIEW_BYTES) {
        truncated = true;
      }
      return { text, truncated, totalBytes };
    },
  });

  async function handleCopy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  }

  const label = getCodeLanguageLabel(name, contentType);
  const showingSource = kind !== "markdown" || markdownMode === "source";
  const previewData = query.data;

  return (
    <div className="preview-text-wrap">
      <div className="preview-text-toolbar">
        <span className="preview-lang-badge">{label}</span>
        <div className="preview-text-controls">
          {kind === "markdown" ? (
            <div className="preview-mode-switch" role="group" aria-label="Markdown 预览模式">
              <button
                type="button"
                className={`button compact${markdownMode === "rendered" ? " primary" : " secondary"}`}
                aria-pressed={markdownMode === "rendered"}
                onClick={() => setMarkdownMode("rendered")}
              >
                渲染
              </button>
              <button
                type="button"
                className={`button compact${markdownMode === "source" ? " primary" : " secondary"}`}
                aria-pressed={markdownMode === "source"}
                onClick={() => setMarkdownMode("source")}
              >
                源码
              </button>
            </div>
          ) : null}
          {showingSource ? (
            <button
              type="button"
              className="button secondary compact"
              aria-pressed={wrapLines}
              onClick={() => setWrapLines((current) => !current)}
            >
              <WrapText size={14} />
              自动换行
            </button>
          ) : null}
          {previewData ? (
            <button
              type="button"
              className="button secondary compact"
              onClick={() => void handleCopy(previewData.text)}
            >
              {copied ? <Check size={14} /> : <Copy size={14} />}
              {copied ? "已复制" : "复制"}
            </button>
          ) : null}
        </div>
      </div>

      {query.isPending ? (
        <p className="workspace-notice preview-message">正在读取文本内容…</p>
      ) : query.isError ? (
        <div className="preview-message">
          <p className="form-error" role="alert">
            {query.error instanceof Error ? query.error.message : "文本读取失败。"}
          </p>
        </div>
      ) : previewData ? (
        <>
          {previewData.truncated ? (
            <div className="preview-text-banner" role="status">
              <span>
                仅预览前 1 MiB
                {previewData.totalBytes !== null
                  ? `（文件总大小 ${formatBytes(previewData.totalBytes)}）`
                  : ""}
                ，请下载查看完整内容。
              </span>
              {onDownload ? (
                <button
                  type="button"
                  className="button secondary compact"
                  onClick={onDownload}
                >
                  <Download size={14} />
                  下载完整文件
                </button>
              ) : null}
            </div>
          ) : null}
          {previewData.text.length === 0 ? (
            <p className="workspace-notice preview-message">（空文件）</p>
          ) : kind === "markdown" && markdownMode === "rendered" ? (
            <MarkdownPreview content={previewData.text} />
          ) : (
            <div
              className={`preview-code-body${wrapLines ? " wrap" : ""}`}
              role="region"
              aria-label={`${name} 文本内容`}
            >
              {previewData.text.replace(/\r\n?/g, "\n").split("\n").map((line, index) => (
                <div className="preview-code-line" key={index}>
                  <span className="preview-line-no" aria-hidden="true">
                    {index + 1}
                  </span>
                  <span className="preview-line-text">{line || " "}</span>
                </div>
              ))}
            </div>
          )}
        </>
      ) : null}
    </div>
  );
}
