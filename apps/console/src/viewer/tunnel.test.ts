import { beforeEach, expect, it, vi } from "vitest";
import { newDeviceKey, publicKeyBytes, randomBytes, sign, toBase64Url } from "./protocol";
import type { Bytes, Grant } from "./protocol";
import { Kind, Tunnel, always, signAnswer } from "./tunnel";
import { TunnelKey, tunnelBindingMessage, tunnelKeys } from "./tunnel-crypto";
import type { TunnelCheck, TunnelKeys } from "./tunnel-crypto";

const HOST = "00000000-0000-4000-8000-000000000001";
const ME = "00000000-0000-4000-8000-000000000002";
const ID = "00000000-0000-4000-8000-000000000003";
const grant: Grant = { sessionId: ID, hostDeviceId: HOST, controllerDeviceId: ME, capabilities: ["view"], policyRevision: 1, grantExpiry: 2_000_000_000 };

class FakeSocket {
  static OPEN = 1;
  static last: FakeSocket;
  readyState = 0;
  bufferedAmount = 0;
  binaryType = "";
  sent: Bytes[] = [];
  onopen?: () => void;
  onmessage?: (e: { data: unknown }) => void;
  onclose?: (e: { code: number }) => void;
  constructor(readonly url: string, readonly protocols: string[]) { FakeSocket.last = this; }
  send(data: Bytes) { this.sent.push(data); this.bufferedAmount += data.length; }
  close() { if (this.readyState !== 3) { this.readyState = 3; this.onclose?.({ code: 1005 }); } }
  up() { this.readyState = 1; this.onopen?.(); }
}
const ws = () => FakeSocket.last;
let host: TunnelKeys;
let tunnel: Tunnel;
let got: [number, string | number][];
let gone: number;
/** Until everything that is sealed or opened is through: that is real work, and takes its time. */
const settle = async () => { do await new Promise((r) => setTimeout(r, 15)); while (tunnel.buffered > ws().bufferedAmount); };
const text = (s: string) => new TextEncoder().encode(s) as Bytes;
const hear = async (kind: number, data: Bytes) => { const f = await host.send.seal(kind, data); ws().onmessage?.({ data: f.buffer }); await settle(); };
const opened = async () => { const all = []; for (const f of ws().sent.splice(0)) all.push(await host.receive.open(f)); return all; };

/** Both ends' keys, made as a session makes them. */
async function pairOfKeys(): Promise<{ mine: TunnelKeys; theirs: TunnelKeys }> {
  const [pc, browser, own] = [await newDeviceKey(), await newDeviceKey(), await TunnelKey.generate()];
  const [pcKey, browserKey] = [await publicKeyBytes(pc.publicKey), await publicKeyBytes(browser.publicKey)];
  const [pcNonce, myNonce] = [randomBytes(32), randomBytes(32)];
  const signature = await sign(pc.privateKey, await tunnelBindingMessage({
    role: "offer", grant, signerDeviceId: HOST, peerDeviceId: ME, n: 1, signerKey: own.publicKey, peerKey: new Uint8Array(0), signerNonce: pcNonce, peerNonce: myNonce,
  }));
  const offer = { n: 1, key: toBase64Url(own.publicKey), binding: { v: 1, device_id: HOST, nonce: toBase64Url(pcNonce), signature } };
  const page = await TunnelKey.generate();
  const check: TunnelCheck = { grant, role: "offer", ownDeviceId: ME, peerDeviceId: HOST, peerPublicKey: pcKey, ownNonce: myNonce, peerNonce: pcNonce, now: 1, lastN: 0 };
  const keys = await tunnelKeys(check, offer, page);
  const answer = await signAnswer(check, offer, page, browser.privateKey);
  const theirs = await tunnelKeys({ grant, role: "answer", ownDeviceId: HOST, peerDeviceId: ME, peerPublicKey: browserKey, ownNonce: pcNonce, peerNonce: myNonce, now: 1, lastN: 0 }, answer, own);
  return { mine: keys, theirs };
}

