import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import {
  Download,
  Folder,
  Globe2,
  RefreshCw,
  Share2,
  Trash2,
  UserPlus,
  Users,
} from "lucide-react";
import { useEffect, useState } from "react";

import {
  fetchMyPublicLinks,
  fetchOutgoingShares,
  fetchReceivedShares,
  fetchSpaceMembers,
  removeSpaceMember,
  revokeNodeGrant,
  revokeShareLink,
  setNodeGrant,
  setSpaceMemberRole,
  type SpaceMemberDto,
} from "../api/share";
import {
  performDownload,
  requestDownload,
  fetchSpaces,
  type SpaceDto,
} from "../api/workspace";
import { useToast } from "../app/ToastProvider";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { DirectoryPicker, type DirectorySelection } from "../components/DirectoryPicker";
import { formatDate } from "../format";

type ShareTab = "received" | "outgoing" | "public";

const tabs: Array<{ id: ShareTab; label: string }> = [
  { id: "received", label: "与我共享" },
  { id: "outgoing", label: "我共享的" },
  { id: "public", label: "公开链接" },
];

const roleLabels: Record<string, string> = {
  owner: "所有者",
  admin: "管理员",
  editor: "编辑者",
  viewer: "查看者",
  member: "成员",
};

function permissionLabel(permission: string): string {
  return roleLabels[permission] ?? permission;
}

function isExpired(expiresAt: string | null | undefined): boolean {
  return Boolean(expiresAt && new Date(expiresAt).getTime() <= Date.now());
}

