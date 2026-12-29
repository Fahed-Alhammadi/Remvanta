// A session with a computer that knows the tunnel. The computer's side is played by the test, with
// real keys and real frames; the browser's decoder and WebRTC are stand-ins.
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Session } from "./session";
import type { SessionState } from "./session";
import { grantMessage, newDeviceKey, publicKeyBytes, randomBytes, sign, toBase64Url } from "./protocol";
import type { Bytes, Grant } from "./protocol";
import { TunnelKey, tunnelBindingMessage, tunnelKeys } from "./tunnel-crypto";
import type { TunnelDescription, TunnelKeys } from "./tunnel-crypto";

const HOST = "00000000-0000-4000-8000-000000000001";
const ME = "00000000-0000-4000-8000-000000000002";
const ID = "00000000-0000-4000-8000-000000000003";
const ALL = ["view", "control", "clipboard", "files", "browse"];

const saved = vi.hoisted(() => ({ identity: undefined as unknown }));
/** Stands in for what plays the sound: the test says when it can. */
interface FakeSound { ready: boolean; packets: number; closed: boolean; on: { hushed(w: boolean): void; ready(): void; broken(): void }; can(): void }
const sounds = vi.hoisted(() => ({ made: [] as FakeSound[], plays: true }));
vi.mock("./sound", () => ({
  canPlaySound: async () => sounds.plays,
  Sound: class implements FakeSound {
    ready = false; packets = 0; closed = false;
    constructor(readonly on: FakeSound["on"]) { sounds.made.push(this); }
    can() { this.ready = true; this.on.ready(); }
    packet() { this.packets++; }
    close() { this.closed = true; this.on.hushed(false); }
  },
}));
vi.mock("./store", () => ({
  store: { identity: async () => saved.identity, saveIdentity: async () => {}, forgetIdentity: async () => {}, pin: async () => undefined, savePin: async () => {} },
}));

class FakeSocket {
  static OPEN = 1;
  static signaling: FakeSocket;
  static tunnels: FakeSocket[] = [];
  readyState = 0;
  bufferedAmount = 0;
  binaryType = "";
  said: { type: string; payload: Record<string, unknown> }[] = [];
  frames: Bytes[] = [];
  onopen?: () => void;
  onmessage?: (e: { data: unknown }) => void;
  onclose?: (e: { code: number }) => void;
  constructor(readonly url: string, readonly protocols: string[]) {
    const tunnel = url.includes("/tunnel?");
    if (tunnel) FakeSocket.tunnels.push(this); else FakeSocket.signaling = this;
    queueMicrotask(() => { if (this.readyState) return; this.readyState = 1; if (tunnel) this.onopen?.(); else this.hear("hello", {}); });
  }
  hear(type: string, payload: object) { this.onmessage?.({ data: JSON.stringify({ v: 1, type, session_id: ID, payload }) }); }
  send(data: string | Bytes) { if (typeof data === "string") this.said.push(JSON.parse(data) as FakeSocket["said"][0]); else this.frames.push(data); }
  close(code = 1006) { if (this.readyState !== 3) { this.readyState = 3; this.onclose?.({ code }); } }
}
class FakeChannel {
  readyState = "open"; bufferedAmount = 0; sent: string[] = [];
  onopen?: () => void; onclose?: () => void; onmessage?: (e: { data: unknown }) => void;
  constructor(readonly label: string) {}
  addEventListener() {}
  send(data: string) { this.sent.push(data); }
  close() { this.readyState = "closed"; }
}
class FakePeer {
  static last: FakePeer;
  connectionState = "new";
  decoded = 0;
  /** The packets that came. Some always do, until the way is cut. */
  packets = 0;
  cut = false;
  /** It goes by the relay. */
  relayed = false;
  answered = false;
  onconnectionstatechange?: () => void;
  ondatachannel?: (e: object) => void;
  ontrack?: (e: object) => void;
  /** How setting it up goes wrong. */
  static fails = "";
  localDescription = { sdp: `a=fingerprint:sha-256 ${"AB:".repeat(31)}AB` };
  constructor() { FakePeer.last = this; }
  async getStats() {
    if (!this.cut) this.packets++;
    return new Map<string, object>([
      ["v", { type: "inbound-rtp", kind: "video", framesDecoded: this.decoded, packetsReceived: this.packets }],
      ["p", { type: "candidate-pair", state: "succeeded", nominated: true, localCandidateId: "l" }],
      ["l", { type: "local-candidate", candidateType: this.relayed ? "relay" : "host" }],
    ]);
  }
  async setRemoteDescription() { if (FakePeer.fails === "remote") throw new Error("InvalidAccessError"); this.answered = true; }
  async setLocalDescription() {}
  async createAnswer() { if (FakePeer.fails === "answer") throw new Error("OperationError"); return {}; }
  close() { this.connectionState = "closed"; }
  now(state: string) { this.connectionState = state; this.onconnectionstatechange?.(); }
  channel(label: string) { const c = new FakeChannel(label); this.ondatachannel?.({ channel: c }); c.onopen?.(); return c; }
}
class FakeDecoder {
  static supported = true;
  static isConfigSupported = async () => ({ supported: FakeDecoder.supported });
  static last: FakeDecoder;
  state = "unconfigured";
  constructor(private readonly on: { output(f: object): void; error(): void }) { FakeDecoder.last = this; }
  configure() { this.state = "configured"; }
  decode(c: { timestamp: number }) { this.on.output({ timestamp: c.timestamp, displayWidth: 1920, displayHeight: 1080, close() {} }); }
  close() { this.state = "closed"; }
  fail() { this.state = "closed"; this.on.error(); }
}

let state: SessionState;
let states: SessionState[];
let session: Session;
let drawn: number;
let working = 0;
const signaling = () => FakeSocket.signaling;
const wire = () => FakeSocket.tunnels.at(-1)!;
const pc = () => FakePeer.last;
const said = (type: string) => signaling().said.filter((m) => m.type === type).map((m) => m.payload);
const settle = async () => { for (let quiet = 0; quiet < 12; quiet = working ? 0 : quiet + 1) await new Promise((r) => setImmediate(r)); };
const pass = async (ms: number) => { for (let t = 0; t < ms; t += 250) { await vi.advanceTimersByTimeAsync(250); await settle(); } };

