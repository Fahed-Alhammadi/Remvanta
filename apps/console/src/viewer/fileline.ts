// Which way the files take. A session can have two: WebRTC and the tunnel through the server.
// It is chosen at the first message and then stays, so that no file moves from one to the other
// in the middle. When it is cut, what was on its way fails and the next message chooses again.

import { after } from "./clock";
import type { Line } from "./files";

/** How long the first message waits for the better way. */
const PATIENCE = 5000;

export type Way = Line;

export class FileLine implements Line {
  private way?: Way;
  private waiting: string[] = [];
  private stop?: () => void;

  /**
   * `choose` gives the way to take now, or none yet. `waited`: there is no more time, so any way
   * will do. `cut`: all that was on its way is lost.
   */
  constructor(private readonly choose: (waited: boolean) => Way | undefined, private readonly cut: () => void) {}

  get bufferedAmount(): number { return this.way?.bufferedAmount ?? 0; }
  get most(): number { return this.way?.most ?? 0; }
  low(then: () => void) { this.way?.low?.(then); }
  uses(way: Way): boolean { return this.way === way; }

  send(data: string | ArrayBuffer) {
    if (this.way) return this.way.send(data);
    // Bytes only ever follow an answer. Without a way they are the rest of a file that was cut.
    if (typeof data !== "string") return;
    this.waiting.push(data);
    this.stop ??= after(PATIENCE, () => this.look(true));
    this.look();
  }

  /** Something changed: there may be a way now. */
  look(waited = false) {
    if (this.way || !this.waiting.length) return;
    this.way = this.choose(waited);
    if (!this.way && !waited) return;
    this.rest();
    const waiting = this.waiting.splice(0);
    if (!this.way) return this.cut();
    for (const message of waiting) this.way.send(message);
  }

  /** This way is cut. */
  gone(way: Way) {
    if (this.way !== way) return;
    this.way = undefined;
    this.cut();
  }

  close() {
    this.rest();
    this.way = undefined;
    this.waiting = [];
  }

  private rest() {
    this.stop?.();
    this.stop = undefined;
  }
}
