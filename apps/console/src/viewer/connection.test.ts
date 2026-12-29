import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ApiError } from "../api";
import { Connection, endInAllTabs } from "./connection";
import { idle } from "./session";
import type { Session, SessionState } from "./session";

/** Stands in for a Session: the test says what happens to it. */
class Fake {
  state: SessionState = idle;
  failure?: ApiError;
  started = 0;
  silent = 0;
  silentFor() { return this.silent; }
  constructor(readonly tell: (s: SessionState) => void, readonly again: boolean) {}
  async start() { this.started++; }
  end(reason = "ended_by_controller") { if (this.state.phase !== "ended") this.say({ phase: "ended", reason }); }
  say(change: Partial<SessionState>) { this.state = { ...this.state, ...change }; this.tell(this.state); }
  connect(unattended = true) { this.say({ id: `s${this.again ? 2 : 1}`, phase: "waiting", unattended, peerName: "Den PC" }); this.say({ phase: "connected" }); }
  drop(reason = "connection_lost") { this.say({ phase: "ended", reason }); }
  refuse(status: number, code: string) { this.failure = new ApiError(status, code, "no"); this.say({ phase: "ended", reason: "refused", refusal: code }); }
}

let made: Fake[];
let seen: SessionState[];
let ended: string[];
let open: Connection[];
const connect = (user = "u", computer = "den") => {
  const c = new Connection(user, computer, (tell, again) => { const f = new Fake(tell, again); made.push(f); return f as unknown as Session; }, (s) => seen.push(s));
  open.push(c);
  c.start();
  return c;
};
const last = () => seen.at(-1)!;
const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);
/** A message to another tab does not go through the fake clock. */
const realTimeout = globalThis.setTimeout;
const delivered = () => new Promise((r) => realTimeout(r, 30));

beforeEach(() => {
  made = []; seen = []; ended = []; open = [];
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "Date", "performance"] });
  vi.stubGlobal("fetch", async (path: string) => { ended.push(path); return new Response("{}", { status: 200 }); });
});
afterEach(() => { for (const c of open) c.end(); vi.useRealTimers(); vi.unstubAllGlobals(); });

it("starts a new session after an interruption, and ends the old one first", async () => {
  connect();
  expect(made[0]!.again).toBe(false);
  made[0]!.connect();
  made[0]!.drop();
  expect(last()).toMatchObject({ phase: "preparing", again: true, peerName: "Den PC" });
  expect(made.length).toBe(1);
  await pass(0);
  expect(ended).toEqual(["/api/v1/sessions/s1/end"]);
  expect(made.length).toBe(2);
  expect(made[1]).toMatchObject({ again: true, started: 1 });
  made[1]!.connect();
  expect(last()).toMatchObject({ phase: "connected", again: false });
  expect(seen.some((s) => s.phase === "ended")).toBe(false);
});

it("never does it when a person was asked, when a person ended it, or before there was a connection", async () => {
  connect();
  made[0]!.connect(false);
  made[0]!.drop();
  expect(last()).toMatchObject({ phase: "ended", reason: "connection_lost" });
  for (const reason of ["ended_by_host", "ended_by_admin", "device_revoked", "user_changed", "max_duration", "refused"]) {
    connect();
    made.at(-1)!.connect();
    made.at(-1)!.drop(reason);
    expect(last()).toMatchObject({ phase: "ended", reason });
  }
  connect();
  made.at(-1)!.say({ unattended: true, phase: "connecting" });
  made.at(-1)!.drop();
  expect(last().phase).toBe("ended");
  const count = made.length;
  await pass(300_000);
  expect(made.length).toBe(count);
});

it("tries every 5 seconds for 2 minutes while the refusal may pass", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop("lease_expired");
  await pass(0);
  let tries = 0;
  while (last().phase !== "ended") {
    made.at(-1)!.refuse(409, tries % 2 ? "BUSY" : "OFFLINE");
    tries++;
    await pass(5000);
    expect(tries).toBeLessThan(30);
  }
  expect(tries).toBe(24);
  expect(last()).toMatchObject({ reason: "refused", again: false });
  const count = made.length;
  await pass(300_000);
  expect(made.length).toBe(count);
});

