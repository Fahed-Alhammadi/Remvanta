// @vitest-environment jsdom
// The whole page against an invented server: what one person sees, and the way back in for an owner.
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AuditEvent, Backup, Device, Group, Policy, Session as SessionRow, User } from "./api";
import { App } from "./app";
import { ways } from "./pages/overview";
import { RouteBadge } from "./ui";
import { always } from "./viewer/tunnel";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const owner: User = { id: "u", username: "admin", role: "owner", status: "active", mfa_enabled: true, created_at: "2026-12-27T09:00:00Z" };
const full: Policy = {
  id: "p", name: "Standard", revision: 3, allowed_capabilities: ["view", "control", "clipboard", "files", "browse", "audio"], unattended_allowed: true,
  browser_unattended_allowed: false, unattended_clipboard_allowed: true, max_session_seconds: 28800, approval_timeout_seconds: 60, group_count: 1,
};
const group: Group = { id: "g", name: "Home", policy_id: "p", device_count: 1, member_count: 0 };
const pc: Device = {
  id: "d", name: "Office PC", group_id: "g", platform: "windows", os_version: "11 (service)", agent_version: "0.11.0", connection: "app", status: "ONLINE",
  unattended_enabled: true, unattended_allowed: true, control_from_browser: true, capabilities: ["view", "control"],
  readiness: { screen: "granted", control: "granted", audio: "granted" }, last_seen_at: "2026-12-27T10:00:00Z", created_at: "2026-12-27T09:00:00Z",
};

let root: Root;
let host: HTMLElement;
let server: { users: User[] | null; groups: Group[]; policies: Policy[] };
/** What the page told the other tabs of this browser. */
let told: [string, unknown][];
/** The answer to GET /me. */
let me: [number, unknown];
let changes: { method: string; path: string; body: unknown; ifMatch?: string }[];
/** What the next change is answered with, when it is refused. */
let refusal: [number, string, string] | undefined;
let audit: AuditEvent[] = [];
let backups: Backup[] = [];
let mails = false;
/** What the server answers when somebody is invited. */
let made: unknown;
/** What it answers when somebody is changed. */
let changed: unknown = {};

function answer(method: string, path: string): [number, unknown] {
  if (method !== "GET") {
    if (refusal) {
      const [status, code, message] = refusal;
      refusal = undefined;
      return [status, { error: { code, message, request_id: "r" } }];
    }
    if (path === "/users") return [201, made];
    if (method === "PATCH" && path.startsWith("/users/")) return [200, changed];
    return path === "/owner-reset" ? [204, null] : [200, {}];
  }
  const [name] = path.split("?");
  const page = (items: unknown[]): [number, unknown] => [200, { items }];
  switch (name) {
    case "/server/info": return [200, { name: "Remvanta", version: "0.12.0", apps: { windows: "0.11.0", macos: "0.11.0", linux: "0.11.0" }, organization: "Home Lab", protocol: 1, min_supported_protocol: 1, setup_complete: true, sends_email: mails }];
    case "/me": return me;
    case "/users": return server.users ? page(server.users) : [500, { error: { code: "INTERNAL", message: "Something went wrong.", request_id: "r" } }];
    case "/groups": return page(server.groups);
    case "/policies": return page(server.policies);
    case "/devices": return page([pc]);
    case "/devices/d": return [200, pc];
    case "/settings": return [200, {
      general: { organization_name: "Home Lab", revision: 1 }, relay: { host: "", revision: 1 }, retention: { audit_days: 0, session_days: 0, revision: 1 },
      security: { session_idle_minutes: 60, session_max_days: 30, sign_in_attempts: 10, sign_in_window_minutes: 15, step_up_minutes: 10, revision: 1 },
      backup: { automatic: true, keep: 7, revision: 1 }, devices: { allow_requests: true, revision: 1 }, email: { host: "", port: 587, security: "starttls", username: "", from: "", address: "", password_set: false, revision: 1 },
    }];
    case "/backups": return [200, { items: backups, available: true, folder: "backups" }];
    case "/audit": return page(audit);
    case "/join-requests": return [200, { items: [], allowed: true, address: "" }];
    default: return page([]);
  }
}