/** The computer's side. */
let host: {
  key: CryptoKeyPair; publicKey: Bytes; nonce: Bytes; grant: Grant; browser: Bytes; myNonce: Bytes; authorized: object;
  keys?: TunnelKeys; own?: TunnelKey; n: number; pictures: number;
};
async function offer(n: number, change: { signed?: object; sent?: Partial<TunnelDescription>; binding?: object; key?: CryptoKey; times?: number } = {}) {
  host.own = await TunnelKey.generate();
  const { grant, nonce } = host;
  host.myNonce = fromB64(String(said("rtc.hello")[0]!.nonce));
  const message = await tunnelBindingMessage({
    role: "offer", grant, signerDeviceId: HOST, peerDeviceId: ME, n, signerKey: host.own.publicKey, peerKey: new Uint8Array(0), signerNonce: nonce, peerNonce: host.myNonce, ...change.signed,
  });
  const binding = { v: 1, device_id: HOST, nonce: toBase64Url(nonce), signature: await sign(change.key ?? host.key.privateKey, message), ...change.binding };
  for (let i = 0; i < (change.times ?? 1); i++) signaling().hear("tunnel.offer", { n, key: toBase64Url(host.own.publicKey), binding, ...change.sent });
  await settle();
}
const fromB64 = (s: string) => new Uint8Array(Buffer.from(s, "base64url")) as Bytes;
/** A tunnel that both ends have, from its offer to the computer's first word. */
async function tunnel(n = 1, speak = true, can: object | null = { clipboard: true, files: true }) {
  await offer(n);
  const answer = said("tunnel.answer").at(-1) as unknown as TunnelDescription;
  expect(answer.n).toBe(n);
  host.keys = await tunnelKeys({ grant: host.grant, role: "answer", ownDeviceId: HOST, peerDeviceId: ME, peerPublicKey: host.browser, ownNonce: host.nonce, peerNonce: host.myNonce,
    now: Date.now() / 1000, lastN: n - 1 }, answer, host.own!);
  host.pictures = 0;
  if (!speak) return;
  if (can) await tell(1, JSON.stringify({ t: "can", ...can }));
  await tell(1, '{"t":"displays","displays":[],"current":""}');
}
async function tell(kind: number, data: string | Uint8Array) {
  const content = typeof data === "string" ? new TextEncoder().encode(data) : data;
  const frame = await host.keys!.send.seal(kind, content as Bytes);
  wire().onmessage?.({ data: frame.buffer });
  await settle();
}
/** What the page sent on the tunnel since the last look, as text. */
async function heard() {
  const out: [number, string][] = [];
  for (const f of wire().frames.splice(0)) { const { kind, data } = await host.keys!.receive.open(f); out.push([kind, new TextDecoder().decode(data)]); }
  return out;
}
const controls = async () => (await heard()).filter(([k]) => k === 1).map(([, t]) => JSON.parse(t) as { t: string });
const show = (whole = true) => {
  const unit = whole ? [0, 0, 1, 0x67, 0x42, 0xc0, 0x28, 0, 0, 1, 0x65, 1] : [0, 0, 1, 0x41, 1];
  return tell(5, new Uint8Array([whole ? 3 : 1, 0, 0, 0, ++host.pictures, ...unit]));
};

const realCrypto = globalThis.crypto;
beforeEach(async () => {
  FakeSocket.tunnels = []; FakeDecoder.supported = true; FakePeer.fails = ""; sounds.made = []; sounds.plays = true; states = []; drawn = 0; working = 0;
  vi.stubGlobal("crypto", {
    getRandomValues: (a: Bytes) => realCrypto.getRandomValues(a), randomUUID: () => realCrypto.randomUUID(),
    subtle: new Proxy(realCrypto.subtle, { get: (subtle, name) => (...args: unknown[]) => {
      working++;
      return (subtle[name as "sign"] as (...a: unknown[]) => Promise<unknown>).apply(subtle, args).finally(() => { working--; });
    } }),
  });
  const [mine, key] = [await newDeviceKey(), await newDeviceKey()];
  saved.identity = { userId: "u", deviceId: ME, privateKey: mine.privateKey, publicKey: "" };
  const server = await crypto.subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"]) as CryptoKeyPair;
  const signingKey = toBase64Url(new Uint8Array(await crypto.subtle.exportKey("raw", server.publicKey)));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "Date", "performance"] });
  const expires = Math.floor(Date.now() / 1000) + 28800;
  const grant = { sessionId: ID, hostDeviceId: HOST, controllerDeviceId: ME, capabilities: ALL, policyRevision: 1, grantExpiry: expires };
  const signature = toBase64Url(new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, server.privateKey, await grantMessage(grant))));
  const publicKey = await publicKeyBytes(key.publicKey);
  host = { key, publicKey, nonce: randomBytes(32), grant, browser: await publicKeyBytes(mine.publicKey), myNonce: new Uint8Array(32), n: 0, pictures: 0, authorized: {
    role: "controller", lease_renew_seconds: 10, ice_servers: [], peer: { device_id: HOST, name: "Den PC", public_key: toBase64Url(publicKey), key_protection: "hardware" },
    authorization: { v: 1, session_id: ID, host_device_id: HOST, controller_device_id: ME, capabilities: ALL, policy_revision: 1, grant_expires_at: new Date(expires * 1000).toISOString(), signature },
  } };
  const answers: Record<string, unknown> = {
    "/server/info": { signing_key: signingKey }, "/viewer/devices": { items: [{ id: ME }] }, "/agent/challenge": { challenge_id: "c", nonce: "AAAA" }, "/agent/auth": { token: "t" },
    "/sessions": { id: ID, unattended: true },
  };
  vi.stubGlobal("fetch", async (address: string) => new Response(JSON.stringify(answers[address.replace("/api/v1", "")] ?? {}), { status: 200 }));
  vi.stubGlobal("WebSocket", FakeSocket);
  vi.stubGlobal("RTCPeerConnection", FakePeer);
  vi.stubGlobal("VideoDecoder", FakeDecoder);
  vi.stubGlobal("EncodedVideoChunk", class { constructor(init: object) { Object.assign(this, init); } });
  vi.stubGlobal("document", { visibilityState: "visible", addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("location", { protocol: "https:", host: "remote.example.com" });
});
afterEach(async () => { session?.end(); await vi.advanceTimersByTimeAsync(1000); vi.useRealTimers(); vi.unstubAllGlobals(); });

