// The page for one person. While one person uses the server, with one group and one policy
// that allows everything, groups, users and policies decide nothing and are hidden. They are
// never hidden when they could be the reason why something does not work.
import { useCallback, useState } from "react";
import { api } from "./api";
import type { ApiError, Capability, Group, Policy, PolicyInput, User } from "./api";
import { capabilityOrder } from "./format";
import { useLoad } from "./hooks";

const rights: [Capability, string][] = [
  ["control", "mouse and keyboard"], ["clipboard", "clipboard text"], ["files", "sending files"], ["browse", "looking through its files"], ["audio", "sound"],
];

/** What a policy does not allow of the full control of a computer, in words. */
export function fullControlLacks(p: Policy): string[] {
  const lacks = rights.filter(([c]) => !p.allowed_capabilities.includes(c) || (c === "clipboard" && !p.unattended_clipboard_allowed)).map(([, words]) => words);
  return p.unattended_allowed ? lacks : [...lacks, "connecting with nobody there"];
}

/** The same policy with full control allowed. Its name and times stay, and so does a right to restart that it has. */
export function fullControl(p: Policy): PolicyInput {
  return {
    name: p.name, allowed_capabilities: capabilityOrder.filter((c) => c !== "restart" || p.allowed_capabilities.includes(c)),
    unattended_allowed: true, browser_unattended_allowed: p.browser_unattended_allowed, unattended_clipboard_allowed: true,
    max_session_seconds: p.max_session_seconds, approval_timeout_seconds: p.approval_timeout_seconds,
  };
}

/** One user of any state, one group, and the one policy it uses lacks nothing. */
export function onlyOnePerson(users: User[], groups: Group[], policies: Policy[]): boolean {
  return users.length === 1 && groups.length === 1 && policies.length === 1
    && groups[0]!.policy_id === policies[0]!.id && fullControlLacks(policies[0]!).length === 0;
}

/** Hidden until the answer is there, so the links do not flash. An error shows them: a strict policy must never be hidden. */
export function hidesGroups(one: { data: boolean | undefined; error: ApiError | undefined }): boolean {
  return !one.error && one.data !== false;
}

const KEY = "remvanta.groups";

export interface SimpleView {
  /** Groups, users and policies are hidden. */
  simple: boolean;
  /** One person uses this server, so there is a choice to hide them or not. */
  onePerson: boolean;
  showGroups: (show: boolean) => void;
  /** Looks again, after a change to users, groups or policies. */
  recheck: () => void;
  /** The last look failed. */
  unsure: boolean;
}

/** Whether this browser shows groups, users and policies. Only owners and admins may see them at all. */
export function useSimple(isAdmin: boolean): SimpleView {
  const one = useLoad(async () => {
    if (!isAdmin) return false;
    const [users, groups, policies] = await Promise.all([api.all<User>("/users"), api.all<Group>("/groups"), api.all<Policy>("/policies")]);
    return onlyOnePerson(users, groups, policies);
  }, [isAdmin]);
  const [shown, setShown] = useState(() => {
    try {
      return localStorage.getItem(KEY) === "shown";
    } catch {
      return false;
    }
  });
  const showGroups = useCallback((show: boolean) => {
    try {
      if (show) localStorage.setItem(KEY, "shown");
      else localStorage.removeItem(KEY);
    } catch {
      // Storage may be blocked. The choice then lasts until the page is closed.
    }
    setShown(show);
  }, []);
  return { simple: isAdmin && !shown && hidesGroups(one), onePerson: one.data === true && !one.error, showGroups, recheck: one.reload, unsure: !!one.error };
}
