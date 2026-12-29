// Using a computer from the browser. The page is a controller like a Remvanta app: it
// registers this browser, proves its key, asks for a session, and then goes through the
// same signed exchange with the computer. Nothing is shown and nothing is sent until the
// computer's offer passed every check. See docs/adr/0012-browser-control.md.
//
// The other way between the two, through the server, is in paths.ts.

import { ApiError, api, request } from "../api";
import { finalReason } from "../endtext";
import { every, wait } from "./clock";
import { GET_CLIPBOARD, clipboardAnswer, setClipboard } from "./clipboard";
import type { ClipboardAnswer } from "./clipboard";
import { ASK_DISPLAYS, chooseDisplay, parseDisplays } from "./displays";
import type { RemoteDisplay } from "./displays";
import type { Way } from "./fileline";
import type { Files, Transfer } from "./files";
import { RELEASE } from "./input";
import { Paths, rtcNow } from "./paths";
import { canDecode } from "./picture";
import {
  bindingMessage, deviceAuthMessage, fromBase64Url, grantMessage, newDeviceKey, publicKeyBytes, randomBytes, sameBytes, sdpFingerprint, sign,
  toBase64Url, verificationCode, verifyDevice, verifyServer,
} from "./protocol";
import type { Bytes, Grant } from "./protocol";
import { LEASE, SILENCE, backWait, inTime, serverAway } from "./reconnect";
import { canPlaySound } from "./sound";
import { store } from "./store";
import type { Identity } from "./store";
import { signAnswer } from "./tunnel";
import { TunnelKey, tunnelKeys } from "./tunnel-crypto";
import type { TunnelCheck, TunnelDescription } from "./tunnel-crypto";

export type Phase = "preparing" | "waiting" | "connecting" | "connected" | "reconnecting" | "ended";

export interface SessionState {
  /** The session's id on the server. Empty until there is one. */
  id: string;
  phase: Phase;
  /** `away`: the connection to the server is gone, and the page tries to get it back. The picture may go on. */
  server: "" | "away";
  /** An earlier session broke off, and this one takes its place (see connection.ts). */
  again: boolean;
  peerName: string;
  /** Empty until the host's identity was checked. */
  trust: "" | "verified" | "unverified";
  code: string;
  keyProtection: string;
  /** `server`: through the tunnel. */
  route: "" | "direct" | "relay" | "server";
  /** Where the picture of now is: in `stream`, on the page's canvas, or nowhere yet. */
  picture: "" | "stream" | "canvas";
  /** The person wants it always through the server, and it is not: the computer or this browser cannot do that. */
  noTunnel: "" | "computer" | "browser";
  /** Why it ended, as a code: `ended`, `declined`, `peer_unverified`, … */
  reason: string;
  /** A message for the person when it ended with an error from the server. */
  message: string;
  /** The server's error code when it refused the request: `MFA_REQUIRED`, `OFFLINE`, … */
  refusal: string;
  stream?: MediaStream;
  /** The device's screens, in its own order. Empty when it offers no choice. */
  displays: RemoteDisplay[];
  /** The id of the screen that is shown. */
  currentDisplay: string;
  /** True when nobody at the computer is asked: the server said so when the session was made. */
  unattended: boolean;
  /** What this session may do, from the server's signed grant. Empty until it arrived. */
  control: boolean;
  /** True once the computer opened the clipboard channel, which it does only when that was granted. */
  clipboard: boolean;
  /** The computer opened the files channel. `browse`: its disk may be looked at too. */
  files: boolean;
  browse: boolean;
  transfers: Transfer[];
  /** The computer sends its sound along on the path in use, and this browser can play it. */
  sound: boolean;
  /** It would, but this browser cannot play what comes through the server. */
  soundless: boolean;
  /** The browser holds the sound that comes through the server back until somebody clicks on the page. */
  hushed: boolean;
}

/** What the page starts from, and what a new try goes back to. */
export const idle: SessionState = {
  id: "", phase: "preparing", server: "", again: false, peerName: "", trust: "", code: "", keyProtection: "", route: "", picture: "", noTunnel: "", reason: "", message: "", refusal: "", displays: [], currentDisplay: "",
  unattended: false, control: false, clipboard: false, files: false, browse: false, transfers: [], sound: false, soundless: false, hushed: false,
};

/** How this page takes the picture that comes through the server. */
export interface Through {
  /** "Always through the server": WebRTC is not used when there is a tunnel. */
  always: boolean;
  /** Where that picture is drawn. */
  canvas: () => HTMLCanvasElement | null;
}

