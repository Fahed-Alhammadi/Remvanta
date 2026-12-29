// The two paths of a session: WebRTC, and the tunnel through the server for when WebRTC does not
// get through. A computer that knows the tunnel offers one first, so every session with it starts
// there. This page alone decides which path is used, and numbers its moves, so that the computer
// can tell old input that was stuck on one path from new input on the other.
//
// This file has the tunnel, what comes on it, and the choice. The session (session.ts) has the
// connection to the server, the checks of who the computer is, and WebRTC itself.

import { after, every, wait } from "./clock";
import { ASK_DISPLAYS } from "./displays";
import { FileLine } from "./fileline";
import type { Way } from "./fileline";
import { Files } from "./files";
import { Picture } from "./picture";
import type { Bytes } from "./protocol";
import type { SessionState } from "./session";
import { Sound } from "./sound";
import { Kind, Tunnel, parseCan } from "./tunnel";
import type { Can } from "./tunnel";
import type { TunnelKeys } from "./tunnel-crypto";

/** With neither path for so long, the session is over. */
const PATHLESS = 30_000;
/** How often the page looks whether WebRTC shows pictures. */
const LOOK = 250;
/** When nothing at all came by WebRTC for so long, the page moves to the tunnel. The browser itself needs 5 to 10 s to say it. */
const MUTE = 2500;
/** How often the page looks for that. */
const LISTEN = 500;
/** For so long the page stays on a tunnel that works while something is held down there. */
const HOLDS = 30_000;
/** A file is read on while less than this of it waits. How much is on the way is the tunnel's business. */
const MOST = 128 * 1024;
/** Said every second while something is held down, so that the computer lets go when the line went away without a word. */
const HELD = JSON.stringify({ t: "held" });
/** The computer's sound may come on this tunnel, cannot be played after all, and must not come any more, on any path. */
const SOUND = JSON.stringify({ t: "sound" });
const SOUNDLESS = JSON.stringify({ t: "soundless" });
const NO_SOUND = JSON.stringify({ t: "nosound" });

type Route = "direct" | "relay";

/** What the paths need of their session. */
export interface Around {
  state(): SessionState;
  set(change: Partial<SessionState>): void;
  over(): boolean;
  /** The lease has run out, as after a sleep. The session has ended by then. */
  expired(): boolean;
  /** There was neither path for too long. */
  lost(): void;
  /** Whether the grant has this. */
  may(what: string): boolean;
  /** This browser can play the sound that comes on a tunnel. */
  plays(): boolean;
  /** Tells the server how the session goes. */
  report(state: Record<string, unknown>): void;
  /** Where tunnel `n` is dialled, and with which token. Nothing when there is no token to be had. */
  dialling(n: number): Promise<{ address: string; token: string } | undefined>;
  rtc(): { pc?: RTCPeerConnection; control?: RTCDataChannel };
  closeRtc(): void;
  /** Lets go of every key and button, on the path in use. */
  release(): void;
  /** What came on the control channel, or for it on the tunnel, and what came for the clipboard. */
  told(message: string): void;
  answered(message: string): void;
  /** The path in use was cut: no answer comes any more. */
  unanswered(): void;
  save(name: string, data: Blob): void;
  /** "Always through the server". */
  always(): boolean;
  canvas(): HTMLCanvasElement | null;
}

/** What the browser counts about WebRTC: the way it goes, the pictures it decoded, and a sum of all that came, which only grows. */
export async function rtcNow(pc: RTCPeerConnection): Promise<{ route: Route; pictures: number; came: number }> {
  let route: Route = "direct";
  let pictures = 0;
  let came = 0;
  const stats = await pc.getStats().catch(() => undefined);
  stats?.forEach((report: { type?: string; kind?: string; framesDecoded?: number; packetsReceived?: number; bytesReceived?: number; state?: string; nominated?: boolean; localCandidateId?: string; remoteCandidateId?: string }) => {
    if (report.type === "inbound-rtp" && report.kind === "video") pictures += report.framesDecoded ?? 0;
    if (report.type === "inbound-rtp") came += report.packetsReceived ?? 0;
    if (report.type === "candidate-pair") came += report.bytesReceived ?? 0;
    if (report.type !== "candidate-pair" || report.state !== "succeeded" || !report.nominated) return;
    for (const id of [report.localCandidateId, report.remoteCandidateId]) {
      if ((stats.get(id ?? "") as { candidateType?: string } | undefined)?.candidateType === "relay") route = "relay";
    }
  });
  return { route, pictures, came };
}

