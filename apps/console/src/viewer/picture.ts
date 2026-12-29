// The picture that comes through the server: H.264 in the Annex B form, cut into frames of the
// tunnel (contracts/control.md), decoded with WebCodecs and drawn on a canvas. A picture that
// comes over WebRTC never passes here: the browser shows that itself, in a video.

import { after } from "./clock";
import { toHex } from "./protocol";
import type { Bytes } from "./protocol";

const LAST = 1;
const WHOLE = 2;
/** The flags and the picture's number in front of each piece. */
const HEAD = 5;
/** No honest picture is as large as this. */
const MOST = 16 * 1024 * 1024;
/** The wait before a whole picture is asked for again when the last one broke the decoder too. */
const PAUSE = 1000;
/** When pictures arrive and none is shown for so long, a whole one is asked for. The time doubles with each, up to the longest. */
const UNSHOWN = 2000;
const PATIENCE = 32_000;

/** `ack`: picture n was shown. `key`: send a whole picture; n is the last one that arrived, shown or not. */
export type PictureWord = { t: "ack" | "key"; n: number };

/** Whether this browser can show such pictures: what the computer's encoder makes, at the size it makes. */
export async function canDecode(): Promise<boolean> {
  if (typeof VideoDecoder === "undefined" || typeof EncodedVideoChunk === "undefined") return false;
  try {
    return (await VideoDecoder.isConfigSupported({ codec: "avc1.42E028", codedWidth: 1920, codedHeight: 1080 })).supported === true;
  } catch {
    return false;
  }
}

/** The stream's description of itself (its SPS), which stands in every whole picture, and the name of its format. */
export function streamOf(data: Bytes): { codec: string; description: string } | undefined {
  const start = (from: number) => {
    for (let i = from; i + 3 < data.length; i++) if (data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 1) return i;
    return -1;
  };
  for (let at = start(0); at >= 0; at = start(at + 3)) {
    if ((data[at + 3]! & 0x1f) !== 7) continue;
    const next = start(at + 3);
    const description = toHex(data.subarray(at + 3, next < 0 ? data.length : next));
    return description.length < 8 ? undefined : { codec: `avc1.${description.slice(2, 8)}`, description };
  }
  return undefined;
}

export class Picture {
  private decoder?: VideoDecoder;
  /** The description the decoder was set up with. */
  private description = "";
  /** The number of the last picture that arrived whole, shown or not. */
  private arrived = 0;
  private pieces: Bytes[] = [];
  private size = 0;
  private whole = false;
  /** Pictures are shown: they come this way now. */
  private wanted = false;
  /** All others are thrown away until a whole picture comes. */
  private waits = true;
  /** How often the decoder broke since the last picture that was shown. */
  private broken = 0;
  private asking?: ReturnType<typeof setTimeout>;
  /** Runs while the last picture that arrived is not shown: what stops it, and how long it waits. */
  private unshown?: () => void;
  private patience = UNSHOWN;
  /** It asked because of that, and this decoder has shown nothing since. */
  private asked = false;
  /** The pictures in the decoder, oldest first, and when each came. */
  private inside: { n: number; at: number }[] = [];

  constructor(
    private readonly canvas: () => HTMLCanvasElement | null,
    private readonly say: (word: PictureWord) => void,
    private readonly shown: () => void,
  ) {
    document.addEventListener("visibilitychange", this.looked);
  }

  /** A new tunnel: numbers begin again, and it starts with a whole picture. */
  begin() {
    this.drop();
    this.calm();
    this.patience = UNSHOWN;
    this.arrived = this.size = 0;
    this.pieces = [];
  }

  /** Whether the pictures come this way now. The computer starts again with a whole one by itself. */
  follow(on: boolean) {
    this.drop();
    this.calm();
    this.wanted = on;
  }

  /** The content of one frame. Throws at what an honest computer does not send. */
  piece(content: Bytes) {
    if (content.length < HEAD) throw new Error("a piece without a head");
    const n = new DataView(content.buffer, content.byteOffset).getUint32(1);
    if (n !== this.arrived + 1) throw new Error("not the next picture");
    if (!this.pieces.length) this.whole = (content[0]! & WHOLE) !== 0;
    this.pieces.push(content.subarray(HEAD));
    this.size += content.length - HEAD;
    const last = (content[0]! & LAST) !== 0;
    // Empty pieces add nothing to the size, so they would be counted by nobody.
    if (this.size > MOST || (!last && content.length === HEAD)) throw new Error("a picture without an end");
    if (!last) return;

    const data = new Uint8Array(this.size);
    let at = 0;
    for (const piece of this.pieces) { data.set(piece, at); at += piece.length; }
    this.pieces = [];
    this.size = 0;
    this.arrived = n;
    if (!this.wanted || document.visibilityState === "hidden") return;
    // The computer stops when it hears nothing, and only this side knows that something is missing.
    this.wait();
    if (this.waits && !this.whole) return;
    this.decode(n, data);
  }