/** Files wait when so much is on its way out on WebRTC. */
const MOST_RTC = 1 << 20;

interface Envelope { v: number; type: string; session_id?: string; payload?: Record<string, unknown> }
interface SignalBinding { v: number; device_id: string; nonce: string; signature: string }
interface Authorized {
  role: string;
  authorization: {
    v: number; session_id: string; host_device_id: string; controller_device_id: string; capabilities: string[];
    policy_revision: number; grant_expires_at: string; signature: string;
  };
  peer: { device_id: string; name: string; public_key: string; key_protection: string };
  lease_renew_seconds: number;
  ice_servers: { urls: string[]; username?: string; credential?: string }[];
}

/** A short name for this browser, shown to the person at the host and in the console. */
export function browserName(agent = navigator.userAgent): string {
  const browser = /Edg\//.test(agent) ? "Edge" : /Firefox\//.test(agent) ? "Firefox" : /Chrome\//.test(agent) ? "Chrome" : /Safari\//.test(agent) ? "Safari" : "Browser";
  const system = /Windows/.test(agent) ? "Windows" : /Mac OS X|Macintosh/.test(agent) ? "macOS" : /Android/.test(agent) ? "Android"
    : /iPhone|iPad/.test(agent) ? "iOS" : /Linux/.test(agent) ? "Linux" : "";
  return system ? `${browser} on ${system}` : browser;
}

const socketBase = () => `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws/v1`;

class Refused extends Error {
  constructor(readonly reason: string) { super(reason); }
}

/** A check of who the computer is. What it cannot read or refuses ends the session as not verified. */
async function checked<T>(check: () => T | Promise<T>): Promise<T> {
  try {
    return await check();
  } catch {
    throw new Refused("peer_unverified");
  }
}

export class Session {
  private state: SessionState = idle;
  private ws?: WebSocket;
  private control?: RTCDataChannel;
  private pointer?: RTCDataChannel;
  private clipboard?: RTCDataChannel;
  /** The files of this session, once there is a way for them. */
  get files(): Files | undefined { return this.paths.files; }
  /** The one clipboard request that waits for its answer. */
  private asked?: { kind: "set" | "get"; done: (answer: ClipboardAnswer | null) => void; timer: ReturnType<typeof setTimeout> };
  private pc?: RTCPeerConnection;
  private identity?: Identity;
  private signingKey = "";
  private sessionId = "";
  private grant?: Grant;
  private peerKey?: Bytes;
  private ownNonce = randomBytes(32);
  private peerNonce?: Bytes;
  private verified = false;
  private earlyIce: RTCIceCandidateInit[] = [];
  private renew?: () => void;
  /** When the server last said that this session may go on, by both of the browser's clocks. */
  private word?: { wall: number; steady: number };
  private watch?: () => void;
  /** The page is trying to get back to the server. */
  private returning = false;
  /** When it last did. A new connection gets its own time to prove itself. */
  private back = -Infinity;
  /** The server's answer that ended it before it began. */
  failure?: ApiError;
  private over = false;
  private queue: Promise<void> = Promise.resolve();
  private early: Envelope[] = [];
  private token?: { value: string; at: number };

  /** This browser can take the picture through the server, and told the computer so. */
  private able = false;
  /** And the sound. */
  private hears = false;
  private readonly paths = new Paths({
    state: () => this.state, set: (change) => this.set(change), over: () => this.over, expired: () => this.expired(), lost: () => this.finish("connection_lost", ""),
    may: (what) => !!this.grant?.capabilities.includes(what), plays: () => this.hears, report: (state) => this.send("rtc.state", state), dialling: (n) => this.dialling(n),
    rtc: () => ({ pc: this.pc, control: this.control }), closeRtc: () => this.closeRtc(), release: () => this.release(),
    told: (message) => this.told(message), answered: (message) => this.answered(clipboardAnswer(message)), unanswered: () => this.asked?.done(null),
    save: (name, data) => this.save(name, data), always: () => this.through.always, canvas: () => this.through.canvas(),
  });

  /**
   * `want` is what to ask for. The server gives what the policy, the role and the computer allow.
   * `alone`: only without asking anyone at the computer. When nothing is said, someone there may be asked.
   */
  constructor(
    private readonly userId: string, private readonly hostId: string, private readonly want: string[], private readonly onChange: (state: SessionState) => void,
    private readonly save: (name: string, data: Blob) => void = () => {}, private readonly alone = false,
    private readonly through: Through = { always: false, canvas: () => null },
  ) {}

