import { useQuery } from "@tanstack/react-query";
import { Search } from "lucide-react";
import { useState } from "react";

import { searchDirectoryTeams, searchDirectoryUsers } from "../api/share";
import { UserAvatar, UserStatus } from "./UserAvatar";

export interface DirectorySelection {
  granteeType: "user" | "team";
  granteeId: string;
  label: string;
}

interface PickerUser {
  id: string;
  displayName: string;
  avatarUrl?: string | null;
  statusEmoji?: string | null;
  statusText?: string | null;
}

interface PickerOption {
  id: string;
  label: string;
  user?: PickerUser;
}

interface DirectoryPickerProps {
  value: DirectorySelection | null;
  onChange: (value: DirectorySelection | null) => void;
  types?: Array<"user" | "team">;
  searchLabel?: string;
  selectLabel?: string;
  submitLabel?: string;
}

export function DirectoryPicker({
  value,
  onChange,
  types = ["user", "team"],
  searchLabel = "查找用户或团队",
  selectLabel = "选择被授权者或成员",
  submitLabel = "查找",
}: DirectoryPickerProps) {
  const [kind, setKind] = useState<"user" | "team">(types[0] ?? "user");
  const [query, setQuery] = useState("");
  const [submitted, setSubmitted] = useState<string | null>(null);

  const directoryQuery = useQuery({
    queryKey: ["directory", kind, submitted],
    queryFn: async () => {
      const term = submitted ?? "";
      if (kind === "user") {
        const users = await searchDirectoryUsers(term);
        return users.map<PickerOption>((user) => ({
          id: user.id,
          label: `${user.statusEmoji ? `${user.statusEmoji} ` : ""}${user.displayName} · ${user.email ?? "未设置邮箱"}`,
          user: {
            id: user.id,
            displayName: user.displayName,
            avatarUrl: user.avatarUrl,
            statusEmoji: user.statusEmoji,
            statusText: user.statusText,
          },
        }));
      }
      const teams = await searchDirectoryTeams(term);
      return teams.map<PickerOption>((team) => ({
        id: team.id,
        label: `${team.name} · 团队`,
      }));
    },
    enabled: submitted !== null,
    retry: false,
  });

  const options = directoryQuery.data ?? [];

  return (
    <div className="directory-picker">
      <div className="directory-picker-search">
        {types.length > 1 ? (
          <select
            aria-label="查找类型"
            value={kind}
            onChange={(event) => {
              setKind(event.target.value as "user" | "team");
              setSubmitted(null);
              onChange(null);
            }}
          >
            <option value="user">用户</option>
            <option value="team">团队</option>
          </select>
        ) : null}
        <input
          aria-label={searchLabel}
          type="text"
          value={query}
          placeholder={kind === "user" ? "显示名称或邮箱" : "团队名称"}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              setSubmitted(query.trim());
            }
          }}
        />
        <button
          className="button secondary compact"
          type="button"
          onClick={() => setSubmitted(query.trim())}
        >
          <Search size={14} />
          {submitLabel}
        </button>
      </div>
      {directoryQuery.isFetching ? (
        <p className="settings-note">正在查找…</p>
      ) : directoryQuery.isError ? (
        <p className="form-error" role="alert">
          {directoryQuery.error.message}
        </p>
      ) : submitted !== null && options.length === 0 ? (
        <p className="settings-note">没有匹配的{kind === "user" ? "用户" : "团队"}。</p>
      ) : options.length > 0 ? (
        <>
          <select
            aria-label={selectLabel}
            value={value?.granteeId ?? ""}
            onChange={(event) => {
              const selected = options.find((option) => option.id === event.target.value);
              onChange(
                selected
                  ? { granteeType: kind, granteeId: selected.id, label: selected.label }
                  : null,
              );
            }}
          >
            <option value="">请选择</option>
            {options.map((option) => (
              <option key={option.id} value={option.id}>
                {option.label}
              </option>
            ))}
          </select>
          {value
            ? (() => {
                const selected = options.find((option) => option.id === value.granteeId);
                return selected?.user ? (
                  <div className="directory-selected-user">
                    <UserAvatar user={selected.user} size="sm" />
                    <div className="cell-stack">
                      <strong>{selected.user.displayName}</strong>
                      <UserStatus
                        emoji={selected.user.statusEmoji}
                        text={selected.user.statusText}
                      />
                    </div>
                  </div>
                ) : null;
              })()
            : null}
        </>
      ) : null}
    </div>
  );
}
