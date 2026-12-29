/** What a browser takes as the sign of a person who may hear something. */
export const gestures = ["pointerup", "click", "keydown"] as const;

/**
 * Plays what a computer sends, with its sound when `sound` is on.
 *
 * A browser refuses to start a video with sound on a page nobody has clicked in yet (a reload, a
 * bookmark, a new tab), and leaves the picture black. The picture then starts without sound, and
 * the sound joins at the first click or key. `hushed` says whether it still waits for that.
 * Returns what stops the waiting.
 */
export function play(video: HTMLVideoElement, sound: boolean, hushed: (waits: boolean) => void): () => void {
  let here = true;
  const listen = (on: boolean) => {
    for (const type of gestures) {
      if (on) window.addEventListener(type, loud, true); else window.removeEventListener(type, loud, true);
    }
  };
  const quiet = async (e: unknown) => {
    if (!here || !(e instanceof DOMException) || e.name !== "NotAllowedError" || video.muted) return;
    video.muted = true;
    hushed(true);
    listen(true);
    await video.play()?.catch(() => {});
  };
  async function loud() {
    listen(false);
    video.muted = false;
    try {
      await video.play();
      if (here) hushed(false);
    } catch (e) {
      // Not every key counts as a sign of a person (Escape does not).
      await quiet(e);
    }
  }
  hushed(false);
  video.muted = !sound;
  void video.play()?.catch(quiet);
  return () => { here = false; listen(false); };
}