export class Paths {
  /** The files of this session, once there is a way for them. */
  files?: Files;
  /**
   * The number of the last tunnel that got its keys, 0 when the computer offered none. The offers
   * of a session are handled one after another (the session's `queue`): two at once could both
   * pass the check against the same number.
   */
  lastN = 0;
  /** The tunnel of now, and whether the computer was heard on it since it is needed. */
  private tunnel?: Tunnel;
  private heard = false;
  /** How WebRTC goes, whether it has shown a picture, and which wait for one is the newest. */
  private rtcRoute: Route = "direct";
  private rtcShown = false;
  private turn = 0;
  /** Looks whether anything still comes by WebRTC, while that is the path. */
  private listening?: () => void;
  private path: "tunnel" | "rtc" = "rtc";
  /** The number of the last move, over all tunnels of the session. Starting on the tunnel is the first. */
  private moves = 0;
  /** What is on at the computer, as it says first on each tunnel. Until then clipboard and files wait. */
  private can?: Can;
  private picture?: Picture;
  /** Runs while neither path works. */
  private pathless?: () => void;
  private line?: FileLine;
  private rtcFiles?: Way;
  private tunnelFiles?: Way;
  /** The keys and buttons that are down on the tunnel, and what says so. */
  private held = new Set<string>();
  private holding?: () => void;

  /** What plays the sound of the present tunnel. */
  private sound?: Sound;
  /** It turned out that it cannot be played here. */
  private deaf = false;
  /** The person turned the sound off, for the rest of the session. */
  private quiet = false;
  /** The sound that WebRTC brought along. */
  private rtcSound?: MediaStreamTrack;

  constructor(private readonly session: Around) {}

  /** The session goes through the server now, or waits to do so again. */
  get onTunnel(): boolean { return this.path === "tunnel"; }

  /**
   * The computer offered tunnel `n`, and the offer passed the checks. `answer` sends this side's
   * answer: the old tunnel goes first, and the new one is dialled after it.
   */
  offered(n: number, keys: TunnelKeys, answer: () => void) {
    const first = this.lastN === 0;
    this.lastN = n;
    if (first) this.beginOnTunnel();
    // The computer gave the old one up, whatever it looks like from here.
    this.tunnelGone();
    answer();
    void this.dial(n, keys);
  }

  /** The first offer: this session has the two paths. */
  private beginOnTunnel() {
    this.picture = new Picture(this.session.canvas, (word) => this.tunnel?.send(Kind.control, JSON.stringify(word)), () => {
      if (this.path === "tunnel" && this.session.state().picture !== "canvas") this.session.set({ picture: "canvas" });
    });
    this.path = "tunnel";
    this.moves = 1;
    this.picture.follow(true);
    if (this.session.may("files")) this.useFiles();
    this.soundNow();
    // The computer goes on without WebRTC when its offer gets no answer.
    if (this.session.always()) this.dropRtc();
  }

  /** Opens this side of tunnel `n`, once. When that fails, the computer waits a while and offers the next. */
  private async dial(n: number, keys: TunnelKeys) {
    const to = await this.session.dialling(n);
    if (!to || this.session.over() || this.lastN !== n) return;
    const tunnel: Tunnel = new Tunnel(to.address, to.token, keys, {
      open: () => {
        // Its first message, always: the computer sends no picture before it.
        tunnel.send(Kind.control, this.pathMessage());
        if (this.path === "tunnel") tunnel.send(Kind.control, ASK_DISPLAYS);
        this.askSound();
      },
      message: (kind, data) => this.fromTunnel(kind, data),
      closed: (ended) => { if (this.tunnel === tunnel) this.tunnelGone(ended); },
    });
    this.tunnel = tunnel;
    this.tunnelFiles = {
      get bufferedAmount() { return tunnel.filesWaiting; }, most: MOST, low: (then) => tunnel.whenFilesLeft(then),
      send: (data) => (typeof data === "string" ? tunnel.send(Kind.fileText, data) : tunnel.send(Kind.fileBytes, new Uint8Array(data))),
    };
    this.picture?.begin();
    this.tuneIn();
  }