  private set(change: Partial<SessionState>) {
    // What arrives late never brings an ended session back to the page.
    if (this.over) return;
    this.state = { ...this.state, ...change };
    this.onChange(this.state);
  }

  /** Runs until the session is connected or has ended. Never throws: the outcome is in the state. */
  async start(): Promise<void> {
    try {
      this.signingKey = (await api.get<{ signing_key: string }>("/server/info")).signing_key;
      this.identity = await this.ensureIdentity();
      const token = await this.deviceToken(this.identity);
      if (this.over) return;
      await inTime(this.openSignaling(token), 15_000);
      if (this.over) return;
      // `unattended` is usually left out: the server goes straight in when nobody has to be asked.
      const session = await request<{ id: string; unattended?: boolean }>("POST", "/sessions",
        { device_id: this.hostId, capabilities: this.want, ...(this.alone ? { unattended: true } : {}) }, { Authorization: `Bearer ${token}` });
      this.sessionId = session.id;
      // The person left while the server was making it: nobody else would end it.
      if (this.over) return this.endOnServer();
      this.set({ id: session.id, phase: this.grant ? this.state.phase : "waiting", unattended: session.unattended === true });
      for (const envelope of this.early.splice(0)) this.queue = this.queue.then(() => this.receive(envelope));
    } catch (e) {
      const error = e instanceof ApiError ? e : undefined;
      this.failure = error;
      this.finish(error ? "refused" : "failed", error?.message ?? "", true, error?.code ?? "");
    }
  }

  /** This browser's registration, made on first use without a question. */
  private ensureIdentity(): Promise<Identity> {
    // Two windows that open at once must not register this browser twice.
    return navigator.locks ? navigator.locks.request("remvanta.identity", () => this.identityNow()) as Promise<Identity> : this.identityNow();
  }

  private async identityNow(): Promise<Identity> {
    const saved = await store.identity(this.userId);
    if (saved) {
      const mine = await api.get<{ items: { id: string }[] }>("/viewer/devices");
      if (mine.items.some((v) => v.id === saved.deviceId)) return saved;
      await store.forgetIdentity(this.userId);
    }
    const pair = await newDeviceKey();
    const publicKey = toBase64Url(await publicKeyBytes(pair.publicKey));
    const made = await api.post<{ id: string }>("/viewer/devices", { name: browserName(), public_key: publicKey });
    const identity: Identity = { userId: this.userId, deviceId: made.id, privateKey: pair.privateKey, publicKey };
    await store.saveIdentity(identity);
    return identity;
  }

  /** Proves the key to the server and gets a short-lived device token. */
  private async deviceToken(identity: Identity): Promise<string> {
    const challenge = await api.post<{ challenge_id: string; nonce: string }>("/agent/challenge");
    const signature = await sign(identity.privateKey, deviceAuthMessage(identity.deviceId, fromBase64Url(challenge.nonce)));
    const answer = await api.post<{ token: string }>("/agent/auth", { challenge_id: challenge.challenge_id, device_id: identity.deviceId, signature });
    this.token = { value: answer.token, at: Date.now() };
    return answer.token;
  }

  private openSignaling(token: string): Promise<void> {
    return new Promise((resolve, reject) => {
      const address = `${socketBase()}?window=${this.hostId}`;
      // A page cannot set a header on a WebSocket, so the token goes as a subprotocol.
      const ws = new WebSocket(address, ["remvanta.v1", `bearer.${token}`]);
      this.ws = ws;
      let ready = false;
      ws.onmessage = (event) => {
        if (this.ws !== ws) return;
        let envelope: Envelope;
        try {
          envelope = JSON.parse(String(event.data)) as Envelope;
        } catch {
          return;
        }
        if (!ready && envelope.type === "hello") {
          ready = true;
          resolve();
          return;
        }
        // One message at a time, in the order they came: each step builds on the one before.
        this.queue = this.queue.then(() => this.receive(envelope));
      };
      ws.onclose = () => {
        if (!ready) reject(new Error("signaling"));
        else if (this.ws === ws) void this.lost();
      };
    });
  }