it("stops at a refusal that will not pass", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  made[1]!.refuse(403, "UNATTENDED_OFF");
  expect(last()).toMatchObject({ phase: "ended", refusal: "UNATTENDED_OFF" });
  await pass(300_000);
  expect(made.length).toBe(2);
});

it("does not go round for ever when each new session breaks off too", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop();
  for (let i = 0; i < 60 && last().phase !== "ended"; i++) {
    await pass(0);
    made.at(-1)!.connect();
    await pass(10_000);
    made.at(-1)!.drop();
  }
  expect(last().phase).toBe("ended");
  expect(made.length).toBeLessThan(15);
});

it("gives a connection that held the full time again", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  made[1]!.connect();
  await pass(600_000);
  made[1]!.drop();
  await pass(0);
  expect(made.length).toBe(3);
});

it("does not show a computer again after a long sleep", async () => {
  connect();
  made[0]!.connect();
  made[0]!.silent = 480_000;
  made[0]!.drop();
  expect(last()).toMatchObject({ phase: "ended", reason: "connection_lost", again: false });
  await pass(300_000);
  expect(made.length).toBe(1);

  // A shorter one leaves what is left of the time after the lease.
  connect();
  made[1]!.connect();
  made[1]!.silent = 140_000;
  made[1]!.drop();
  await pass(0);
  expect(made.length).toBe(3);
  made[2]!.refuse(0, "UNREACHABLE");
  await pass(5000);
  made[3]!.refuse(0, "UNREACHABLE");
  expect(last()).toMatchObject({ phase: "ended", refusal: "UNREACHABLE" });
});

it("starts nothing when this computer slept while it waited for the next try", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  made[1]!.refuse(409, "OFFLINE");
  await pass(1000);
  vi.setSystemTime(Date.now() + 480_000);
  await pass(5000);
  expect(made.length).toBe(2);
  expect(last()).toMatchObject({ phase: "ended", refusal: "OFFLINE", again: false });
});

it("ends a try that hangs when the time is over, and one that gets through after it", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  await pass(119_000);
  expect(last().phase).toBe("preparing");
  await pass(1000);
  expect(made[1]!.state).toMatchObject({ phase: "ended", reason: "connection_lost" });
  expect(last()).toMatchObject({ phase: "ended", again: false });

  // The answer is read before the timer runs: this computer slept.
  connect();
  made[2]!.connect();
  made[2]!.drop();
  await pass(0);
  vi.setSystemTime(Date.now() + 480_000);
  made[3]!.say({ id: "s2", phase: "waiting", unattended: true });
  expect(made[3]!.state).toMatchObject({ phase: "ended", reason: "connection_lost" });
  expect(last().phase).toBe("ended");
  await pass(300_000);
  expect(made.length).toBe(4);
});

it("leaves a new session alone that was connected in time", async () => {
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  await pass(100_000);
  made[1]!.connect();
  await pass(600_000);
  expect(last().phase).toBe("connected");
});

it("Stop, or a closed page, ends the waiting too", async () => {
  const c = connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  made[1]!.refuse(0, "UNREACHABLE");
  await pass(2000);
  c.end();
  expect(last()).toMatchObject({ phase: "ended", reason: "ended_by_controller", again: false });
  await pass(300_000);
  expect(made.length).toBe(2);

  // Also in the moment in which the old session is being ended.
  const d = connect("v");
  made.at(-1)!.connect();
  made.at(-1)!.drop();
  d.end();
  const count = made.length;
  await pass(300_000);
  expect(made.length).toBe(count);
});

it("starts no new session before the server has said how the old one ended", async () => {
  let answers = false;
  vi.stubGlobal("fetch", async () => (answers ? new Response(JSON.stringify({ state: "ENDED", end_reason: "ended_by_controller" }), { status: 200 }) : new Response("<html>", { status: 502 })));
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(12_000);
  expect(made.length).toBe(1);
  expect(last()).toMatchObject({ phase: "preparing", again: true });
  answers = true;
  await pass(5001);
  expect(made.length).toBe(2);
});

it("does not come back to a computer where somebody pressed Stop meanwhile", async () => {
  for (const reason of ["ended_by_host", "ended_by_admin", "device_revoked"]) {
    vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ state: "ENDED", end_reason: reason }), { status: 200 }));
    connect();
    const at = made.length;
    made.at(-1)!.connect();
    made.at(-1)!.drop();
    await pass(130_000);
    expect(made.length, reason).toBe(at);
    expect(last()).toMatchObject({ phase: "ended", reason });
  }
});

