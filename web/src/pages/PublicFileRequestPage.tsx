import { useQuery } from "@tanstack/react-query";
import { ArrowUpFromLine, CheckCircle2, FileUp, RefreshCw } from "lucide-react";
import { type FormEvent, useState } from "react";

import {
  createPublicFileRequestUpload,
  fetchPublicFileRequest,
  uploadPublicFileRequestBody,
} from "../api/extras";
import { PublicTopbar } from "../components/PublicTopbar";
import { formatBytes, formatDate } from "../format";

interface PublicFileRequestPageProps {
  token: string;
}

export function PublicFileRequestPage({ token }: PublicFileRequestPageProps) {
  const requestQuery = useQuery({
    queryKey: ["public-file-request", token],
    queryFn: () => fetchPublicFileRequest(token),
    retry: false,
  });
  const [file, setFile] = useState<File | null>(null);
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [uploaded, setUploaded] = useState<{ name: string; size: number }[]>([]);

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!file || uploading) return;
    setUploading(true);
    setError(null);
    setMessage(null);
    try {
      const session = await createPublicFileRequestUpload(token, {
        name: file.name,
        contentType: file.type || null,
        sizeBytes: file.size,
      });
      const result = await uploadPublicFileRequestBody(token, session.uploadId, file);
      setMessage(`已提交 ${result.name}（${formatBytes(result.sizeBytes)}）`);
      setUploaded((current) => [...current, { name: result.name, size: result.sizeBytes }]);
      setFile(null);
      void requestQuery.refetch();
    } catch (uploadError) {
      setError(uploadError instanceof Error ? uploadError.message : "上传失败");
    } finally {
      setUploading(false);
    }
  }

  if (requestQuery.isPending) {
    return (
      <div className="public-share-page">
        <PublicTopbar label="公开文件请求" icon={<ArrowUpFromLine size={13} />} />
        <main className="public-share-main">
          <div className="route-loading" aria-live="polite">
            <span className="spinner" aria-hidden="true" />
            正在加载文件请求…
          </div>
        </main>
      </div>
    );
  }

  if (requestQuery.isError || !requestQuery.data) {
    return (
      <div className="public-share-page">
        <PublicTopbar label="公开文件请求" icon={<ArrowUpFromLine size={13} />} />
        <main className="public-share-main">
          <section className="public-share-card" role="alert">
            <p className="eyebrow">File request</p>
            <h1>文件请求不可用</h1>
            <p className="form-error">
              {requestQuery.error?.message ?? "文件请求不存在、已撤销或已过期。"}
            </p>
            <button
              className="button secondary"
              type="button"
              onClick={() => void requestQuery.refetch()}
            >
              <RefreshCw size={16} />
              重试
            </button>
          </section>
        </main>
      </div>
    );
  }

  const request = requestQuery.data;
  const remainingFiles = Math.max(0, request.maxFiles - request.uploadedFiles);

  return (
    <div className="public-share-page">
      <PublicTopbar label="公开文件请求" icon={<ArrowUpFromLine size={13} />} />
      <main className="public-share-main">
        <section className="public-share-card" aria-labelledby="file-request-title">
        <p className="eyebrow">File request</p>
        <h1 id="file-request-title">{request.title}</h1>
        {request.description ? <p className="page-desc">{request.description}</p> : null}
        <dl className="detail-list">
          <div>
            <dt>接收限制</dt>
            <dd>
              剩余 {remainingFiles} 个文件 · 单文件最多 {formatBytes(request.maxFileBytes)} · 总计最多{" "}
              {formatBytes(request.maxTotalBytes)}（已提交 {request.uploadedFiles} 个 /{" "}
              {formatBytes(request.uploadedBytes)}）
            </dd>
          </div>
          {request.allowedContentTypes?.length ? (
            <div>
              <dt>允许类型</dt>
              <dd>{request.allowedContentTypes.join(", ")}</dd>
            </div>
          ) : null}
          {request.expiresAt ? (
            <div>
              <dt>截止时间</dt>
              <dd>{formatDate(request.expiresAt)}</dd>
            </div>
          ) : null}
        </dl>

        <form className="dialog-form" onSubmit={handleSubmit}>
          <label>
            <span>选择要提交的文件</span>
            <input
              aria-label="选择要提交的文件"
              type="file"
              disabled={uploading}
              onChange={(event) => {
                setFile(event.target.files?.[0] ?? null);
                setMessage(null);
                setError(null);
              }}
            />
          </label>
          {file ? (
            <p className="dialog-hint">
              已选择 {file.name} · {formatBytes(file.size)}
            </p>
          ) : null}
          {error ? (
            <p className="form-error" role="alert">
              {error}
            </p>
          ) : null}
          {message ? (
            <p className="settings-note webdav-check-success" role="status">
              <CheckCircle2 size={14} /> {message}
            </p>
          ) : null}
          <div className="dialog-actions">
            <button
              className="button primary"
              type="submit"
              disabled={!file || uploading || remainingFiles === 0}
            >
              <ArrowUpFromLine size={16} />
              {uploading ? "上传中…" : "提交文件"}
            </button>
          </div>
        </form>

        {uploaded.length > 0 ? (
          <div className="file-request-uploaded">
            <h2>本次已提交</h2>
            <ul>
              {uploaded.map((item, index) => (
                <li key={`${item.name}-${index}`}>
                  <FileUp size={14} /> {item.name} · {formatBytes(item.size)}
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        <p className="settings-note">
          你只能向该请求对应的目录提交文件，无法浏览目录中的其他内容；上传会经过配额与安全检查。
          </p>
        </section>
      </main>
    </div>
  );
}