  /**
   * The connection to the server is gone. The computer sends its picture directly and may go
   * on, so the page tries to get back to the same session until its lease is over. Before
   * there is a picture nothing is worth keeping: what the two sides said meanwhile is lost.
   */
  private async lost() {
    if (this.over || this.returning) return;
    const running = this.state.phase === "connected" || this.state.phase === "reconnecting";
    this.returning = true;
    if (running) this.set({ server: "away" });
    // The server closes the connection, without a last message, to a browser that was removed. Ask at once.
    let next: () => Promise<void> = () => this.stillKnown();
    for (let n = 0; !this.over; n++) {
      try {
        await next();
        if (n > 0) {
          // It may have closed again in the last step, when `lost` did nothing.
          if (this.ws?.readyState !== WebSocket.OPEN) throw new Error("signaling");
          this.returning = false;
          this.back = performance.now();
          this.set({ server: "" });
          return;
        }
      } catch (e) {
        if (this.over) return;
        if (e instanceof Refused) return this.finish(e.reason, "", false);
        // An answer from the server itself is final: the sign-in is over, or the session is.
        if (e instanceof ApiError && !serverAway(e)) return this.finish("refused", e.message, true, e.code);
        this.dropSignaling();
      }
      if (!running) return this.finish("connection_lost", "");
      next = () => this.comeBack();
      await wait(backWait(n));
    }
  }

  /** Refuses when this browser was removed. Only the list itself says so, never a missing answer. */
  private async stillKnown() {
    const mine = await inTime(api.get<{ items: { id: string }[] }>("/viewer/devices"));
    if (mine.items.some((v) => v.id === this.identity?.deviceId)) return;
    await store.forgetIdentity(this.userId).catch(() => undefined);
    throw new Refused("device_revoked");
  }

  /** One try to go on with the same session over a new connection. */
  private async comeBack() {
    await this.stillKnown();
    const identity = this.identity;
    if (this.over || !identity) return;
    // A device token is short-lived: the first one may be over by now.
    const token = await inTime(this.deviceToken(identity));
    if (this.over) return;
    await inTime(this.openSignaling(token));
    // The session may have ended meanwhile, and the message about it is lost.
    const session = await inTime(api.get<{ state: string; end_reason?: string; end_detail?: string }>(`/sessions/${this.sessionId}`));
    if (this.over) return;
    if (!["AUTHORIZED", "NEGOTIATING", "CONNECTED", "RECONNECTING"].includes(session.state)) throw new Refused(finalReason(session.end_reason ?? "ended", session.end_detail));
    this.send("lease.renew", {});
    // The server heard nothing of what the connection to the computer did.
    if (this.state.phase === "connected") this.send("rtc.state", { state: "connected", route: this.state.route || "direct" });
    else if (this.state.phase === "reconnecting") this.send("rtc.state", { state: "reconnecting" });
  }

  /** Leaves a connection to the server that is of no use, without waiting for it to close. */
  private dropSignaling() {
    const ws = this.ws;
    this.ws = undefined;
    ws?.close();
  }

  /** How long the server has said nothing about this session. 0 before its first word. */
  silentFor(): number {
    if (!this.word) return 0;
    // One clock stands still while this computer sleeps, the other can be set: the later one counts.
    return Math.max(Date.now() - this.word.wall, performance.now() - this.word.steady);
  }

  /** The server said that this session may go on. */
  private vouched() {
    if (this.over) return;
    // After a sleep an old word may be read before the watch has looked. It comes too late.
    if (this.silentFor() >= LEASE) return this.checkLease();
    this.word = { wall: Date.now(), steady: performance.now() };
    this.watch?.();
    this.watch = every(1000, () => this.checkLease());
  }

  /** Whether the lease has run out. The session ends then. */
  private expired(): boolean {
    if (this.silentFor() < LEASE) return false;
    this.checkLease();
    return true;
  }

  /** Nothing is shown for longer than the lease after the server's last word. The computer stops then as well. */
  private checkLease() {
    if (!this.word) return;
    const silent = this.silentFor();
    if (silent >= LEASE) return this.finish("connection_lost", "");
    // A cut line says nothing for minutes: the connection looks open, and no answer comes.
    if (silent >= SILENCE && performance.now() - this.back >= SILENCE && !this.returning) {
      this.dropSignaling();
      void this.lost();
    }
  }

  private send(type: string, payload: Record<string, unknown>) {
    if (this.ws?.readyState !== WebSocket.OPEN || !this.sessionId) return;
    this.ws.send(JSON.stringify({ v: 1, type, session_id: this.sessionId, message_id: crypto.randomUUID(), payload }));
  }

