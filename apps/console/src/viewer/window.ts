// How much of the files may be on the way through the server, so that they do not stand in front of
// the mouse and the picture. The buffers of the proxy and the server count too, so the other end says
// how much it has read, and when by its own clock. How that changes shows whether something piles up on
// the way there. The two clocks need not agree, and a word that is held up on its way back, behind
// pictures, says nothing about the way there.
//
// The core has the same rule (core/crates/engine/src/window.rs), and both are held to
// contracts/vectors/files-window.json. All times are in ms.
//
// The other end can say what it likes: that makes only this side's files slow or fast, between the
// smallest window and the largest.

/** The window at the start, and the smallest: two pieces, so that one can go while the word about the other comes. */
const FIRST = 64 * 1024;
const LEAST = 16 * 1024;
const MOST = 4 * 1024 * 1024;
/** With less than this above the way the window grows, if half of it was used at least. With more than that it shrinks. */
const CALM = 100;
const PILED = 250;
/** The way is the shortest of so long, and of as long before it. */
const STRETCH = 30_000;
/** The first stretch ends so soon: a file that began behind a picture took the wait for the way. */
const SOON = 2000;

export class FilesWindow {
  size = FIRST;
  /** All bytes that ever went, and that the other end has read. */
  private gone = 0;
  private seen = 0;
  /** Where each frame that is on the way ends, counted as `gone` is, and when it went. */
  private underWay: { end: number; at: number }[] = [];
  /** The shortest way there of this stretch and of the one before, as the other end's clock minus this one's. */
  private way = Infinity;
  private before = Infinity;
  private stretch?: number;
  /**
   * A new stretch begins with the line empty of files, else what stands in it becomes the way, and the window grows
   * on top of it. Until more than so many bytes were read, only the smallest window may be on the way.
   */
  private empties?: number;
  private shrunk = -Infinity;

  /** Whether a frame with so many bytes may go now. One alone always may. */
  room(bytes: number): boolean {
    return this.gone === this.seen || this.gone - this.seen + bytes <= (this.empties === undefined ? this.size : LEAST);
  }

  sent(bytes: number, now: number) {
    this.stretch ??= now + SOON - STRETCH;
    this.gone += bytes;
    this.underWay.push({ end: this.gone, at: now });
  }

  /**
   * The other end has read so many bytes since the beginning, the newest of them `at` this time of its own
   * clock. What cannot be true changes nothing.
   */
  read(bytes: number, at: number, now: number) {
    if (!Number.isSafeInteger(bytes) || !Number.isSafeInteger(at) || at < 0 || bytes <= this.seen || bytes > this.gone) return;
    const place = this.underWay.findIndex((frame) => frame.end >= bytes);
    const newest = this.underWay[place]!;
    this.underWay.splice(0, newest.end === bytes ? place + 1 : place);
    const took = at - newest.at;
    const rest = now - this.stretch!;
    if (rest >= STRETCH) {
      // After a long rest what was before says nothing any more.
      this.before = rest >= 2 * STRETCH ? Infinity : this.way;
      this.way = Infinity;
      this.stretch = now;
      this.empties = this.gone;
    }
    this.way = Math.min(this.way, took);
    const more = took - Math.min(this.way, this.before);
    // Small files that go one after the other leave most of it empty, and so say nothing about the line.
    const used = (this.gone - this.seen) * 2 >= this.size;
    // While the line is being emptied it only shrinks: when it just became slow, the old size would fill it again.
    const grows = used && this.empties === undefined;
    if (this.empties !== undefined && bytes > this.empties) this.empties = undefined;
    if (more < CALM) this.size = grows ? Math.min(MOST, this.size + bytes - this.seen) : this.size;
    // Not before a word can show what the last time did: that takes the way there and back.
    else if (more > PILED && now - this.shrunk >= now - newest.at - more) {
      this.size = Math.max(LEAST, Math.floor((this.size * 7) / 10));
      this.shrunk = now;
    }
    this.seen = bytes;
  }
}