  private fromTunnel(kind: number, data: Bytes) {
    // After a sleep this may be read before the watch has looked. Nothing from before is shown.
    if (this.session.over() || this.session.expired()) return;
    if (!this.heard) {
      this.heard = true;
      if (this.path === "tunnel") this.pathWorks("server");
      this.line?.look();
    }
    const words = () => new TextDecoder().decode(data);
    if (kind === Kind.control) {
      const can = parseCan(words());
      if (can) this.canNow(can); else this.session.told(words());
    }
    else if (kind === Kind.clipboard) this.session.answered(words());
    else if (kind === Kind.picture) this.picture?.piece(data);
    else if (kind === Kind.sound) this.sound?.packet(data);
    else if ((kind === Kind.fileText || kind === Kind.fileBytes) && this.tunnelFiles && this.line?.uses(this.tunnelFiles)) {
      this.files?.message(kind === Kind.fileText ? words() : data.buffer);
    }
  }

  /** What the computer has turned off is hidden, as a missing channel does without a tunnel. */
  private canNow(can: Can) {
    this.can = can;
    const files = can.files && this.session.may("files");
    this.session.set({ clipboard: can.clipboard && this.session.may("clipboard"), files, browse: files && this.session.may("browse") });
    this.line?.look();
  }

  /** The tunnel is cut, or replaced. Only the computer offers a new one. `ended`: the session is over, and the server is about to say why. */
  private tunnelGone(ended = false) {
    const way = this.tunnelFiles;
    this.tunnel?.close();
    this.tunnel = this.tunnelFiles = undefined;
    // The computer lets go of everything then.
    this.nothingHeld();
    this.heard = false;
    this.can = undefined;
    this.tuneOut();
    if (way) this.line?.gone(way);
    if (this.path !== "tunnel") return;
    this.session.unanswered();
    this.pathBroke(ended);
  }

  /** What WebRTC does while there is a tunnel, too: the session goes on over the one that works. */
  besideTunnel(pc: RTCPeerConnection) {
    this.turn++;
    if (pc.connectionState === "connected") return void this.awaitPicture(pc);
    if (!["disconnected", "failed"].includes(pc.connectionState)) return;
    if (pc.connectionState === "failed") {
      this.dropRtc();
      return this.take("tunnel");
    }
    // Some seconds after a way was mended Firefox calls it disconnected for a millisecond, while everything comes.
    const turn = this.turn;
    after(LOOK, () => { if (turn === this.turn) this.take("tunnel"); });
  }

  /**
   * Moves to WebRTC once it shows a picture. Those from before it broke do not count. `silent`: the sum of all that
   * had come when nothing came any more, else that of now. The browser may decode some of that for a second or two
   * more, so first something has to come.
   * The computer lets go of everything at a move. So a drag or a held key on a tunnel that works is waited for.
   */
  private async awaitPicture(pc: RTCPeerConnection, silent = -1) {
    const turn = ++this.turn;
    let before = 0;
    if (this.rtcShown) {
      const now = await rtcNow(pc);
      before = now.pictures;
      // A browser that counts nothing says nothing.
      if (silent < 0 && now.came) silent = now.came;
    }
    let since = 0;
    for (;;) {
      const { route, pictures, came } = await rtcNow(pc);
      if (this.session.over() || turn !== this.turn || pc.connectionState !== "connected") return;
      // The sum can also become smaller, when the browser forgets a way that it no longer needs.
      if (came <= silent) [before, silent] = [pictures, came];
      // The computer has to hear of the move on WebRTC before anything else there.
      if (pictures > before && this.session.rtc().control?.readyState === "open") {
        since ||= performance.now();
        if (this.held.size && this.heard && performance.now() - since < HOLDS) {
          // WebRTC may break meanwhile without a word: the move needs a picture that comes after this.
          before = pictures;
          await wait(LOOK);
          continue;
        }
        const changed = route !== this.rtcRoute;
        this.rtcRoute = route;
        this.rtcShown = true;
        // It was called broken for a moment only, and the session never left it.
        if (this.path === "rtc" && changed) this.pathWorks(route);
        return this.take("rtc");
      }
      await wait(LOOK);
    }
  }

