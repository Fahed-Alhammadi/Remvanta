import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Session } from "./session";
import type { SessionState } from "./session";
import { grantMessage, newDeviceKey, publicKeyBytes, toBase64Url } from "./protocol";

const HOST = "00000000-0000-4000-8000-000000000001";
const ME = "00000000-0000-4000-8000-000000000002";
const ID = "00000000-0000-4000-8000-000000000003";

const saved = vi.hoisted(() => ({ identity: undefined as unknown, forgotten: 0 }));
vi.mock("./store", () => ({
  store: {
    identity: async () => saved.identity, saveIdentity: async () => {}, forgetIdentity: async () => { saved.forgotten++; },
    pin: async () => undefined, savePin: async () => {},
  },
}));

class FakeSocket {
  static OPEN = 1;
  static all: FakeSocket[] = [];
  /** What the network does with a new connection. */
  static net: "up" | "down" | "silent" = "up";
  readyState = 0;
  sent: { type: string; payload: Record<string, unknown> }[] = [];
  onmessage?: (e: { data: string }) => void;
  onclose?: () => void;
  constructor() {
    FakeSocket.all.push(this);
    const net = FakeSocket.net;
    queueMicrotask(() => {
      if (net === "down") return this.drop();
      if (net === "silent") return;
      this.readyState = 1;
      this.hear("hello", {});
    });
  }
  hear(type: string, payload: object) { this.onmessage?.({ data: JSON.stringify({ v: 1, type, session_id: ID, payload }) }); }
  send(data: string) { this.sent.push(JSON.parse(data) as FakeSocket["sent"][0]); }
  drop() { if (this.readyState !== 3) { this.readyState = 3; this.onclose?.(); } }
  close() { this.drop(); }
  types() { return this.sent.map((m) => m.type); }
}
class FakePeer {
  static all: FakePeer[] = [];
  connectionState = "new";
  onconnectionstatechange?: () => void;
  ontrack?: (e: object) => void;
  constructor() { FakePeer.all.push(this); }
  async getStats() { return new Map(); }
  close() { this.connectionState = "closed"; }
  now(state: string) { this.connectionState = state; this.onconnectionstatechange?.(); }
}

type Answer = { status: number; body: unknown } | { text: string; status: number } | "none" | "hang";
let answers: Record<string, Answer | (() => Answer)>;
let calls: { path: string; body?: Record<string, unknown>; keepalive?: boolean }[];
let state: SessionState;
let session: Session;
let authorized: object;
const picture = {} as MediaStream;
const ws = () => FakeSocket.all.at(-1)!;
const pc = () => FakePeer.all.at(-1)!;

/** Lets everything that waits for real work, such as a signature, go on. The clock stands still. */
const settle = async () => { for (let quiet = 0; quiet < 12; quiet = signing ? 0 : quiet + 1) await new Promise((r) => setImmediate(r)); };
/** How many keys and signatures are being worked on. They take real time, more of it on a busy machine. */
let signing = 0;
const realCrypto = globalThis.crypto;
const countedCrypto = {
  getRandomValues: (a: Uint8Array<ArrayBuffer>) => realCrypto.getRandomValues(a), randomUUID: () => realCrypto.randomUUID(),
  subtle: new Proxy(realCrypto.subtle, {
    get: (subtle, name) => (...args: unknown[]) => {
      signing++;
      return (subtle[name as "sign"] as (...a: unknown[]) => Promise<unknown>).apply(subtle, args).finally(() => { signing--; });
    },
  }),
};
const pass = async (ms: number) => { for (let t = 0; t < ms; t += 500) { await vi.advanceTimersByTimeAsync(500); await settle(); } };

