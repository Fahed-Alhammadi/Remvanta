// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { play } from "./playback";

/** A video in a browser that refuses sound until `touched`, as Chrome does. */
function strict() {
  const browser = { touched: false, playing: false, waits: false };
  const video = document.createElement("video");
  video.play = async () => {
    if (!video.muted && !browser.touched) { browser.playing = false; throw new DOMException("no", "NotAllowedError"); }
    browser.playing = true;
  };
  return { browser, video };
}
const settle = () => new Promise((r) => setTimeout(r));
let stop = () => {};
afterEach(() => stop());

it("shows the picture without sound until somebody clicks, then the sound joins", async () => {
  const { browser, video } = strict();
  stop = play(video, true, (w) => { browser.waits = w; });
  await settle();
  expect([browser.playing, video.muted, browser.waits]).toEqual([true, true, true]);
  // A key that the browser does not count changes nothing, and the next one is still heard.
  window.dispatchEvent(new Event("keydown"));
  await settle();
  expect([browser.playing, video.muted, browser.waits]).toEqual([true, true, true]);
  browser.touched = true;
  window.dispatchEvent(new Event("pointerup"));
  await settle();
  expect([browser.playing, video.muted, browser.waits]).toEqual([true, false, false]);
});

it("plays with sound at once where the browser allows it, and never unmutes when sound is off", async () => {
  const { browser, video } = strict();
  browser.touched = true;
  stop = play(video, true, (w) => { browser.waits = w; });
  await settle();
  expect([browser.playing, video.muted, browser.waits]).toEqual([true, false, false]);
  stop();
  stop = play(video, false, (w) => { browser.waits = w; });
  window.dispatchEvent(new Event("click"));
  await settle();
  expect([browser.playing, video.muted, browser.waits]).toEqual([true, true, false]);
});

it("stops waiting when the session is over", async () => {
  const { browser, video } = strict();
  const waits = vi.fn();
  stop = play(video, true, waits);
  await settle();
  stop();
  browser.touched = true;
  window.dispatchEvent(new Event("click"));
  await settle();
  expect(video.muted).toBe(true);
  expect(waits).toHaveBeenLastCalledWith(true);
});
