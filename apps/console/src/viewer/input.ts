// What the person does with the mouse and the keyboard, as the messages of
// contracts/control.md. Everything here is pure: the page gives it an event and sends
// what comes back, or nothing when it comes back null.

export interface Box { left: number; top: number; width: number; height: number }

const BUTTONS = ["left", "middle", "right"] as const;
const KEY_CODE = /^[A-Za-z0-9]{1,32}$/;

/** Lets go of every key and button on the computer. */
export const RELEASE = JSON.stringify({ t: "release" });

const unit = (value: number) => Math.min(1, Math.max(0, value));
// Six digits place the pointer within a pixel on any screen and keep the message short.
const short = (value: number) => Math.round(value * 1e6) / 1e6;

/**
 * Where the picture is inside its element. The element keeps the picture's shape and
 * leaves bars beside or above it; a position must be counted from the picture.
 */
export function pictureBox(element: Box, pictureWidth: number, pictureHeight: number): Box {
  if (!(pictureWidth > 0) || !(pictureHeight > 0) || !(element.width > 0) || !(element.height > 0)) return { left: element.left, top: element.top, width: 0, height: 0 };
  const scale = Math.min(element.width / pictureWidth, element.height / pictureHeight);
  const width = pictureWidth * scale;
  const height = pictureHeight * scale;
  return { left: element.left + (element.width - width) / 2, top: element.top + (element.height - height) / 2, width, height };
}

/** A pointer event as `move` or `button`. A position outside the picture counts as its edge. */
export function pointerMessage(event: { type: string; button: number; clientX: number; clientY: number }, box: Box): string | null {
  if (!(box.width > 0) || !(box.height > 0) || !Number.isFinite(event.clientX) || !Number.isFinite(event.clientY)) return null;
  const x = short(unit((event.clientX - box.left) / box.width));
  const y = short(unit((event.clientY - box.top) / box.height));
  if (event.type === "pointermove") return JSON.stringify({ t: "move", x, y });
  if (event.type !== "pointerdown" && event.type !== "pointerup") return null;
  const button = BUTTONS[event.button];
  return button ? JSON.stringify({ t: "button", button, down: event.type === "pointerdown", x, y }) : null;
}

/** A wheel event as `scroll`, in lines. The browser counts the other way round on both axes. */
export function wheelMessage(event: { deltaX: number; deltaY: number; deltaMode: number }): string | null {
  // 0: pixels, 1: lines, 2: pages.
  const perUnit = event.deltaMode === 1 ? 1 : event.deltaMode === 2 ? 20 : 1 / 40;
  const lines = (delta: number) => (Number.isFinite(delta) ? short(Math.min(100, Math.max(-100, -delta * perUnit))) + 0 : 0);
  const dx = lines(event.deltaX);
  const dy = lines(event.deltaY);
  return dx === 0 && dy === 0 ? null : JSON.stringify({ t: "scroll", dx, dy });
}

/** A physical key by its `code`. Null for a key the browser cannot name or the contract refuses. */
export function keyMessage(code: string, down: boolean): string | null {
  return KEY_CODE.test(code) && code !== "Unidentified" ? JSON.stringify({ t: "key", code, down }) : null;
}

const SEND_KEYS: [string, string[]][] = [
  ["Ctrl+Alt+Del", ["ControlLeft", "AltLeft", "Delete"]],
  ["Windows or Command key", ["MetaLeft"]],
  ["Alt+Tab", ["AltLeft", "Tab"]],
  ["Escape", ["Escape"]],
  ["Print Screen", ["PrintScreen"]],
];

/**
 * The keys the toolbar offers for a computer of that system: the ones a browser keeps for
 * itself. Windows takes Ctrl+Alt+Del only from a system service, never from an app, so it
 * is offered for a Windows computer only when the Remvanta service runs there. Such a
 * computer says so at the end of its system's name (`system`, the device's `os_version`).
 */
export function keysToSend(platform: string, system = ""): [string, string[]][] {
  const takesIt = platform !== "windows" || system.endsWith(SERVICE_MARK);
  return SEND_KEYS.filter(([label]) => takesIt || label !== "Ctrl+Alt+Del");
}

/** The end of the system's name of a Windows computer that the Remvanta service hosts. */
export const SERVICE_MARK = " (service)";

/** Several keys at once, as the toolbar sends them: down in order, up in reverse. */
export function chord(codes: string[]): string[] {
  const down = codes.map((code) => keyMessage(code, true));
  const up = [...codes].reverse().map((code) => keyMessage(code, false));
  const all = [...down, ...up];
  return all.every((message): message is string => message !== null) ? all : [];
}