beforeEach(async () => {
  FakeSocket.all = []; FakePeer.all = []; FakeSocket.net = "up"; calls = []; saved.forgotten = 0;
  const pair = await newDeviceKey();
  saved.identity = { userId: "u", deviceId: ME, privateKey: pair.privateKey, publicKey: "" };
  const server = await crypto.subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"]) as CryptoKeyPair;
  const signingKey = toBase64Url(new Uint8Array(await crypto.subtle.exportKey("raw", server.publicKey)));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "Date", "performance"] });
  const expires = Math.floor(Date.now() / 1000) + 28800;
  const grant = { sessionId: ID, hostDeviceId: HOST, controllerDeviceId: ME, capabilities: ["view"], policyRevision: 1, grantExpiry: expires };
  const signature = toBase64Url(new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, server.privateKey, await grantMessage(grant))));
  authorized = {
    role: "controller", lease_renew_seconds: 10, ice_servers: [],
    peer: { device_id: HOST, name: "Den PC", public_key: toBase64Url(await publicKeyBytes((await newDeviceKey()).publicKey)), key_protection: "hardware" },
    authorization: { v: 1, session_id: ID, host_device_id: HOST, controller_device_id: ME, capabilities: ["view"], policy_revision: 1, grant_expires_at: new Date(expires * 1000).toISOString(), signature },
  };
  answers = {
    "/server/info": { status: 200, body: { signing_key: signingKey } },
    "/viewer/devices": { status: 200, body: { items: [{ id: ME }] } },
    "/agent/challenge": { status: 200, body: { challenge_id: "c", nonce: "AAAA" } },
    "/agent/auth": { status: 200, body: { token: "t" } },
    "/sessions": { status: 201, body: { id: ID, unattended: true } },
    [`/sessions/${ID}`]: { status: 200, body: { state: "CONNECTED" } },
    [`/sessions/${ID}/end`]: { status: 200, body: {} },
  };
  vi.stubGlobal("crypto", countedCrypto);
  vi.stubGlobal("WebSocket", FakeSocket);
  vi.stubGlobal("RTCPeerConnection", FakePeer);
  vi.stubGlobal("location", { protocol: "https:", host: "remote.example.com" });
  vi.stubGlobal("fetch", async (address: string, init: RequestInit) => {
    const path = address.replace("/api/v1", "");
    calls.push({ path, body: init.body ? JSON.parse(String(init.body)) as Record<string, unknown> : undefined, keepalive: init.keepalive });
    const entry = answers[path]!;
    const answer = typeof entry === "function" ? entry() : entry;
    if (answer === "none") throw new TypeError("network");
    if (answer === "hang") return new Promise(() => {});
    if ("text" in answer) return new Response(answer.text, { status: answer.status });
    return new Response(JSON.stringify(answer.body), { status: answer.status });
  });
});
afterEach(async () => { session?.end(); await vi.advanceTimersByTimeAsync(1000); vi.useRealTimers(); vi.unstubAllGlobals(); });

const make = (alone = false) => { session = new Session("u", HOST, ["view"], (s) => { state = s; }, () => {}, alone); return session; };
/** A session with its picture. */
const connected = async () => {
  void make().start();
  await settle();
  ws().hear("session.authorized", authorized);
  await settle();
  pc().ontrack?.({ track: { kind: "video" }, streams: [picture] });
  pc().now("connected");
  await settle();
  expect(state).toMatchObject({ phase: "connected", stream: picture, server: "", id: ID, unattended: true });
};
const everything = (answer: Answer) => { for (const path of Object.keys(answers)) answers[path] = answer; };

it("keeps the picture while the server is away, and goes on with the same session", async () => {
  await connected();
  const before = { ...answers };
  everything("none");
  FakeSocket.net = "down";
  ws().drop();
  await settle();
  expect(state).toMatchObject({ phase: "connected", server: "away", stream: picture });
  await pass(6000);
  expect(state).toMatchObject({ phase: "connected", server: "away" });
  answers = before;
  FakeSocket.net = "up";
  await pass(8000);
  expect(state).toMatchObject({ phase: "connected", server: "", stream: picture });
  expect(ws().types().slice(0, 2)).toEqual(["lease.renew", "rtc.state"]);
  expect(ws().sent[1]!.payload).toMatchObject({ state: "connected", route: "direct" });
  expect(FakePeer.all.length).toBe(1);
  // It is a full session again: the lease is renewed and a second interruption is survived.
  ws().hear("lease.renewed", {});
  await pass(10_000);
  expect(ws().types().filter((t) => t === "lease.renew").length).toBeGreaterThan(1);
  ws().hear("lease.renewed", {});
  await settle();
  ws().drop();
  await pass(1000);
  expect(state).toMatchObject({ phase: "connected", server: "" });
  expect(calls.filter((c) => c.path === "/sessions").length).toBe(1);
});