/** A session up to the page's `rtc.hello`, and the computer's. */
async function begin(always = false, want = ALL) {
  const canvas = { width: 0, height: 0, getContext: () => ({ drawImage: () => { drawn++; } }) } as unknown as HTMLCanvasElement;
  session = new Session("u", HOST, want, (s) => { state = s; states.push(s); }, () => {}, false, { always, canvas: () => canvas });
  void session.start();
  await settle();
  signaling().hear("session.authorized", host.authorized);
  await settle();
  signaling().hear("rtc.hello", { nonce: toBase64Url(host.nonce) });
  await settle();
}
/** The lease goes on, as it does while the server is there. */
const live = async (ms: number) => { for (let t = 0; t < ms; t += 5000) { signaling().hear("lease.renewed", {}); await pass(Math.min(5000, ms - t)); } };
const stream = {} as MediaStream;
/** WebRTC comes up beside the tunnel and shows a picture. */
async function webrtc() {
  const channels = { control: pc().channel("control"), clipboard: pc().channel("clipboard"), files: pc().channel("files") };
  pc().ontrack?.({ track: { kind: "video" }, streams: [stream] });
  pc().now("connected");
  await pass(500);
  pc().decoded = 3;
  await pass(500);
  return channels;
}

it("starts on the tunnel, and shows the first picture there", async () => {
  await begin();
  expect(said("rtc.hello")[0]).toMatchObject({ tunnel: 1 });
  // The contract allows nothing in it that it does not name.
  const contract = readFileSync(new URL("../../../../contracts/openapi.yaml", import.meta.url), "utf8");
  const hello = /\n    SignalRtcHello:\n([\s\S]*?)\n    \S/.exec(contract)![1]!;
  expect(Object.keys(said("rtc.hello")[0]!)).toEqual([...hello.matchAll(/^        (\w+):/gm)].map((m) => m[1]));
  await tunnel(1, false);
  expect([wire().url, wire().protocols]).toEqual([`wss://remote.example.com/ws/v1/tunnel?session=${ID}&n=1`, ["remvanta.tunnel.v1", "bearer.t"]]);
  expect((await heard())[0]).toEqual([1, '{"t":"path","to":"tunnel","m":1}']);
  // The server took this end. That is not the computer yet.
  expect(state.phase).toBe("connecting");
  await tell(1, '{"t":"can","clipboard":true,"files":true}');
  await tell(1, '{"t":"displays","displays":[{"id":"1","name":"A"},{"id":"2","name":"B"}],"current":"1"}');
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "", currentDisplay: "1", clipboard: true, files: true, browse: true });
  expect(said("rtc.state")).toEqual([{ state: "connected", route: "server" }]);
  await show();
  expect(state.picture).toBe("canvas");
  expect(await controls()).toEqual([{ t: "ack", n: 1 }]);
  for (const x of [1, 2, 3]) session.input(`{"t":"move","x":${x}}`, true);
  session.input('{"t":"key","code":"KeyA","down":true}');
  session.selectDisplay("2");
  await settle();
  expect(await controls()).toEqual([{ t: "move", x: 1 }, { t: "move", x: 3 }, { t: "key", code: "KeyA", down: true }, { t: "display", id: "2" }]);
});

it.each<[string, () => Promise<void>]>([
  ["another key than the signed one", async () => offer(1, { sent: { key: toBase64Url((await TunnelKey.generate()).publicKey) } })],
  ["another nonce", () => offer(1, { binding: { nonce: toBase64Url(randomBytes(32)) } })],
  ["another number than the signed one", () => offer(1, { sent: { n: 2 } })],
  ["no number", () => offer(0)],
  ["a signature of another device", async () => offer(1, { key: (await newDeviceKey()).privateKey })],
  ["an answer in place of an offer", () => offer(1, { signed: { role: "answer" } })],
  ["nothing in it", () => offer(1, { sent: { key: undefined, binding: undefined } as unknown as Partial<TunnelDescription> })],
])("ends a session whose offer has %s, and answers nothing", async (_, wrong) => {
  await begin();
  await wrong();
  expect(state).toMatchObject({ phase: "ended", reason: "peer_unverified" });
  expect(said("tunnel.answer")).toEqual([]);
  expect(FakeSocket.tunnels).toHaveLength(0);
});

it("ends a session when a number comes twice, also when both offers come at once", async () => {
  await begin();
  await tunnel(1);
  await offer(1);
  expect(state).toMatchObject({ phase: "ended", reason: "peer_unverified" });

  await begin();
  await offer(1, { times: 2 });
  expect(state).toMatchObject({ phase: "ended", reason: "peer_unverified" });
  expect(said("tunnel.answer")).toHaveLength(1);
});

it("does not say that it knows the tunnel without a decoder for it, and takes no offer then", async () => {
  FakeDecoder.supported = false;
  await begin();
  expect(said("rtc.hello")[0]).not.toHaveProperty("tunnel");
  await offer(1);
  expect(said("tunnel.answer")).toEqual([]);
  expect(state.phase).toBe("connecting");
  session.end();
  vi.stubGlobal("VideoDecoder", undefined);
  await begin();
  expect(said("rtc.hello")[0]).not.toHaveProperty("tunnel");
});

it("moves to WebRTC with its first picture, and back when it breaks", async () => {
  await begin();
  await tunnel();
  await show();
  await heard();
  const channels = { control: pc().channel("control") };
  pc().ontrack?.({ track: { kind: "video" }, streams: [stream] });
  pc().now("connected");
  await pass(1000);
  // Connected is not enough: there is no picture yet.
  expect(state).toMatchObject({ route: "server", picture: "canvas", stream });
  expect(await controls()).toEqual([]);
  expect(channels.control.sent).toEqual([]);
  pc().decoded = 1;
  await pass(500);
  expect(state).toMatchObject({ phase: "connected", route: "direct", picture: "stream" });
  expect(await controls()).toEqual([{ t: "release" }, { t: "path", to: "rtc", m: 2 }]);
  expect(said("rtc.state").at(-1)).toEqual({ state: "connected", route: "direct" });
  // There the move comes before anything else, so that the first key is not lost.
  session.input('{"t":"key","code":"KeyA","down":true}');
  expect(channels.control.sent).toEqual(['{"t":"path","to":"rtc","m":2}', '{"t":"displays"}', '{"t":"key","code":"KeyA","down":true}']);
  // What was still on its way is not shown.
  const before = drawn;
  await show(false);
  expect(drawn).toBe(before);

  pc().now("disconnected");
  await pass(250);
  expect(channels.control.sent.at(-1)).toBe('{"t":"release"}');
  expect(channels.control.sent.join()).not.toContain('"to":"tunnel"');
  expect((await controls())[0]).toEqual({ t: "path", to: "tunnel", m: 3 });
  // The last picture stays until the first new one is there.
  expect(state).toMatchObject({ phase: "reconnecting", picture: "stream" });
  await show();
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "canvas" });
  expect(said("rtc.state").slice(-2)).toEqual([{ state: "reconnecting" }, { state: "connected", route: "server" }]);

  // It comes back. Its pictures from before do not count.
  pc().now("connected");
  await pass(1000);
  expect(state.route).toBe("server");
  pc().decoded = 2;
  await pass(500);
  expect(state).toMatchObject({ route: "direct", picture: "stream" });
  expect(channels.control.sent.slice(-2)).toEqual(['{"t":"path","to":"rtc","m":4}', '{"t":"displays"}']);
});