export function SharesPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { tab?: string };
  const activeTab: ShareTab =
    search.tab === "outgoing" || search.tab === "public" ? search.tab : "received";
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [revokeGrantTarget, setRevokeGrantTarget] = useState<{
    nodeType: string;
    nodeId: string;
    granteeType: string;
    granteeId: string;
    name: string;
    granteeName: string;
  } | null>(null);
  const [revokeLinkTarget, setRevokeLinkTarget] = useState<{
    id: string;
    name: string;
    tokenPrefix: string;
  } | null>(null);
  const [grantNodeType, setGrantNodeType] = useState<"file" | "folder">("folder");
  const [grantNodeId, setGrantNodeId] = useState("");
  const [grantSelection, setGrantSelection] = useState<DirectorySelection | null>(null);
  const [grantPermission, setGrantPermission] = useState("viewer");
  const [selectedSpaceId, setSelectedSpaceId] = useState("");
  const [memberSelection, setMemberSelection] = useState<DirectorySelection | null>(null);
  const [newMemberRole, setNewMemberRole] = useState("editor");

  const spacesQuery = useQuery({ queryKey: ["spaces"], queryFn: fetchSpaces });
  const receivedQuery = useQuery({
    queryKey: ["shares", "received"],
    queryFn: fetchReceivedShares,
    enabled: activeTab === "received",
    retry: false,
  });
  const outgoingQuery = useQuery({
    queryKey: ["shares", "outgoing"],
    queryFn: fetchOutgoingShares,
    enabled: activeTab === "outgoing",
    retry: false,
  });
  const publicQuery = useQuery({
    queryKey: ["shares", "public"],
    queryFn: fetchMyPublicLinks,
    enabled: activeTab === "public",
    retry: false,
  });

  const revokeGrantMutation = useMutation({
    mutationFn: (target: NonNullable<typeof revokeGrantTarget>) =>
      revokeNodeGrant(
        target.nodeType,
        target.nodeId,
        target.granteeType,
        target.granteeId,
      ),
    onSuccess: async () => {
      toast.notify("已撤销共享授权", "success");
      setRevokeGrantTarget(null);
      await queryClient.invalidateQueries({ queryKey: ["shares"] });
      await queryClient.invalidateQueries({ queryKey: ["entries"] });
      await queryClient.invalidateQueries({ queryKey: ["spaces"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const revokeLinkMutation = useMutation({
    mutationFn: (linkId: string) => revokeShareLink(linkId),
    onSuccess: async () => {
      toast.notify("分享链接已撤销", "success");
      setRevokeLinkTarget(null);
      await queryClient.invalidateQueries({ queryKey: ["shares", "public"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const updateGrantMutation = useMutation({
    mutationFn: (input: {
      nodeType: string;
      nodeId: string;
      granteeType: string;
      granteeId: string;
      permission: string;
    }) =>
      setNodeGrant(
        input.nodeType,
        input.nodeId,
        input.granteeType,
        input.granteeId,
        input.permission,
      ),
    onSuccess: async () => {
      toast.notify("已更新共享权限", "success");
      await queryClient.invalidateQueries({ queryKey: ["shares", "outgoing"] });
      await queryClient.invalidateQueries({ queryKey: ["node-grants"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const addGrantMutation = useMutation({
    mutationFn: () => {
      const nodeId = grantNodeId.trim();
      if (!nodeId) throw new Error("请填写节点 ID");
      if (!grantSelection) throw new Error("请先查找并选择用户或团队");
      return setNodeGrant(
        grantNodeType,
        nodeId,
        grantSelection.granteeType,
        grantSelection.granteeId,
        grantPermission,
      );
    },
    onSuccess: async () => {
      setGrantNodeId("");
      setGrantSelection(null);
      toast.notify("已添加节点授权", "success");
      await queryClient.invalidateQueries({ queryKey: ["shares", "outgoing"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const teamSpaces = (spacesQuery.data ?? []).filter(
    (space: SpaceDto) =>
      space.kind === "team" && (space.role === "owner" || space.role === "admin"),
  );
  const membersQuery = useQuery({
    queryKey: ["space-members", selectedSpaceId],
    queryFn: () => fetchSpaceMembers(selectedSpaceId),
    enabled: Boolean(selectedSpaceId),
    retry: false,
  });

  useEffect(() => {
    if (
      teamSpaces.length > 0 &&
      !teamSpaces.some((space: SpaceDto) => space.id === selectedSpaceId)
    ) {
      setSelectedSpaceId(teamSpaces[0]!.id);
    }
  }, [selectedSpaceId, teamSpaces]);

  const addMemberMutation = useMutation({
    mutationFn: () => {
      if (!memberSelection) throw new Error("请先查找并选择用户");
      return setSpaceMemberRole(
        selectedSpaceId,
        memberSelection.granteeId,
        newMemberRole,
      );
    },
    onSuccess: async () => {
      setMemberSelection(null);
      toast.notify("已更新空间成员", "success");
      await queryClient.invalidateQueries({
        queryKey: ["space-members", selectedSpaceId],
      });
      await queryClient.invalidateQueries({ queryKey: ["shares", "received"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const updateMemberMutation = useMutation({
    mutationFn: (input: { userId: string; role: string }) =>
      setSpaceMemberRole(selectedSpaceId, input.userId, input.role),
    onSuccess: async () => {
      toast.notify("已调整成员角色", "success");
      await queryClient.invalidateQueries({
        queryKey: ["space-members", selectedSpaceId],
      });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  const removeMemberMutation = useMutation({
    mutationFn: (userId: string) => removeSpaceMember(selectedSpaceId, userId),
    onSuccess: async () => {
      toast.notify("已移除空间成员", "success");
      await queryClient.invalidateQueries({
        queryKey: ["space-members", selectedSpaceId],
      });
      await queryClient.invalidateQueries({ queryKey: ["shares", "received"] });
    },
    onError: (error) => toast.notify(error.message, "error"),
  });

  async function handleDownload(fileId: string, name: string) {
    setDownloadingId(fileId);
    try {
      const ticket = await requestDownload(fileId, "direct", true);
      await performDownload(ticket);
      toast.notify(`已开始下载 ${name}`, "success");
    } catch (error) {
      toast.notify(error instanceof Error ? error.message : "下载失败", "error");
    } finally {
      setDownloadingId(null);
    }
  }

  function switchTab(tab: ShareTab) {
    void navigate({ to: "/shares", search: { tab } });
  }

  function refreshActive() {
    if (activeTab === "received") void receivedQuery.refetch();
    else if (activeTab === "outgoing") void outgoingQuery.refetch();
    else void publicQuery.refetch();
  }

  const refreshing =
    activeTab === "received"
      ? receivedQuery.isFetching
      : activeTab === "outgoing"
        ? outgoingQuery.isFetching
        : publicQuery.isFetching;

  const sharedSpaces = (spacesQuery.data ?? []).filter(
    (space: SpaceDto) => space.kind === "team" || space.role !== "owner",
  );

  return (
    <section className="page-stack" aria-labelledby="shares-title">
      <header className="page-header">
        <div>
          <p className="eyebrow">Sharing</p>
          <h1 id="shares-title">共享</h1>
          <p className="page-desc">
            管理租户内的节点授权、团队共享空间与公开只读链接；内部共享内容继续在文件页中浏览。
          </p>
        </div>
        <button
          className="button secondary"
          type="button"
          onClick={refreshActive}
          disabled={refreshing}
        >
          <RefreshCw size={16} className={refreshing ? "spin" : ""} />
          刷新
        </button>
      </header>

      <div className="shares-tabs" role="tablist" aria-label="共享视图">
        {tabs.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            aria-selected={activeTab === tab.id}
            className={`shares-tab${activeTab === tab.id ? " active" : ""}`}
            onClick={() => switchTab(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      {activeTab === "received" ? (
        <div className="page-stack">
          <article className="settings-card">
            <div className="settings-card-head">
              <div className="settings-icon">
                <Users size={20} />
              </div>
              <div>
                <h2>团队 / 共享空间</h2>
                <p>你作为成员或被授权者加入的空间</p>
              </div>
            </div>
            {spacesQuery.isPending ? (
              <p className="settings-note">正在加载空间…</p>
            ) : sharedSpaces.length === 0 ? (
              <p className="workspace-notice">暂无团队或共享空间。</p>
            ) : (
              <div className="shared-space-grid">
                {sharedSpaces.map((space) => (
                  <Link
                    key={space.id}
                    className="shared-space-card"
                    to="/files/space/$spaceId"
                    params={{ spaceId: space.id }}
                  >
                    <Folder size={20} />
                    <span className="cell-stack">
                      <strong>{space.name}</strong>
                      <span className="cell-muted">
                        {space.kind === "team" ? "团队空间" : "共享空间"} ·{" "}
                        {permissionLabel(space.role)}
                      </span>
                    </span>
                  </Link>
                ))}
              </div>
            )}
          </article>

          <article className="settings-card">
            <div className="settings-card-head">
              <div className="settings-icon">
                <Share2 size={20} />
              </div>
              <div>
                <h2>共享给我的节点</h2>
                <p>直接被授权或通过团队授权的文件/文件夹根</p>
              </div>
            </div>
            {receivedQuery.isPending ? (
              <p className="settings-note">正在加载收到的共享…</p>
            ) : receivedQuery.isError ? (
              <div className="empty-state compact-empty">
                <p className="form-error">{receivedQuery.error.message}</p>
                <button className="button secondary compact" type="button" onClick={() => receivedQuery.refetch()}>
                  重试
                </button>
              </div>
            ) : (receivedQuery.data ?? []).length === 0 ? (
              <p className="workspace-notice">目前没有直接共享给你的文件或文件夹。</p>
            ) : (
              <div className="simple-table-wrap">
                <table className="simple-table">
                  <thead>
                    <tr>
                      <th>名称</th>
                      <th>类型</th>
                      <th>来自空间</th>
                      <th>权限</th>
                      <th>授权方式</th>
                      <th>更新时间</th>
                      <th>操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {(receivedQuery.data ?? []).map((item) => (
                      <tr key={`${item.granteeType}-${item.granteeId}-${item.nodeType}-${item.nodeId}`}>
                        <td>
                          <div className="file-name-cell">
                            <span className={`entry-icon ${item.nodeType === "folder" ? "folder" : "file"}`} aria-hidden="true">
                              {item.nodeType === "folder" ? <Folder size={17} /> : "FILE"}
                            </span>
                            <span className="file-name">{item.name}</span>
                          </div>
                        </td>
                        <td>{item.nodeType === "folder" ? "文件夹" : "文件"}</td>
                        <td>{item.spaceName}</td>
                        <td>
                          <span className="role-pill">{permissionLabel(item.permission)}</span>
                        </td>
                        <td>{item.granteeType === "team" ? "团队授权" : "用户授权"}</td>
                        <td>{formatDate(item.updatedAt)}</td>
                        <td>
                          {item.nodeType === "folder" ? (
                            <Link
                              className="button secondary compact"
                              to="/files/space/$spaceId/folder/$folderId"
                              params={{ spaceId: item.spaceId, folderId: item.nodeId }}
                            >
                              打开
                            </Link>
                          ) : (
                            <button
                              className="button secondary compact"
                              type="button"
                              disabled={downloadingId === item.nodeId}
                              onClick={() => void handleDownload(item.nodeId, item.name)}
                            >
                              <Download size={14} />
                              下载
                            </button>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </article>
        </div>
      ) : activeTab === "outgoing" ? (
        <div className="page-stack">
          <article className="settings-card">
            <div className="settings-card-head">
              <div className="settings-icon">
                <Share2 size={20} />
              </div>
              <div>
                <h2>我共享出去的授权</h2>
                <p>你创建或管理的节点授权（按空间管理员权限）；权限调整与撤销立即生效</p>
              </div>
            </div>

            <div className="shares-add-form" aria-label="添加节点授权">
              <p className="field-label">添加节点授权</p>
              <div className="shares-add-grid">
                <select
                  aria-label="授权节点类型"
                  value={grantNodeType}
                  onChange={(event) =>
                    setGrantNodeType(event.target.value as "file" | "folder")
                  }
                >
                  <option value="folder">文件夹</option>
                  <option value="file">文件</option>
                </select>
                <input
                  aria-label="授权节点 ID"
                  type="text"
                  placeholder="节点 UUID（可在文件详情查看）"
                  value={grantNodeId}
                  onChange={(event) => setGrantNodeId(event.target.value)}
                />
                <DirectoryPicker value={grantSelection} onChange={setGrantSelection} />
                <select
                  aria-label="授权权限"
                  value={grantPermission}
                  onChange={(event) => setGrantPermission(event.target.value)}
                >
                  <option value="viewer">查看者</option>
                  <option value="editor">编辑者</option>
                  <option value="admin">管理员</option>
                </select>
                <button
                  className="button secondary"
                  type="button"
                  disabled={addGrantMutation.isPending}
                  onClick={() => addGrantMutation.mutate()}
                >
                  添加授权
                </button>
              </div>
              {addGrantMutation.isError ? (
                <p className="form-error" role="alert">
                  {addGrantMutation.error.message}
                </p>
              ) : null}
              <p className="settings-note">
                也可以打开文件/文件夹详情的“分享链接”，在“内部共享（节点授权）”区直接管理当前节点授权。
              </p>
            </div>

            {outgoingQuery.isPending ? (
              <p className="settings-note">正在加载共享授权…</p>
            ) : outgoingQuery.isError ? (
              <div className="empty-state compact-empty">
                <p className="form-error">{outgoingQuery.error.message}</p>
                <button className="button secondary compact" type="button" onClick={() => outgoingQuery.refetch()}>
                  重试
                </button>
              </div>
            ) : (outgoingQuery.data ?? []).length === 0 ? (
              <p className="workspace-notice">尚未向其他用户或团队授权节点。</p>
            ) : (
              <div className="simple-table-wrap">
                <table className="simple-table">
                  <thead>
                    <tr>
                      <th>节点</th>
                      <th>类型</th>
                      <th>所属空间</th>
                      <th>被授权者</th>
                      <th>权限</th>
                      <th>创建时间</th>
                      <th>操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {(outgoingQuery.data ?? []).map((item) => (
                      <tr key={item.grantId}>
                        <td>{item.name}</td>
                        <td>{item.nodeType === "folder" ? "文件夹" : "文件"}</td>
                        <td>{item.spaceName}</td>
                        <td>
                          {item.granteeName ?? item.granteeId.slice(0, 8)} ·{" "}
                          {item.granteeType === "team" ? "团队" : "用户"}
                        </td>
                        <td>
                          <select
                            aria-label={`调整 ${item.granteeName ?? item.granteeId} 的权限`}
                            value={item.permission}
                            disabled={updateGrantMutation.isPending}
                            onChange={(event) =>
                              updateGrantMutation.mutate({
                                nodeType: item.nodeType,
                                nodeId: item.nodeId,
                                granteeType: item.granteeType,
                                granteeId: item.granteeId,
                                permission: event.target.value,
                              })
                            }
                          >
                            <option value="viewer">查看者</option>
                            <option value="editor">编辑者</option>
                            <option value="admin">管理员</option>
                          </select>
                        </td>
                        <td>{formatDate(item.createdAt)}</td>
                        <td>
                          <button
                            className="text-button danger-text"
                            type="button"
                            onClick={() =>
                              setRevokeGrantTarget({
                                nodeType: item.nodeType,
                                nodeId: item.nodeId,
                                granteeType: item.granteeType,
                                granteeId: item.granteeId,
                                name: item.name,
                                granteeName: item.granteeName ?? item.granteeId,
                              })
                            }
                          >
                            <Trash2 size={14} />
                            撤销
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </article>

          <article className="settings-card">
            <div className="settings-card-head">
              <div className="settings-icon">
                <UserPlus size={20} />
              </div>
              <div>
                <h2>团队空间成员</h2>
                <p>选择你管理的团队空间，添加/调整/移除成员；必须保留至少一名所有者</p>
              </div>
            </div>
            {spacesQuery.isPending ? (
              <p className="settings-note">正在加载空间…</p>
            ) : teamSpaces.length === 0 ? (
              <p className="workspace-notice">没有你可管理的团队空间（需要团队空间所有者或管理员）。</p>
            ) : (
              <>
                <label className="shares-space-select">
                  <span>团队空间</span>
                  <select
                    aria-label="选择团队空间"
                    value={selectedSpaceId}
                    onChange={(event) => {
                      setSelectedSpaceId(event.target.value);
                      setMemberSelection(null);
                    }}
                  >
                    {teamSpaces.map((space: SpaceDto) => (
                      <option key={space.id} value={space.id}>
                        {space.name}（{permissionLabel(space.role)}）
                      </option>
                    ))}
                  </select>
                </label>

                <div className="shares-add-form" aria-label="添加空间成员">
                  <div className="shares-add-grid">
                    <DirectoryPicker
                      types={["user"]}
                      value={memberSelection}
                      onChange={setMemberSelection}
                      searchLabel="查找空间成员"
                      selectLabel="选择空间成员"
                      submitLabel="搜索空间成员"
                    />
                    <select
                      aria-label="成员角色"
                      value={newMemberRole}
                      onChange={(event) => setNewMemberRole(event.target.value)}
                    >
                      <option value="viewer">查看者</option>
                      <option value="editor">编辑者</option>
                      <option value="admin">管理员</option>
                      <option value="owner">所有者</option>
                    </select>
                    <button
                      className="button secondary"
                      type="button"
                      disabled={addMemberMutation.isPending}
                      onClick={() => addMemberMutation.mutate()}
                    >
                      添加成员
                    </button>
                  </div>
                  {addMemberMutation.isError ? (
                    <p className="form-error" role="alert">
                      {addMemberMutation.error.message}
                    </p>
                  ) : null}
                </div>

                {membersQuery.isPending ? (
                  <p className="settings-note">正在加载空间成员…</p>
                ) : membersQuery.isError ? (
                  <div className="empty-state compact-empty">
                    <p className="form-error">{membersQuery.error.message}</p>
                    <button className="button secondary compact" type="button" onClick={() => membersQuery.refetch()}>
                      重试
                    </button>
                  </div>
                ) : (
                  <div className="simple-table-wrap">
                    <table className="simple-table">
                      <thead>
                        <tr>
                          <th>成员</th>
                          <th>邮箱</th>
                          <th>角色</th>
                          <th>加入时间</th>
                          <th>操作</th>
                        </tr>
                      </thead>
                      <tbody>
                        {(membersQuery.data ?? []).map((member: SpaceMemberDto) => (
                          <tr key={member.userId}>
                            <td>{member.displayName}</td>
                            <td>{member.email ?? "—"}</td>
                            <td>
                              <select
                                aria-label={`调整 ${member.displayName} 的角色`}
                                value={member.role}
                                disabled={updateMemberMutation.isPending}
                                onChange={(event) =>
                                  updateMemberMutation.mutate({
                                    userId: member.userId,
                                    role: event.target.value,
                                  })
                                }
                              >
                                <option value="viewer">查看者</option>
                                <option value="editor">编辑者</option>
                                <option value="admin">管理员</option>
                                <option value="owner">所有者</option>
                              </select>
                            </td>
                            <td>{formatDate(member.createdAt)}</td>
                            <td>
                              <button
                                className="text-button danger-text"
                                type="button"
                                aria-label={`移除成员 ${member.displayName}`}
                                disabled={removeMemberMutation.isPending}
                                onClick={() =>
                                  removeMemberMutation.mutate(member.userId)
                                }
                              >
                                <Trash2 size={14} />
                                移除
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </>
            )}
          </article>
        </div>
      ) : (
        <article className="settings-card">
          <div className="settings-card-head">
            <div className="settings-icon">
              <Globe2 size={20} />
            </div>
            <div>
              <h2>我的公开只读链接</h2>
              <p>不显示明文 token；显示密码保护、访问/下载次数与固定版本；新链接请从文件/文件夹详情抽屉创建</p>
            </div>
          </div>
          {publicQuery.isPending ? (
            <p className="settings-note">正在加载公开链接…</p>
          ) : publicQuery.isError ? (
            <div className="empty-state compact-empty">
              <p className="form-error">{publicQuery.error.message}</p>
              <button className="button secondary compact" type="button" onClick={() => publicQuery.refetch()}>
                重试
              </button>
            </div>
          ) : (publicQuery.data ?? []).length === 0 ? (
            <p className="workspace-notice">尚未创建公开分享链接。</p>
          ) : (
            <div className="simple-table-wrap">
              <table className="simple-table">
                <thead>
                  <tr>
                    <th>节点</th>
                    <th>类型</th>
                    <th>前缀</th>
                    <th>状态 / 保护</th>
                    <th>次数</th>
                    <th>版本</th>
                    <th>创建 / 最近访问</th>
                    <th>过期时间</th>
                    <th>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {(publicQuery.data ?? []).map((item) => {
                    const expired = isExpired(item.expiresAt);
                    return (
                      <tr key={item.id}>
                        <td>{item.name}</td>
                        <td>{item.nodeType === "folder" ? "文件夹" : "文件"}</td>
                        <td>
                          <code>{item.tokenPrefix}…</code>
                        </td>
                        <td>
                          <div className="cell-stack">
                            <span className={`status-pill ${expired ? "status-expired" : "status-active"}`}>
                              {expired ? "已过期" : "有效"}
                            </span>
                            <span className="cell-muted">
                              {item.passwordProtected ? "密码保护" : "无密码"}
                            </span>
                          </div>
                        </td>
                        <td>
                          <div className="cell-stack">
                            <span>
                              访问 {item.viewCount ?? 0}/{item.maxViews ?? "∞"}
                            </span>
                            <span className="cell-muted">
                              下载 {item.downloadCount ?? 0}/{item.maxDownloads ?? "∞"}
                            </span>
                          </div>
                        </td>
                        <td>
                          {item.pinnedVersionNo
                            ? `固定 v${item.pinnedVersionNo}`
                            : "跟随最新"}
                        </td>
                        <td>
                          <div className="cell-stack">
                            <span>{formatDate(item.createdAt)}</span>
                            <span className="cell-muted">
                              {item.lastAccessedAt ? formatDate(item.lastAccessedAt) : "尚未访问"}
                            </span>
                          </div>
                        </td>
                        <td>{item.expiresAt ? formatDate(item.expiresAt) : "不过期"}</td>
                        <td>
                          <button
                            className="text-button danger-text"
                            type="button"
                            onClick={() =>
                              setRevokeLinkTarget({
                                id: item.id,
                                name: item.name,
                                tokenPrefix: item.tokenPrefix,
                              })
                            }
                          >
                            <Trash2 size={14} />
                            撤销
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </article>
      )}

      <ConfirmDialog
        open={Boolean(revokeGrantTarget)}
        title="撤销共享授权"
        description={
          revokeGrantTarget ? (
            <p>
              确定撤销 <strong>{revokeGrantTarget.granteeName}</strong> 对{" "}
              <strong>{revokeGrantTarget.name}</strong> 的访问权限吗？撤销立即生效。
            </p>
          ) : null
        }
        confirmLabel="确认撤销"
        tone="danger"
        pending={revokeGrantMutation.isPending}
        error={revokeGrantMutation.isError ? revokeGrantMutation.error.message : null}
        onConfirm={() => {
          if (revokeGrantTarget) revokeGrantMutation.mutate(revokeGrantTarget);
        }}
        onClose={() => {
          if (!revokeGrantMutation.isPending) setRevokeGrantTarget(null);
        }}
      />

      <ConfirmDialog
        open={Boolean(revokeLinkTarget)}
        title="撤销分享链接"
        description={
          revokeLinkTarget ? (
            <p>
              确定撤销 <code>{revokeLinkTarget.tokenPrefix}…</code>（{revokeLinkTarget.name}）吗？已分享的链接将立即失效。
            </p>
          ) : null
        }
        confirmLabel="确认撤销"
        tone="danger"
        pending={revokeLinkMutation.isPending}
        error={revokeLinkMutation.isError ? revokeLinkMutation.error.message : null}
        onConfirm={() => {
          if (revokeLinkTarget) revokeLinkMutation.mutate(revokeLinkTarget.id);
        }}
        onClose={() => {
          if (!revokeLinkMutation.isPending) setRevokeLinkTarget(null);
        }}
      />
    </section>
  );
}
