// When each packet of the computer's sound is heard. It runs where the browser makes its sound
// (sound.worklet.ts), and knows nothing of that, so that it can be tested alone.
//
// A packet's number is its place on the computer's clock: 20 ms each. What is played runs behind
// that clock by the way here and a small reserve. Late packets make the reserve longer, and
// when it was longer than needed for a while, a piece is left out. Where the sound has a gap or a
// jump it fades, so that there is no click.
//
// The browser's output can stand still for a moment. Then every packet has more to spare than it
// needs, and that is seen after about a second: more time went by than was played. When only the line
// changed, both went on alike, and the reserve stays as long as the line needed it.
//
// Everything is counted in frames: one sample of each channel, 48,000 a second.

export const RATE = 48_000;
/** 20 ms. */
export const PACKET = 960;

const ms = (n: number) => (n * RATE) / 1000;
/** How long the first packet waits, and what is left when the reserve is cut. */
const RESERVE = ms(60);
/** What comes a little late is played, and the next ones get so much time more than that. */
const SPARE = ms(10);
/** What comes later than this is left out. */
const LATE = ms(200);
/** When everything came too late for so long, the way has become longer: it begins anew. */
const TOO_LONG = ms(1000);
/** Numbers so far ahead mean another clock. */
const AHEAD = ms(1000);
/** The reserve is looked at so often. It is cut by what the last two times had to spare. */
const LOOK = ms(5000);
/**
 * So often it is asked whether the output stood still. What such a stop took is left out when it is more than this. The
 * browser's clock and that of the sound do not run quite alike, and that is far less in this time.
 */
const GLANCE = ms(500);
const STOOD = ms(60);
/** A sound comes back within this time, and goes away within less: by so much with each frame. */
const FADE = ms(10);
const AWAY = 0.99;

export type Channels = [Float32Array, Float32Array];

export class Reserve {
  private readonly packets = new Map<number, Channels>();
  /** The frame that is played next. Undefined before the first packet. */
  next?: number;
  /** How many frames were played, sound or not. */
  private played = 0;
  /** Since when everything comes too late. */
  private tooLate?: number;
  /** The least time a packet had to spare, now and in the time before, and when that is looked at. */
  private spare = Infinity;
  private spareBefore = Infinity;
  private look = LOOK;
  /**
   * How far the clock is ahead of what was played: the least of now, as the browser asks for several blocks at once, and
   * of the two times before. And the least time that a packet had to spare now.
   */
  private ahead = Infinity;
  private aheadBefore: [number, number] = [Infinity, Infinity];
  private least = Infinity;
  private glance = GLANCE;
  /** How far the sound has come back, and what is left of the one before a gap. */
  private loud = 0;
  private readonly rest: [number, number] = [0, 0];
  private readonly last: [number, number] = [0, 0];

  /** `clock` gives ms, from whenever. It goes on while the output stands still. When somebody sets it, a longer reserve may be cut once too early. */
  constructor(private readonly clock: () => number = Date.now) {}

  get waiting(): number { return this.packets.size; }

  /** Packet `n` came. */
  take(n: number, channels: Channels) {
    this.time();
    const due = n * PACKET;
    if (this.next === undefined || due - this.next > AHEAD) this.begin(due);
    let spare = due - this.next!;
    if (spare < -LATE) {
      this.tooLate ??= this.played;
      if (this.played - this.tooLate < TOO_LONG) return;
      this.begin(due);
      spare = RESERVE;
    } else if (spare < 0) {
      this.next = due - SPARE;
      spare = SPARE;
      this.breaks();
    }
    this.tooLate = undefined;
    this.spare = Math.min(this.spare, spare);
    this.least = Math.min(this.least, spare);
    this.packets.set(n, channels);
  }

  private begin(due: number) {
    this.packets.clear();
    this.next = due - RESERVE;
    this.spare = this.spareBefore = this.least = Infinity;
    this.look = this.played + LOOK;
    this.breaks();
  }

  private time() { this.ahead = Math.min(this.ahead, Math.round(ms(this.clock())) - this.played); }

  /** What follows does not go on from what was heard last. */
  private breaks() {
    if (this.loud > 0) for (const c of [0, 1] as const) this.rest[c] = this.last[c];
    this.loud = 0;
  }

  /** Gives the next frames, as many as there is room for. */
  fill(out: Channels) {
    const frames = out[0].length;
    this.time();
    if (this.played >= this.glance) this.stood();
    if (this.played >= this.look) this.cut();
    for (let i = 0; i < frames; i++) {
      const packet = this.next === undefined ? undefined : this.packets.get(Math.floor(this.next / PACKET));
      if (packet) this.loud = Math.min(1, this.loud + 1 / FADE); else this.breaks();
      for (const c of [0, 1] as const) {
        const sample = (packet ? packet[c][this.next! % PACKET]! * this.loud : 0) + this.rest[c];
        this.rest[c] *= AWAY;
        this.last[c] = sample;
        out[c][i] = sample;
      }
      if (this.next !== undefined) this.next++;
    }
    this.played += frames;
    for (const n of this.packets.keys()) if ((n + 1) * PACKET <= this.next!) this.packets.delete(n);
  }

  /** Leaves out what no packet needed as reserve. */
  private cut() {
    this.look = this.played + LOOK;
    const least = Math.min(this.spare, this.spareBefore);
    [this.spareBefore, this.spare] = [this.spare, Infinity];
    const more = least - RESERVE;
    if (!Number.isFinite(more) || more <= PACKET) return;
    this.spareBefore -= more;
    this.skip(more);
  }

  /** Leaves out what the output did not play while it stood still: each packet has that much more to spare from then on. */
  private stood() {
    this.glance = this.played + GLANCE;
    const more = Math.min(this.ahead - Math.min(...this.aheadBefore), this.least - RESERVE);
    this.aheadBefore = [this.aheadBefore[1], this.ahead];
    // Without a packet it is not known what there is to spare. It is asked again the next time.
    if (this.least !== Infinity && more > STOOD) {
      this.spare = Math.min(this.spare, this.least - more);
      this.skip(more);
      this.aheadBefore = [this.ahead, this.ahead];
    }
    this.ahead = this.least = Infinity;
  }

  private skip(more: number) {
    this.next! += more;
    this.least -= more;
    this.breaks();
  }
}