const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 5)); });
async function show(address: string) {
  window.history.replaceState(null, "", address);
  await act(async () => root.render(<App />));
  await settle();
}
const links = () => [...host.querySelectorAll("nav[aria-label=Main] a")].map((a) => a.textContent);
const everyDay = ["Overview", "Devices", "Sessions", "Audit log", "Settings"];
const all = ["Overview", "Devices", "Groups", "Sessions", "Users", "Policies", "Audit log", "Settings"];
const buttons = (name: string) => [...host.querySelectorAll("button")].filter((b) => b.textContent === name);
const press = async (name: string) => { await act(async () => buttons(name).at(-1)!.click()); await settle(); };
const type = async (at: number, value: string) => {
  const input = host.querySelectorAll("input")[at]!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

beforeEach(() => {
  server = { users: [owner], groups: [group], policies: [full] };
  changes = [];
  told = [];
  me = [200, { status: "authenticated", csrf_token: "t", user: owner }];
  refusal = undefined;
  backups = [];
  mails = false;
  changed = {};
  vi.stubGlobal("BroadcastChannel", class { constructor(readonly name: string) {} postMessage(word: unknown) { told.push([this.name, word]); } close() {} });
  localStorage.clear();
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    const path = url.replace("/api/v1", "");
    const method = init.method!;
    if (method !== "GET") changes.push({ method, path, body: init.body ? JSON.parse(init.body as string) : undefined, ifMatch: (init.headers as Record<string, string>)["If-Match"] });
    const [status, body] = answer(method, path);
    return new Response(status === 204 ? null : JSON.stringify(body), { status });
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
});

describe("the people of a server", () => {
  const aisha = { ...owner, id: "u2", username: "aisha", role: "technician", mfa_enabled: false } as User;
  const row = (name: string) => [...host.querySelectorAll("tbody tr")].find((r) => r.textContent!.includes(name))!;
  const inRow = async (name: string, label: string) => {
    await act(async () => row(name).querySelector<HTMLButtonElement>(`button[aria-label^="${label}"]`)!.click());
  };
  const menu = async (name: string, item: string) => { await inRow(name, "Actions for"); await press(item); };

  it("has something to do for everybody, and leads to the own account", async () => {
    server.users = [owner, aisha];
    await show("/users");
    expect(row(owner.username).querySelector("a")!.getAttribute("href")).toBe("/account");
    expect(row(owner.username).querySelector("button")).toBeNull();
    await inRow("aisha", "Edit");
    const role = host.querySelector<HTMLSelectElement>("dialog select")!;
    await act(async () => { role.value = "viewer"; role.dispatchEvent(new Event("change", { bubbles: true })); });
    expect(host.textContent).toContain("signs them out");
    await press("Save changes");
    expect(changes).toMatchObject([{ method: "PATCH", path: "/users/u2", body: { role: "viewer" } }]);
    expect(Object.keys(changes[0]!.body as object)).toEqual(["role"]); // nothing else is sent
  });

  it("says that a new owner starts fresh, and goes on to the new link", async () => {
    server.users = [owner, aisha];
    await show("/users");
    await inRow("aisha", "Edit");
    const role = host.querySelector<HTMLSelectElement>("dialog select")!;
    await act(async () => { role.value = "owner"; role.dispatchEvent(new Event("change", { bubbles: true })); });
    expect(host.textContent).toContain("they start fresh");
    changed = { ...aisha, role: "owner", status: "invited" };
    await press("Save changes");
    expect(changes).toMatchObject([{ method: "PATCH", path: "/users/u2", body: { role: "owner", email: "" } }]);
    expect(host.querySelector("dialog h2")!.textContent).toBe("New invitation link");
  });

  it("keeps an admin away from owners", async () => {
    const admin = { ...owner, id: "u3", username: "adm", role: "admin" } as User;
    me = [200, { status: "authenticated", csrf_token: "t", user: admin }];
    server.users = [owner, admin, aisha];
    await show("/users");
    expect(row(owner.username).querySelector("button, a")).toBeNull();
    expect(row("aisha").querySelectorAll("button")).toHaveLength(2);
  });

  it("deletes a person after asking", async () => {
    server.users = [owner, aisha];
    await show("/users");
    await menu("aisha", "Delete user");
    expect(changes).toEqual([]);
    await press("Delete user");
    expect(changes).toMatchObject([{ method: "DELETE", path: "/users/u2" }]);
  });

  it("sends the invitation by email when the server can, or gives the link when that is chosen", async () => {
    mails = true;
    await show("/users");
    await press("Invite user");
    const field = async (label: string, value: string) => {
      const id = [...host.querySelectorAll("dialog label")].find((l) => l.textContent!.startsWith(label))!.getAttribute("for")!;
      await type([...host.querySelectorAll("input")].findIndex((i) => i.id === id), value);
    };
    await field("Username", "lena");
    expect(buttons("Send invitation")[0]!.disabled).toBe(true); // no address yet
    await field("Email", "lena@example.com");
    expect(host.textContent).toContain("The server sends a link to lena@example.com.");
    await act(async () => host.querySelectorAll<HTMLInputElement>('dialog input[type="radio"]')[1]!.click());
    expect(buttons("Create invitation link")).toHaveLength(1);
    await act(async () => host.querySelectorAll<HTMLInputElement>('dialog input[type="radio"]')[0]!.click());
    made = { user: { ...aisha, username: "lena", email: "lena@example.com" }, invitation_token: "t".repeat(43), expires_at: "2026-12-30T09:00:00Z", emailed: true };
    await act(async () => host.querySelector("dialog form")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    await settle();
    expect(changes).toMatchObject([{ method: "POST", path: "/users", body: { username: "lena", email: "lena@example.com", role: "technician", send_email: true } }]);
    expect(host.textContent).toContain("The link went to lena@example.com.");
    expect(host.querySelector("[data-testid=invitation-link]")!.textContent).toMatch(/\/invite#t{43}\/lena$/);
  });

  it("says when an invitation ran out", async () => {
    const soon = new Date(Date.now() + 3600_000).toISOString();
    server.users = [owner, { ...aisha, status: "invited" }, { ...aisha, id: "u4", username: "lena", status: "invited", invitation_expires_at: soon }];
    await show("/users");
    expect(row("aisha").textContent).toContain("Needs a new link");
    expect(row("lena").textContent).toContain("Invited");
    await inRow("lena", "Actions for");
    expect(buttons("New invitation link")).toHaveLength(1);
    expect(buttons("Disable account")).toHaveLength(0);
  });
});

describe("deleting several backups", () => {
  it("goes on with what is left after an error, and takes a missing file for deleted", async () => {
    backups = ["a", "b", "c", "d"].map((name) => ({ name, kind: "manual", size_bytes: 1, created_at: "2026-12-29T09:00:00Z" }) as Backup);
    await show("/settings");
    await act(async () => host.querySelector<HTMLInputElement>('input[aria-label="Select all backups"]')!.click());
    await act(async () => host.querySelector<HTMLInputElement>('input[aria-label="Select d"]')!.click());
    expect(host.textContent).toContain("3 of 4 selected");
    await press("Delete selected");
    // The first is gone already. The second goes. The third cannot be reached.
    const answers: Record<string, [number, string][]> = { "/backups/a": [[404, "NOT_FOUND"]], "/backups/c": [[500, "INTERNAL"]] };
    const before = globalThis.fetch;
    vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
      const next = answers[url.replace("/api/v1", "")]?.shift();
      return next ? new Response(JSON.stringify({ error: { code: next[1], message: "It did not work.", request_id: "r" } }), { status: next[0] }) : before(url, init);
    });
    await press("Delete 3 backups");
    expect(host.textContent).toContain("2 of 3 were deleted, then it stopped. It did not work.");
    expect(host.querySelector("dialog h2")!.textContent).toBe("Delete this backup?"); // the one that is left
    expect(changes.map((c) => c.path)).toEqual(["/backups/b"]);
    await press("Delete backup");
    expect(changes.map((c) => c.path)).toEqual(["/backups/b", "/backups/c"]);
    expect(host.querySelector("dialog")).toBeNull();
  });
});

describe("the page for one person", () => {
  it("hides groups, users and policies, also in the list of computers", async () => {
    await show("/devices");
    expect(links()).toEqual(everyDay);
    expect(host.querySelector("select[aria-label=Group]")).toBeNull();
    expect([...host.querySelectorAll("th")].map((t) => t.textContent)).not.toContain("Group");
    expect(host.textContent).toContain("Office PC");
  });

  it("still opens a hidden page by its address", async () => {
    await show("/policies");
    expect(links()).toEqual(everyDay);
    expect(host.querySelector("h1")!.textContent).toBe("Policies");
  });

  it("brings them back from Settings, and keeps that for this browser", async () => {
    await show("/settings");
    await press("Show groups and users");
    expect(links()).toEqual(all);
    expect(localStorage.getItem("remvanta.groups")).toBe("shown");
    await press("Hide groups and users");
    expect(links()).toEqual(everyDay);
    expect(localStorage.getItem("remvanta.groups")).toBeNull();
  });

  it("shows them with a second user, and offers no choice then", async () => {
    server.users = [owner, { ...owner, id: "u2", username: "aisha", status: "invited" }];
    await show("/settings");
    expect(links()).toEqual(all);
    expect(host.textContent).not.toContain("Groups and users");
  });

  it("shows them when a list cannot be loaded, and looks again on the next page", async () => {
    server.users = null;
    await show("/settings");
    expect(links()).toEqual(all);
    server.users = [owner];
    await act(async () => host.querySelector<HTMLElement>("nav a[href='/devices']")!.click());
    await settle();
    expect(links()).toEqual(everyDay);
  });
});

describe("allowing full control", () => {
  const strict: Policy = { ...full, allowed_capabilities: ["view", "control", "clipboard"] };
  const NAME = "Allow full control of your computers";

  it.each(["/devices", "/readiness", "/devices/d"])("is offered once on %s, and only where something is missing", async (address) => {
    await show(address);
    expect(buttons(NAME)).toHaveLength(0);
    server.policies = [strict];
    await act(async () => root.unmount());
    root = createRoot(host);
    await show(address);
    expect(buttons(NAME)).toHaveLength(1);
    expect(host.textContent).toContain('The policy "Standard" does not allow: sending files, looking through its files and sound.');
  });

  it("has one button for each policy that a computer uses", async () => {
    server.policies = [strict, { ...strict, id: "p2", name: "Unused", group_count: 0 }];
    await show("/readiness");
    expect(buttons(NAME)).toHaveLength(1);
  });

  it("says what it does, changes that policy, and the page becomes the simple one", async () => {
    server.policies = [strict];
    await show("/devices");
    expect(links()).toEqual(all);
    await press(NAME);
    const dialog = host.querySelector("dialog")!;
    expect(dialog.textContent).toContain('This changes the policy "Standard" and nothing else. It allows: sending files, looking through its files, sound. Open sessions end.');
    expect(dialog.textContent).toContain('It cannot turn on "Allow access to this computer": that switch is on the computer itself.');
    server.policies = [full];
    await press("Allow");
    expect(changes).toEqual([{ method: "PATCH", path: "/policies/p", ifMatch: "3", body: {
      name: "Standard", allowed_capabilities: ["view", "control", "clipboard", "files", "browse", "audio"], unattended_allowed: true, browser_unattended_allowed: false,
      unattended_clipboard_allowed: true, max_session_seconds: 28800, approval_timeout_seconds: 60,
    } }]);
    expect(buttons(NAME)).toHaveLength(0);
    expect(links()).toEqual(everyDay);
  });

  it("does not try again by itself when someone else changed the policy, but says what is missing now", async () => {
    server.policies = [strict];
    await show("/devices");
    await press(NAME);
    refusal = [412, "CHANGED", "Someone else changed this policy."];
    server.policies = [{ ...strict, revision: 4, allowed_capabilities: ["view", "control", "clipboard", "files", "browse"] }];
    await press("Allow");
    expect(changes).toHaveLength(1);
    expect(host.querySelector("dialog")!.textContent).toContain("Someone else changed this policy.");
    expect(host.querySelector("dialog")!.textContent).toContain("It allows: sound.");
    await press("Allow");
    expect(changes[1]!.ifMatch).toBe("4");
  });
});

describe("signing out", () => {
  it("ends what this browser controls in its other tabs, once the server confirmed it", async () => {
    await show("/account");
    refusal = [500, "INTERNAL", "Something went wrong."];
    await press("Sign out");
    expect(told).toEqual([]);
    await press("Try again");
    expect(host.querySelector("h1")!.textContent).toBe("Sign in");
    expect(told).toEqual([["remvanta.viewer.u", "signed_out"]]);
  });

  it("does the same, once, when the sign-in was over already", async () => {
    await show("/account");
    refusal = [401, "UNAUTHENTICATED", "Sign in."];
    await press("Sign out");
    expect(host.querySelector("h1")!.textContent).toBe("Sign in");
    expect(told).toEqual([["remvanta.viewer.u", "signed_out"]]);
  });

  it("says nothing to other tabs when nobody was signed in here", async () => {
    me = [401, { error: { code: "UNAUTHENTICATED", message: "Sign in.", request_id: "r" } }];
    await show("/");
    expect(host.querySelector("h1")!.textContent).toBe("Sign in");
    expect(told).toEqual([]);
  });
});

describe("the way back in for an owner", () => {
  it("is named where the password is asked, and where the second step is", async () => {
    const words = "Lost your password or your second step?";
    me = [401, { error: { code: "UNAUTHENTICATED", message: "Sign in.", request_id: "r" } }];
    await show("/");
    expect(host.textContent).toContain(words);
    await act(async () => root.unmount());
    root = createRoot(host);
    me = [200, { status: "mfa_required", csrf_token: "t" }];
    await show("/");
    expect(host.querySelector("h1")!.textContent).toBe("Verify your identity");
    expect(host.textContent).toContain(words);
    expect(host.textContent).toContain("remvanta reset-owner");
  });

  const token = "a-token-that-is-long-enough";
  it("takes the token out of the address and sends it once with the new password", async () => {
    await show(`/reset#${token}`);
    expect(window.location.hash).toBe("");
    expect(host.textContent).toContain("This signs you out everywhere and removes your passkeys, authenticator and recovery codes.");
    await type(0, "a-long-new-password");
    await type(1, "a-long-new-passwort");
    expect(buttons("Set password")[0]!.disabled).toBe(true);
    await type(1, "a-long-new-password");
    await press("Set password");
    expect(changes.map((c) => [c.path, c.body])).toEqual([["/owner-reset", { token, password: "a-long-new-password" }]]);
    expect(host.querySelector("h1")!.textContent).toBe("Your password is set");
  });

  it("says when the link is spent, and takes a newer one opened in the same tab", async () => {
    await show(`/reset#${token}`);
    await type(0, "a-long-new-password");
    await type(1, "a-long-new-password");
    refusal = [400, "RESET_INVALID", "This link is not valid or has expired."];
    await press("Set password");
    expect(host.querySelector("[role=alert]")!.textContent).toBe("This link is not valid or has expired.");
    await act(async () => { window.location.hash = "another-token-that-is-long"; });
    await settle();
    await press("Set password");
    expect((changes[1]!.body as { token: string }).token).toBe("another-token-that-is-long");
  });

  it("asks for the whole link when there is no token", async () => {
    await show("/reset");
    expect(host.querySelector("h1")!.textContent).toBe("This link is not complete");
  });
});

describe("the way a session goes", () => {
  it("has the same words everywhere", async () => {
    const all: [NonNullable<SessionRow["route"]>, string][] = [["direct", "Direct"], ["relay", "Through the relay"], ["server", "Through the server (443)"], ["gateway", "RDP or VNC"]];
    for (const [route, words] of all) {
      await act(async () => root.render(<RouteBadge route={route} />));
      expect(host.textContent).toBe(words);
    }
    expect(ways({ active: 6, waiting: 0, direct: 1, relay: 2, server: 3 })).toBe("1 direct, 2 through the relay, 3 through the server");
    expect(ways({ active: 1, waiting: 0, direct: 0, relay: 0, server: 1 })).toBe("1 through the server");
    await show("/sessions?tab=history");
    expect([...host.querySelectorAll("[aria-label=Route] option")].map((o) => o.textContent)).toEqual(["All routes", "Direct", "Through the relay", "Through the server (443)"]);
  });

  it("needs WebRTC or a decoder for the way through the server, not both", async () => {
    vi.stubGlobal("isSecureContext", true);
    vi.stubGlobal("RTCPeerConnection", undefined);
    await show("/devices/d");
    expect(host.textContent).toContain("This browser cannot show another computer's screen.");
    vi.stubGlobal("VideoDecoder", class {});
    await show("/devices");
    await show("/devices/d");
    expect(host.textContent).not.toContain("This browser cannot show another computer's screen.");
  });

  it("can be always through the server, for one computer in this browser", async () => {
    vi.stubGlobal("isSecureContext", true);
    vi.stubGlobal("RTCPeerConnection", class {});
    await show("/devices/d");
    const box = () => [...host.querySelectorAll("label")].find((l) => l.textContent === "Always through the server")!.control as HTMLInputElement;
    expect(box().checked).toBe(false);
    await act(async () => box().click());
    expect(box().checked).toBe(true);
    expect([always.get("d"), always.get("other")]).toEqual([true, false]);
  });
});

describe("the audit log", () => {
  it("says how many files a line stands for, and shows a line for one file as before", async () => {
    const line = (id: string, metadata: Record<string, string>): AuditEvent => ({ id, event: "session.file", outcome: "success", occurred_at: "2026-12-28T10:00:00Z", metadata: { direction: "to_host", ...metadata } });
    audit = [line("many", { bytes: "3400000", files: "12" }), line("one", { bytes: "3400000" }), line("odd", { bytes: "x", files: "12" })];
    await show("/audit");
    const rows = [...host.querySelectorAll("tbody tr")].map((row) => row.querySelector("[data-label=Event]")!.textContent);
    audit = [];
    expect(rows).toEqual(["Session file 12 files, 3.4 MB", "Session file", "Session file"]);
  });
});
