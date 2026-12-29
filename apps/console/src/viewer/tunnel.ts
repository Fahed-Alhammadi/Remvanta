// A session's path through the server: a second WebSocket, on which the server passes sealed
// frames between this page and the computer. It cannot read them. See "The tunnel" in
// docs/security/peer-binding.md for the keys and contracts/control.md for what the frames carry.

import { after } from "./clock";
import { fromBase64Url, sign, toBase64Url } from "./protocol";
import type { Bytes } from "./protocol";
import { maxContent, tunnelBindingMessage } from "./tunnel-crypto";
import type { TunnelCheck, TunnelDescription, TunnelKey, TunnelKeys } from "./tunnel-crypto";
import { FilesWindow } from "./window";

export const Kind = { control: 1, clipboard: 2, fileText: 3, fileBytes: 4, picture: 5, sound: 6 } as const;

/** The kinds whose messages are cut into pieces, and the most bytes one message may have. */
const inPieces = new Map<number, number>([[Kind.clipboard, 200_000], [Kind.fileText, 1 << 20], [Kind.fileBytes, 40_000]]);
/** The shortest piece that is not the last of its message. */
const LEAST_PIECE = 1024;
/** What a frame has beside its content: kind, counter and seal. */
const AROUND = 25;

/** The most of a file's message in one frame, with the byte in front. A longer one would hold up the mouse on a slow line. */
const FILE_PIECE = 8 * 1024;
/** The computer is told how much of its files was read after so many bytes, or after this time. */
const TOLD_AFTER = 8 * 1024;
const TOLD_WITHIN = 100;

/** The code with which the server closes the tunnel of a session that has ended. After every other one a new tunnel may come. */
const SESSION_ENDED = 4002;

const text = new TextEncoder();

/** Signs the answer to the computer's offer of a tunnel. Only for an offer that `tunnelKeys` has checked with this same key. */
export async function signAnswer(check: TunnelCheck, offer: TunnelDescription, own: TunnelKey, deviceKey: CryptoKey): Promise<TunnelDescription> {
  const signature = await sign(deviceKey, await tunnelBindingMessage({
    role: "answer", grant: check.grant, signerDeviceId: check.ownDeviceId, peerDeviceId: check.peerDeviceId, n: offer.n,
    signerKey: own.publicKey, peerKey: fromBase64Url(offer.key), signerNonce: check.ownNonce, peerNonce: check.peerNonce,
  }));
  const binding = { v: 1, device_id: check.ownDeviceId, nonce: toBase64Url(check.ownNonce), signature };
  return { n: offer.n, key: toBase64Url(own.publicKey), binding };
}

/** Which of these are on at the computer: what it would open a channel for without a tunnel. */
export interface Can { clipboard: boolean; files: boolean }

/** Reads the computer's first word on a tunnel. Null for every other message. */
export function parseCan(message: string): Can | null {
  if (message.length > 512) return null;
  try {
    const m = JSON.parse(message) as Record<string, unknown> | null;
    if (m?.t !== "can" || typeof m.clipboard !== "boolean" || typeof m.files !== "boolean") return null;
    return { clipboard: m.clipboard, files: m.files };
  } catch {
    return null;
  }
}

/** The computer's word how many bytes of files it has read, and when. Null for every other message. */
function parseRead(message: Bytes): { bytes: number; at: number } | null {
  if (message.length > 512) return null;
  try {
    const m = JSON.parse(new TextDecoder().decode(message)) as Record<string, unknown> | null;
    return m?.t === "read" ? { bytes: m.bytes as number, at: m.at as number } : null;
  } catch {
    return null;
  }
}

export interface TunnelEvents {
  /** The server took this end. The computer may not be there yet. */
  open(): void;
  /** One whole message, or for pictures and sound the content of one frame. What this throws ends the tunnel. */
  message(kind: number, data: Bytes): void;
  /** It is over, and only the computer can offer a new one. `ended`: the session is over too. Not said after `close`. */
  closed(ended: boolean): void;
}

/** One connection with keys of its own. It is never dialled again. */
export class Tunnel {
  private readonly ws: WebSocket;
  private over = false;
  /** Bytes that are being sealed, and all that ever went in. */
  private sealing = 0;
  private total = 0;
  /** Where the last message of `sendLatest` ends, counted as `total` is, and the newest one that was left out since. */
  private latest = 0;
  private left?: [kind: number, message: string];
  private looking?: ReturnType<typeof setInterval>;
  /** Pieces of files that wait until the computer has read enough of those before them. */
  private readonly window = new FilesWindow();
  private files: [kind: number, content: Bytes][] = [];
  private filesBytes = 0;
  private freed: (() => void)[] = [];
  /** The bytes of the computer's files that were read, when the newest were, and how many of them it was told. */
  private read = 0;
  private readAt = 0;
  private told = 0;
  private telling?: () => void;
  private readonly parts = new Map<number, { pieces: Bytes[]; size: number }>();

  constructor(address: string, token: string, private readonly keys: TunnelKeys, private readonly on: TunnelEvents) {
    // A page cannot set a header on a WebSocket, so the token goes as a subprotocol.
    const ws = new WebSocket(address, ["remvanta.tunnel.v1", `bearer.${token}`]);
    this.ws = ws;
    ws.binaryType = "arraybuffer";
    ws.onopen = () => { if (!this.over) on.open(); };
    ws.onmessage = (event: MessageEvent) => {
      if (this.over) return;
      if (!(event.data instanceof ArrayBuffer)) return this.lost();
      // They come out in the order they came in. The first that is refused ends it.
      keys.receive.open(new Uint8Array(event.data)).then(({ kind, data }) => { if (!this.over) this.take(kind, data); }).catch(() => this.lost());
    };
    ws.onclose = (event: CloseEvent) => this.lost(event.code === SESSION_ENDED);
  }

