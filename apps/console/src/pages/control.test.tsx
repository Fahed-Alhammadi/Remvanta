// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Device, User } from "../api";
import { Session } from "../session";
import type { SessionContext } from "../session";
import type { SessionState } from "../viewer/session";
import { ControlDevice } from "./control";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** Stands in for a session with a computer: the test says what happens to it. */
interface Fake { tell(change: Partial<SessionState>): void; ended: string; again: boolean }
const made = vi.hoisted(() => [] as Fake[]);
vi.mock("../viewer/session", async (original) => {
  const real = await original<typeof import("../viewer/session")>();
  class FakeSession implements Fake {
    ended = "";
    private state = real.idle;
    constructor(_user: string, _host: string, _want: string[], private readonly change: (s: SessionState) => void, _save: unknown, readonly again: boolean) { made.push(this); }
    async start() {}
    tell(change: Partial<SessionState>) { this.state = { ...this.state, ...change }; this.change(this.state); }
    end(reason = "ended_by_controller") { if (this.state.phase === "ended") return; this.ended = reason; this.tell({ phase: "ended", reason, stream: undefined }); }
    silentFor() { return 0; }
    input() {}
    release() {}
  }
  return { ...real, Session: FakeSession };
});

let root: Root;
let box: HTMLElement;
let shown: Element | null;
const keyboard = { lock: vi.fn(async () => {}), unlock: vi.fn() };
const device = { id: "d", name: "Den PC", platform: "windows", connection: "app", control_from_browser: true, unattended_enabled: true, unattended_allowed: true, capabilities: ["view", "control"] } as unknown as Device;
const context = { user: { id: "u", role: "owner" } as User } as SessionContext;
const button = (name: string) => [...box.querySelectorAll("button")].find((b) => b.textContent === name);
const show = (element: Element | null) => { shown = element; document.dispatchEvent(new Event("fullscreenchange")); };
const connect = () => act(async () => made.at(-1)!.tell({ id: "s", phase: "connected", unattended: true, control: true, clipboard: true, files: true, trust: "verified", route: "direct", stream: {} as MediaStream }));

beforeEach(async () => {
  made.length = 0; shown = null; keyboard.lock.mockClear(); keyboard.unlock.mockClear();
  vi.stubGlobal("fetch", async () => new Response("{}"));
  vi.stubGlobal("BroadcastChannel", class { postMessage() {} close() {} });
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v) });
  Object.defineProperty(navigator, "keyboard", { value: keyboard, configurable: true });
  Object.defineProperty(document, "fullscreenElement", { get: () => shown, configurable: true });
  Object.assign(document, { exitFullscreen: async () => show(null) });
  Object.assign(HTMLElement.prototype, { requestFullscreen: async function (this: Element) { show(this); } });
  box = document.body.appendChild(document.createElement("div"));
  root = createRoot(box);
  await act(async () => root.render(<Session.Provider value={context}><ControlDevice id="d" device={device} /></Session.Provider>));
});
afterEach(async () => { await act(async () => root.unmount()); box.remove(); vi.unstubAllGlobals(); });

