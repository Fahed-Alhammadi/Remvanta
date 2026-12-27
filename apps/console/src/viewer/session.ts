// Using a computer from the browser. The page is a controller like a Remvanta app: it
// registers this browser, proves its key, asks for a session, and then goes through the
// same signed exchange with the computer. Nothing is shown and nothing is sent until the
// computer's offer passed every check. See docs/adr/0012-browser-control.md.

import { ApiError, api, request } from "../api";
import { finalReason } from "../endtext";
import { GET_CLIPBOARD, clipboardAnswer, setClipboard } from "./clipboard";
import type { ClipboardAnswer } from "./clipboard";
import { ASK_DISPLAYS, chooseDisplay, parseDisplays } from "./displays";
import type { RemoteDisplay } from "./displays";
import { Files } from "./files";
import type { Transfer } from "./files";
import { RELEASE } from "./input";
import {
  bindingMessage, deviceAuthMessage, fromBase64Url, grantMessage, newDeviceKey, publicKeyBytes, randomBytes, sameBytes, sdpFingerprint, sign,
  toBase64Url, verificationCode, verifyDevice, verifyServer,
} from "./protocol";
import type { Bytes, Grant } from "./protocol";
import { LEASE, SILENCE, backWait, inTime, serverAway } from "./reconnect";
import { store } from "./store";
import type { Identity } from "./store";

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
  route: "" | "direct" | "relay";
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
  /** The computer sends its sound along. */
  sound: boolean;
}

/** What the page starts from, and what a new try goes back to. */
export const idle: SessionState = {
  id: "", phase: "preparing", server: "", again: false, peerName: "", trust: "", code: "", keyProtection: "", route: "", reason: "", message: "", refusal: "", displays: [], currentDisplay: "",
  unattended: false, control: false, clipboard: false, files: false, browse: false, transfers: [], sound: false,
};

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

class Refused extends Error {
  constructor(readonly reason: string) { super(reason); }
}

export class Session {
  private state: SessionState = idle;
  private ws?: WebSocket;
  private control?: RTCDataChannel;
  private pointer?: RTCDataChannel;
  private clipboard?: RTCDataChannel;
  /** The files of this session, once the computer opened their channel. */
  files?: Files;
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
  private renew?: ReturnType<typeof setInterval>;
  /** When the server last said that this session may go on, by both of the browser's clocks. */
  private word?: { wall: number; steady: number };
  private watch?: ReturnType<typeof setInterval>;
  /** The page is trying to get back to the server. */
  private returning = false;
  /** When it last did. A new connection gets its own time to prove itself. */
  private back = -Infinity;
  /** The server's answer that ended it before it began. */
  failure?: ApiError;
  private over = false;
  private queue: Promise<void> = Promise.resolve();
  private early: Envelope[] = [];

  /**
   * `want` is what to ask for. The server gives what the policy, the role and the computer allow.
   * `alone`: only without asking anyone at the computer. When nothing is said, someone there may be asked.
   */
  constructor(
    private readonly userId: string, private readonly hostId: string, private readonly want: string[], private readonly onChange: (state: SessionState) => void,
    private readonly save: (name: string, data: Blob) => void = () => {}, private readonly alone = false,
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
    return answer.token;
  }

