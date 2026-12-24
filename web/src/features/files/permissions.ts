export const roleLabels: Record<string, string> = {
  owner: "所有者",
  admin: "管理员",
  editor: "编辑者",
  viewer: "查看者",
};

const editableRoles = new Set(["owner", "admin", "editor"]);
const managementRoles = new Set(["owner", "admin"]);

export function canEditSpace(role: string | null | undefined): boolean {
  return Boolean(role && editableRoles.has(role));
}

export function canManageSpace(role: string | null | undefined): boolean {
  return Boolean(role && managementRoles.has(role));
}

export function roleLabel(role: string | null | undefined): string {
  return (role && roleLabels[role]) || role || "未知";
}
