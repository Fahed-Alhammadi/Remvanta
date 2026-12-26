import { describe, expect, it } from "vitest";
import type { Capability, Group, Policy, User } from "./api";
import { ApiError } from "./api";
import { fullControl, fullControlLacks, hidesGroups, onlyOnePerson } from "./simple";

const policy: Policy = {
  id: "p", name: "Standard", revision: 3, allowed_capabilities: ["view", "control", "clipboard", "files", "browse", "audio"], unattended_allowed: true,
  browser_unattended_allowed: false, unattended_clipboard_allowed: true, max_session_seconds: 28800, approval_timeout_seconds: 60, group_count: 1,
};
const group: Group = { id: "g", name: "Devices", policy_id: "p", device_count: 2, member_count: 0 };
const user: User = { id: "u", username: "admin", role: "owner", status: "active", mfa_enabled: true, created_at: "2026-12-27T09:00:00Z" };
const without = (c: Capability): Policy => ({ ...policy, allowed_capabilities: policy.allowed_capabilities.filter((x) => x !== c) });

describe("what a policy lacks for full control", () => {
  it("is nothing for the policy a new server starts with, and restart is not asked for", () => {
    expect(fullControlLacks(policy)).toEqual([]);
  });

  it("names each missing right", () => {
    expect(fullControlLacks(without("control"))).toEqual(["mouse and keyboard"]);
    expect(fullControlLacks(without("clipboard"))).toEqual(["clipboard text"]);
    expect(fullControlLacks(without("files"))).toEqual(["sending files"]);
    expect(fullControlLacks(without("browse"))).toEqual(["looking through its files"]);
    expect(fullControlLacks(without("audio"))).toEqual(["sound"]);
    expect(fullControlLacks({ ...policy, unattended_allowed: false })).toEqual(["connecting with nobody there"]);
    // Allowed, but not when nobody is there: that is where it matters.
    expect(fullControlLacks({ ...policy, unattended_clipboard_allowed: false })).toEqual(["clipboard text"]);
  });

  it("names them all for the policy of the first versions", () => {
    expect(fullControlLacks({ ...policy, allowed_capabilities: ["view"], unattended_allowed: false }))
      .toEqual(["mouse and keyboard", "clipboard text", "sending files", "looking through its files", "sound", "connecting with nobody there"]);
  });
});

describe("the change that allows full control", () => {
  it("adds what is missing and changes nothing else", () => {
    const strict: Policy = { ...policy, name: "Mine", allowed_capabilities: ["view"], unattended_allowed: false, unattended_clipboard_allowed: false, browser_unattended_allowed: true, max_session_seconds: 600, approval_timeout_seconds: 20 };
    expect(fullControl(strict)).toEqual({
      name: "Mine", allowed_capabilities: ["view", "control", "clipboard", "files", "browse", "audio"], unattended_allowed: true,
      browser_unattended_allowed: true, unattended_clipboard_allowed: true, max_session_seconds: 600, approval_timeout_seconds: 20,
    });
    expect(fullControlLacks({ ...strict, ...fullControl(strict) })).toEqual([]);
  });

  it("keeps the right to restart where it was given, and never gives it", () => {
    expect(fullControl({ ...policy, allowed_capabilities: ["view", "restart"] }).allowed_capabilities).toContain("restart");
    expect(fullControl(policy).allowed_capabilities).not.toContain("restart");
  });
});

describe("a server for one person", () => {
  it("has one user, one group and one policy that lacks nothing", () => {
    expect(onlyOnePerson([user], [group], [policy])).toBe(true);
  });

  it("is not one with a second user, whatever the state of that user", () => {
    for (const status of ["active", "invited", "disabled"] as const) {
      expect(onlyOnePerson([user, { ...user, id: "u2", status }], [group], [policy])).toBe(false);
    }
  });

  it("is not one with a second group or policy, or with a policy its group does not use", () => {
    expect(onlyOnePerson([user], [group, { ...group, id: "g2" }], [policy])).toBe(false);
    expect(onlyOnePerson([user], [group], [policy, { ...policy, id: "p2", group_count: 0 }])).toBe(false);
    expect(onlyOnePerson([user], [{ ...group, policy_id: "other" }], [policy])).toBe(false);
    expect(onlyOnePerson([user], [], [policy])).toBe(false);
  });

  it("is not one while the policy lacks a right", () => {
    for (const c of ["control", "clipboard", "files", "browse", "audio"] as const) expect(onlyOnePerson([user], [group], [without(c)])).toBe(false);
    expect(onlyOnePerson([user], [group], [{ ...policy, unattended_allowed: false }])).toBe(false);
    expect(onlyOnePerson([user], [group], [{ ...policy, unattended_clipboard_allowed: false }])).toBe(false);
  });
});

describe("whether groups, users and policies are hidden", () => {
  const failed = new ApiError(500, "INTERNAL", "Something went wrong.");
  it("hides them until it is known, and for one person", () => {
    expect(hidesGroups({ data: undefined, error: undefined })).toBe(true);
    expect(hidesGroups({ data: true, error: undefined })).toBe(true);
  });
  it("shows them for more, and when a list could not be loaded, also after it was loaded before", () => {
    expect(hidesGroups({ data: false, error: undefined })).toBe(false);
    expect(hidesGroups({ data: undefined, error: failed })).toBe(false);
    expect(hidesGroups({ data: true, error: failed })).toBe(false);
  });
});
