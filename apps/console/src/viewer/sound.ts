// The sound that comes through the server: Opus, 20 ms in each packet (contracts/control.md),
// decoded with WebCodecs and played by a worklet, which decides when each packet is heard
// (reserve.ts). Sound that comes over WebRTC never passes here: the video element plays that.

import { after } from "./clock";
import { gestures } from "./playback";
import type { Bytes } from "./protocol";
import { PACKET, RATE } from "./reserve";
import type { Channels } from "./reserve";
import worklet from "./sound.worklet.ts?worker&url";

const FORMAT = { codec: "opus", sampleRate: RATE, numberOfChannels: 2 };
/** The number in front of each packet. */
const HEAD = 4;
/** No packet of 20 ms is longer. */
const MOST = 1276;
/** The time in a packet, in microseconds. */
const TIME = 20_000;
/** So many packets may wait for the decoder: a second. A Linux computer sends half a second at once. */
const QUEUE = 50;
/** So many packets in a row that cannot be played, and there is no sound. */
const HOPELESS = 10;
/** A browser needs a moment to start its sound, also when it may. */
const MOMENT = 500;
/** When it has not started so long after a click, there is nothing to play it on: a computer without any sound output, in Firefox. */
const HOPE = 5000;

/** Whether this browser can play such sound. */
export async function canPlaySound(): Promise<boolean> {
  if (typeof AudioDecoder === "undefined" || typeof EncodedAudioChunk === "undefined" || typeof AudioWorkletNode === "undefined") return false;
  try {
    return (await AudioDecoder.isConfigSupported(FORMAT)).supported === true;
  } catch {
    return false;
  }
}

export interface SoundEvents {
  /** Whether the browser holds the sound back until somebody clicks on the page. */
  hushed(waits: boolean): void;
  /** It is heard from now on: the player is there, and the browser lets it play. Said once. */
  ready(): void;
  /** It cannot be played after all. */
  broken(): void;
}

/** Plays what comes on one tunnel. */
export class Sound {
  /** Set once packets can be played. */
  ready = false;
  private readonly context = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
  private node?: AudioWorkletNode;
  private decoder?: AudioDecoder;
  private over = false;
  /**
   * The numbers of the packets in the decoder. Each comes out as one piece, in turn. The time on a piece is
   * of no use: Chrome counts it on from the first packet, also over a gap.
   */
  private inside: number[] = [];
  /** The number of the last packet. */
  private last = 0;
  /** How many could not be played since the last one that could. */
  private failed = 0;
  private waiting?: () => void;
  private hoping?: () => void;

  constructor(private readonly on: SoundEvents) {
    this.context.onstatechange = () => this.looked();
    this.looked();
    void this.prepare();
  }

  private async prepare() {
    try {
      await this.context.audioWorklet.addModule(worklet);
      if (this.over) return;
      this.node = new AudioWorkletNode(this.context, "remvanta-sound", { numberOfInputs: 0, outputChannelCount: [2] });
      this.node.connect(this.context.destination);
    } catch {
      if (!this.over) this.on.broken();
      return;
    }
    this.begin();
  }

  private begin() {
    if (this.ready || !this.node || this.context.state !== "running") return;
    this.ready = true;
    this.on.ready();
  }

  /** The content of one frame. Throws at what an honest computer does not send. */
  packet(content: Bytes) {
    if (content.length <= HEAD || content.length > HEAD + MOST) throw new Error("a packet of a wrong size");
    const n = new DataView(content.buffer, content.byteOffset).getUint32(0);
    if (n <= this.last) throw new Error("not the next packet");
    this.last = n;
    // What cannot be heard now is not kept for later.
    if (this.over || !this.node || this.context.state !== "running" || this.failed >= HOPELESS) return;
    try {
      const decoder = this.decoder ??= this.open();
      if (decoder.decodeQueueSize > QUEUE) return;
      this.inside.push(n);
      decoder.decode(new EncodedAudioChunk({ type: "key", timestamp: n * TIME, data: content.subarray(HEAD) }));
    } catch {
      this.fail();
    }
  }

  private open(): AudioDecoder {
    const decoder: AudioDecoder = new AudioDecoder({
      output: (data) => { if (this.decoder === decoder) this.play(data); data.close(); },
      error: () => { if (this.decoder === decoder) this.fail(); },
    });
    decoder.configure(FORMAT);
    return decoder;
  }

  private play(data: AudioData) {
    const n = this.inside.shift();
    if (n === undefined) return;
    // A packet says itself how much time it holds. The decoder stays: some give less for their first packet.
    if (data.numberOfFrames !== PACKET || data.numberOfChannels !== 2 || data.sampleRate !== RATE) return this.missed();
    this.failed = 0;
    const channels: Channels = [new Float32Array(PACKET), new Float32Array(PACKET)];
    channels.forEach((channel, planeIndex) => data.copyTo(channel, { planeIndex, format: "f32-planar" }));
    this.node?.port.postMessage({ n, channels }, channels.map((channel) => channel.buffer));
  }

  private fail() {
    this.leave();
    this.missed();
  }

  private missed() {
    if (++this.failed === HOPELESS) this.on.broken();
  }

  private leave() {
    const decoder = this.decoder;
    this.decoder = undefined;
    this.inside = [];
    if (decoder && decoder.state !== "closed") decoder.close();
  }

  /** The browser starts sound only after a click or a key on the page. Not every key counts. */
  private looked() {
    if (this.over) return;
    if (this.context.state === "running") {
      this.hoping?.();
      this.hoping = undefined;
      this.hush(false);
      return this.begin();
    }
    this.waiting ??= after(MOMENT, () => this.hush(true));
    this.touched();
  }

  private hush(waits: boolean) {
    this.waiting?.();
    this.waiting = undefined;
    for (const type of gestures) {
      if (waits) window.addEventListener(type, this.touched, true); else window.removeEventListener(type, this.touched, true);
    }
    this.on.hushed(waits);
  }

  private touched = () => {
    void this.context.resume().catch(() => undefined);
    // Only a click or a key that counts for the browser.
    if (navigator.userActivation?.hasBeenActive) this.hoping ??= after(HOPE, () => this.on.broken());
  };

  close() {
    if (this.over) return;
    this.hush(false);
    this.hoping?.();
    this.over = true;
    this.leave();
    this.node?.disconnect();
    void this.context.close().catch(() => undefined);
  }
}
