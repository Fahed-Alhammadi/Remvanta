// Plays the computer's sound, in the browser's own sound thread. It is a file of its own because a
// worklet has to be, and the page's security rules allow none made from text.

import { Reserve } from "./reserve";
import type { Channels } from "./reserve";

// TypeScript knows the page's side of this only.
declare class AudioWorkletProcessor { readonly port: MessagePort }
declare function registerProcessor(name: string, processor: new () => AudioWorkletProcessor): void;

registerProcessor("remvanta-sound", class extends AudioWorkletProcessor {
  private readonly reserve = new Reserve();

  constructor() {
    super();
    this.port.onmessage = (event: MessageEvent<{ n: number; channels: Channels }>) => this.reserve.take(event.data.n, event.data.channels);
  }

  process(_: Float32Array[][], outputs: Float32Array[][]): boolean {
    const [left, right] = outputs[0]!;
    if (left && right) this.reserve.fill([left, right]);
    return true;
  }
});
