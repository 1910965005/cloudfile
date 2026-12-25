import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import {
  File,
  FileArchive,
  FileAudio,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Folder,
  Presentation,
  RefreshCw,
  Search,
} from "lucide-react";
import { type FormEvent, useState } from "react";

import { searchFiles, type SearchHit } from "../api/extras";
import { describeEntryType, formatBytes, formatDate } from "../format";

export function SearchPage() {
  const navigate = useNavigate();
  const [draft, setDraft] = useState("");
  const [query, setQuery] = useState("");
  const [kind, setKind] = useState<"all" | "file" | "folder">("all");

  const resultsQuery = useQuery({
    queryKey: ["search", query, kind],
    queryFn: () =>
      searchFiles({
        q: query,
        kind: kind === "all" ? null : kind,
        limit: 100,
        offset: 0,
      }),
    enabled: query.trim().length > 0,
    retry: false,
  });

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setQuery(draft.trim());
  }

  function openHit(hit: SearchHit) {
    if (hit.nodeType === "folder") {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId: hit.spaceId, folderId: hit.nodeId },
      });
    } else {
      if (hit.parentId) {
        void navigate({
          to: "/files/space/$spaceId/folder/$folderId",
          params: { spaceId: hit.spaceId, folderId: hit.parentId },
          search: { file: hit.nodeId },
        });
      } else {
        void navigate({
          to: "/files/space/$spaceId",
          params: { spaceId: hit.spaceId },
          search: { file: hit.nodeId },
        });
      }
    }
  }

  function hitTypeLabel(hit: SearchHit) {
    return describeEntryType({
      kind: hit.nodeType,
      name: hit.name,
      contentType: hit.contentType,
    });
  }

  function HitIcon({ hit }: { hit: SearchHit }) {
    if (hit.nodeType === "folder") return <Folder size={18} />;
    const type = hitTypeLabel(hit);
    if (type.startsWith("视频")) return <FileVideo size={18} />;
    if (type.startsWith("音乐")) return <FileAudio size={18} />;
    if (type.startsWith("图片")) return <FileImage size={18} />;
    if (type.includes("Excel") || type.includes("CSV")) return <FileSpreadsheet size={18} />;
    if (type.includes("PPT")) return <Presentation size={18} />;
    if (type.includes("压缩包")) return <FileArchive size={18} />;
    if (type.includes("文本") || type.includes("JSON") || type.includes("XML") || type.includes("网页")) {
      return <FileText size={18} />;
    }
    return <File size={18} />;
  }

  const items = resultsQuery.data?.items ?? [];

  return (
    <section className="page-stack" aria-labelledby="search-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Search</p>
          <h1 id="search-title">全局搜索</h1>
          <p className="page-desc">
            跨你有权访问的空间搜索文件和文件夹名称；可按类型筛选。结果按最近修改时间排序。
          </p>
        </div>
      </header>

      <form className="search-page-form" onSubmit={handleSubmit}>
        <label className="search-page-input">
          <Search size={18} />
          <input
            aria-label="搜索文件或文件夹"
            type="search"
            placeholder="输入名称关键词，例如：报告 / 项目"
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            autoFocus
          />
        </label>
        <select
          aria-label="搜索类型"
          value={kind}
          onChange={(event) => setKind(event.target.value as "all" | "file" | "folder")}
        >
          <option value="all">全部类型</option>
          <option value="file">仅文件</option>
          <option value="folder">仅文件夹</option>
        </select>
        <button className="button primary" type="submit" disabled={!draft.trim()}>
          <Search size={16} />
          搜索
        </button>
      </form>

      {query.trim() === "" ? (
        <div className="empty-state">
          <div className="empty-icon" aria-hidden="true">
            <Search size={28} />
          </div>
          <h2>开始搜索</h2>
          <p>输入文件名或文件夹名关键词，跨空间查找内容。</p>
        </div>
      ) : resultsQuery.isPending ? (
        <div className="route-loading">
          <span className="spinner" aria-hidden="true" />
          正在搜索…
        </div>
      ) : resultsQuery.isError ? (
        <div className="empty-state">
          <h2>搜索失败</h2>
          <p className="form-error">{resultsQuery.error.message}</p>
          <button className="button secondary" type="button" onClick={() => resultsQuery.refetch()}>
            <RefreshCw size={16} />
            重试
          </button>
        </div>
      ) : items.length === 0 ? (
        <div className="empty-state">
          <h2>没有匹配结果</h2>
          <p>尝试更换关键词或取消类型筛选。</p>
        </div>
      ) : (
        <div className="file-table">
          <div className="search-result-summary cell-muted">
            找到 {resultsQuery.data?.total ?? items.length} 个结果
          </div>
          {items.map((hit) => (
            <div className="file-row search-hit-row" role="row" key={`${hit.nodeType}-${hit.nodeId}`}>
              <div className="file-name-cell">
                <span
                  className={`entry-icon ${hit.nodeType === "folder" ? "folder" : `search-${hit.nodeType}-icon`}`}
                  aria-hidden="true"
                >
                  <HitIcon hit={hit} />
                </span>
                <button
                  type="button"
                  className="file-name folder-link file-name-button"
                  title={hit.name}
                  onClick={() => openHit(hit)}
                >
                  {hit.name}
                </button>
              </div>
              <span className="file-meta">{hitTypeLabel(hit)}</span>
              <span className="file-meta">{hit.spaceName}</span>
              <span className="file-meta">
                {hit.nodeType === "folder" ? "—" : formatBytes(hit.sizeBytes ?? 0)}
              </span>
              <span className="file-meta">{formatDate(hit.updatedAt)}</span>
              <div className="search-hit-actions">
                <button
                  type="button"
                  className="button secondary compact"
                  aria-label={hit.nodeType === "folder" ? `进入目录 ${hit.name}` : `查看文件详情 ${hit.name}`}
                  onClick={() => openHit(hit)}
                >
                  {hit.nodeType === "folder" ? "进入" : "详情"}
                </button>
              </div>
            </div>
          ))}
          <div className="workspace-notice">
            需要进入所在目录查看完整路径与版本？<Link to="/files">返回文件页</Link>
          </div>
        </div>
      )}
    </section>
  );
}
