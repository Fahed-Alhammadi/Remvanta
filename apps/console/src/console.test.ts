import { describe, expect, it } from "vitest";
import { ApiError, onStepUp, onUnauthenticated, query, request, setCsrfToken, signedOutAnyway } from "./api";
import type { Role } from "./api";
import { dateTime, duration, eventLabel, fileSize, initials, rangeStart, relativeTime } from "./format";
import { toBytes, toText } from "./passkey";
import { match } from "./router";
import { navItems, shownNav } from "./session";

const failure = (p: Promise<unknown>): Promise<ApiError> =>
  p.then(() => { throw new Error("expected a failure"); }, (e: unknown) => e as ApiError);
const answer = (status: number, body?: unknown) => async () => new Response(body === undefined ? null : JSON.stringify(body), { status });

describe("the server client", () => {
  it("sends the CSRF token and JSON on changes, and neither on reads", async () => {
    setCsrfToken("token-1");
    const seen: RequestInit[] = [];
    const spy: typeof fetch = async (_url, init) => { seen.push(init!); return new Response("{}", { status: 200 }); };
    await request("POST", "/groups", { name: "Office" }, {}, spy);
    await request("GET", "/groups", undefined, {}, spy);
    const post = seen[0]!.headers as Record<string, string>;
    const get = seen[1]!.headers as Record<string, string>;
    expect(post["X-CSRF-Token"]).toBe("token-1");
    expect(post["Content-Type"]).toBe("application/json");
    expect(seen[0]!.body).toBe('{"name":"Office"}');
    expect(seen[0]!.credentials).toBe("same-origin");
    expect(get["X-CSRF-Token"]).toBeUndefined();
    expect(seen[1]!.body).toBeUndefined();
  });

  it("turns the server's error into an ApiError with its fields", async () => {
    const err = await failure(request("POST", "/groups", {}, {}, answer(400, { error: { code: "INVALID", message: "Not valid.", request_id: "r", fields: { name: "Required." } } })));
    expect(err).toBeInstanceOf(ApiError);
    expect(err.status).toBe(400);
    expect(err.code).toBe("INVALID");
    expect(err.fields.name).toBe("Required.");
  });

  it("tells the app when the session is gone, but not for a wrong password", async () => {
    let signedOut = 0;
    onUnauthenticated(() => signedOut++);
    await request("GET", "/me", undefined, {}, answer(401, { error: { code: "UNAUTHENTICATED", message: "Sign in again.", request_id: "r" } })).catch(() => {});
    expect(signedOut).toBe(1);
    await request("POST", "/auth/login", {}, {}, answer(401, { error: { code: "INVALID_CREDENTIALS", message: "No.", request_id: "r" } })).catch(() => {});
    expect(signedOut).toBe(1);
  });

  it("gives a clear error when the server cannot be reached or answers with something else", async () => {
    const down = await failure(request("GET", "/me", undefined, {}, async () => { throw new TypeError("failed"); }));
    expect(down.code).toBe("UNREACHABLE");
    const html = await failure(request("GET", "/me", undefined, {}, async () => new Response("<html>", { status: 502 })));
    expect(html.code).toBe("BAD_RESPONSE");
    // A firewall in front of the server answers with a page of its own.
    const refused = await failure(request("PUT", "/account/picture", {}, {}, async () => new Response("<html>", { status: 403 })));
    // Some proxies answer so while the server is away.
    expect((await failure(request("GET", "/me", undefined, {}, async () => new Response("<html>", { status: 404 })))).message).toContain("Check that the server is running");
    expect([refused.code, refused.message]).toEqual(["BAD_RESPONSE", "Something in front of your server refused this (answer 403). Look at your reverse proxy or its firewall."]);
    expect(await request("POST", "/auth/logout", {}, {}, answer(204))).toBeUndefined();
  });

  it("builds query strings without empty values and escapes the rest", () => {
    expect(query({ q: "", status: undefined, group_id: null })).toBe("");
    expect(query({ q: "a&b=c", limit: 25, active: false })).toBe("?q=a%26b%3Dc&limit=25&active=false");
  });
});

describe("formatting", () => {
  const now = new Date("2026-12-19T12:00:00Z");
  it("shows how long ago", () => {
    expect(relativeTime(undefined, now)).toBe("Never");
    expect(relativeTime("2026-12-19T11:59:30Z", now)).toBe("Just now");
    expect(relativeTime("2026-12-19T11:59:00Z", now)).toBe("1 minute ago");
    expect(relativeTime("2026-12-19T10:00:00Z", now)).toBe("2 hours ago");
    expect(relativeTime("2026-12-16T12:00:00Z", now)).toBe("3 days ago");
    expect(relativeTime("2026-12-19T12:00:20Z", now)).toBe("Just now"); // a clock a little ahead
  });
  it("shows durations", () => {
    expect(duration(undefined, undefined, now)).toBe("");
    expect(duration("2026-12-19T11:59:15Z", undefined, now)).toBe("45 s");
    expect(duration("2026-12-19T11:00:00Z", "2026-12-19T11:02:05Z")).toBe("2 min 5 s");
    expect(duration("2026-12-19T09:00:00Z", "2026-12-19T11:30:00Z")).toBe("2 h 30 min");
    expect(duration("2026-12-19T11:00:00Z", "2026-12-19T10:00:00Z")).toBe("0 s");
  });
  it("shows UTC times in one fixed form", () => {
    expect(dateTime("2026-12-19T08:05:09.123Z", true)).toBe("2026-12-19 08:05:09 UTC");
    expect(dateTime(undefined)).toBe("");
  });
  it("names events, people and ranges", () => {
    expect(eventLabel("session.requested")).toBe("Session requested");
    expect(eventLabel("group.members_changed")).toBe("Group members changed");
    expect(initials("Fahed Alhammadi")).toBe("FA");
    expect(initials("admin")).toBe("AD");
    expect(initials("")).toBe("?");
    expect(rangeStart("7d", now)).toBe("2026-12-12T12:00:00.000Z");
    expect(rangeStart("all", now)).toBeUndefined();
  });
});