  private async receive(envelope: Envelope) {
    if (this.over || !envelope.session_id) return;
    // The answer to POST /sessions can arrive after the first messages about the session.
    // They wait for it: this page only ever follows the session it asked for itself.
    if (!this.sessionId) {
      if (this.early.length < 32) this.early.push(envelope);
      return;
    }
    if (envelope.session_id !== this.sessionId) return;
    const payload = envelope.payload ?? {};
    try {
      switch (envelope.type) {
        case "session.authorized":
          await this.authorized(payload as unknown as Authorized);
          break;
        case "rtc.hello":
          // The nonce is fixed for the session: a second hello cannot replace it.
          if (!this.peerNonce) {
            const nonce = await checked(() => fromBase64Url(String(payload.nonce ?? "")));
            if (nonce.length !== 32) throw new Refused("peer_unverified");
            this.peerNonce = nonce;
          }
          break;
        case "tunnel.offer":
          await this.tunnelOffer(payload as unknown as TunnelDescription);
          break;
        case "rtc.offer":
          // A computer that knows the tunnel has offered it before this.
          if (this.through.always && !this.paths.lastN) this.set({ noTunnel: this.able ? "computer" : "browser" });
          await this.offer(String(payload.sdp ?? ""), payload.binding as SignalBinding);
          break;
        case "rtc.ice": {
          const candidate: RTCIceCandidateInit = {
            candidate: String(payload.candidate ?? ""),
            sdpMid: typeof payload.sdp_mid === "string" ? payload.sdp_mid : null,
            sdpMLineIndex: typeof payload.sdp_mline_index === "number" ? payload.sdp_mline_index : null,
          };
          if (this.verified && this.pc) await this.pc.addIceCandidate(candidate).catch(() => undefined);
          else if (this.earlyIce.length < 64) this.earlyIce.push(candidate);
          break;
        }
        case "session.ended":
        case "session.revoked":
          this.finish(finalReason(String(payload.reason ?? "ended"), typeof payload.detail === "string" ? payload.detail : undefined), "", false);
          break;
        case "error":
          if (typeof payload.message === "string") this.finish("refused", payload.message);
          break;
        case "lease.renewed":
          this.vouched();
          break;
      }
    } catch (e) {
      // Only a failed check says something about the computer. Every other error is this page's own.
      this.finish(e instanceof Refused ? e.reason : "page_error", "");
    }
  }

  /** The server's grant: checked before anything else happens. */
  private async authorized(a: Authorized) {
    const identity = this.identity;
    // It comes again after each new connection to the server. Only the first one is read.
    if (this.grant) return this.vouched();
    if (!identity) return;
    const { grant, peerKey, code } = await checked(async () => {
      const auth = a.authorization;
      const grant: Grant = {
        sessionId: auth.session_id, hostDeviceId: auth.host_device_id, controllerDeviceId: auth.controller_device_id,
        capabilities: auth.capabilities, policyRevision: auth.policy_revision, grantExpiry: Math.floor(Date.parse(auth.grant_expires_at) / 1000),
      };
      const signed = await verifyServer(this.signingKey, await grantMessage(grant), auth.signature);
      const fits = auth.v === 1 && a.role === "controller" && grant.sessionId === this.sessionId && grant.controllerDeviceId === identity.deviceId
        && grant.hostDeviceId === this.hostId && a.peer.device_id === this.hostId && grant.grantExpiry > Date.now() / 1000
        // Seeing comes first, and a grant for more than this page asked for is not its grant.
        && grant.capabilities.includes("view") && grant.capabilities.every((c) => this.want.includes(c))
        && new Set(grant.capabilities).size === grant.capabilities.length;
      const peerKey = fromBase64Url(a.peer.public_key);
      if (!signed || !fits || peerKey.length !== 65 || peerKey[0] !== 4) throw new Error("not this session's grant");
      return { grant, peerKey, code: await verificationCode(peerKey) };
    });

    // The first key seen for a device is remembered. A different one later is refused.
    const pin = await store.pin(this.userId, this.hostId);
    if (pin && !sameBytes(fromBase64Url(pin.key), peerKey)) throw new Refused("peer_unverified");
    if (!pin) await store.savePin(this.userId, this.hostId, a.peer.public_key, false);
    const able = await inTime(canDecode(), 2000).catch(() => false);
    const hears = able && grant.capabilities.includes("audio") && await inTime(canPlaySound(), 2000).catch(() => false);
    // The person left meanwhile: nothing may be started that nobody would stop.
    if (this.over) return;
    this.grant = grant;
    this.peerKey = peerKey;
    this.able = able;
    this.hears = hears;
    this.vouched();
    this.set({
      phase: "connecting", peerName: a.peer.name, trust: pin?.verified ? "verified" : "unverified",
      code, keyProtection: a.peer.key_protection, control: grant.capabilities.includes("control"),
    });
    // Whoever was told may have ended it.
    if (this.over) return;

    const seconds = Math.min(60, Math.max(2, a.lease_renew_seconds || 10));
    // After a sleep it can be due before the watch looks. Then there is nothing left to renew.
    this.renew = every(seconds * 1000, () => (this.silentFor() >= LEASE ? this.checkLease() : this.send("lease.renew", {})));
    try {
      this.prepareRtc(grant, a.ice_servers);
    } catch {
      // Missing or blocked in this browser. The tunnel may do without it.
      if (!able) throw new Refused("connection_failed");
    }
    this.send("rtc.hello", { nonce: toBase64Url(this.ownNonce), ...(able ? { tunnel: 1 } : {}) });
  }