  private openSignaling(token: string): Promise<void> {
    return new Promise((resolve, reject) => {
      const address = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws/v1?window=${this.hostId}`;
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
      await new Promise((resolve) => setTimeout(resolve, backWait(n)));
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
    if (this.pc?.connectionState === "connected") this.send("rtc.state", { state: "connected", route: this.state.route || "direct" });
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
    clearInterval(this.watch);
    this.watch = setInterval(() => this.checkLease(), 1000);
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
            const nonce = fromBase64Url(String(payload.nonce ?? ""));
            if (nonce.length !== 32) throw new Refused("peer_unverified");
            this.peerNonce = nonce;
          }
          break;
        case "rtc.offer":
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
      this.finish(e instanceof Refused ? e.reason : "peer_unverified", "");
    }
  }

  /** The server's grant: checked before anything else happens. */
  private async authorized(a: Authorized) {
    const identity = this.identity;
    // It comes again after each new connection to the server. Only the first one is read.
    if (this.grant) return this.vouched();
    if (!identity) return;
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
    if (!signed || !fits || peerKey.length !== 65 || peerKey[0] !== 4) throw new Refused("peer_unverified");

    // The first key seen for a device is remembered. A different one later is refused.
    const pin = await store.pin(this.userId, this.hostId);
    if (pin && !sameBytes(fromBase64Url(pin.key), peerKey)) throw new Refused("peer_unverified");
    if (!pin) await store.savePin(this.userId, this.hostId, a.peer.public_key, false);
    const code = await verificationCode(peerKey);
    // The person left meanwhile: nothing may be started that nobody would stop.
    if (this.over) return;
    this.grant = grant;
    this.peerKey = peerKey;
    this.vouched();
    this.set({
      phase: "connecting", peerName: a.peer.name, trust: pin?.verified ? "verified" : "unverified",
      code, keyProtection: a.peer.key_protection, control: grant.capabilities.includes("control"),
    });
    // Whoever was told may have ended it.
    if (this.over) return;

    const pc = new RTCPeerConnection({ iceServers: a.ice_servers.map((s) => ({ urls: s.urls, username: s.username, credential: s.credential })) });
    this.pc = pc;
    this.control = this.pointer = this.clipboard = undefined;
    pc.onicecandidate = (event) => {
      if (event.candidate) this.send("rtc.ice", { candidate: event.candidate.candidate, sdp_mid: event.candidate.sdpMid ?? undefined, sdp_mline_index: event.candidate.sdpMLineIndex ?? undefined });
    };
    pc.ontrack = (event) => {
      if (event.track.kind === "video") this.set({ stream: event.streams[0] ?? new MediaStream([event.track]) });
      else if (event.track.kind === "audio" && grant.capabilities.includes("audio")) this.set({ sound: true });
    };
    // The computer opens the channels. `control` also carries the questions about its
    // screens, which every session may ask. `pointer` is used only by a session that may
    // control, and `clipboard` exists only when the clipboard was granted.
    pc.ondatachannel = (event) => {
      const channel = event.channel;
      if (channel.label === "control" && !this.control) {
        this.control = channel;
        channel.onopen = () => channel.send(ASK_DISPLAYS);
        channel.onmessage = (message) => {
          const list = typeof message.data === "string" ? parseDisplays(message.data) : null;
          if (list && this.pc === pc) this.set({ displays: list.displays, currentDisplay: list.current });
        };
      } else if (channel.label === "pointer" && !this.pointer && grant.capabilities.includes("control")) {
        this.pointer = channel;
      } else if (channel.label === "clipboard" && !this.clipboard && grant.capabilities.includes("clipboard")) {
        this.clipboard = channel;
        channel.onopen = () => { if (this.pc === pc) this.set({ clipboard: true }); };
        channel.onclose = () => { if (this.pc === pc && !this.over) this.set({ clipboard: false }); };
        channel.onmessage = (message) => this.answered(typeof message.data === "string" ? clipboardAnswer(message.data) : null);
      } else if (channel.label === "files" && !this.files && grant.capabilities.includes("files")) {
        channel.binaryType = "arraybuffer";
        const files = new Files(channel, (transfers) => { if (this.pc === pc) this.set({ transfers }); }, this.save);
        this.files = files;
        channel.onopen = () => { if (this.pc === pc) this.set({ files: true, browse: grant.capabilities.includes("browse") }); };
        channel.onclose = () => { files.close(); if (this.pc === pc && !this.over) this.set({ files: false }); };
        channel.onmessage = (message) => files.message(message.data);
      } else {
        channel.close();
      }
    };
    pc.onconnectionstatechange = () => void this.connectionChanged();
    const seconds = Math.min(60, Math.max(2, a.lease_renew_seconds || 10));
    this.renew = setInterval(() => this.send("lease.renew", {}), seconds * 1000);
    this.send("rtc.hello", { nonce: toBase64Url(this.ownNonce) });
  }

  /** The host's offer. It must be signed by the pinned key over this session, both nonces and its own certificate. */
  private async offer(sdp: string, binding: SignalBinding) {
    const { pc, grant, identity, peerKey, peerNonce } = this;
    if (!pc || !grant || !identity || !peerKey || this.verified) return;
    if (!peerNonce || !binding || binding.v !== 1 || binding.device_id !== this.hostId || !sameBytes(fromBase64Url(binding.nonce), peerNonce)) {
      throw new Refused("peer_unverified");
    }
    const theirs = await bindingMessage({
      role: "offer", grant, signerDeviceId: this.hostId, peerDeviceId: identity.deviceId,
      fingerprint: sdpFingerprint(sdp), signerNonce: peerNonce, peerNonce: this.ownNonce,
    });
    if (!(await verifyDevice(peerKey, theirs, binding.signature))) throw new Refused("peer_unverified");
    this.verified = true;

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
    if (pc.connectionState === "connected") {
      let route: "direct" | "relay" = "direct";
      const stats = await pc.getStats().catch(() => undefined);
      stats?.forEach((report: { type?: string; state?: string; nominated?: boolean; localCandidateId?: string; remoteCandidateId?: string }) => {
        if (report.type !== "candidate-pair" || report.state !== "succeeded" || !report.nominated) return;
        for (const id of [report.localCandidateId, report.remoteCandidateId]) {
          if ((stats.get(id ?? "") as { candidateType?: string } | undefined)?.candidateType === "relay") route = "relay";
        }
      });
      // Both may have changed while the browser counted.
      if (this.over || pc.connectionState !== "connected") return;
      this.send("rtc.state", { state: "connected", route });
      this.set({ phase: "connected", route });
    } else if (pc.connectionState === "disconnected" && this.state.phase === "connected") {
      this.send("rtc.state", { state: "reconnecting" });
      this.set({ phase: "reconnecting" });
    } else if (pc.connectionState === "failed") {
      this.finish("connection_failed", "");
    }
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
    if (!message || this.state.phase !== "connected" || !this.state.control || !this.verified) return;
    const control = this.control?.readyState === "open" ? this.control : undefined;
    if (move) {
      if (this.pointer?.readyState === "open") this.pointer.send(message);
      else if (control && control.bufferedAmount < 16_384) control.send(message);
    } else {
      control?.send(message);
    }
  }

  /** Lets go of every key and button on the computer. Sent when the page loses the keyboard. */
  release() {
    if (this.state.control && this.control?.readyState === "open") this.control.send(RELEASE);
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
    if (this.asked) return Promise.resolve({ t: "error", code: "busy" });
    if (this.state.phase !== "connected" || channel?.readyState !== "open") return Promise.resolve(null);
    return new Promise((resolve) => {
      const done = (answer: ClipboardAnswer | null) => {
        if (this.asked?.done !== done) return;
        clearTimeout(this.asked.timer);
        this.asked = undefined;
        resolve(answer);
      };
      this.asked = { kind, done, timer: setTimeout(() => done(null), 10_000) };
      channel.send(message);
    });
  }

  /** The computer's message on the clipboard channel. Only the answer to this page's own request counts. */
  private answered(answer: ClipboardAnswer | null) {
    const asked = this.asked;
    if (!asked || !answer) return;
    if (answer.t === "error" || (asked.kind === "set" && answer.t === "ok") || (asked.kind === "get" && answer.t === "text")) asked.done(answer);
  }

  /** Ends the session from this side. */
  end(reason = "ended_by_controller") {
    this.finish(reason, "");
  }

  /** For when the signaling cannot carry it. `keepalive`: it is also sent while the page is closing. */
  private endOnServer() {
    request("POST", `/sessions/${this.sessionId}/end`, {}, {}, (input, init) => fetch(input, { ...init, keepalive: true })).catch(() => undefined);
  }

  /** The computer stops recording what it plays. A new session brings it back. */
  noSound() {
    if (this.control?.readyState === "open") this.control.send('{"t":"nosound"}');
    this.set({ sound: false });
  }

  /** Shows another of the device's screens. The device answers with its list again. */
  selectDisplay(id: string) {
    if (this.state.phase === "connected" && this.control?.readyState === "open" && this.state.displays.some((d) => d.id === id)) {
      this.control.send(chooseDisplay(id));
    }
  }

  /** `tell`: the server does not know yet. */
  private finish(reason: string, message: string, tell = true, refusal = "") {
    if (this.over) return;
    this.asked?.done(null);
    this.files?.close();
    if (tell && this.sessionId) {
      if (this.ws?.readyState === WebSocket.OPEN) this.send("session.end", {});
      else this.endOnServer();
    }
    clearInterval(this.renew);
    clearInterval(this.watch);
    this.pc?.close();
    const ws = this.ws;
    // Give the last message a moment to leave before the connection closes.
    if (ws) setTimeout(() => ws.close(), 200);
    this.over = true;
    this.state = { ...this.state, phase: "ended", server: "", reason, message, refusal, stream: undefined, clipboard: false, files: false, sound: false };
    this.onChange(this.state);
  }
}