  /**
   * A way that is cut without a word looks connected for some seconds, and the picture stands still. A screen
   * on which nothing changes is told from that: its computer sends it again a few times a second.
   */
  private listen() {
    this.listening?.();
    const { pc } = this.session.rtc();
    if (!pc) return;
    let [last, since, looked] = [0, performance.now(), performance.now()];
    this.listening = every(LISTEN, () => void rtcNow(pc).then(({ came }) => {
      if (this.path !== "rtc" || this.session.rtc().pc !== pc) return;
      const now = performance.now();
      // When this page itself stood still, what came meanwhile is counted only after this.
      if (came !== last || now - looked > 2 * LISTEN) since = now;
      [last, looked] = [came, now];
      // A browser that counts nothing says nothing. And without a tunnel there is nowhere to go.
      if (!came || now - since < MUTE || !this.tunnel || !this.heard) return;
      this.take("tunnel");
      // It goes back when pictures come again, also when the browser never noticed.
      void this.awaitPicture(pc, came);
    }));
  }

  /** Changes the path. Everything held is let go on the old one first. */
  private take(to: "tunnel" | "rtc") {
    if (this.session.over() || this.path === to) return;
    this.session.release();
    this.nothingHeld();
    this.path = to;
    this.moves++;
    if (to === "rtc") this.say(this.pathMessage());
    this.tunnel?.send(Kind.control, this.pathMessage());
    this.picture?.follow(to === "tunnel");
    if (to === "tunnel") this.tuneIn(); else this.tuneOut();
    if (to === "rtc") this.listen(); else this.listening?.();
    if (this.quiet) this.say(NO_SOUND);
    this.soundNow();
    if (to === "rtc") {
      this.session.set({ picture: "stream" });
      this.pathWorks(this.rtcRoute);
    } else {
      // The tunnel lay idle. It counts as working when the computer is heard on it.
      this.heard = false;
      this.pathBroke();
    }
    this.say(ASK_DISPLAYS);
    this.line?.look();
  }

  private pathMessage() { return JSON.stringify({ t: "path", to: this.path, m: this.moves }); }

  /** The session is connected over this. */
  pathWorks(route: Route | "server") {
    this.pathless?.();
    this.pathless = undefined;
    this.session.report({ state: "connected", route });
    this.session.set({ phase: "connected", route });
  }

  /** The path in use is gone, and the other one does not work yet. */
  private pathBroke(quiet = false) {
    if (this.session.over()) return;
    if (this.session.state().phase === "connected" && !quiet) {
      this.session.report({ state: "reconnecting" });
      this.session.set({ phase: "reconnecting" });
    }
    this.pathless ??= after(PATHLESS, () => this.session.lost());
  }

  /** WebRTC is over for this session. */
  dropRtc() {
    this.turn++;
    this.session.closeRtc();
    // A connection that this side closes says nothing about its channels.
    const way = this.rtcFiles;
    this.rtcFiles = undefined;
    if (way) this.line?.gone(way);
  }

  // -------------------------------------------------------------- sound

  private get wantsSound(): boolean { return this.session.may("audio") && !this.quiet; }
  private get playsSound(): boolean { return this.session.plays() && !this.deaf; }

  /** Gets ready to play what comes on the present tunnel, when that is the path. */
  private tuneIn() {
    this.tuneOut();
    if (!this.tunnel || this.path !== "tunnel" || !this.wantsSound || !this.playsSound) return;
    const broken = () => {
      this.deaf = true;
      // The computer was asked, and must not go on recording for nobody.
      if (this.sound?.ready) this.tunnel?.send(Kind.control, SOUNDLESS);
      this.tuneOut();
      this.soundNow();
    };
    try {
      this.sound = new Sound({ hushed: (hushed) => { if (this.session.state().hushed !== hushed) this.session.set({ hushed }); }, ready: () => this.askSound(), broken });
      if (this.deaf) this.tuneOut();
    } catch {
      broken();
    }
  }

  private tuneOut() {
    this.sound?.close();
    this.sound = undefined;
  }

