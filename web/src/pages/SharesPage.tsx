import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import * as Dialog from "@radix-ui/react-dialog";
import {
  Download,
  RefreshCw,
  Share2,
  Trash2,
  UserPlus,
  Users,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";

import {
  fetchOutgoingShares,
  fetchReceivedShares,
  fetchSpaceMembers,
  removeSpaceMember,
  revokeNodeGrant,
  setNodeGrant,
  setSpaceMemberRole,
  type ReceivedShareDto,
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
import { FileRequestsManager } from "../components/FileRequestsManager";
import { PublicLinksManager } from "../components/PublicLinksManager";
import { FolderIcon } from "../components/FolderIcon";
import { UserAvatar, UserStatus } from "../components/UserAvatar";
import { formatDate } from "../format";

type ShareTab = "received" | "outgoing" | "public" | "requests";

const tabs: Array<{ id: ShareTab; label: string }> = [
  { id: "received", label: "与我共享" },
  { id: "outgoing", label: "我共享的" },
  { id: "public", label: "公开链接" },
  { id: "requests", label: "文件请求" },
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

export function SharesPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as { tab?: string };
  const activeTab: ShareTab =
    search.tab === "outgoing" ||
    search.tab === "public" ||
    search.tab === "requests"
      ? search.tab
      : "received";
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [revokeGrantTarget, setRevokeGrantTarget] = useState<{
    nodeId: string;
    granteeType: string;
    granteeId: string;
    name: string;
    granteeName: string;
  } | null>(null);
  const [grantNodeId, setGrantNodeId] = useState("");
  const [grantSelection, setGrantSelection] = useState<DirectorySelection | null>(null);
  const [grantPermission, setGrantPermission] = useState("viewer");
  const [selectedSpaceId, setSelectedSpaceId] = useState("");
  const [memberSelection, setMemberSelection] = useState<DirectorySelection | null>(null);
  const [newMemberRole, setNewMemberRole] = useState("editor");
  const [selectedReceivedKey, setSelectedReceivedKey] = useState<string | null>(null);
  const [receivedFileDetail, setReceivedFileDetail] = useState<ReceivedShareDto | null>(null);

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

  const revokeGrantMutation = useMutation({
    mutationFn: (target: NonNullable<typeof revokeGrantTarget>) =>
      revokeNodeGrant(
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

  const updateGrantMutation = useMutation({
    mutationFn: (input: {
      nodeId: string;
      granteeType: string;
      granteeId: string;
      permission: string;
    }) =>
      setNodeGrant(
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

  function isReceivedControlTarget(target: EventTarget | null) {
    return (
      target instanceof Element &&
      Boolean(target.closest("input, button, a, label, select, textarea, [role='menu']"))
    );
  }

  function openReceivedShare(item: ReceivedShareDto) {
    if (item.kind === "folder") {
      void navigate({
        to: "/files/space/$spaceId/folder/$folderId",
        params: { spaceId: item.spaceId, folderId: item.nodeId },
        search: { from: "shares" },
      });
      return;
    }
    setReceivedFileDetail(item);
  }

  function switchTab(tab: ShareTab) {
    void navigate({ to: "/shares", search: { tab } });
  }

  const activeQuery =
    activeTab === "received"
      ? receivedQuery
      : activeTab === "outgoing"
        ? outgoingQuery
        : undefined;

  function refreshActive() {
    void activeQuery?.refetch();
    if (activeTab === "public") {
      void queryClient.invalidateQueries({ queryKey: ["shares", "public"] });
    } else if (activeTab === "requests") {
      void queryClient.invalidateQueries({ queryKey: ["file-requests"] });
    }
  }

  const refreshing = activeQuery?.isFetching ?? false;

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
            管理租户内的节点授权、团队共享空间、公开只读链接与文件请求；内部共享内容继续在文件页中浏览。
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
                    search={{ from: "shares" }}
                  >
                    <FolderIcon size={22} />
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
                <p>直接被授权或通过团队授权的文件/文件夹根；双击目录直接打开，单击选中</p>
              </div>
            </div>
            {receivedQuery.isPending ? (
              <p className="settings-note">正在加载收到的共享…</p>
            ) : receivedQuery.isError ? (
              <div className="empty-state compact-empty" role="alert">
                <p className="form-error">{receivedQuery.error.message}</p>
                <button className="button secondary compact" type="button" onClick={() => receivedQuery.refetch()}>
                  重试
                </button>
              </div>
            ) : (receivedQuery.data ?? []).length === 0 ? (
              <p className="workspace-notice">目前没有直接共享给你的文件或文件夹。</p>
            ) : (
              <div className="simple-table-wrap">
                <table className="simple-table shares-received-table">
                  <thead>
                    <tr>
                      <th>名称 / 来源路径</th>
                      <th>类型</th>
                      <th>来自空间</th>
                      <th>共享者</th>
                      <th>权限</th>
                      <th>授权方式</th>
                      <th>更新时间</th>
                      <th>操作</th>
                    </tr>
                  </thead>
                  <tbody>
                    {(receivedQuery.data ?? []).map((item) => {
                      const rowKey = item.grantId;
                      const selected = selectedReceivedKey === rowKey;
                      return (
                        <tr
                          key={rowKey}
                          className={`share-received-row${selected ? " selected" : ""}`}
                          tabIndex={0}
                          aria-selected={selected}
                          onClick={(event) => {
                            if (isReceivedControlTarget(event.target)) return;
                            setSelectedReceivedKey(rowKey);
                          }}
                          onDoubleClick={(event) => {
                            if (isReceivedControlTarget(event.target)) return;
                            event.preventDefault();
                            openReceivedShare(item);
                          }}
                          onKeyDown={(event) => {
                            if (event.target !== event.currentTarget) return;
                            if (event.key === "Enter") {
                              event.preventDefault();
                              openReceivedShare(item);
                            } else if (event.key === " ") {
                              event.preventDefault();
                              setSelectedReceivedKey(rowKey);
                            }
                          }}
                        >
                          <td>
                            <div className="file-name-cell shares-name-cell">
                              {item.kind === "folder" ? (
                                <FolderIcon size={20} />
                              ) : (
                                <span className="entry-icon file" aria-hidden="true">FILE</span>
                              )}
                              <span className="cell-stack">
                                <button
                                  className="file-name folder-link file-name-button"
                                  type="button"
                                  title={item.name}
                                  onClick={(event) => {
                                    event.stopPropagation();
                                    setSelectedReceivedKey(rowKey);
                                  }}
                                  onDoubleClick={(event) => {
                                    event.preventDefault();
                                    event.stopPropagation();
                                    openReceivedShare(item);
                                  }}
                                >
                                  {item.name}
                                </button>
                                <span className="shares-source-path" title={item.sourcePath ?? "/"}>
                                  {item.sourcePath ?? "/"}
                                </span>
                              </span>
                            </div>
                          </td>
                          <td>{item.kind === "folder" ? "文件夹" : "文件"}</td>
                          <td>
                            <span className="cell-stack">
                              <span>{item.spaceName}</span>
                              <span className="cell-muted">
                                {item.spaceKind === "team" ? "团队空间" : "个人空间"}
                              </span>
                            </span>
                          </td>
                          <td>
                            {item.sharedBy ? (
                              <Link
                                className="shares-user-link"
                                to="/users/$userId"
                                params={{ userId: item.sharedBy.userId }}
                                onClick={(event) => event.stopPropagation()}
                              >
                                <UserAvatar
                                  user={{
                                    id: item.sharedBy.userId,
                                    displayName: item.sharedBy.displayName,
                                    avatarUrl: item.sharedBy.avatarUrl,
                                  }}
                                  size="sm"
                                />
                                <span className="cell-stack">
                                  <strong>{item.sharedBy.displayName}</strong>
                                  <UserStatus
                                    emoji={item.sharedBy.statusEmoji}
                                    text={item.sharedBy.statusText}
                                  />
                                </span>
                              </Link>
                            ) : (
                              <span className="cell-muted">未知</span>
                            )}
                          </td>
                          <td>
                            <span className="role-pill">{permissionLabel(item.permission)}</span>
                          </td>
                          <td>
                            {item.granteeType === "team"
                              ? `团队授权${item.teamName ? ` · ${item.teamName}` : ""}`
                              : "用户授权"}
                          </td>
                          <td>{formatDate(item.updatedAt)}</td>
                          <td>
                            {item.kind === "folder" ? (
                              <Link
                                className="button secondary compact"
                                to="/files/space/$spaceId/folder/$folderId"
                                params={{ spaceId: item.spaceId, folderId: item.nodeId }}
                                search={{ from: "shares" }}
                                onClick={(event) => event.stopPropagation()}
                              >
                                打开
                              </Link>
                            ) : (
                              <button
                                className="button secondary compact"
                                type="button"
                                disabled={downloadingId === item.nodeId}
                                onClick={(event) => {
                                  event.stopPropagation();
                                  void handleDownload(item.nodeId, item.name);
                                }}
                              >
                                <Download size={14} />
                                下载
                              </button>
                            )}
                          </td>
                        </tr>
                      );
                    })}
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
              <div className="empty-state compact-empty" role="alert">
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
                        <td>{item.kind === "folder" ? "文件夹" : "文件"}</td>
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
                  <div className="empty-state compact-empty" role="alert">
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
                            <td>
                              <Link
                                className="member-name-cell shares-user-link"
                                to="/users/$userId"
                                params={{ userId: member.userId }}
                              >
                                <UserAvatar
                                  user={{
                                    id: member.userId,
                                    displayName: member.displayName,
                                    avatarUrl: member.avatarUrl,
                                  }}
                                  size="sm"
                                />
                                <div className="cell-stack">
                                  <strong>{member.displayName}</strong>
                                  <UserStatus
                                    emoji={member.statusEmoji}
                                    text={member.statusText}
                                  />
                                </div>
                              </Link>
                            </td>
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
      ) : activeTab === "public" ? (
        <PublicLinksManager />
      ) : (
        <FileRequestsManager />
      )}

      <Dialog.Root
        open={Boolean(receivedFileDetail)}
        onOpenChange={(next) => {
          if (!next) setReceivedFileDetail(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog-content" aria-describedby={undefined}>
            <div className="dialog-head">
              <Dialog.Title>共享文件详情</Dialog.Title>
              <Dialog.Close asChild>
                <button className="icon-button" type="button" aria-label="关闭">
                  <X size={18} />
                </button>
              </Dialog.Close>
            </div>
            {receivedFileDetail ? (
              <>
                <dl className="detail-list">
                  <div>
                    <dt>名称</dt>
                    <dd>{receivedFileDetail.name}</dd>
                  </div>
                  <div>
                    <dt>来源路径</dt>
                    <dd>
                      <code>{receivedFileDetail.sourcePath ?? "/"}</code>
                    </dd>
                  </div>
                  <div>
                    <dt>来自空间</dt>
                    <dd>
                      {receivedFileDetail.spaceName} ·{" "}
                      {receivedFileDetail.spaceKind === "team" ? "团队空间" : "个人空间"}
                    </dd>
                  </div>
                  <div>
                    <dt>共享者</dt>
                    <dd>
                      {receivedFileDetail.sharedBy ? (
                        <Link
                          className="shares-user-link"
                          to="/users/$userId"
                          params={{ userId: receivedFileDetail.sharedBy.userId }}
                        >
                          <UserAvatar
                            user={{
                              id: receivedFileDetail.sharedBy.userId,
                              displayName: receivedFileDetail.sharedBy.displayName,
                              avatarUrl: receivedFileDetail.sharedBy.avatarUrl,
                            }}
                            size="sm"
                          />
                          <span>{receivedFileDetail.sharedBy.displayName}</span>
                        </Link>
                      ) : (
                        "未知"
                      )}
                    </dd>
                  </div>
                  <div>
                    <dt>权限</dt>
                    <dd>{permissionLabel(receivedFileDetail.permission)}</dd>
                  </div>
                  <div>
                    <dt>授权方式</dt>
                    <dd>
                      {receivedFileDetail.granteeType === "team"
                        ? `团队授权${receivedFileDetail.teamName ? ` · ${receivedFileDetail.teamName}` : ""}`
                        : "用户授权"}
                    </dd>
                  </div>
                  <div>
                    <dt>更新时间</dt>
                    <dd>{formatDate(receivedFileDetail.updatedAt)}</dd>
                  </div>
                </dl>
                <div className="dialog-actions">
                  <button
                    className="button secondary"
                    type="button"
                    disabled={downloadingId === receivedFileDetail.nodeId}
                    onClick={() =>
                      void handleDownload(receivedFileDetail.nodeId, receivedFileDetail.name)
                    }
                  >
                    <Download size={15} />
                    下载
                  </button>
                  <Dialog.Close asChild>
                    <button className="button secondary" type="button">
                      关闭
                    </button>
                  </Dialog.Close>
                </div>
              </>
            ) : null}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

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

    </section>
  );
}