  private prepareRtc(grant: Grant, servers: Authorized["ice_servers"]) {
    const pc = new RTCPeerConnection({ iceServers: servers.map((s) => ({ urls: s.urls, username: s.username, credential: s.credential })) });
    this.pc = pc;
    pc.onicecandidate = (event) => {
      if (event.candidate) this.send("rtc.ice", { candidate: event.candidate.candidate, sdp_mid: event.candidate.sdpMid ?? undefined, sdp_mline_index: event.candidate.sdpMLineIndex ?? undefined });
    };
    pc.ontrack = (event) => {
      if (event.track.kind === "video") this.set({ stream: event.streams[0] ?? new MediaStream([event.track]), ...(this.paths.lastN ? {} : { picture: "stream" }) });
      else if (event.track.kind === "audio" && grant.capabilities.includes("audio")) this.paths.rtcSounds(event.track);
    };
    // The computer opens the channels. `control` also carries the questions about its
    // screens, which every session may ask. `pointer` is used only by a session that may
    // control, and `clipboard` exists only when the clipboard was granted.
    pc.ondatachannel = (event) => {
      const channel = event.channel;
      if (channel.label === "control" && !this.control) {
        this.control = channel;
        channel.onopen = () => { if (!this.paths.onTunnel) channel.send(ASK_DISPLAYS); };
        channel.onmessage = (message) => { if (this.pc === pc && typeof message.data === "string") this.told(message.data); };
      } else if (channel.label === "pointer" && !this.pointer && grant.capabilities.includes("control")) {
        this.pointer = channel;
      } else if (channel.label === "clipboard" && !this.clipboard && grant.capabilities.includes("clipboard")) {
        this.clipboard = channel;
        channel.onopen = () => { if (this.pc === pc) this.set({ clipboard: true }); };
        channel.onclose = () => { if (this.pc === pc && !this.over && !this.paths.lastN) this.set({ clipboard: false }); };
        channel.onmessage = (message) => this.answered(typeof message.data === "string" ? clipboardAnswer(message.data) : null);
      } else if (channel.label === "files" && !this.paths.hasRtcFiles && grant.capabilities.includes("files")) {
        channel.binaryType = "arraybuffer";
        channel.bufferedAmountLowThreshold = MOST_RTC / 4;
        const way: Way = {
          get bufferedAmount() { return channel.bufferedAmount; }, most: MOST_RTC,
          send: (data) => { if (channel.readyState === "open") channel.send(data as string); },
          low: (then) => channel.addEventListener("bufferedamountlow", then, { once: true }),
        };
        const files = this.paths.useFiles();
        channel.onopen = () => {
          if (this.pc !== pc) return;
          this.set({ files: true, browse: grant.capabilities.includes("browse") });
          this.paths.rtcOpened(way);
        };
        channel.onclose = () => {
          this.paths.rtcClosed(way);
          if (this.pc === pc && !this.over && !this.paths.lastN) this.set({ files: false });
        };
        channel.onmessage = (message) => { if (!this.paths.lastN || this.paths.uses(way)) files.message(message.data); };
      } else {
        channel.close();
      }
    };
    pc.onconnectionstatechange = () => void this.connectionChanged();
  }