  /** Leaves nothing of it on the page. */
  close() {
    document.removeEventListener("visibilitychange", this.looked);
    this.follow(false);
    const canvas = this.canvas();
    if (canvas) canvas.width = canvas.height = 0;
  }

  private decode(n: number, data: Bytes) {
    try {
      if (this.whole) {
        // What was to be asked for is here.
        clearTimeout(this.asking);
        this.prepare(data);
      }
      this.waits = false;
      this.inside.push({ n, at: performance.now() });
      // The number travels as the time: it comes back with the picture.
      this.decoder!.decode(new EncodedVideoChunk({ type: this.whole ? "key" : "delta", timestamp: n, data }));
    } catch {
      this.fail();
    }
  }

  /** Sets the decoder up for a whole picture, when there is none or the pictures have another size now. */
  private prepare(data: Bytes) {
    const stream = streamOf(data);
    if (!stream) throw new Error("a whole picture that does not say what it is");
    if (this.decoder && this.description === stream.description) return;
    if (!this.decoder) {
      // What comes late, from a decoder that was left, is not shown.
      const decoder: VideoDecoder = new VideoDecoder({
        output: (frame) => { if (this.decoder === decoder) this.draw(frame); else frame.close(); },
        error: () => { if (this.decoder === decoder) this.fail(); },
      });
      this.decoder = decoder;
    }
    this.description = stream.description;
    this.decoder.configure({
      codec: stream.codec, optimizeForLatency: true,
      // When it broke, the next try is without the graphics card.
      ...(this.broken % 2 ? { hardwareAcceleration: "prefer-software" } : {}),
    });
  }

  private draw(frame: VideoFrame) {
    const { timestamp, displayWidth: width, displayHeight: height } = frame;
    const came = this.inside.find((p) => p.n === timestamp)?.at;
    this.inside = this.inside.filter((p) => p.n > timestamp);
    const canvas = this.canvas();
    const context = canvas?.getContext("2d", { alpha: false });
    if (canvas && context) {
      if (canvas.width !== width || canvas.height !== height) { canvas.width = width; canvas.height = height; }
      context.drawImage(frame, 0, 0, width, height);
    }
    frame.close();
    if (!canvas || !context) return;
    this.broken = 0;
    this.calm();
    this.asked = false;
    // When it took longer, this browser is slow, and more whole pictures would make it slower.
    if (came !== undefined && performance.now() - came < UNSHOWN) this.patience = UNSHOWN;
    if (timestamp < this.arrived) this.wait();
    this.say({ t: "ack", n: timestamp });
    this.shown();
  }

  /** The decoder broke. It asks once: until a whole picture came, all others are thrown away. */
  private fail() {
    this.drop();
    const again = this.broken++ > 0;
    if (again) this.asking = setTimeout(() => this.ask(), PAUSE);
    else this.ask();
  }

  private ask() { this.say({ t: "key", n: this.arrived }); }

  /** A tab in the background shows nothing: the computer stops when no answer comes. */
  private looked = () => {
    if (document.visibilityState === "hidden") {
      this.drop();
      this.calm();
    } else if (this.wanted) this.ask();
  };

  private wait() {
    this.unshown ??= after(this.patience, () => {
      this.unshown = undefined;
      // It asked before, and the decoder still keeps what it has: it is stuck without saying so.
      if (this.asked && this.inside[0] && performance.now() - this.inside[0].at >= UNSHOWN) {
        this.broken++;
        this.drop();
      }
      this.asked = true;
      this.patience = Math.min(2 * this.patience, PATIENCE);
      this.ask();
      this.wait();
    });
  }

  private calm() {
    this.unshown?.();
    this.unshown = undefined;
  }

  private drop() {
    clearTimeout(this.asking);
    const decoder = this.decoder;
    this.decoder = undefined;
    this.inside = [];
    this.asked = false;
    this.waits = true;
    if (decoder && decoder.state !== "closed") decoder.close();
  }
}
