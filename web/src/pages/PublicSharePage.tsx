import { useMutation, useQuery } from "@tanstack/react-query";
import { ChevronRight, Download, Eye, FileText, Link2, LockKeyhole, RefreshCw } from "lucide-react";
import { type FormEvent, useState } from "react";

import { FolderIcon } from "../components/FolderIcon";
import { MediaPreviewStage, type PreviewItem } from "../components/MediaPreviewStage";
import { PreviewDialog } from "../components/PreviewDialog";
import { PublicTopbar } from "../components/PublicTopbar";
import {
  PublicShareError,
  fetchPublicShare,
  fetchPublicShareEntries,
  publicShareCompatibleDownloadUrl,
  publicShareDownloadUrl,
  publicShareManifestUrl,
  unlockPublicShare,
} from "../api/share";
import { formatBytes, formatDate } from "../format";
import { isPreviewableFile } from "../preview-utils";

interface FolderCrumb {
  id: string;
  name: string;
}

export function PublicSharePage({ token }: { token: string }) {
  const [crumbs, setCrumbs] = useState<FolderCrumb[]>([]);
  const [password, setPassword] = useState("");
  const [previewId, setPreviewId] = useState<string | null>(null);
  const shareQuery = useQuery({
    queryKey: ["public-share", token],
    queryFn: () => fetchPublicShare(token),
    retry: false,
  });

  const unlockMutation = useMutation({
    mutationFn: () => unlockPublicShare(token, password),
    onSuccess: async () => {
      setPassword("");
      await shareQuery.refetch();
    },
  });

  const shareError = shareQuery.error instanceof PublicShareError ? shareQuery.error : null;
  const locked = shareError?.code === "share_password_required";

  function handleUnlock(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (unlockMutation.isPending) return;
    unlockMutation.mutate();
  }

  const isFolder = shareQuery.data?.kind === "folder";
  const currentFolderId = crumbs.length > 0 ? crumbs[crumbs.length - 1]!.id : null;
  const entriesQuery = useQuery({
    queryKey: ["public-share-entries", token, currentFolderId],
    queryFn: () => fetchPublicShareEntries(token, currentFolderId),
    enabled: isFolder,
    retry: false,
  });

  const previewableEntries: PreviewItem[] = (entriesQuery.data ?? [])
    .filter((entry) => entry.kind === "file" && isPreviewableFile(entry.contentType, entry.name))
    .map((entry) => ({
      id: entry.id,
      name: entry.name,
      contentType: entry.contentType,
      sizeBytes: entry.sizeBytes,
    }));
  const previewIndex = previewId
    ? previewableEntries.findIndex((item) => item.id === previewId)
    : -1;

  function triggerPublicDownload(entryId?: string) {
    const href = publicShareDownloadUrl(token, entryId ? { entry: entryId } : {});
    window.location.assign(href);
  }

  return (
    <div className="public-share-page">
      <PublicTopbar label="公开只读分享" icon={<Link2 size={13} />} />

      <main className="public-share-main">
        {shareQuery.isPending ? (
          <div className="route-loading">
            <span className="spinner" aria-hidden="true" />
            正在读取分享内容…
          </div>
        ) : locked ? (
          <section className="public-share-card public-share-lock" aria-labelledby="share-lock-title">
            <div className="public-share-head">
              <div className="settings-icon" aria-hidden="true">
                <LockKeyhole size={22} />
              </div>
              <div>
                <p className="eyebrow">Protected share</p>
                <h1 id="share-lock-title">此分享已设置访问密码</h1>
                <p className="page-desc">请输入分享者提供的密码后继续查看与下载。</p>
              </div>
            </div>
            <form className="login-form" onSubmit={handleUnlock}>
              <label>
                <span>访问密码</span>
                <input
                  aria-label="访问密码"
                  type="password"
                  autoComplete="off"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  required
                />
              </label>
              {unlockMutation.isError ? (
                <p className="form-error" role="alert">
                  {unlockMutation.error.message === "invalid share password"
                    ? "密码错误，请重试。"
                    : unlockMutation.error.message}
                </p>
              ) : null}
              <button
                className="button primary"
                type="submit"
                disabled={unlockMutation.isPending}
              >
                {unlockMutation.isPending ? "正在验证…" : "解锁分享"}
              </button>
            </form>
          </section>
        ) : shareQuery.isError ? (
          <div className="empty-state">
            <div className="empty-icon" aria-hidden="true">
              <Link2 size={30} />
            </div>
            <h1>分享链接不可用</h1>
            <p className="form-error">
              {shareQuery.error.message || "分享链接不存在、已过期或已被撤销。"}
            </p>
            <a className="button secondary" href="/">
              返回 cloudfile
            </a>
          </div>
        ) : (
          <section className="public-share-card" aria-labelledby="public-share-title">
            <div className="public-share-head">
              <div className="settings-icon">
                {isFolder ? <FolderIcon size={24} /> : <FileText size={22} />}
              </div>
              <div>
                <p className="eyebrow">{isFolder ? "Shared folder" : "Shared file"}</p>
                <h1 id="public-share-title">{shareQuery.data?.name}</h1>
                <p className="page-desc">
                  {isFolder
                    ? "只读文件夹分享：可浏览并下载其中的文件"
                    : `只读文件分享${shareQuery.data?.sizeBytes != null ? ` · ${formatBytes(shareQuery.data.sizeBytes)}` : ""}`}
                  {" · 更新于 "}
                  {formatDate(shareQuery.data?.updatedAt ?? "")}
                </p>
              </div>
            </div>

            {isFolder ? (
              <>
                <div className="public-share-toolbar">
                  <nav className="breadcrumbs" aria-label="共享目录路径">
                    <button className="crumb" type="button" onClick={() => setCrumbs([])}>
                      {shareQuery.data?.name}
                    </button>
                    {crumbs.map((crumb, index) => (
                      <span className="crumb-wrap" key={crumb.id}>
                        <ChevronRight size={14} aria-hidden="true" />
                        <button
                          className="crumb"
                          type="button"
                          onClick={() => setCrumbs((previous) => previous.slice(0, index + 1))}
                        >
                          {crumb.name}
                        </button>
                      </span>
                    ))}
                  </nav>
                  <div className="public-share-download-links">
                    <a
                      className="button secondary compact"
                      href={publicShareDownloadUrl(token, {
                        entry: currentFolderId ?? undefined,
                      })}
                    >
                      <Download size={14} />
                      下载当前目录 ZIP
                    </a>
                    <a
                      className="button ghost compact"
                      href={publicShareDownloadUrl(token, {
                        entry: currentFolderId ?? undefined,
                        format: "tar.gz",
                      })}
                    >
                      tar.gz
                    </a>
                    <a
                      className="button ghost compact"
                      href={publicShareManifestUrl(token, "aria2")}
                    >
                      aria2 清单
                    </a>
                    <a
                      className="button ghost compact"
                      href={publicShareManifestUrl(token, "json")}
                    >
                      JSON 清单
                    </a>
                  </div>
                </div>
                {entriesQuery.isPending ? (
                  <div className="route-loading">
                    <span className="spinner" aria-hidden="true" />
                    正在加载目录…
                  </div>
                ) : entriesQuery.isError ? (
                  <div className="empty-state">
                    <h2>无法加载共享目录</h2>
                    <p className="form-error">{entriesQuery.error.message}</p>
                    <button
                      className="button secondary"
                      type="button"
                      onClick={() => entriesQuery.refetch()}
                    >
                      <RefreshCw size={16} />
                      重试
                    </button>
                  </div>
                ) : (entriesQuery.data ?? []).length === 0 ? (
                  <p className="workspace-notice">此文件夹为空。</p>
                ) : (
                  <div className="public-share-list">
                    {(entriesQuery.data ?? []).map((entry) =>
                      entry.kind === "folder" ? (
                        <div
                          className="public-share-row"
                          key={entry.id}
                          onDoubleClick={(event) => {
                            if (event.target instanceof Element && event.target.closest("a, button")) {
                              return;
                            }
                            setCrumbs((previous) => [...previous, { id: entry.id, name: entry.name }]);
                          }}
                        >
                          <FolderIcon size={20} />
                          <button
                            className="folder-link"
                            type="button"
                            onClick={() =>
                              setCrumbs((previous) => [...previous, { id: entry.id, name: entry.name }])
                            }
                          >
                            {entry.name}
                          </button>
                          <span className="file-meta">文件夹</span>
                          <a
                            className="button secondary compact"
                            href={publicShareDownloadUrl(token, { entry: entry.id })}
                            aria-label={`下载 ${entry.name}`}
                          >
                            <Download size={14} />
                            下载
                          </a>
                        </div>
                      ) : (
                        <div
                          className="public-share-row"
                          key={entry.id}
                          onDoubleClick={(event) => {
                            if (event.target instanceof Element && event.target.closest("a, button")) {
                              return;
                            }
                            if (isPreviewableFile(entry.contentType, entry.name)) {
                              setPreviewId(entry.id);
                            }
                          }}
                        >
                          <span className="entry-icon file" aria-hidden="true">
                            FILE
                          </span>
                          <span className="file-name">{entry.name}</span>
                          <span className="file-meta">
                            {formatBytes(entry.sizeBytes ?? 0)}
                          </span>
                          <div className="public-share-row-actions">
                            {isPreviewableFile(entry.contentType, entry.name) ? (
                              <button
                                className="button secondary compact"
                                type="button"
                                aria-label={`预览 ${entry.name}`}
                                onClick={() => setPreviewId(entry.id)}
                              >
                                <Eye size={14} />
                                预览
                              </button>
                            ) : null}
                            <a
                              className="button secondary compact"
                              href={publicShareDownloadUrl(token, { entry: entry.id })}
                              download={entry.name}
                            >
                              <Download size={14} />
                              下载
                            </a>
                          </div>
                        </div>
                      ),
                    )}
                  </div>
                )}
              </>
            ) : (
              <div className="public-share-actions">
                {shareQuery.data &&
                isPreviewableFile(shareQuery.data.contentType, shareQuery.data.name) ? (
                  <div className="public-share-preview">
                    <MediaPreviewStage
                      item={{
                        id: shareQuery.data.nodeId,
                        name: shareQuery.data.name,
                        contentType: shareQuery.data.contentType,
                        sizeBytes: shareQuery.data.sizeBytes,
                      }}
                      mode="public-file"
                      publicToken={token}
                      compact
                      onDownload={() => triggerPublicDownload()}
                    />
                  </div>
                ) : null}
                <div className="public-share-actions-row">
                  <a
                    className="button primary"
                    href={publicShareDownloadUrl(token)}
                    download={shareQuery.data?.name}
                  >
                    <Download size={16} />
                    下载文件
                  </a>
                  <a
                    className="button ghost compact"
                    href={publicShareCompatibleDownloadUrl(token)}
                  >
                    ?download=1
                  </a>
                </div>
                <p className="settings-note">
                  该链接为只读访问；如果无法访问，请联系分享者确认链接是否已过期或撤销。
                </p>
              </div>
            )}
          </section>
        )}
      </main>
      {previewId && previewIndex >= 0 ? (
        <PreviewDialog
          entries={previewableEntries}
          index={previewIndex}
          onIndexChange={(nextIndex) => {
            const next = previewableEntries[nextIndex];
            if (next) setPreviewId(next.id);
          }}
          onClose={() => setPreviewId(null)}
          publicShareToken={token}
          onDownload={(item) => triggerPublicDownload(item.id)}
        />
      ) : null}
    </div>
  );
}