describe("routing", () => {
  it("matches patterns and reads parameters", () => {
    expect(match("/devices/:id", "/devices/0190-ab")).toEqual({ id: "0190-ab" });
    expect(match("/devices/:id", "/devices")).toBeNull();
    expect(match("/devices/:id", "/devices/a/b")).toBeNull();
    expect(match("/", "/")).toEqual({});
    expect(match("/devices/:id", "/devices/%E0%A4%A")).toBeNull(); // a broken escape is not a page
  });
  it("shows each role only the pages the server lets it open", () => {
    const pages = (role: string) => navItems.filter((i) => (i.roles as string[]).includes(role)).map((i) => i.label);
    expect(pages("owner")).toEqual(["Overview", "Devices", "Groups", "Sessions", "Users", "Policies", "Audit log", "Settings"]);
    expect(pages("technician")).toEqual(["Overview", "Devices", "Sessions"]);
    expect(pages("viewer")).toEqual(["Overview", "Devices", "Sessions"]);
    expect(pages("auditor")).toEqual(["Overview", "Sessions", "Audit log"]);
  });
  it("leaves out groups, users and policies while one person uses the server", () => {
    const links = (role: Role, simple: boolean) => shownNav(role, simple).map((i) => i.label);
    expect(links("owner", true)).toEqual(["Overview", "Devices", "Sessions", "Audit log", "Settings"]);
    expect(links("owner", false)).toEqual(["Overview", "Devices", "Groups", "Sessions", "Users", "Policies", "Audit log", "Settings"]);
    expect(links("technician", false)).toEqual(["Overview", "Devices", "Sessions"]);
  });
});

describe("proving identity again", () => {
  const refusal = { error: { code: "STEP_UP_REQUIRED", message: "Confirm it is you first.", request_id: "r" } };
  it("asks once, then sends the same change again", async () => {
    let asked = 0;
    onStepUp(async () => { asked++; return true; });
    const bodies: unknown[] = [];
    const server: typeof fetch = async (_url, init) => {
      bodies.push(init!.body);
      return bodies.length === 1 ? new Response(JSON.stringify(refusal), { status: 403 }) : new Response('{"ok":true}', { status: 200 });
    };
    expect(await request("PUT", "/settings/relay", { host: "" }, { "If-Match": "1" }, server)).toEqual({ ok: true });
    expect(asked).toBe(1);
    expect(bodies).toEqual(['{"host":""}', '{"host":""}']);
  });
  it("gives up when the person cancels, and never asks twice for one change", async () => {
    onStepUp(async () => false);
    let err = await failure(request("DELETE", "/devices/1", undefined, {}, answer(403, refusal)));
    expect(err.code).toBe("STEP_UP_REQUIRED");
    let asked = 0;
    onStepUp(async () => { asked++; return true; });
    err = await failure(request("DELETE", "/devices/1", undefined, {}, answer(403, refusal)));
    expect(err.code).toBe("STEP_UP_REQUIRED");
    expect(asked).toBe(1);
    onStepUp(async () => false);
  });
});

describe("small helpers of part D", () => {
  it("moves passkey bytes to URL-safe text and back", () => {
    const bytes = new Uint8Array([251, 255, 0, 62, 63, 1]);
    const text = toText(bytes.buffer)!;
    expect(text).toBe("-_8APj8B");
    expect([...toBytes(text)]).toEqual([...bytes]);
    expect(toText(null)).toBeUndefined();
  });
  it("writes file sizes the way people read them", () => {
    expect(fileSize(512)).toBe("512 B");
    expect(fileSize(31_400)).toBe("31.4 kB");
    expect(fileSize(1_420_000)).toBe("1.4 MB");
    expect(fileSize(250_000_000)).toBe("250 MB");
  });
});

describe("signing out", () => {
  it("counts as done only when the server said the session is over", () => {
    expect(signedOutAnyway(new ApiError(401, "UNAUTHENTICATED", "Sign in again."))).toBe(true);
    // No answer at all (the request or its answer was lost), or a server error: still signed in.
    expect(signedOutAnyway(new ApiError(0, "NETWORK", "Cannot reach your server."))).toBe(false);
    expect(signedOutAnyway(new ApiError(500, "INTERNAL", "Something went wrong."))).toBe(false);
    expect(signedOutAnyway(new TypeError("Failed to fetch"))).toBe(false);
  });
});