it("leaves WebRTC when nothing comes by it any more, long before the browser says so", async () => {
  await begin();
  await tunnel();
  await webrtc();
  await heard();
  // On a still screen there are no new pictures. That is no reason.
  await live(10_000);
  expect(state).toMatchObject({ phase: "connected", route: "direct" });
  pc().cut = true;
  await pass(2000);
  expect(state.route).toBe("direct");
  await pass(1500);
  expect(state.phase).toBe("reconnecting");
  expect((await controls())[0]).toEqual({ t: "path", to: "tunnel", m: 3 });
  await show();
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "canvas" });
  // It stays there while the browser still calls WebRTC connected, also when that decodes what had come before the cut.
  await pass(1000);
  pc().decoded += 2;
  await pass(2000);
  expect(state.route).toBe("server");
  // It goes back with the next picture that comes.
  pc().cut = false;
  await pass(500);
  expect(state.route).toBe("server");
  pc().decoded++;
  await pass(500);
  expect(state).toMatchObject({ phase: "connected", route: "direct", picture: "stream" });
});

it("stays on WebRTC when the browser calls it disconnected for a moment only", async () => {
  await begin();
  await tunnel();
  await webrtc();
  await heard();
  // Firefox does so some seconds after a way was mended.
  pc().now("disconnected");
  pc().now("connected");
  for (let i = 0; i < 8; i++) { pc().decoded++; await pass(250); }
  expect(state).toMatchObject({ phase: "connected", route: "direct", picture: "stream" });
  expect(await controls()).toEqual([]);
  expect(states.some((s) => s.phase === "reconnecting")).toBe(false);
});

it("says the new way when WebRTC changed it in such a moment", async () => {
  await begin();
  await tunnel();
  await webrtc();
  expect(state.route).toBe("direct");
  pc().now("disconnected");
  pc().relayed = true;
  pc().now("connected");
  for (let i = 0; i < 4; i++) { pc().decoded++; await pass(250); }
  expect(state).toMatchObject({ phase: "connected", route: "relay", picture: "stream" });
  expect(said("rtc.state").at(-1)).toEqual({ state: "connected", route: "relay" });
});

it("a WebRTC that is called connected again counts only with something new, not with what the browser still decodes", async () => {
  await begin();
  await tunnel();
  await webrtc();
  pc().now("disconnected");
  await pass(250);
  await show();
  expect(state).toMatchObject({ phase: "connected", route: "server" });
  pc().cut = true;
  pc().now("connected");
  for (let i = 0; i < 6; i++) { pc().decoded += 2; await pass(250); }
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "canvas" });
  pc().cut = false;
  await pass(250);
  pc().decoded++;
  await pass(500);
  expect(state).toMatchObject({ phase: "connected", route: "direct", picture: "stream" });
});

it("stays on a silent WebRTC when there is no tunnel to go to", async () => {
  await begin();
  await tunnel();
  await webrtc();
  wire().close();
  pc().cut = true;
  await pass(5000);
  expect(state).toMatchObject({ phase: "connected", route: "direct" });
  // The next tunnel comes up. The computer is heard on it.
  await tunnel(2);
  await pass(1000);
  await show();
  expect(state).toMatchObject({ phase: "connected", route: "server" });
});

it("does not move to WebRTC before it can say so there", async () => {
  await begin();
  await tunnel();
  await heard();
  const late = pc().channel("control");
  late.readyState = "connecting";
  pc().ontrack?.({ track: { kind: "video" }, streams: [stream] });
  pc().decoded = 1;
  pc().now("connected");
  await pass(1000);
  expect([state.route, late.sent, await controls()]).toEqual(["server", [], []]);
  late.readyState = "open";
  await pass(500);
  expect(state.route).toBe("direct");
  expect(late.sent[0]).toBe('{"t":"path","to":"rtc","m":2}');
});

it("counts the moves over all tunnels, and says the present one again on a new tunnel", async () => {
  await begin();
  await tunnel();
  const { control } = await webrtc();
  await heard();
  wire().close();
  await tunnel(2);
  expect(await controls()).toEqual([{ t: "path", to: "rtc", m: 2 }]);
  // Said again is no move: WebRTC hears nothing of it.
  expect(control.sent.filter((m) => m.includes("path"))).toHaveLength(1);
  // This move falls into a cut. The next tunnel begins with it.
  wire().close();
  pc().now("disconnected");
  await pass(250);
  await tunnel(3);
  expect((await controls())[0]).toEqual({ t: "path", to: "tunnel", m: 3 });
  wire().close();
  await tunnel(4);
  expect((await controls())[0]).toEqual({ t: "path", to: "tunnel", m: 3 });
  // And this one too, back to WebRTC while there is no tunnel.
  wire().close();
  pc().now("connected");
  pc().decoded = 9;
  await pass(500);
  expect(control.sent.filter((m) => m.includes("path")).at(-1)).toBe('{"t":"path","to":"rtc","m":4}');
  await tunnel(5);
  expect(await controls()).toEqual([{ t: "path", to: "rtc", m: 4 }]);
});

it.each([
  [{ clipboard: false, files: true }, { clipboard: false, files: true, browse: true }],
  [{ clipboard: true, files: false }, { clipboard: true, files: false, browse: false }],
])("shows only what is not turned off on that computer: %j", async (can, shown) => {
  await begin();
  await tunnel(1, true, can);
  expect(state).toMatchObject(shown);
  await heard();
  void session.fetchClipboard();
  await settle();
  expect((await heard()).map(([k]) => k)).toEqual(can.clipboard ? [2] : []);
});