it("full screen takes the bar along, with the browser's own keys while typing", async () => {
  await connect();
  await act(async () => button("Full screen")!.click());
  const panel = shown as HTMLElement;
  expect(panel.getAttribute("aria-label")).toBe("The computer's screen");
  // The bar has the keys, Disconnect and the way out, and nothing else to press.
  expect([...panel.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Encrypted · Verified device", "Disconnect", "Leave full screen"]);
  expect(panel.querySelector("[aria-label='Send keys']")).not.toBeNull();
  const stage = panel.querySelector<HTMLElement>(".stage")!;
  expect(document.activeElement).toBe(stage);
  expect(keyboard.lock).toHaveBeenCalledOnce();
  expect(panel.textContent).toContain("Hold Escape to leave full screen.");

  // Another window takes the keyboard: the person has all keys again.
  await act(async () => stage.blur());
  expect(keyboard.unlock).toHaveBeenCalledOnce();
  expect(panel.textContent).not.toContain("Hold Escape");
  await act(async () => stage.focus());
  expect(keyboard.lock).toHaveBeenCalledTimes(2);

  await act(async () => button("Leave full screen")!.click());
  expect(keyboard.unlock).toHaveBeenCalledTimes(2);
  expect(box.querySelector("[aria-label='Clipboard']")).not.toBeNull();
  expect(made[0]!.ended).toBe("");
});

it("says that the server is away, and connects again without leaving full screen", async () => {
  await connect();
  await act(async () => button("Full screen")!.click());
  await act(async () => made[0]!.tell({ server: "away" }));
  expect(box.textContent).toContain("Server away, reconnecting");
  await act(async () => { made[0]!.tell({ phase: "ended", reason: "connection_lost", server: "" }); });
  expect(box.querySelector("h2")!.textContent).toBe("Connecting again");
  expect(box.textContent).toContain("The connection was interrupted.");
  expect(shown).not.toBeNull();
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  expect(made.map((m) => m.again)).toEqual([false, true]);
  await connect();
  expect(button("Disconnect")).toBeDefined();
  expect(box.textContent).not.toContain("Connecting again");
});

it("a session that breaks off while the person types leaves no button under the next key, and gives the keyboard back", async () => {
  await connect();
  const stage = box.querySelector<HTMLElement>(".stage")!;
  const typing = () => box.textContent!.includes("Your keyboard is on that computer");
  await act(async () => stage.focus());
  expect(typing()).toBe(true);
  await act(async () => { made[0]!.tell({ phase: "ended", reason: "connection_lost", stream: undefined }); });
  expect(button("Stop")).toBeDefined();
  expect(typing()).toBe(false);
  // Without a tabindex the browser would drop the focus.
  expect(stage.getAttribute("tabindex")).toBe("-1");
  expect(document.activeElement).toBe(stage);
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  await connect();
  expect(typing()).toBe(true);

  // Taken back by the person, it lands on Disconnect as before.
  await act(async () => stage.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", code: "ShiftLeft", ctrlKey: true, altKey: true, shiftKey: true, bubbles: true })));
  expect(document.activeElement).toBe(button("Disconnect"));
});

it("does not take the keyboard for a new session when the person went elsewhere", async () => {
  await connect();
  const stage = box.querySelector<HTMLElement>(".stage")!;
  await act(async () => stage.focus());
  await act(async () => { made[0]!.tell({ phase: "ended", reason: "connection_lost", stream: undefined }); });
  await act(async () => button("Stop")!.focus());
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  await connect();
  expect(document.activeElement).toBe(button("Disconnect"));
  expect(box.textContent).not.toContain("Your keyboard is on that computer");
});

it("in full screen a broken connection stands first, in place of the trust", async () => {
  await connect();
  const status = () => [...box.querySelectorAll(".session-bar [role=status] .badge")].map((b) => b.textContent);
  await act(async () => made[0]!.tell({ server: "away" }));
  expect(status().slice(0, 2)).toEqual(["Server away, reconnecting", "Encrypted · Verified device"]);
  await act(async () => button("Full screen")!.click());
  expect(status()).toEqual(["Server away, reconnecting", "Your keyboard is on that computer"]);
  expect((shown as HTMLElement).classList.contains("broken")).toBe(true);
  await act(async () => made[0]!.tell({ server: "" }));
  expect(status()[0]).toBe("Encrypted · Verified device");
  expect((shown as HTMLElement).classList.contains("broken")).toBe(false);
});

it.each([
  ["UNREACHABLE", "Cannot reach your server. Check the connection and try again.", "Your server cannot be reached", ""],
  ["BAD_RESPONSE", "The server sent an answer the console could not read.", "Your server cannot be reached", ""],
  ["STEP_UP_REQUIRED", "Confirm it is you.", "Confirm that it is youPress Connect again and use your passkey or a code.", ""],
  ["RATE_LIMITED", "Too many tries.", "The session ended", "The server said: Too many tries."],
])("says why there is no session: %s", async (refusal, message, title, said) => {
  await act(async () => made[0]!.tell({ phase: "ended", reason: "refused", refusal, message }));
  const note = box.querySelector(".stage-note")!.textContent!;
  expect(note).toContain(title);
  // What the server said stands there once, and only when the server said it.
  expect(note.split(message).length - 1).toBe(said ? 1 : 0);
  if (said) expect(note).toContain(said);
  else expect(note).not.toContain("The server said");
});

it("Stop ends the waiting, and the page says how it ended", async () => {
  await connect();
  // The server does not answer, so the page is still waiting when Stop is pressed.
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  await act(async () => { made[0]!.tell({ phase: "ended", reason: "connection_lost" }); });
  await act(async () => button("Stop")!.click());
  expect(box.textContent).toContain("You disconnected");
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  expect(made.length).toBe(1);
  await act(async () => button("Connect again")!.click());
  expect(made.length).toBe(2);
  expect(made[1]!.again).toBe(false);
});

it("Disconnect in full screen ends it and shows the page", async () => {
  await connect();
  await act(async () => button("Full screen")!.click());
  await act(async () => button("Disconnect")!.click());
  expect(made[0]!.ended).toBe("ended_by_controller");
  expect(shown).toBeNull();
  expect(box.textContent).toContain("You disconnected");
});

it("closing the tab and leaving the page end it, also while it connects again", async () => {
  await connect();
  await act(async () => { window.dispatchEvent(new Event("pagehide")); });
  expect(made[0]!.ended).toBe("ended_by_controller");

  await act(async () => button("Connect again")!.click());
  await connect();
  // The sign-in is over: the app takes this page away.
  await act(async () => root.render(null));
  expect(made[1]!.ended).toBe("ended_by_controller");

  await act(async () => root.render(<Session.Provider value={context}><ControlDevice id="d" device={device} /></Session.Provider>));
  await connect();
  await act(async () => { made[2]!.tell({ phase: "ended", reason: "connection_lost" }); window.dispatchEvent(new Event("pagehide")); });
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  expect(made.length).toBe(3);
});

/** What a person drags over the page. */
function dragging(type: string, files: { name: string; folder?: boolean }[]) {
  const event = new Event(type, { bubbles: true, cancelable: true });
  const items = files.map((f) => ({ kind: "file", getAsFile: () => (f.folder ? null : new File(["x"], f.name)),
    webkitGetAsEntry: () => ({ name: f.name, isDirectory: f.folder === true, createReader: () => ({ readEntries: (done: (e: unknown[]) => void) => done([]) }) }) }));
  Object.assign(event, { dataTransfer: { types: ["Files"], items, files: [], dropEffect: "" } });
  return event;
}
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });

it("sends what is dropped on the screen to the Desktop, whole folders too", async () => {
  await connect();
  const sent: string[] = [];
  const files = { list: async () => ({ path: "/home/me", places: [{ name: "Home", path: "/home/me" }, { name: "Desktop", path: "/home/me/Desktop" }], entries: [], cut: false, makes: true }),
    sendAll: (all: File[], to?: string) => { for (const f of all) sent.push(`${f.name} > ${to}`); }, sendFolder: (f: { name: string }, to: string) => sent.push(`${f.name}/ > ${to}`) };
  Object.assign(made[0]!, { files });
  await act(async () => made[0]!.tell({ browse: true }));
  const stage = box.querySelector(".stage")!;
  const over = dragging("dragover", [{ name: "a.txt" }]);
  await act(async () => { stage.dispatchEvent(over); });
  expect(over.defaultPrevented).toBe(true);
  expect(box.textContent).toContain("Drop to send to Den PC");
  await act(async () => { stage.dispatchEvent(dragging("drop", [{ name: "a.txt" }, { name: "Photos", folder: true }])); });
  await settle();
  expect(sent).toEqual(["a.txt > /home/me/Desktop", "Photos/ > /home/me/Desktop"]);
  expect(box.textContent).not.toContain("Drop to send");
  expect(made[0]!.ended).toBe("");

  // A computer from before 0.12 makes no folders: the files go, and the page says why the folder did not.
  sent.length = 0;
  const older = { ...await files.list(), makes: false };
  files.list = async () => older;
  await act(async () => { stage.dispatchEvent(dragging("drop", [{ name: "b.txt" }, { name: "Photos", folder: true }])); });
  await settle();
  expect(sent).toEqual(["b.txt > /home/me/Desktop"]);
});

it("a file that is dropped where none can be sent does not replace the page", async () => {
  const stage = box.querySelector(".stage")!;
  for (const type of ["dragover", "drop"]) {
    const event = dragging(type, [{ name: "a.txt" }]);
    await act(async () => { stage.dispatchEvent(event); });
    expect(event.defaultPrevented, type).toBe(true);
  }
  expect(box.textContent).not.toContain("Drop to send");
});
