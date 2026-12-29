// One computer on the page, over one session or several. A session that broke off is followed
// by a new one, when nobody at the computer has to be asked for it. See reconnect.ts.

import { api } from "../api";
import { finalReason } from "../endtext";
import { after } from "./clock";
import { AGAIN_EVERY, AGAIN_FOR, HELD, LEASE, inTime, interrupted, serverAway, tryAgain } from "./reconnect";
import { idle } from "./session";
import type { Session, SessionState } from "./session";

/** What the tabs of one browser tell each other: signed out, or which computer a tab connects to now. */
type Word = "signed_out" | { computer: string };

const tabs = (userId: string) => new BroadcastChannel(`remvanta.viewer.${userId}`);

/** Ends what this person controls in any tab of this browser. For signing out: the server leaves such sessions open. */
export function endInAllTabs(userId: string) {
  const channel = tabs(userId);
  channel.postMessage("signed_out" satisfies Word);
  channel.close();
}

const place = (computer: string) => `remvanta.left.${computer}`;

/**
 * The session of a page that was closed. A browser does not always send what a page says then (Firefox), and the server
 * takes some seconds to notice: until then it would tell the next page that somebody is connected already.
 */
const left = {
  note: (computer: string, session: string) => localStorage.setItem(place(computer), session),
  read: (computer: string) => localStorage.getItem(place(computer)),
  /** Another page may have noted a newer one meanwhile. That one stays. */
  forget: (computer: string, session: string) => { if (left.read(computer) === session) localStorage.removeItem(place(computer)); },
};

export class Connection {
  /** The session of now. The one before stays here until the next one starts. */
  session?: Session;
  private over = false;
  private state: SessionState = idle;
  /** No new try after this moment. 0 until something broke off. */
  private until = 0;
  /** When the session of now was connected first. */
  private since = 0;
  private rest?: () => void;
  /** The session that broke off, until the server has said how it ended. */
  private broken = "";
  private readonly tabs: BroadcastChannel;

  /** `make` gives a new session. `again`: it takes the place of one that broke off. */
  constructor(
    userId: string, private readonly computer: string, private readonly make: (onChange: (state: SessionState) => void, again: boolean) => Session,
    private readonly onChange: (state: SessionState) => void,
  ) {
    // A computer has one session at a time, so two tabs would take it from each other for ever, each
    // coming back by itself. The tab where a person connected to it last has it.
    this.tabs = tabs(userId);
    this.tabs.onmessage = (event: MessageEvent) => { 
      const word = event.data as Word;
      if (word === "signed_out") this.end("signed_out");
      else if (typeof word === "object" && word?.computer === this.computer) this.end("other_tab");
    };
  }

  start() {
    this.tabs.postMessage({ computer: this.computer } satisfies Word);
    const before = left.read(this.computer);
    if (!before) return this.open(false);
    // The note stays until the server has answered: this page may be loaded again before that, and the request is lost then.
    // No answer, or that it is over already: both leave the last word to the new request.
    void inTime(api.post(`/sessions/${before}/end`))
      .then(() => left.forget(this.computer, before), (error: unknown) => { if (!serverAway(error)) left.forget(this.computer, before); })
      .then(() => { if (!this.over) this.open(false); });
  }

  /** Ends it for good, also while the page waits to connect again. `closing`: the page goes away. */
  end(reason = "ended_by_controller", closing = false) {
    if (this.over) return;
    const session = this.broken || this.state.id;
    if (closing && session) left.note(this.computer, session);
    this.session?.end(reason, closing);
    // Between two sessions there is none that could say so.
    if (!this.over) this.stop({ ...this.state, phase: "ended", again: false, reason, message: "", refusal: "" });
  }

  private set(state: SessionState) {
    this.state = state;
    this.onChange(state);
  }

  private stop(state: SessionState) {
    this.over = true;
    this.rest?.();
    this.tabs.close();
    this.set(state);
  }

  private open(again: boolean) {
    this.since = 0;
    const session: Session = this.make((state) => { if (this.session === session && !this.over) this.changed(session, state); }, again);
    this.session = session;
    // A request that hangs, or a computer that slept meanwhile, must not start a session long after the interruption.
    if (again) this.rest = after(this.until - Date.now(), () => { if (this.session === session && this.late()) session.end("connection_lost"); });
    void session.start();
  }

  /** The time for new tries is over, and this one is not connected yet. */
  private late(): boolean {
    return this.until > 0 && !this.since && Date.now() >= this.until;
  }

  private changed(session: Session, state: SessionState) {
    if (state.phase !== "ended") {
      if (this.late()) return session.end("connection_lost");
      if (state.phase === "connected") this.since ||= Date.now();
      return this.set({ ...state, again: !this.since && this.until > 0 });
    }
    this.rest?.();
    const now = Date.now();
    let wait = AGAIN_EVERY;
    if (this.since) {
      // Never when a person was asked: a question would come up at that computer by itself.
      if (!state.unattended || !interrupted(state.reason)) return this.stop(state);
      // One that breaks off again and again does not get the full time each time.
      // It counts from the server's last word: after a long sleep a computer is not shown again by itself.
      if (!this.until || now - this.since >= HELD) this.until = now + Math.min(AGAIN_FOR, LEASE + AGAIN_FOR - session.silentFor());
      wait = 0;
    } else if (!this.until || !tryAgain(state.reason, session.failure)) {
      return this.stop(state);
    }
    if (now + wait >= this.until) return this.stop(state);
    this.set({ ...idle, peerName: state.peerName || this.state.peerName, unattended: true, again: true });
    void this.next(state, wait);
  }

  /** The old session is ended first: a computer has one at a time, and this one may still be open on the server. */
  private async next(old: SessionState, wait: number) {
    if (old.id) this.broken = old.id;
    // The server's word about the session that broke off comes first: somebody at the computer may have ended it
    // while this page heard nothing. Until the server has answered there is no new session.
    if (this.broken) {
      const said = await inTime(api.post<{ end_reason?: string; end_detail?: string }>(`/sessions/${this.broken}/end`))
        .catch((error: unknown) => (serverAway(error) ? undefined : {} as { end_reason?: string; end_detail?: string }));
      if (this.over) return;
      if (!said) {
        this.rest = after(AGAIN_EVERY, () => { if (Date.now() < this.until) void this.next(old, 0); else this.stop(old); });
        return;
      }
      this.broken = "";
      const reason = finalReason(said.end_reason, said.end_detail);
      if (reason && reason !== "ended_by_controller" && !interrupted(reason)) return this.stop({ ...old, reason });
    }
    // Looked at again when it is time: this computer may have slept while it waited.
    this.rest = after(wait, () => { if (Date.now() < this.until) this.open(true); else this.stop(old); });
  }
}