  /** Sends one message. Nothing waits here for a tunnel that is not open: a new one starts with what is true then. */
  send(kind: number, message: string | Bytes) {
    if (this.over || this.ws.readyState !== WebSocket.OPEN) return;
    const data = typeof message === "string" ? text.encode(message) : message;
    if (!inPieces.has(kind)) return this.seal(kind, data);
    const most = (kind === Kind.clipboard ? maxContent : FILE_PIECE) - 1;
    for (let at = 0; ; at += most) {
      const piece = data.subarray(at, at + most);
      const last = at + piece.length >= data.length;
      const content = new Uint8Array(1 + piece.length);
      content[0] = last ? 1 : 0;
      content.set(piece, 1);
      if (kind === Kind.clipboard) this.seal(kind, content);
      else { this.files.push([kind, content]); this.filesBytes += content.length; }
      if (last) return this.pump();
    }
  }

  /** Sends the pieces of files that may go now. */
  private pump() {
    while (this.files.length && this.window.room(this.files[0]![1].length)) {
      const [kind, content] = this.files.shift()!;
      this.filesBytes -= content.length;
      this.window.sent(content.length, performance.now());
      this.seal(kind, content);
    }
    if (!this.files.length) for (const then of this.freed.splice(0)) then();
  }

  /** How many bytes of files wait here. */
  get filesWaiting(): number { return this.filesBytes; }

  /** Calls once, when no file waits any more. */
  whenFilesLeft(then: () => void) { this.freed.push(then); }

  /** Counts what came of the computer's files, and tells it in time. */
  private count(bytes: number) {
    this.read += bytes;
    this.readAt = performance.now();
    if (this.read - this.told >= TOLD_AFTER) this.tell();
    else this.telling ??= after(TOLD_WITHIN, () => this.tell());
  }

  private tell() {
    this.telling?.();
    this.telling = undefined;
    this.told = this.read;
    this.send(Kind.control, JSON.stringify({ t: "read", bytes: this.read, at: Math.floor(this.readAt) }));
  }

  /** Sends it when the one before has left this computer, or never when a newer one came by then. */
  sendLatest(kind: number, message: string) {
    this.left = [kind, message];
    if (this.total - this.buffered >= this.latest) return this.sendLeft();
    // A socket does not say when it has drained.
    this.looking ??= setInterval(() => { if (this.over || this.total - this.buffered >= this.latest) this.sendLeft(); }, 10);
  }

  /** Sends what must not come before the newest message of `sendLatest`, such as a click after a move. */
  sendAfter(kind: number, message: string) {
    this.sendLeft();
    this.send(kind, message);
  }

  private sendLeft() {
    clearInterval(this.looking);
    this.looking = undefined;
    const left = this.left;
    this.left = undefined;
    if (!left) return;
    this.send(...left);
    this.latest = this.total;
  }

  /** How many bytes wait to leave this computer. */
  get buffered(): number { return this.sealing + this.ws.bufferedAmount; }

  close() {
    this.over = true;
    clearInterval(this.looking);
    this.telling?.();
    this.files = [];
    this.filesBytes = 0;
    this.ws.close();
  }

  private seal(kind: number, content: Bytes) {
    const size = content.length + AROUND;
    this.sealing += size;
    this.total += size;
    this.keys.send.seal(kind, content).then((frame) => {
      this.sealing -= size;
      if (!this.over) this.ws.send(frame);
    }).catch(() => this.lost());
  }

  private take(kind: number, data: Bytes) {
    if (kind === Kind.fileText || kind === Kind.fileBytes) this.count(data.length);
    const read = kind === Kind.control ? parseRead(data) : null;
    if (read !== null) {
      this.window.read(read.bytes, read.at, performance.now());
      return this.pump();
    }
    const most = inPieces.get(kind);
    if (most === undefined) return this.on.message(kind, data);
    const part = this.parts.get(kind) ?? { pieces: [], size: 0 };
    this.parts.set(kind, part);
    part.pieces.push(data.subarray(1));
    part.size += data.length - 1;
    // Tiny pieces would make a message of thousands of them. No honest computer sends one before the last.
    if (!data.length || part.size > most || (data.length < LEAST_PIECE && data[0] !== 1)) throw new Error("a message without an end");
    if (data[0] !== 1) return;
    this.parts.delete(kind);
    const whole = new Uint8Array(part.size);
    let at = 0;
    for (const piece of part.pieces) { whole.set(piece, at); at += piece.length; }
    this.on.message(kind, whole);
  }

  private lost(ended = false) {
    if (this.over) return;
    this.close();
    this.on.closed(ended);
  }
}

const place = (computer: string) => `remvanta.always-server.${computer}`;

/** "Always through the server", kept in this browser for each computer. */
export const always = {
  get: (computer: string) => localStorage.getItem(place(computer)) === "on",
  set: (computer: string, on: boolean) => { if (on) localStorage.setItem(place(computer), "on"); else localStorage.removeItem(place(computer)); },
};