it("sends nothing about clipboard and files before the computer said what is on", async () => {
  await begin(true);
  await tunnel(1, true, null);
  expect(state).toMatchObject({ phase: "connected", clipboard: false, files: false, browse: false });
  await heard();
  expect(await session.fetchClipboard()).toEqual({ error: "failed" });
  void session.files!.list("");
  await settle();
  expect(await heard()).toEqual([]);
  await tell(1, '{"t":"can","clipboard":true,"files":true}');
  await settle();
  expect(state).toMatchObject({ clipboard: true, files: true, browse: true });
  expect((await heard()).map(([k]) => k)).toEqual([3]);

  // Not what an honest computer says: nothing changes.
  await tell(1, '{"t":"can","clipboard":"no","files":false}');
  expect(state).toMatchObject({ clipboard: true, files: true });
});

it("goes by what the computer says on the newest tunnel, and waits for it there again", async () => {
  await begin(true);
  await tunnel();
  wire().close();
  // Nothing is taken away while it connects again.
  await settle();
  expect(state).toMatchObject({ phase: "reconnecting", clipboard: true, files: true });
  await tunnel(2, true, null);
  await heard();
  expect(await session.fetchClipboard()).toEqual({ error: "failed" });
  expect(await heard()).toEqual([]);
  await tell(1, '{"t":"can","clipboard":false,"files":false}');
  expect(state).toMatchObject({ clipboard: false, files: false, browse: false });
});

it("what is turned off stays hidden on WebRTC, too", async () => {
  await begin();
  await tunnel(1, true, { clipboard: false, files: false });
  pc().channel("control");
  pc().ontrack?.({ track: { kind: "video" }, streams: [stream] });
  pc().decoded = 1;
  pc().now("connected");
  await pass(500);
  expect(state).toMatchObject({ route: "direct", clipboard: false, files: false, browse: false });
});

it("goes on through the server when WebRTC never gets through", async () => {
  await begin();
  await tunnel();
  await show();
  pc().now("failed");
  await live(40_000);
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "canvas" });
});

it("waits for the next offer after a cut, and never dials the same number twice", async () => {
  await begin();
  await tunnel();
  await show();
  const first = wire();
  first.close();
  await settle();
  expect(state).toMatchObject({ phase: "reconnecting", picture: "canvas" });
  expect(said("rtc.state").at(-1)).toEqual({ state: "reconnecting" });
  await live(15_000);
  expect(FakeSocket.tunnels).toHaveLength(1);
  await tunnel(2);
  expect(state).toMatchObject({ phase: "connected", route: "server" });
  expect((await controls())[0]).toEqual({ t: "path", to: "tunnel", m: 1 });
  await show();
  expect(await controls()).toEqual([{ t: "ack", n: 1 }]);
  // A frame that is not the next one is a cut as well.
  wire().onmessage?.({ data: new Uint8Array(40).buffer });
  await settle();
  expect(state.phase).toBe("reconnecting");
  expect(FakeSocket.tunnels.every((t) => t.readyState === 3)).toBe(true);
});

it("a cut of the tunnel is not seen while WebRTC is used, and the new one hears so first", async () => {
  await begin();
  await tunnel();
  await webrtc();
  states = [];
  wire().close();
  await settle();
  await tunnel(2, false);
  expect(await controls()).toEqual([{ t: "path", to: "rtc", m: 2 }]);
  expect(states.some((s) => s.phase !== "connected" || s.route !== "direct")).toBe(false);
});

it("ends 30 seconds after the last path is gone", async () => {
  await begin();
  await tunnel();
  await show();
  wire().close();
  await live(29_000);
  expect(state.phase).toBe("reconnecting");
  await live(1500);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost", picture: "" });
});

it("shows nothing from before when this computer slept for an hour", async () => {
  await begin();
  await tunnel();
  await show();
  const [before, open] = [drawn, wire()];
  const late = await host.keys!.send.seal(5, new Uint8Array([3, 0, 0, 0, 2, 0, 0, 1, 0x67, 0x42, 0xc0, 0x28, 0, 0, 1, 0x65, 1]) as Bytes);
  vi.setSystemTime(Date.now() + 3_600_000);
  // It lay in the socket when the lid closed, and is read before the watch has looked.
  open.onmessage?.({ data: late.buffer });
  await settle();
  expect(drawn).toBe(before);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost", picture: "", stream: undefined });
  expect(open.readyState).toBe(3);
});

it("always through the server: WebRTC gets no answer when there is a tunnel", async () => {
  await begin(true);
  await tunnel();
  signaling().hear("rtc.offer", { sdp: "x", binding: {} });
  await settle();
  expect(pc().answered).toBe(false);
  expect(pc().connectionState).toBe("closed");
  expect(state).toMatchObject({ phase: "connected", route: "server", noTunnel: "" });
});

/** An honest offer of WebRTC, as every version of the app makes it. */
async function rtcOffer(key = host.key.privateKey) {
  const { bindingMessage, sdpFingerprint } = await import("./protocol");
  const sdp = `a=fingerprint:sha-256 ${"CD:".repeat(31)}CD`;
  const signature = await sign(key, await bindingMessage({ role: "offer", grant: host.grant, signerDeviceId: HOST, peerDeviceId: ME, fingerprint: sdpFingerprint(sdp),
    signerNonce: host.nonce, peerNonce: fromB64(String(said("rtc.hello")[0]!.nonce)) }));
  signaling().hear("rtc.offer", { sdp, binding: { v: 1, device_id: HOST, nonce: toBase64Url(host.nonce), signature } });
  await settle();
}
it("always through the server: says who cannot, and goes on over WebRTC", async () => {
  await begin(true);
  await rtcOffer();
  expect(said("rtc.answer")).toHaveLength(1);
  await webrtc();
  expect(state).toMatchObject({ phase: "connected", route: "direct", picture: "stream", noTunnel: "computer" });
  session.end();
  FakeDecoder.supported = false;
  await begin(true);
  await rtcOffer();
  expect(state.noTunnel).toBe("browser");
});

it("a computer without the tunnel goes as before, to the end", async () => {
  await begin();
  await rtcOffer();
  await webrtc();
  expect(state).toMatchObject({ phase: "connected", route: "direct", picture: "stream", files: true, clipboard: true, noTunnel: "" });
  pc().now("failed");
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_failed" });
});