it("stops showing the computer 30 seconds after the server's last word", async () => {
  await connected();
  await pass(10_000);
  ws().hear("lease.renewed", {});
  await settle();
  everything("none");
  FakeSocket.net = "down";
  ws().drop();
  await pass(29_500);
  expect(state).toMatchObject({ phase: "connected", server: "away" });
  await pass(500);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost", stream: undefined });
  expect(pc().connectionState).toBe("closed");
  const tries = FakeSocket.all.length;
  await pass(60_000);
  expect(FakeSocket.all.length).toBe(tries);
});

it("stops too when the server is reached but does not renew the lease, and when answers never come", async () => {
  await connected();
  FakeSocket.net = "silent";
  ws().drop();
  await pass(30_000);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });

  FakeSocket.net = "up";
  await connected();
  everything("hang");
  ws().drop();
  await pass(30_000);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });
});

it("counts the time this computer slept", async () => {
  await connected();
  vi.setSystemTime(Date.now() + 3_600_000);
  await pass(1000);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });
});

it("takes no old word for a new one after a sleep, and says how long the server was silent", async () => {
  await connected();
  await pass(5000);
  expect(session.silentFor()).toBe(5000);
  vi.setSystemTime(Date.now() + 480_000);
  // It was on its way when the lid closed, and is read before the watch looks.
  ws().hear("lease.renewed", {});
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });
  expect(session.silentFor()).toBeGreaterThanOrEqual(485_000);
});

it("keeps the picture when the proxy answers with a page of its own", async () => {
  await connected();
  const before = { ...answers };
  everything({ status: 404, text: "404 page not found" });
  FakeSocket.net = "down";
  ws().drop();
  await pass(4000);
  expect(state).toMatchObject({ phase: "connected", server: "away", stream: picture });
  answers = before;
  FakeSocket.net = "up";
  await pass(8000);
  expect(state).toMatchObject({ phase: "connected", server: "" });
});

it("starts nothing when it is ended by whoever hears of the grant", async () => {
  session = new Session("u", HOST, ["view"], (s) => { state = s; if (s.phase === "connecting") session.end("connection_lost"); });
  void session.start();
  await settle();
  ws().hear("session.authorized", authorized);
  await settle();
  expect(state.phase).toBe("ended");
  expect(FakePeer.all.length).toBe(0);
});

it("asks for a new connection when the old one only looks open", async () => {
  await connected();
  await pass(20_000);
  expect(FakeSocket.all.length).toBe(2);
  expect(state).toMatchObject({ phase: "connected", server: "" });
});

it("ends with the session's own reason when it was over meanwhile", async () => {
  await connected();
  answers[`/sessions/${ID}`] = { status: 200, body: { state: "ENDED", end_reason: "ended_by_host", end_detail: "app_closed" } };
  ws().drop();
  await pass(1000);
  expect(state).toMatchObject({ phase: "ended", reason: "app_closed" });
  expect(ws().types()).toEqual([]);
});

it("takes it for an interruption when the server took the page for closed", async () => {
  await connected();
  answers[`/sessions/${ID}`] = { status: 200, body: { state: "ENDED", end_reason: "ended_by_controller", end_detail: "connection_lost" } };
  ws().drop();
  await pass(1000);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });

  await connected();
  ws().hear("session.ended", { state: "ENDED", reason: "ended_by_controller", detail: "connection_lost" });
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });
});

