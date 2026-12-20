import Guacamole from "guacamole-common-js";
import { ApiError, api } from "../api";
import type { Session } from "../api";
import { fitScale, wantedSize } from "./fit";

// A connection from this page to a computer reached by RDP or VNC. The page asks the
// server for a session, then opens one WebSocket to the server. The server connects to the
// computer and signs in there: this page never sees that sign-in. What comes back is the
// Guacamole protocol, which Apache Guacamole's own browser library draws and feeds.

export interface RemoteState {
  phase: "asking" | "connecting" | "connected" | "ended";
  /** What this session may do, as the server granted it. */
  control: boolean;
  clipboard: boolean;
  /** Why it is over: the server's refusal of the request (code), or how the session ended. */
  code: string;
  reason: string;
  detail: string;
  message: string;
  /** The last text copied on the remote computer, when the browser could not take it by itself. */
  remoteText: string;
  /** Keys are going to the remote computer. */
  typing: boolean;
}

export interface SignIn { username: string; password: string }

const CONNECTED = 3, DISCONNECTED = 5;
const CTRL = 0xffe3, ALT = 0xffe9, DELETE = 0xffff;
const isCtrl = (k: number) => k === 0xffe3 || k === 0xffe4;
const isAlt = (k: number) => k === 0xffe9 || k === 0xffea || k === 0xfe03;
const isShift = (k: number) => k === 0xffe1 || k === 0xffe2;
/** The most clipboard text sent or taken in one piece. */
const MAX_TEXT = 256 * 1024;

export class Remote {
  private state: RemoteState = { phase: "asking", control: false, clipboard: false, code: "", reason: "", detail: "", message: "", remoteText: "", typing: false };
  private session?: Session;
  private client?: Guacamole.Client;
  private keyboard?: Guacamole.Keyboard;
  private stage?: HTMLElement;
  private observer?: ResizeObserver;
  private resizeTimer = 0;
  private stopped = false;
  private failure = "";
  private held = new Set<number>();

  constructor(private readonly deviceId: string, private readonly onState: (state: RemoteState) => void) {}

  private set(change: Partial<RemoteState>) {
    this.state = { ...this.state, ...change };
    if (!this.stopped || change.phase === "ended") this.onState(this.state);
  }

  /** Asks the server for a session and connects. stage is where the remote screen is put. */
  async start(stage: HTMLElement, signIn?: SignIn) {
    this.stage = stage;
    try {
      this.session = await api.post<Session>("/sessions", {
        device_id: this.deviceId, capabilities: ["view", "control", "clipboard"], ...(signIn ? { credentials: signIn } : {}),
      });
    } catch (e) {
      const err = e instanceof ApiError ? e : new ApiError(0, "ERROR", "Something went wrong.");
      this.set({ phase: "ended", code: err.code, message: err.message });
      return;
    }
    const session = this.session;
    if (this.stopped) {
      void api.post(`/sessions/${session.id}/end`).catch(() => {});
      return;
    }
    const granted = session.granted_capabilities;
    this.set({ phase: "connecting", control: granted.includes("control"), clipboard: granted.includes("clipboard") });

    const scheme = window.location.protocol === "https:" ? "wss:" : "ws:";
    const client = new Guacamole.Client(new Guacamole.WebSocketTunnel(`${scheme}//${window.location.host}/ws/v1/gateway/${session.id}`));
    this.client = client;
    const display = client.getDisplay();
    // Without ImageDecoder (an older browser, or a page served over plain HTTP) the library
    // would load pictures from data: addresses, which this console's content rules forbid.
    // Decoding them from memory needs no address at all.
    if (!("ImageDecoder" in window) && "createImageBitmap" in window) {
      display.drawStream = (layer, x, y, stream, mimetype) => {
        const reader = new Guacamole.BlobReader(stream, mimetype);
        reader.onend = () => display.drawBlob(layer, x, y, reader.getBlob());
      };
    }
    display.onresize = () => this.fit();
    client.onerror = (status) => { this.failure = status.message ?? ""; };
    client.onstatechange = (state) => {
      if (state === CONNECTED) this.set({ phase: "connected" });
      if (state === DISCONNECTED) void this.over();
    };
    if (this.state.clipboard) client.onclipboard = (stream, mimetype) => this.receiveText(stream, mimetype);

    const element = display.getElement();
    element.classList.add("remote-display");
    stage.prepend(element);
    if (this.state.control) this.takeInput(stage, element);
    this.observer = new ResizeObserver(() => this.roomChanged());
    this.observer.observe(stage);

    const size = wantedSize(this.room());
    client.connect(`width=${size.width}&height=${size.height}&dpi=96`);
  }

  private room() {
    const box = this.stage?.getBoundingClientRect();
    return { width: box?.width ?? 0, height: box?.height ?? 0 };
  }

  /** Shrinks the remote picture to the room on the page. */
  private fit() {
    const display = this.client?.getDisplay();
    if (!display) return;
    display.scale(fitScale(this.room(), { width: display.getWidth(), height: display.getHeight() }));
  }