it("the clipboard goes over the path in use", async () => {
  await begin();
  await tunnel();
  await heard();
  const answer = session.fetchClipboard();
  await settle();
  expect(await heard()).toEqual([[2, '\u0001{"t":"get"}']]);
  await tell(2, '\u0001{"t":"text","text":"hello"}');
  expect(await answer).toEqual({ text: "hello" });
  const channels = await webrtc();
  void session.sendClipboard("x");
  expect(channels.clipboard.sent).toEqual(['{"t":"set","text":"x"}']);
});

it("files wait for WebRTC and then stay there", async () => {
  await begin();
  await tunnel();
  await heard();
  void session.files!.list("");
  await pass(1000);
  expect((await heard()).filter(([k]) => k === 3)).toEqual([]);
  const channels = await webrtc();
  expect(channels.files.sent).toHaveLength(1);
  pc().now("disconnected");
  await pass(250);
  await show();
  void session.files!.list("/");
  await settle();
  expect(channels.files.sent).toHaveLength(2);
  // Now the channel is gone: the next question chooses again.
  pc().now("failed");
  const asked = session.files!.list("/a");
  await settle();
  expect((await heard()).filter(([k]) => k === 3).map(([, t]) => t.slice(1))).toEqual(['{"t":"list","id":3,"path":"/a"}']);
  await tell(3, '\u0001{"t":"listing","id":3,"path":"/a","entries":[],"cut":false,"last":true}');
  expect(await asked).toMatchObject({ path: "/a" });
});

it("files go through the server after 5 seconds, or at once when that was chosen, and fail with a cut", async () => {
  await begin();
  await tunnel();
  await heard();
  const asked = session.files!.list("");
  await pass(4500);
  expect(await heard()).toEqual([]);
  await pass(750);
  expect(await heard()).toHaveLength(1);
  wire().close();
  expect(await asked).toEqual({ error: "cut" });
  session.end();

  await begin(true);
  await tunnel();
  await heard();
  void session.files!.list("");
  await settle();
  expect(await heard()).toHaveLength(1);
});

it("a broken decoder asks for a whole picture on the tunnel", async () => {
  await begin();
  await tunnel();
  await show();
  await heard();
  FakeDecoder.last.fail();
  await settle();
  expect(await controls()).toEqual([{ t: "key", n: 1 }]);
});

it("does not say that it connects again when the tunnel closes because the session has ended", async () => {
  await begin();
  await tunnel();
  await show();
  states = [];
  (wire().close as (code: number) => void)(4002);
  await settle();
  signaling().hear("session.ended", { reason: "ended_by_host" });
  await settle();
  expect(states.map((s) => s.phase)).not.toContain("reconnecting");
  expect(state.reason).toBe("ended_by_host");
  expect(said("rtc.state")).toHaveLength(1);
});

it("ends both paths at once, with the reason the server gives", async () => {
  await begin();
  await tunnel();
  await webrtc();
  signaling().hear("session.revoked", { reason: "device_revoked" });
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "device_revoked", picture: "" });
  expect([wire().readyState, pc().connectionState]).toEqual([3, "closed"]);
  const sockets = FakeSocket.tunnels.length;
  await offer(2);
  await pass(35_000);
  expect(FakeSocket.tunnels).toHaveLength(sockets);
});

it.each([["is missing", undefined], ["is blocked", class { constructor() { throw new Error("NotAllowedError"); } }]])("goes through the server when WebRTC %s in this browser", async (_, peer) => {
  vi.stubGlobal("RTCPeerConnection", peer);
  await begin();
  expect(said("rtc.hello")).toMatchObject([{ tunnel: 1 }]);
  await tunnel();
  await rtcOffer();
  await show();
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "canvas" });
  session.end();

  // A computer without the tunnel, and a browser with neither: no connection, and no word about who it is.
  await begin();
  await rtcOffer();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_failed" });
  FakeDecoder.supported = false;
  await begin();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_failed" });
});

it.each(["remote", "answer"])("an error of WebRTC after the check is no word about the computer: %s", async (fails) => {
  FakePeer.fails = fails;
  await begin();
  await tunnel();
  await rtcOffer();
  await show();
  expect(state).toMatchObject({ phase: "connected", route: "server", picture: "canvas" });
  expect(pc().connectionState).toBe("closed");
  session.end();
  await begin();
  await rtcOffer();
  expect(state).toMatchObject({ phase: "ended", reason: "connection_failed" });
});

it("a wrong signature on the offer of WebRTC still ends it as not verified, also beside a tunnel", async () => {
  await begin();
  await tunnel();
  await rtcOffer((await newDeviceKey()).privateKey);
  expect(state).toMatchObject({ phase: "ended", reason: "peer_unverified" });
});

it("keeps the lease with a clock that goes on in the background", async () => {
  const worker = { asked: [] as { id: number; ms: number }[], onmessage: (_: { data: number }) => {}, onerror: () => {}, terminate() {},
    postMessage(m: { id: number; ms: number }) { if (m.id) this.asked.push(m); else this.onmessage({ data: 0 }); } };
  vi.stubGlobal("Worker", function () { return worker; });
  await begin();
  worker.onmessage({ data: 0 });
  await tunnel();
  // The page's own timers stand still from here on: only the worker's word counts.
  const renewed = said("lease.renew").length;
  worker.onmessage({ data: worker.asked.findLast((m) => m.ms === 10_000)!.id });
  expect(said("lease.renew")).toHaveLength(renewed + 1);
  vi.setSystemTime(Date.now() + 3_600_000);
  // After a sleep the renewal can be due before the watch looks. It asks for no more time.
  worker.onmessage({ data: worker.asked.findLast((m) => m.ms === 10_000)!.id });
  expect(said("lease.renew")).toHaveLength(renewed + 1);
  expect(state).toMatchObject({ phase: "ended", reason: "connection_lost" });
  worker.onerror();
});

const HELD = { t: "held" };
const press = (code: string, down: boolean) => session.input(JSON.stringify({ t: "key", code, down }));
it("says every second that something is held down, on the tunnel only and as long as it is", async () => {
  await begin();
  await tunnel();
  await heard();
  const helds = async (ms: number) => { await pass(ms); return (await controls()).filter((m) => m.t === "held"); };
  expect(await helds(3000)).toEqual([]);
  press("KeyA", true);
  session.input('{"t":"button","button":"left","down":true,"x":0,"y":0}');
  press("KeyA", false);
  expect(await helds(3000)).toEqual([HELD, HELD, HELD]);
  session.input('{"t":"button","button":"left","down":false,"x":0,"y":0}');
  expect(await helds(3000)).toEqual([]);
  press("KeyA", true);
  session.release();
  expect(await helds(3000)).toEqual([]);
  // After a move there is nothing to say on the tunnel.
  const { control } = await webrtc();
  await heard();
  press("KeyB", true);
  expect(await helds(3000)).toEqual([]);
  expect(control.sent.join()).not.toContain("held");
});