it("ends at once when this browser was removed or the sign-in is over", async () => {
  await connected();
  answers["/viewer/devices"] = { status: 200, body: { items: [] } };
  ws().drop();
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "device_revoked" });
  expect(saved.forgotten).toBe(1);

  answers["/viewer/devices"] = { status: 200, body: { items: [{ id: ME }] } };
  await connected();
  answers["/viewer/devices"] = { status: 401, body: { error: { code: "UNAUTHENTICATED", message: "Sign in." } } };
  ws().drop();
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "refused", refusal: "UNAUTHENTICATED" });
  expect(pc().connectionState).toBe("closed");
  expect(saved.forgotten).toBe(1);
});

it("does not try to save a session that has no picture yet", async () => {
  void make().start();
  await settle();
  ws().hear("session.authorized", authorized);
  await settle();
  expect(state.phase).toBe("connecting");
  ws().drop();
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });
  expect(calls.at(-1)).toMatchObject({ path: `/sessions/${ID}/end`, keepalive: true });
});

it("a page that is closed also says it in a way that outlives it, and only once", async () => {
  await connected();
  session.end(undefined, true);
  await settle();
  const ends = () => calls.filter((c) => c.path === `/sessions/${ID}/end`);
  expect(ends()).toEqual([{ path: `/sessions/${ID}/end`, body: {}, keepalive: true }]);
  expect(ws().types().filter((t) => t === "session.end")).toHaveLength(1);
  session.end(undefined, true);
  await settle();
  expect(ends()).toHaveLength(1);

  // A person who presses Disconnect has the page still open.
  calls = [];
  await connected();
  session.end();
  await settle();
  expect(ends()).toEqual([]);
});

it("Disconnect works while the server is away, and nothing comes back after it", async () => {
  await connected();
  FakeSocket.net = "down";
  ws().drop();
  await settle();
  session.end();
  expect(state).toMatchObject({ phase: "ended", reason: "ended_by_controller" });
  expect(pc().connectionState).toBe("closed");
  await settle();
  expect(calls.at(-1)).toMatchObject({ path: `/sessions/${ID}/end`, keepalive: true });
  FakeSocket.net = "up";
  const sockets = FakeSocket.all.length;
  await pass(60_000);
  expect(FakeSocket.all.length).toBe(sockets);
  expect(state.phase).toBe("ended");
});

it("Disconnect over an open connection says so there", async () => {
  await connected();
  session.end();
  await pass(500);
  expect(ws().types().at(-1)).toBe("session.end");
  expect(ws().readyState).toBe(3);
  expect(calls.some((c) => c.path.endsWith("/end"))).toBe(false);
});

it("ends a session that the server was still making when the person left", async () => {
  let give: (r: Response) => void = () => {};
  const before = globalThis.fetch;
  vi.stubGlobal("fetch", (address: string, init: RequestInit) => address === "/api/v1/sessions" ? new Promise((r) => { give = r; }) : before(address, init));
  void make().start();
  await settle();
  session.end();
  give(new Response(JSON.stringify({ id: ID, unattended: true }), { status: 201 }));
  await settle();
  expect(calls.at(-1)?.path).toBe(`/sessions/${ID}/end`);
  expect(FakePeer.all.length).toBe(0);
});

it("starts nothing when the person left before the server's grant was checked", async () => {
  void make().start();
  await settle();
  ws().hear("session.authorized", authorized);
  session.end();
  await pass(30_000);
  expect(FakePeer.all.length).toBe(0);
  expect(state.phase).toBe("ended");
});

it("asks for a session without anyone being asked only when told so", async () => {
  void make().start();
  await settle();
  expect(calls.find((c) => c.path === "/sessions")!.body).not.toHaveProperty("unattended");
  session.end();
  calls = [];
  void make(true).start();
  await settle();
  expect(calls.find((c) => c.path === "/sessions")!.body).toMatchObject({ unattended: true });
});
