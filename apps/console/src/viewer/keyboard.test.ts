import { afterEach, expect, it, vi } from "vitest";
import { lockKeyboard, unlockKeyboard } from "./keyboard";

afterEach(() => vi.unstubAllGlobals());

it("asks for the browser's own keys, and gives them back", async () => {
  const keyboard = { lock: vi.fn(async () => {}), unlock: vi.fn() };
  vi.stubGlobal("navigator", { keyboard });
  expect(await lockKeyboard()).toBe(true);
  expect(keyboard.lock).toHaveBeenCalledWith();
  unlockKeyboard();
  expect(keyboard.unlock).toHaveBeenCalledOnce();
});

it("does without them where the browser has no such thing or says no", async () => {
  vi.stubGlobal("navigator", {});
  expect(await lockKeyboard()).toBe(false);
  expect(() => unlockKeyboard()).not.toThrow();
  vi.stubGlobal("navigator", { keyboard: { lock: async () => { throw new Error("no"); } } });
  expect(await lockKeyboard()).toBe(false);
});