it("does not move to WebRTC in the middle of a drag, and waits half a minute at most", async () => {
  const button = (down: boolean) => session.input(JSON.stringify({ t: "button", button: "left", down, x: 0, y: 0 }));
  await begin();
  await tunnel();
  await show();
  button(true);
  await settle();
  await heard();
  await webrtc();
  // Pictures go on coming there.
  for (let i = 0; i < 8; i++) { pc().decoded++; await pass(250); }
  expect(state).toMatchObject({ route: "server", picture: "canvas" });
  expect((await controls()).filter((m) => m.t !== "held")).toEqual([]);
  button(false);
  await pass(500);
  // The way there may have been cut meanwhile: a picture from before does not count.
  expect(state.route).toBe("server");
  pc().decoded++;
  await pass(500);
  expect(state.route).toBe("direct");
  expect((await controls()).filter((m) => m.t !== "ack")).toEqual([{ t: "button", button: "left", down: false, x: 0, y: 0 }, { t: "release" }, { t: "path", to: "rtc", m: 2 }]);

  // One that is never let go of does not keep it there for ever.
  pc().now("disconnected");
  await pass(250);
  await show();
  button(true);
  pc().now("connected");
  for (let i = 0; i < 29; i++) { signaling().hear("lease.renewed", {}); pc().decoded++; await pass(1000); }
  expect(state.route).toBe("server");
  for (let i = 0; i < 4; i++) { pc().decoded++; await pass(500); }
  expect(state.route).toBe("direct");
  // The computer let go of it at the move.
  await heard();
  await pass(3000);
  expect(await controls()).toEqual([]);
});

it("forgets what was held when the tunnel is cut: the computer let go of it", async () => {
  await begin();
  await tunnel();
  press("KeyA", true);
  wire().close(4001);
  await tunnel(2);
  await heard();
  await pass(3000);
  expect((await controls()).filter((m) => m.t === "held")).toEqual([]);
});

it("takes the screens whenever the computer tells them", async () => {
  await begin(true);
  await tunnel();
  expect(state.displays).toEqual([]);
  await tell(1, '{"t":"displays","displays":[{"id":"1","name":"A"},{"id":"2","name":"B"}],"current":"2"}');
  expect([state.displays.length, state.currentDisplay]).toEqual([2, "2"]);
});

it("sends the mouse where it was before it shows another screen", async () => {
  await begin();
  await tunnel();
  await tell(1, '{"t":"displays","displays":[{"id":"1","name":"A"},{"id":"2","name":"B"}],"current":"1"}');
  await heard();
  session.input('{"t":"move","x":1}', true);
  // It is still in the socket, so the last one waits.
  wire().bufferedAmount = 1000;
  for (const x of [2, 3]) session.input(`{"t":"move","x":${x}}`, true);
  session.selectDisplay("2");
  await settle();
  expect(await controls()).toEqual([{ t: "move", x: 1 }, { t: "move", x: 3 }, { t: "display", id: "2" }]);
});

it("an error of this page is not told as a computer that could not be verified", async () => {
  await begin();
  vi.spyOn(session as unknown as { dialling(): unknown }, "dialling").mockImplementation(() => { throw new TypeError("a mistake"); });
  const paths = (session as unknown as { paths: { offered(): void } }).paths;
  vi.spyOn(paths, "offered").mockImplementation(() => { throw new TypeError("a mistake"); });
  await offer(1);
  expect(state).toMatchObject({ phase: "ended", reason: "page_error" });
});

it.each(["the key for the tunnel", "the signature"])("an error of this page with %s is no word about the computer", async (what) => {
  await begin();
  const fails = async () => { throw new DOMException("no", "OperationError"); };
  if (what === "the signature") saved.identity = Object.assign(saved.identity as object, { privateKey: {} });
  else vi.spyOn(TunnelKey, "generate").mockResolvedValueOnce(await TunnelKey.generate()).mockImplementationOnce(fails);
  await offer(1);
  vi.restoreAllMocks();
  expect(state).toMatchObject({ phase: "ended", reason: "page_error" });
  expect(said("tunnel.answer")).toEqual([]);
});

it.each([["no text", { nonce: 5 }], ["a short one", { nonce: "AAAA" }], ["not base64", { nonce: "%%%" }]])("a nonce that is %s ends it as not verified", async (_, hello) => {
  session = new Session("u", HOST, ALL, (s) => { state = s; }, () => {}, false, { always: false, canvas: () => null });
  void session.start();
  await settle();
  signaling().hear("session.authorized", host.authorized);
  signaling().hear("rtc.hello", hello);
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "peer_unverified" });
});

it("a grant that cannot be read ends it as not verified, and a browser that lost its store does not", async () => {
  session = new Session("u", HOST, ALL, (s) => { state = s; }, () => {}, false, { always: false, canvas: () => null });
  void session.start();
  await settle();
  signaling().hear("session.authorized", { ...host.authorized, authorization: undefined });
  await settle();
  expect(state).toMatchObject({ phase: "ended", reason: "peer_unverified" });
  const { store } = await import("./store");
  vi.spyOn(store, "pin").mockRejectedValueOnce(new Error("no database"));
  await begin();
  expect(state).toMatchObject({ phase: "ended", reason: "page_error" });
});

/** A session that asked for the sound and may hear it. */
async function beginWithSound(always = false) {
  const { grant } = host;
  host.grant = { ...grant, capabilities: ["view", "audio"] };
  const server = await crypto.subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"]) as CryptoKeyPair;
  const signature = toBase64Url(new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, server.privateKey, await grantMessage(host.grant))));
  const before = fetch;
  const signing_key = toBase64Url(new Uint8Array(await crypto.subtle.exportKey("raw", server.publicKey)));
  vi.stubGlobal("fetch", async (address: string) => (address.endsWith("/server/info") ? new Response(JSON.stringify({ signing_key })) : before(address)));
  const old = host.authorized as { authorization: object };
  host.authorized = { ...old, authorization: { ...old.authorization, capabilities: ["view", "audio"], signature } };
  await begin(always, ["view", "audio"]);
}
const sound = () => sounds.made.at(-1)!;
const words = async () => (await controls()).map((m) => m.t).filter((t) => ["path", "sound", "soundless", "nosound"].includes(t));