  /** The page's room changed: fit the picture now, and ask the remote computer for a screen of the new size. */
  private roomChanged() {
    this.fit();
    window.clearTimeout(this.resizeTimer);
    this.resizeTimer = window.setTimeout(() => {
      if (this.state.phase !== "connected") return;
      const size = wantedSize(this.room());
      this.client?.sendSize(size.width, size.height);
    }, 400);
  }

  private takeInput(stage: HTMLElement, element: HTMLElement) {
    const client = this.client!;
    const mouse = new Guacamole.Mouse(element);
    mouse.onEach(["mousedown", "mousemove", "mouseup"], (e) => {
      // The library keeps the click to itself, so the page gives the screen the keyboard.
      if (e.state.left || e.state.middle || e.state.right) stage.focus({ preventScroll: true });
      client.sendMouseState(e.state, true);
    });
    const touch = new Guacamole.Mouse.Touchscreen(element);
    touch.onEach(["mousedown", "mousemove", "mouseup"], (e) => client.sendMouseState(e.state, true));

    const keyboard = new Guacamole.Keyboard(stage);
    this.keyboard = keyboard;
    keyboard.onkeydown = (keysym) => {
      this.held.add(keysym);
      const keys = [...this.held];
      // Ctrl+Alt+Shift gives the keyboard back to the page. Without a way out, a person who
      // uses only the keyboard could never leave the remote screen.
      if (keys.some(isCtrl) && keys.some(isAlt) && keys.some(isShift)) {
        this.release();
        stage.blur();
        return false;
      }
      client.sendKeyEvent(1, keysym);
      return false;
    };
    keyboard.onkeyup = (keysym) => {
      this.held.delete(keysym);
      client.sendKeyEvent(0, keysym);
    };
    stage.addEventListener("focus", this.focused);
    stage.addEventListener("blur", this.blurred);
  }

  private focused = () => this.set({ typing: true });
  private blurred = () => { this.release(); this.set({ typing: false }); };

  /** Lets go of every key that is down, so none stays pressed on the remote computer. */
  private release() {
    this.keyboard?.reset();
    for (const keysym of this.held) this.client?.sendKeyEvent(0, keysym);
    this.held.clear();
  }

  /** Ctrl+Alt+Delete cannot be typed: the local computer keeps it for itself. */
  sendCtrlAltDelete() {
    if (!this.client || !this.state.control || this.state.phase !== "connected") return;
    for (const keysym of [CTRL, ALT, DELETE]) this.client.sendKeyEvent(1, keysym);
    for (const keysym of [DELETE, ALT, CTRL]) this.client.sendKeyEvent(0, keysym);
  }

  /** Puts text on the remote computer's clipboard. */
  sendText(text: string) {
    if (!this.client || !this.state.clipboard || this.state.phase !== "connected") return;
    const writer = new Guacamole.StringWriter(this.client.createClipboardStream("text/plain"));
    const all = text.slice(0, MAX_TEXT);
    for (let i = 0; i < all.length; i += 4096) writer.sendText(all.slice(i, i + 4096));
    writer.sendEnd();
  }

  private receiveText(stream: Guacamole.InputStream, mimetype: string) {
    if (!mimetype.startsWith("text/")) return;
    const reader = new Guacamole.StringReader(stream);
    let text = "";
    reader.ontext = (piece) => { if (text.length < MAX_TEXT) text += piece; };
    reader.onend = () => {
      // The browser lets a page write its clipboard only at some moments. When it does not,
      // the text waits on the page with a Copy button.
      const write = navigator.clipboard?.writeText(text);
      if (write) write.then(() => this.set({ remoteText: "" }), () => this.set({ remoteText: text }));
      else this.set({ remoteText: text });
    };
  }

  /**
   * The tunnel closed. The server knows why. On an error this side hangs up first, a moment
   * before the server has recorded the reason, so it is asked a few times.
   */
  private async over() {
    if (this.state.phase === "ended") return;
    this.cleanUp();
    let reason = "", detail = "";
    try {
      for (let attempt = 0; attempt < 10 && !reason; attempt++) {
        if (attempt) await new Promise((done) => setTimeout(done, 300));
        const s = await api.get<Session>(`/sessions/${this.session!.id}`);
        reason = s.end_reason ?? "";
        detail = s.end_detail ?? "";
      }
    } catch { /* the page shows the tunnel's own words */ }
    // The person may have left or disconnected while the server was asked.
    if ((this.state.phase as string) === "ended") return;
    this.set({ phase: "ended", reason, detail, message: this.failure, typing: false });
  }

  /** Stops, because the person asked or left the page. */
  end() {
    if (this.stopped) return;
    this.stopped = true;
    const was = this.state.phase;
    this.cleanUp();
    if (this.client) this.client.disconnect();
    // Asked for but not opened yet: the server would wait for this page.
    else if (this.session) void api.post(`/sessions/${this.session.id}/end`).catch(() => {});
    if (was !== "ended") this.set({ phase: "ended", reason: "ended_by_controller", detail: "", typing: false });
  }

  private cleanUp() {
    window.clearTimeout(this.resizeTimer);
    this.observer?.disconnect();
    this.release();
    this.stage?.removeEventListener("focus", this.focused);
    this.stage?.removeEventListener("blur", this.blurred);
    if (this.client) {
      this.client.onstatechange = null;
      this.client.onclipboard = null;
    }
  }
}