  /** The host's offer. It must be signed by the pinned key over this session, both nonces and its own certificate. */
  private async offer(sdp: string, binding: SignalBinding) {
    const { pc, grant, identity, peerKey, peerNonce } = this;
    if (!grant || !identity || !peerKey || this.verified) return;
    // Without WebRTC only the tunnel is left, and this computer has none.
    if (!pc && !this.paths.lastN) throw new Refused("connection_failed");
    if (!pc) return;
    if (!peerNonce) throw new Refused("peer_unverified");
    const honest = await checked(async () => {
      if (!binding || binding.v !== 1 || binding.device_id !== this.hostId || !sameBytes(fromBase64Url(binding.nonce), peerNonce)) return false;
      const theirs = await bindingMessage({
        role: "offer", grant, signerDeviceId: this.hostId, peerDeviceId: identity.deviceId,
        fingerprint: sdpFingerprint(sdp), signerNonce: peerNonce, peerNonce: this.ownNonce,
      });
      return verifyDevice(peerKey, theirs, binding.signature);
    });
    if (!honest) throw new Refused("peer_unverified");
    this.verified = true;

    // The computer passed the checks. What goes wrong from here on is no word about who it is.
    try {
      await this.answerRtc(pc, sdp, grant, identity, peerNonce);
    } catch {
      if (!this.paths.lastN) throw new Refused("connection_failed");
      this.paths.dropRtc();
    }
  }

  private async answerRtc(pc: RTCPeerConnection, sdp: string, grant: Grant, identity: Identity, peerNonce: Bytes) {
    await pc.setRemoteDescription({ type: "offer", sdp });
    await pc.setLocalDescription(await pc.createAnswer());
    const answer = pc.localDescription?.sdp ?? "";
    const mine = await bindingMessage({
      role: "answer", grant, signerDeviceId: identity.deviceId, peerDeviceId: this.hostId,
      fingerprint: sdpFingerprint(answer), signerNonce: this.ownNonce, peerNonce,
    });
    this.send("rtc.answer", {
      sdp: answer,
      binding: { v: 1, device_id: identity.deviceId, nonce: toBase64Url(this.ownNonce), signature: await sign(identity.privateKey, mine) },
    });
    for (const candidate of this.earlyIce.splice(0)) await pc.addIceCandidate(candidate).catch(() => undefined);
  }

  private async connectionChanged() {
    const pc = this.pc;
    if (!pc || this.over) return;
    if (this.paths.lastN) return this.paths.besideTunnel(pc);
    if (pc.connectionState === "connected") {
      const { route } = await rtcNow(pc);
      // Both may have changed while the browser counted.
      if (this.over || pc.connectionState !== "connected") return;
      this.paths.pathWorks(route);
    } else if (pc.connectionState === "disconnected" && this.state.phase === "connected") {
      this.send("rtc.state", { state: "reconnecting" });
      this.set({ phase: "reconnecting" });
    } else if (pc.connectionState === "failed") {
      this.finish("connection_failed", "");
    }
  }

  /** The computer offers a tunnel: the first of the session, or a new one after a cut. */
  private async tunnelOffer(offer: TunnelDescription) {
    const { grant, identity, peerKey, peerNonce } = this;
    if (!this.able || !grant || !identity || !peerKey) return;
    if (!peerNonce) throw new Refused("peer_unverified");
    // What this page makes itself is no check of the computer: its key before, its signature after.
    const own = await TunnelKey.generate();
    const check: TunnelCheck = {
      role: "offer", grant, ownDeviceId: identity.deviceId, peerDeviceId: this.hostId, peerPublicKey: peerKey, ownNonce: this.ownNonce, peerNonce,
      now: Date.now() / 1000, lastN: this.paths.lastN,
    };
    const keys = await checked(() => tunnelKeys(check, offer, own));
    const answer = await signAnswer(check, offer, own, identity.privateKey);
    if (this.over) return;
    this.paths.offered(offer.n, keys, () => this.send("tunnel.answer", { ...answer }));
  }

  /** Where tunnel `n` is dialled. A device token is short-lived, so an old one is not used again. */
  private async dialling(n: number): Promise<{ address: string; token: string } | undefined> {
    const old = this.token && Math.abs(Date.now() - this.token.at) < 300_000 ? this.token.value : undefined;
    const token = old ?? (this.identity && await inTime(this.deviceToken(this.identity)).catch(() => undefined));
    return token ? { address: `${socketBase()}/tunnel?session=${this.sessionId}&n=${n}`, token } : undefined;
  }

  private closeRtc() {
    const pc = this.pc;
    this.pc = this.control = this.pointer = this.clipboard = undefined;
    pc?.close();
  }

  /** What the computer tells there. This page only knows the list of screens. */
  private told(message: string) {
    const list = parseDisplays(message);
    if (list) this.set({ displays: list.displays, currentDisplay: list.current });
  }