  /** The computer records nothing for this tunnel before it is asked, and is asked once this side can play. */
  private askSound() {
    if (this.quiet) this.tunnel?.send(Kind.control, NO_SOUND);
    else if (this.sound?.ready) this.tunnel?.send(Kind.control, SOUND);
  }

  /** WebRTC has the computer's sound. */
  rtcSounds(track: MediaStreamTrack) {
    this.rtcSound = track;
    this.soundNow();
  }

  /** The computer stops recording what it plays. What it did not hear now it is told again with each path and tunnel. */
  noSound() {
    this.quiet = true;
    this.tuneOut();
    this.say(NO_SOUND);
    this.soundNow();
  }

  /**
   * What the page says about the sound on the path in use. What still comes by WebRTC is silent meanwhile, or both
   * would be heard. The video element is not muted for that: it would have to ask the browser for its sound again.
   */
  private soundNow() {
    if (this.rtcSound) this.rtcSound.enabled = this.path === "rtc";
    const here = this.path === "tunnel" ? this.playsSound : this.rtcSound !== undefined;
    this.session.set({ sound: this.wantsSound && here, soundless: this.wantsSound && this.path === "tunnel" && !here });
  }

  /** Files, over the way that is chosen with the first message about them. */
  useFiles(): Files {
    if (this.files) return this.files;
    const line = new FileLine((waited) => {
      if (!this.lastN || (this.path === "rtc" && this.rtcFiles)) return this.rtcFiles;
      // WebRTC may still come, and is better for them.
      return (waited || !this.session.rtc().pc) && this.heard && this.can?.files ? this.tunnelFiles : undefined;
    }, () => files.cut());
    const files: Files = new Files(line, (transfers) => this.session.set({ transfers }), this.session.save);
    this.line = line;
    this.files = files;
    return files;
  }

  /** WebRTC opened its channel for files, or closed it. */
  rtcOpened(way: Way) {
    this.rtcFiles = way;
    this.line?.look();
  }

  rtcClosed(way: Way) {
    this.rtcFiles = undefined;
    if (this.lastN) this.line?.gone(way);
    else this.files?.close();
  }

  get hasRtcFiles(): boolean { return this.rtcFiles !== undefined; }

  /** Whether the files go this way now. */
  uses(way: Way): boolean { return this.line?.uses(way) === true; }

  // -------------------------------------------------------------- what goes over the path in use

  /** A message for the control channel, or its place on the tunnel. */
  say(message: string) {
    if (this.path === "tunnel") return this.tunnel?.send(Kind.control, message);
    const { control } = this.session.rtc();
    if (control?.readyState === "open") control.send(message);
  }

  /** A move of the mouse, on the tunnel. Everything there goes through one socket: it goes when the one before has left. */
  move(message: string) { this.tunnel?.sendLatest(Kind.control, message); }

  /** What must come after the newest move: clicks, keys, letting go. */
  afterMove(message: string) {
    if (this.path !== "tunnel") return this.say(message);
    this.tunnel?.sendAfter(Kind.control, message);
    this.note(message);
  }

  /** Keeps what is held down on the tunnel. */
  private note(message: string) {
    const m = JSON.parse(message) as { t: string; code?: string; button?: string; down?: boolean };
    if (m.t === "release") return this.nothingHeld();
    const what = m.code ?? m.button;
    if (!what || !this.tunnel) return;
    if (m.down) this.held.add(what); else this.held.delete(what);
    if (!this.held.size) return this.nothingHeld();
    this.holding ??= every(1000, () => this.tunnel?.send(Kind.control, HELD));
  }

  private nothingHeld() {
    this.held.clear();
    this.holding?.();
    this.holding = undefined;
  }

  /** How to send something for the clipboard on the tunnel. Nothing when it is off there, or not known yet. */
  get clipboard(): ((message: string) => void) | undefined {
    const tunnel = this.tunnel;
    return tunnel && this.can?.clipboard && this.session.may("clipboard") ? (message) => tunnel.send(Kind.clipboard, message) : undefined;
  }

  close() {
    this.files?.close();
    this.line?.close();
    this.pathless?.();
    this.listening?.();
    this.nothingHeld();
    this.tuneOut();
    this.tunnel?.close();
    this.picture?.close();
  }
}