it("asks for the sound on each tunnel once it can play it, after the path", async () => {
  await beginWithSound();
  await tunnel();
  expect(await words()).toEqual(["path"]);
  expect(state).toMatchObject({ sound: true, soundless: false });
  sound().can();
  await settle();
  expect(await words()).toEqual(["sound"]);
  await tell(6, new Uint8Array([0, 0, 0, 1, 9]));
  expect(sound().packets).toBe(1);
  sound().on.hushed(true);
  expect(state.hushed).toBe(true);
  wire().close(4001);
  await settle();
  // Numbers begin again on the next one, and nothing of the old one is heard.
  expect([sound().closed, state.hushed]).toEqual([true, false]);
  await tunnel(2);
  expect(sounds.made).toHaveLength(2);
  // This time it was ready before the connection was.
  sound().can();
  await settle();
  expect(await words()).toEqual(["path", "sound"]);
});

it("plays what comes on the tunnel only while that is the path", async () => {
  await beginWithSound();
  await tunnel();
  sound().can();
  const { control } = await webrtc();
  expect(state.route).toBe("direct");
  expect(sound().closed).toBe(true);
  // WebRTC has no sound of its own yet.
  expect(state.sound).toBe(false);
  pc().ontrack?.({ track: { kind: "audio" }, streams: [stream] });
  expect(state.sound).toBe(true);
  await tell(6, new Uint8Array([0, 0, 0, 1, 9]));
  expect(sounds.made.map((s) => s.packets)).toEqual([0]);
  await heard();
  pc().now("disconnected");
  await pass(250);
  expect(sounds.made).toHaveLength(2);
  sound().can();
  await settle();
  expect(await words()).toEqual(["path", "sound"]);
  expect(control.sent.join()).not.toContain('"sound"');
});

it("WebRTC's sound is silent while the session goes through the server, and there again at once after a move", async () => {
  await beginWithSound();
  // It comes on beside the tunnel. The one of the tunnel is heard, and not both.
  const track = { kind: "audio", enabled: true };
  pc().ontrack?.({ track, streams: [stream] });
  await tunnel();
  sound().can();
  await tell(6, new Uint8Array([0, 0, 0, 1, 9]));
  expect([track.enabled, sound().packets, state.sound]).toEqual([false, 1, true]);
  await webrtc();
  expect([track.enabled, sound().closed, state.route]).toEqual([true, true, "direct"]);
  // Silent from the move on, and not only from the tunnel's first picture on.
  pc().now("disconnected");
  await pass(250);
  expect([track.enabled, state.picture]).toEqual([false, "stream"]);
  sound().can();
  await tell(6, new Uint8Array([0, 0, 0, 1, 9]));
  expect([track.enabled, sound().packets, state.route]).toEqual([false, 1, "server"]);
  pc().now("connected");
  await pass(500);
  pc().decoded += 3;
  await pass(500);
  expect([track.enabled, state.route]).toEqual([true, "direct"]);
});

it("leaves WebRTC's sound alone where there is no tunnel", async () => {
  await beginWithSound();
  const track = { kind: "audio", enabled: true };
  pc().ontrack?.({ track, streams: [stream] });
  pc().ontrack?.({ track: { kind: "video" }, streams: [stream] });
  expect([track.enabled, state.sound, state.picture]).toEqual([true, true, "stream"]);
});

it("the sound that was turned off stays off, on every path and every tunnel", async () => {
  await beginWithSound();
  await tunnel();
  sound().can();
  await settle();
  await heard();
  session.noSound();
  await settle();
  expect(await words()).toEqual(["nosound"]);
  expect([sound().closed, state.sound]).toEqual([true, false]);
  wire().close(4001);
  await settle();
  await tunnel(2);
  // The computer may not have heard it before the cut.
  expect(await words()).toEqual(["path", "nosound"]);
  const { control } = await webrtc();
  pc().ontrack?.({ track: { kind: "audio" }, streams: [stream] });
  expect(control.sent.slice(0, 2)).toEqual(['{"t":"path","to":"rtc","m":2}', '{"t":"nosound"}']);
  expect([state.sound, sounds.made.length]).toEqual([false, 1]);
});

it("a browser that cannot play it asks for nothing and says so, but not on WebRTC", async () => {
  sounds.plays = false;
  await beginWithSound();
  await tunnel();
  expect(await words()).toEqual(["path"]);
  expect([state.sound, state.soundless, sounds.made.length]).toEqual([false, true, 0]);
  await webrtc();
  pc().ontrack?.({ track: { kind: "audio" }, streams: [stream] });
  expect([state.sound, state.soundless]).toEqual([true, false]);
  pc().now("failed");
  await settle();
  expect([state.sound, state.soundless]).toEqual([false, true]);
});

it("says so too when it finds out later, and always through the server has sound", async () => {
  await beginWithSound(true);
  await tunnel();
  expect(state).toMatchObject({ sound: true, soundless: false, route: "server" });
  sound().can();
  await settle();
  expect(await words()).toEqual(["path", "sound"]);
  sound().on.broken();
  await settle();
  expect(state).toMatchObject({ sound: false, soundless: true });
  expect(sound().closed).toBe(true);
  // The computer must not go on recording for nobody.
  expect(await words()).toEqual(["soundless"]);
  wire().close(4001);
  await settle();
  await tunnel(2);
  expect(sounds.made).toHaveLength(1);
});

it("says nothing about a sound that it never asked for", async () => {
  await beginWithSound();
  await tunnel();
  sound().on.broken();
  await settle();
  expect([await words(), state.soundless]).toEqual([["path"], true]);
});

it("without the grant nothing about sound is asked, played or said", async () => {
  await begin();
  await tunnel();
  await tell(6, new Uint8Array([0, 0, 0, 1, 9]));
  expect([state.sound, state.soundless, sounds.made.length, state.phase]).toEqual([false, false, 0, "connected"]);
  expect(await words()).toEqual(["path"]);
});

it("a packet that no honest computer sends ends the tunnel, and the end of the session ends the sound", async () => {
  await beginWithSound();
  await tunnel();
  (sound() as unknown as { packet(): void }).packet = () => { throw new Error("not the next packet"); };
  await tell(6, new Uint8Array(2000));
  expect(state.phase).toBe("reconnecting");
  await tunnel(2);
  session.end();
  expect(sound().closed).toBe(true);
});