it("comes back when the server had taken the page for closed", async () => {
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ state: "ENDED", end_reason: "ended_by_controller", end_detail: "connection_lost" }), { status: 200 }));
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(0);
  expect(made.length).toBe(2);
});

it("gives up when the server says nothing for the whole time", async () => {
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  connect();
  made[0]!.connect();
  made[0]!.drop();
  await pass(150_000);
  expect(made.length).toBe(1);
  expect(last()).toMatchObject({ phase: "ended", reason: "connection_lost" });
});

it("goes on while another window controls another computer, until signing out", async () => {
  connect();
  made[0]!.connect();
  connect("u", "office");
  await delivered();
  expect(made.map((m) => m.state.phase)).not.toContain("ended");
  endInAllTabs("u");
  await delivered();
  expect(made.map((m) => [m.state.phase, m.state.reason])).toEqual([["ended", "signed_out"], ["ended", "signed_out"]]);
});

it("ends the session of a page that was closed before it asks again, when the server may not have heard of it", async () => {
  const page = connect();
  made[0]!.connect();
  page.end(undefined, true);
  // Loaded again. The server would say that somebody is connected already.
  connect();
  expect(made.length).toBe(1);
  await pass(0);
  expect(ended).toEqual(["/api/v1/sessions/s1/end"]);
  expect(made.length).toBe(2);
  expect(made[1]).toMatchObject({ again: false, started: 1 });

  // Once is enough, and a session that a person ended is not such a one.
  made[1]!.connect();
  open.at(-1)!.end();
  connect();
  expect(made.length).toBe(3);

  // A page that was closed while it waited to connect again, one of another computer, and one that is left meanwhile.
  made[2]!.connect();
  made[2]!.drop();
  open.at(-1)!.end(undefined, true);
  connect("u", "office");
  expect(made.length).toBe(4);
  connect().end();
  await pass(0);
  expect(made.length).toBe(4);
});

it("still knows the session of a closed page when it is loaded again twice at once", async () => {
  const page = connect();
  made[0]!.connect();
  page.end(undefined, true);
  // The first new page goes away before the server has answered it: the browser gives its request up.
  let lose = () => {};
  vi.stubGlobal("fetch", (path: string) => { ended.push(path); return new Promise((_, reject) => { lose = () => reject(new TypeError("aborted")); }); });
  connect().end(undefined, true);
  lose();
  await pass(0);
  // This one hears that it is over already. That is an answer.
  vi.stubGlobal("fetch", async (path: string) => { ended.push(path); return new Response('{"error":{"code":"NOT_FOUND","message":"no"}}', { status: 404 }); });
  connect();
  await pass(0);
  expect(ended).toEqual(["/api/v1/sessions/s1/end", "/api/v1/sessions/s1/end"]);
  expect(made.length).toBe(2);
  connect();
  expect(made.length).toBe(3);
});

it("asks all the same when the server does not answer about the closed page", async () => {
  connect().end(undefined, true);
  made[0]!.connect();
  const page = connect();
  made.at(-1)!.connect();
  page.end(undefined, true);
  vi.stubGlobal("fetch", async () => { throw new TypeError("no network"); });
  const before = made.length;
  connect();
  await pass(0);
  expect(made.length).toBe(before + 1);
});

it("yields to another tab, also while it waits, and to signing out", async () => {
  connect();
  made[0]!.connect();
  connect();
  await delivered();
  expect(made[0]!.state).toMatchObject({ phase: "ended", reason: "other_tab" });
  expect(made[1]!.state.phase).not.toBe("ended");

  made[1]!.connect();
  made[1]!.drop();
  // Another person's tab has nothing to do with it.
  connect("another person");
  await delivered();
  expect(seen.some((s) => s.peerName === "Den PC" && s.phase === "ended" && !made.some((m) => m.state === s))).toBe(false);
  seen = [];
  connect();
  await delivered();
  expect(seen).toContainEqual(expect.objectContaining({ phase: "ended", reason: "other_tab", again: false }));
  await pass(300_000);
  expect(made.length).toBe(4);

  endInAllTabs("u");
  await delivered();
  expect(made.at(-1)!.state).toMatchObject({ phase: "ended", reason: "signed_out" });
});