beforeEach(async () => {
  got = []; gone = 0;
  vi.stubGlobal("WebSocket", FakeSocket);
  const { mine, theirs } = await pairOfKeys();
  host = theirs;
  tunnel = new Tunnel("wss://remote.example.com/ws/v1/tunnel?session=s&n=1", "token", mine, {
    open: () => tunnel.send(Kind.control, "first"),
    message: (kind, data) => { if (data.length === 3 && data[0] === 0xff) throw new Error("bad"); got.push([kind, data.length > 100 ? data.length : new TextDecoder().decode(data)]); },
    closed: () => { gone++; },
  });
});

it("signs in as a browser must, and seals what it sends in order", async () => {
  expect(ws().protocols).toEqual(["remvanta.tunnel.v1", "bearer.token"]);
  expect(ws().binaryType).toBe("arraybuffer");
  tunnel.send(Kind.control, "too early");
  ws().up();
  tunnel.send(Kind.control, "second");
  expect(tunnel.buffered).toBeGreaterThan(0);
  await settle();
  expect((await opened()).map((f) => [f.kind, new TextDecoder().decode(f.data)])).toEqual([[1, "first"], [1, "second"]]);
});

it("cuts clipboard and files into pieces and puts them together again", async () => {
  ws().up();
  await settle();
  await opened();
  tunnel.send(Kind.clipboard, "x".repeat(40_000));
  tunnel.send(Kind.fileBytes, new Uint8Array(32_776));
  await settle();
  const frames = await opened();
  expect(frames.map((f) => [f.kind, f.data[0], f.data.length])).toEqual([[2, 0, 32_768], [2, 1, 7234], ...Array(4).fill([4, 0, 8192]), [4, 1, 13]]);

  await hear(Kind.clipboard, new Uint8Array([0, ...text("ab".repeat(600))]));
  await hear(Kind.fileText, new Uint8Array([1, ...text("{}")]));
  expect(got).toEqual([[3, "{}"]]);
  await hear(Kind.clipboard, new Uint8Array([1, ...text("cd")]));
  expect(got.at(-1)).toEqual([2, 1202]);
});

it("ends with the first frame that is not the next one", async () => {
  ws().up();
  const first = await host.send.seal(1, text("one"));
  const second = await host.send.seal(1, text("two"));
  ws().onmessage?.({ data: second.buffer });
  ws().onmessage?.({ data: first.buffer });
  await settle();
  expect([got.length, gone, ws().readyState]).toEqual([0, 1, 3]);
  tunnel.send(Kind.control, "x");
  await settle();
  expect(gone).toBe(1);
});

it("ends when a message is text", async () => {
  ws().up();
  ws().onmessage?.({ data: "hello" });
  expect(gone).toBe(1);
});
it("ends when a clipboard message has no end", async () => {
  ws().up();
  for (let i = 0; i < 8; i++) await hear(Kind.clipboard, new Uint8Array(32_768));
  expect(gone).toBe(1);
});
it.each([0, 1, 1022])("ends when a piece with %i bytes is not the last", async (bytes) => {
  ws().up();
  await hear(Kind.clipboard, new Uint8Array(1 + bytes));
  expect(gone).toBe(1);
});
it("takes an empty last piece", async () => {
  ws().up();
  await hear(Kind.clipboard, new Uint8Array([0, ...text("a".repeat(1023))]));
  await hear(Kind.clipboard, new Uint8Array([1]));
  expect([gone, got]).toEqual([0, [[2, 1023]]]);
});
it("ends when what is in a frame is refused", async () => {
  ws().up();
  await hear(Kind.picture, new Uint8Array([0xff, 1, 1]));
  expect(gone).toBe(1);
});

it("says nothing more once this side closed it", async () => {
  ws().up();
  const frame = await host.send.seal(1, text("late"));
  tunnel.close();
  ws().onmessage?.({ data: frame.buffer });
  await settle();
  expect([got.length, gone, ws().readyState]).toEqual([0, 0, 3]);
});

