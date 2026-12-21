import { describe, expect, it } from "vitest";
import { RELEASE, chord, keyMessage, keysToSend, pictureBox, pointerMessage, wheelMessage } from "./input";

const box = { left: 100, top: 50, width: 800, height: 400 };
const read = (text: string | null) => JSON.parse(text ?? "null") as Record<string, unknown>;

describe("pointer messages", () => {
  it("gives a move as fractions of the picture", () => {
    expect(read(pointerMessage({ type: "pointermove", button: -1, clientX: 500, clientY: 250 }, box))).toEqual({ t: "move", x: 0.5, y: 0.5 });
    expect(read(pointerMessage({ type: "pointermove", button: -1, clientX: 100, clientY: 50 }, box))).toEqual({ t: "move", x: 0, y: 0 });
    expect(read(pointerMessage({ type: "pointermove", button: -1, clientX: 900, clientY: 450 }, box))).toEqual({ t: "move", x: 1, y: 1 });
  });

  it("keeps a position outside the picture on its edge", () => {
    expect(read(pointerMessage({ type: "pointermove", button: -1, clientX: -40, clientY: 9000 }, box))).toEqual({ t: "move", x: 0, y: 1 });
  });

  it("names the three buttons and says down or up", () => {
    expect(read(pointerMessage({ type: "pointerdown", button: 0, clientX: 300, clientY: 150 }, box))).toEqual({ t: "button", button: "left", down: true, x: 0.25, y: 0.25 });
    expect(read(pointerMessage({ type: "pointerup", button: 2, clientX: 300, clientY: 150 }, box))).toEqual({ t: "button", button: "right", down: false, x: 0.25, y: 0.25 });
    expect(read(pointerMessage({ type: "pointerdown", button: 1, clientX: 300, clientY: 150 }, box))).toMatchObject({ button: "middle" });
  });

  it("sends nothing for a button the contract does not have, a picture with no size, or another event", () => {
    expect(pointerMessage({ type: "pointerdown", button: 3, clientX: 300, clientY: 150 }, box)).toBeNull();
    expect(pointerMessage({ type: "pointermove", button: -1, clientX: 300, clientY: 150 }, { ...box, width: 0 })).toBeNull();
    expect(pointerMessage({ type: "pointerenter", button: -1, clientX: 300, clientY: 150 }, box)).toBeNull();
    expect(pointerMessage({ type: "pointermove", button: -1, clientX: Number.NaN, clientY: 150 }, box)).toBeNull();
  });

  it("never sends more than 512 bytes", () => {
    const text = pointerMessage({ type: "pointerdown", button: 0, clientX: 100 + 800 / 3, clientY: 50 + 400 / 7 }, box) ?? "";
    expect(text.length).toBeLessThan(100);
  });
});

describe("the picture inside its element", () => {
  it("finds the bars beside a picture that is narrower than its element", () => {
    // A 4:3 picture in a 1000 x 300 element is 400 wide, with 300 empty on each side.
    expect(pictureBox({ left: 10, top: 20, width: 1000, height: 300 }, 1600, 1200)).toEqual({ left: 310, top: 20, width: 400, height: 300 });
  });

  it("finds the bars above and below a picture that is wider than its element", () => {
    expect(pictureBox({ left: 0, top: 0, width: 800, height: 800 }, 1920, 960)).toEqual({ left: 0, top: 200, width: 800, height: 400 });
  });

  it("has no size before the first picture", () => {
    expect(pictureBox({ left: 0, top: 0, width: 800, height: 600 }, 0, 0).width).toBe(0);
  });
});

