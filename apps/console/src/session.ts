import { createContext, useContext } from "react";
import type { Role, ServerInfo, User } from "./api";

export interface SessionContext {
  user: User;
  info: ServerInfo;
  /** Owner or admin: may change things. */
  isAdmin: boolean;
  signOut: () => Promise<void>;
  /** Reads the user again after something about the account changed. */
  refresh: () => Promise<void>;
}

export const Session = createContext<SessionContext | null>(null);

export function useSession(): SessionContext {
  const s = useContext(Session);
  if (!s) throw new Error("no session");
  return s;
}

export interface NavItem { to: string; label: string; icon: string; roles: Role[] }

/** The sidebar, in order. A role sees only what the server will let it open. */
export const navItems: NavItem[] = [
  { to: "/", label: "Overview", icon: "overview", roles: ["owner", "admin", "technician", "viewer", "auditor"] },
  { to: "/devices", label: "Devices", icon: "monitor", roles: ["owner", "admin", "technician", "viewer"] },
  { to: "/groups", label: "Groups", icon: "layers", roles: ["owner", "admin"] },
  { to: "/sessions", label: "Sessions", icon: "activity", roles: ["owner", "admin", "technician", "viewer", "auditor"] },
  { to: "/users", label: "Users", icon: "users", roles: ["owner", "admin"] },
  { to: "/policies", label: "Policies", icon: "shield", roles: ["owner", "admin"] },
  { to: "/audit", label: "Audit log", icon: "clipboard", roles: ["owner", "admin", "auditor"] },
  { to: "/settings", label: "Settings", icon: "settings", roles: ["owner", "admin"] },
];

export const roleNames: Record<Role, string> = { owner: "Owner", admin: "Admin", technician: "Technician", viewer: "Viewer", auditor: "Auditor" };
export const roleHelp: Record<Role, string> = {
  owner: "Everything, including other owners.",
  admin: "Manages devices, groups, users and policies.",
  technician: "Connects to devices in their groups.",
  viewer: "Views devices in their groups. Never controls.",
  auditor: "Reads sessions and the audit log. Never connects.",
};

export function displayName(u: { display_name?: string; username: string }): string {
  return u.display_name || u.username;
}