it("holds files back until the computer has read them, and nothing else", async () => {
  const sizes = async () => (await opened()).map((f) => [f.kind, f.data.length]);
  ws().up();
  await settle();
  await opened();
  const freed = vi.fn();
  // Two messages of a file: each four full pieces and a small one.
  for (let i = 0; i < 2; i++) tunnel.send(Kind.fileBytes, new Uint8Array(32_776));
  await settle();
  const piece = [4, 8192];
  expect(await sizes()).toEqual([piece, piece, piece, piece, [4, 13], piece, piece, piece]);
  expect(tunnel.filesWaiting).toBe(8192 + 13);
  tunnel.whenFilesLeft(freed);
  tunnel.send(Kind.control, "key");
  tunnel.send(Kind.clipboard, "text");
  await settle();
  expect(await sizes()).toEqual([[1, 3], [2, 5]]);
  expect(freed).not.toHaveBeenCalled();
  await hear(Kind.control, text('{"t":"read","bytes":8192,"at":12345}'));
  await settle();
  expect(await sizes()).toEqual([piece, [4, 13]]);
  expect([freed.mock.calls.length, tunnel.filesWaiting]).toEqual([1, 0]);
  expect(got).toEqual([]); // that word is for the tunnel alone
  // Nonsense changes nothing.
  for (const word of ['{"t":"read","bytes":-1,"at":1}', '{"t":"read","bytes":"9","at":[]}', '{"t":"read"}', '{"t":"read","bytes":1e300,"at":1e300}']) await hear(Kind.control, text(word));
  expect(gone).toBe(0);
});

it("tells the computer how much of its files was read, and when", async () => {
  const words = async () => (await opened()).map((f) => JSON.parse(new TextDecoder().decode(f.data)) as { t: string; bytes: number; at: number });
  ws().up();
  await settle();
  await opened();
  await hear(Kind.fileBytes, new Uint8Array(8192));
  const [first] = await words();
  expect(first).toMatchObject({ t: "read", bytes: 8192 });
  expect(Number.isSafeInteger(first!.at)).toBe(true);
  await new Promise((r) => setTimeout(r, 200));
  await hear(Kind.fileText, new Uint8Array([1, ...text("{}")]));
  await hear(Kind.clipboard, new Uint8Array([1, ...text("x")]));
  expect(ws().sent).toHaveLength(0);
  await new Promise((r) => setTimeout(r, 120));
  await settle();
  const [last] = await words();
  expect(last).toMatchObject({ t: "read", bytes: 8195 });
  // The time is that of the reading, not that of the word, which waited for more.
  expect(last!.at - first!.at).toBeGreaterThanOrEqual(199);
  expect(last!.at - first!.at).toBeLessThan(290);
  await new Promise((r) => setTimeout(r, 250));
  expect(ws().sent).toHaveLength(0);
});

it("sends a move only when the one before has left, also behind a file", async () => {
  ws().up();
  await settle();
  await opened();
  ws().bufferedAmount = 0;
  tunnel.send(Kind.fileBytes, new Uint8Array(30_000));
  tunnel.sendLatest(Kind.control, "a");
  tunnel.sendLatest(Kind.control, "b");
  await settle();
  expect(ws().sent).toHaveLength(5);
  // The file has left, and the move with it. The newest of those that were left out follows by itself.
  tunnel.sendLatest(Kind.control, "c");
  ws().bufferedAmount = 0;
  await new Promise((r) => setTimeout(r, 50));
  await settle();
  expect((await opened()).slice(4).map((f) => new TextDecoder().decode(f.data))).toEqual(["a", "c"]);
  ws().bufferedAmount = 0;
  await new Promise((r) => setTimeout(r, 50));
  expect(ws().sent).toHaveLength(0);
});

it("sends a move that was left out before what must come after it, and never again", async () => {
  ws().up();
  await settle();
  await opened();
  for (const move of ["a", "b", "c"]) tunnel.sendLatest(Kind.control, move);
  tunnel.sendAfter(Kind.control, "click");
  tunnel.sendAfter(Kind.control, "key");
  await settle();
  ws().bufferedAmount = 0;
  await new Promise((r) => setTimeout(r, 50));
  await settle();
  expect((await opened()).map((f) => new TextDecoder().decode(f.data))).toEqual(["a", "c", "click", "key"]);
});

it("remembers for each computer whether to go through the server", () => {
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v), removeItem: (k: string) => kept.delete(k) });
  always.set("a", true);
  expect([always.get("a"), always.get("b")]).toEqual([true, false]);
  always.set("a", false);
  expect([always.get("a"), kept.size]).toEqual([false, 0]);
});