describe("wheel messages", () => {
  it("turns a wheel moved away from the person into a positive dy, in lines", () => {
    expect(read(wheelMessage({ deltaX: 0, deltaY: -3, deltaMode: 1 }))).toEqual({ t: "scroll", dx: 0, dy: 3 });
    expect(read(wheelMessage({ deltaX: 2, deltaY: 0, deltaMode: 1 }))).toEqual({ t: "scroll", dx: -2, dy: 0 });
  });

  it("counts 40 pixels as a line and a page as 20 lines", () => {
    expect(read(wheelMessage({ deltaX: 0, deltaY: 120, deltaMode: 0 }))).toEqual({ t: "scroll", dx: 0, dy: -3 });
    expect(read(wheelMessage({ deltaX: 0, deltaY: 1, deltaMode: 2 }))).toEqual({ t: "scroll", dx: 0, dy: -20 });
  });

  it("stays between -100 and 100", () => {
    expect(read(wheelMessage({ deltaX: -1e9, deltaY: 1e9, deltaMode: 0 }))).toEqual({ t: "scroll", dx: 100, dy: -100 });
  });

  it("sends nothing when nothing moved or the numbers are not numbers", () => {
    expect(wheelMessage({ deltaX: 0, deltaY: 0, deltaMode: 0 })).toBeNull();
    expect(wheelMessage({ deltaX: Number.NaN, deltaY: Number.POSITIVE_INFINITY, deltaMode: 0 })).toBeNull();
  });
});

describe("key messages", () => {
  it("names a key by its code", () => {
    expect(read(keyMessage("KeyA", true))).toEqual({ t: "key", code: "KeyA", down: true });
    expect(read(keyMessage("ShiftLeft", false))).toEqual({ t: "key", code: "ShiftLeft", down: false });
  });

  it("refuses what the contract refuses", () => {
    expect(keyMessage("", true)).toBeNull();
    expect(keyMessage("A".repeat(33), true)).toBeNull();
    expect(keyMessage("../etc", true)).toBeNull();
    expect(keyMessage("Key A", true)).toBeNull();
    expect(keyMessage("Unidentified", true)).toBeNull();
    expect(keyMessage("A".repeat(32), true)).not.toBeNull();
  });

  it("presses a chord in order and lets go in reverse", () => {
    expect(chord(["ControlLeft", "AltLeft", "Delete"]).map((m: string) => read(m))).toEqual([
      { t: "key", code: "ControlLeft", down: true }, { t: "key", code: "AltLeft", down: true }, { t: "key", code: "Delete", down: true },
      { t: "key", code: "Delete", down: false }, { t: "key", code: "AltLeft", down: false }, { t: "key", code: "ControlLeft", down: false },
    ]);
  });

  it("sends no part of a chord with a code it may not send", () => {
    expect(chord(["ControlLeft", "not a key"])).toEqual([]);
  });

  it("has one message that lets go of everything", () => {
    expect(read(RELEASE)).toEqual({ t: "release" });
  });
});

describe("the keys offered in the menu", () => {
  it("leaves Ctrl+Alt+Del out for a Windows computer that runs only the app, which Windows ignores it from", () => {
    expect(keysToSend("windows").map(([label]) => label)).toEqual(["Windows or Command key", "Alt+Tab", "Escape", "Print Screen"]);
    expect(keysToSend("windows", "Windows 10.0.26300").map(([label]) => label)).not.toContain("Ctrl+Alt+Del");
  });

  it("offers it for a Windows computer that runs the Remvanta service, which Windows takes it from", () => {
    expect(keysToSend("windows", "Windows 10.0.26300 (service)")[0]).toEqual(["Ctrl+Alt+Del", ["ControlLeft", "AltLeft", "Delete"]]);
  });

  it("offers it everywhere else", () => {
    for (const platform of ["linux", "macos", ""]) expect(keysToSend(platform)[0], platform).toEqual(["Ctrl+Alt+Del", ["ControlLeft", "AltLeft", "Delete"]]);
  });

  it("offers only keys the contract accepts", () => {
    for (const [label, codes] of keysToSend("linux")) expect(chord(codes).length, label).toBe(codes.length * 2);
  });
});