  /** The person compared the code with the one on the device. This browser remembers it. */
  async markVerified() {
    if (!this.peerKey || this.over) return;
    await store.savePin(this.userId, this.hostId, toBase64Url(this.peerKey), true);
    this.set({ trust: "verified" });
  }

  /**
   * Sends one message of `./input`. Moves may be lost when the network is slow (the next
   * one replaces them), so they take the channel that never waits, and are left out while
   * the other one is behind.
   */
  input(message: string | null, move = false) {
    if (!message || this.state.phase !== "connected" || !this.state.control) return;
    if (!move) return this.paths.afterMove(message);
    if (this.paths.onTunnel) this.paths.move(message);
    else if (this.pointer?.readyState === "open") this.pointer.send(message);
    else if (this.control && this.control.bufferedAmount < 16_384) this.paths.say(message);
  }

  /** Lets go of every key and button on the computer. Sent when the page loses the keyboard. */
  release() {
    if (this.state.control) this.paths.afterMove(RELEASE);
  }

  /** Puts text on the computer's clipboard. Answers "ok", or why not as a code. */
  async sendClipboard(text: string): Promise<string> {
    const message = setClipboard(text);
    if (!message) return text === "" ? "not_text" : "too_large";
    const answer = await this.ask("set", message);
    return answer?.t === "ok" ? "ok" : answer?.t === "error" ? answer.code : "failed";
  }

  /** Asks for the text on the computer's clipboard. */
  async fetchClipboard(): Promise<{ text: string } | { error: string }> {
    const answer = await this.ask("get", GET_CLIPBOARD);
    return answer?.t === "text" ? { text: answer.text } : { error: answer?.t === "error" ? answer.code : "failed" };
  }

  private ask(kind: "set" | "get", message: string): Promise<ClipboardAnswer | null> {
    const channel = this.clipboard;
    const send = this.paths.onTunnel ? this.paths.clipboard : channel?.readyState === "open" ? (text: string) => channel.send(text) : undefined;
    if (this.asked) return Promise.resolve({ t: "error", code: "busy" });
    if (this.state.phase !== "connected" || !send) return Promise.resolve(null);
    return new Promise((resolve) => {
      const done = (answer: ClipboardAnswer | null) => {
        if (this.asked?.done !== done) return;
        clearTimeout(this.asked.timer);
        this.asked = undefined;
        resolve(answer);
      };
      this.asked = { kind, done, timer: setTimeout(() => done(null), 10_000) };
      send(message);
    });
  }

  /** The computer's message on the clipboard channel. Only the answer to this page's own request counts. */
  private answered(answer: ClipboardAnswer | null) {
    const asked = this.asked;
    if (!asked || !answer) return;
    if (answer.t === "error" || (asked.kind === "set" && answer.t === "ok") || (asked.kind === "get" && answer.t === "text")) asked.done(answer);
  }

  /** Ends the session from this side. `closing`: the page goes away, and what it says on a WebSocket now may never leave (Firefox). */
  end(reason = "ended_by_controller", closing = false) {
    if (closing && !this.over && this.sessionId) this.endOnServer();
    this.finish(reason, "");
  }

  /** For when the signaling cannot carry it. `keepalive`: it is also sent while the page is closing. */
  private endOnServer() {
    request("POST", `/sessions/${this.sessionId}/end`, {}, {}, (input, init) => fetch(input, { ...init, keepalive: true })).catch(() => undefined);
  }

  /** The computer stops recording what it plays. A new session brings it back. */
  noSound() { this.paths.noSound(); }

  /** Shows another of the device's screens. The device answers with its list again. */
  selectDisplay(id: string) {
    if (this.state.phase === "connected" && this.state.displays.some((d) => d.id === id)) this.paths.afterMove(chooseDisplay(id));
  }

  /** `tell`: the server does not know yet. */
  private finish(reason: string, message: string, tell = true, refusal = "") {
    if (this.over) return;
    this.asked?.done(null);
    if (tell && this.sessionId) {
      if (this.ws?.readyState === WebSocket.OPEN) this.send("session.end", {});
      else this.endOnServer();
    }
    this.renew?.();
    this.watch?.();
    this.paths.close();
    this.pc?.close();
    const ws = this.ws;
    // Give the last message a moment to leave before the connection closes.
    if (ws) setTimeout(() => ws.close(), 200);
    this.over = true;
    this.state = { ...this.state, phase: "ended", server: "", reason, message, refusal, stream: undefined, picture: "", clipboard: false, files: false, sound: false, soundless: false, hushed: false };
    this.onChange(this.state);
  }
}
