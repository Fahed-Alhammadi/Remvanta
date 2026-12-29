// For tests: what is the pitch of a sound?

/** Counts how often it goes from below zero to above. For a steady tone that is its pitch, in whole Hz. */
export function measure(samples: Float32Array, rate: number): number {
  let [ups, first, last] = [0, 0, 0];
  for (let i = 1; i < samples.length; i++) {
    if (samples[i - 1]! >= 0 || samples[i]! < 0) continue;
    if (!ups++) first = i;
    last = i;
  }
  return ups > 1 ? Math.round(((ups - 1) * rate) / (last - first)) : 0;
}
