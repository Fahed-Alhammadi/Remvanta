// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Device, User } from "../api";
import { Session } from "../session";
import type { SessionContext } from "../session";
import type { SessionState, Through } from "../viewer/session";
import { ControlDevice } from "./control";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** Stands in for a session with a computer: the test says what happens to it. */
interface Fake { tell(change: Partial<SessionState>): void; ended: string; closing: boolean; again: boolean; sent: string[]; moves: boolean[]; silenced: number; through: Through }
const made = vi.hoisted(() => [] as Fake[]);
vi.mock("../viewer/session", async (original) => {
  const real = await original<typeof import("../viewer/session")>();
  class FakeSession implements Fake {
    ended = "";
    closing = false;
    private state = real.idle;
    sent: string[] = [];
    /** For each of them, whether it was sent as a move that may be left out. */
    moves: boolean[] = [];
    silenced = 0;
    constructor(_user: string, _host: string, _want: string[], private readonly change: (s: SessionState) => void, _save: unknown, readonly again: boolean, readonly through: Through) { made.push(this); }
    async start() {}
    tell(change: Partial<SessionState>) { this.state = { ...this.state, ...change }; this.change(this.state); }
    end(reason = "ended_by_controller", closing = false) { if (this.state.phase === "ended") return; this.ended = reason; this.closing = closing; this.tell({ phase: "ended", reason, stream: undefined }); }
    silentFor() { return 0; }
    input(message: string | null, move = false) { if (message) { this.sent.push(message); this.moves.push(move); } }
    release() { this.sent.push('{"t":"release"}'); this.moves.push(false); }
    selectDisplay(id: string) { this.sent.push(JSON.stringify({ t: "display", id })); this.moves.push(false); }
    noSound() { this.silenced++; }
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
const connect = () => act(async () => made.at(-1)!.tell({ id: "s", phase: "connected", unattended: true, control: true, clipboard: true, files: true, trust: "verified", route: "direct", picture: "stream", stream: {} as MediaStream }));

beforeEach(async () => {
  made.length = 0; shown = null; keyboard.lock.mockClear(); keyboard.unlock.mockClear();
  vi.stubGlobal("fetch", async () => new Response("{}"));
  vi.stubGlobal("BroadcastChannel", class { postMessage() {} close() {} });
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v), removeItem: (k: string) => kept.delete(k) });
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
  expect([made[0]!.ended, made[0]!.closing]).toEqual(["ended_by_controller", true]);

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

/** Gives an element a place on the page and a picture of this size, which jsdom does not. */
const placed = (element: Element, sizes: object) => {
  Object.assign(element, { getBoundingClientRect: () => ({ left: 0, top: 0, width: 1600, height: 1000 }) });
  for (const [name, value] of Object.entries(sizes)) Object.defineProperty(element, name, { value, configurable: true });
};
const click = async (element: Element, x: number, y: number) => {
  made.at(-1)!.sent.length = 0;
  await act(async () => { element.dispatchEvent(Object.assign(new Event("pointerdown", { bubbles: true }), { button: 0, clientX: x, clientY: y, pointerId: 1 })); });
  const { x: left, y: top } = JSON.parse(made.at(-1)!.sent[0]!) as { x: number; y: number };
  return [left, top];
};

it("a click lands in the same place on the canvas and on the video, whatever the picture's size", async () => {
  await connect();
  const [video, canvas] = [box.querySelector("video")!, box.querySelector("canvas")!];
  // 16:9 in 16:10 leaves a bar of 50 above and below.
  placed(video, { videoWidth: 1920, videoHeight: 1080 });
  placed(canvas, {});
  expect(await click(video, 400, 275)).toEqual([0.25, 0.25]);
  Object.assign(canvas, { width: 1920, height: 1080 });
  await act(async () => made[0]!.tell({ route: "server", picture: "canvas" }));
  expect(await click(canvas, 400, 275)).toEqual([0.25, 0.25]);
  Object.assign(canvas, { width: 1280, height: 720 });
  expect(await click(canvas, 400, 275)).toEqual([0.25, 0.25]);
  // Another screen of another shape: upright, so the bars are at its sides.
  Object.assign(canvas, { width: 800, height: 1000 });
  expect(await click(canvas, 600, 250)).toEqual([0.25, 0.25]);
});

it("sends the last move of the mouse before what follows it", async () => {
  await connect();
  const video = box.querySelector("video")!;
  placed(video, { videoWidth: 1920, videoHeight: 1080 });
  const stage = box.querySelector<HTMLElement>(".stage")!;
  const at = (type: string, clientX: number) => video.dispatchEvent(Object.assign(new Event(type, { bubbles: true }), { button: 0, clientX, clientY: 275, pointerId: 1 }));
  const choose = (label: string, value: string) => {
    const list = box.querySelector<HTMLSelectElement>(`select[aria-label="${label}"]`)!;
    list.value = value;
    list.dispatchEvent(new Event("change", { bubbles: true }));
  };
  await act(async () => made[0]!.tell({ displays: [{ id: "1", name: "A" }, { id: "2", name: "B" }] as SessionState["displays"], currentDisplay: "1" }));
  const follow: [string, () => void][] = [
    ["button", () => at("pointerdown", 400)],
    ["button", () => at("pointerup", 400)],
    ["release", () => at("pointercancel", 0)],
    ["scroll", () => video.dispatchEvent(new WheelEvent("wheel", { deltaY: 10, bubbles: true, cancelable: true }))],
    ["key", () => stage.dispatchEvent(new KeyboardEvent("keydown", { key: "a", code: "KeyA", bubbles: true }))],
    ["display", () => choose("Screen", "2")],
    ["key", () => choose("Send keys", box.querySelector<HTMLOptionElement>("select[aria-label='Send keys'] option:nth-child(2)")!.value)],
    ["release", () => stage.dispatchEvent(new FocusEvent("blur"))],
  ];
  for (const [what, next] of follow) {
    made[0]!.sent.length = made[0]!.moves.length = 0;
    at("pointermove", 200);
    at("pointermove", 300);
    await act(async () => next());
    const sent = made[0]!.sent.map((m) => JSON.parse(m) as { t: string; x?: number });
    expect(sent.slice(0, 2).map((m) => m.t), what).toEqual(["move", what]);
    // It must not be left out, as a move that something newer replaces.
    expect(made[0]!.moves[0], what).toBe(false);
    await act(async () => { await new Promise((r) => setTimeout(r, 40)); });
    // It is not sent once more with the browser's next picture.
    expect(made[0]!.sent.filter((m) => m.includes('"move"')), what).toHaveLength(1);
  }
  made[0]!.sent.length = made[0]!.moves.length = 0;
  at("pointermove", 200);
  await act(async () => { await new Promise((r) => setTimeout(r, 40)); });
  expect(made[0]!.moves).toEqual([true]);
});

it("shows the canvas in place of the video while the picture comes through the server, with the same name", async () => {
  await act(async () => made[0]!.tell({ id: "s", phase: "connected", unattended: true, control: true, trust: "verified", route: "server" }));
  const [video, canvas] = [box.querySelector("video")!, box.querySelector("canvas")!];
  expect(box.textContent).toContain("Through the server (443)");
  expect(box.textContent).toContain("Waiting for the first picture");
  expect(canvas.className).toBe("hidden");
  expect(made[0]!.through.canvas()).toBe(canvas);
  await act(async () => made[0]!.tell({ picture: "canvas" }));
  expect(box.textContent).not.toContain("Waiting for the first picture");
  expect([canvas.className, canvas.getAttribute("role"), canvas.getAttribute("aria-label"), video.className]).toEqual(["", "img", "Screen of Den PC", "hidden"]);
  // WebRTC is there: its video runs under the canvas until the path changes.
  await act(async () => made[0]!.tell({ stream: {} as MediaStream }));
  expect([video.className, video.getAttribute("aria-hidden")]).toEqual(["", "true"]);
  await act(async () => made[0]!.tell({ route: "relay", picture: "stream" }));
  expect([canvas.className, video.getAttribute("aria-hidden"), video.getAttribute("aria-label")]).toEqual(["hidden", "false", "Screen of Den PC"]);
  expect(box.textContent).toContain("Through the relay");
});

it("goes always through the server when this browser was told so, and says when it cannot", async () => {
  expect(made[0]!.through.always).toBe(false);
  await act(async () => { made[0]!.tell({ phase: "ended", reason: "ended_by_host" }); });
  localStorage.setItem("remvanta.always-server.d", "on");
  await act(async () => button("Connect again")!.click());
  expect(made[1]!.through.always).toBe(true);
  await connect();
  await act(async () => made[1]!.tell({ noTunnel: "computer" }));
  expect(box.textContent).toContain("Remvanta on that computer is too old for it");
  expect(box.textContent).not.toContain("Through the server");
  await act(async () => made[1]!.tell({ noTunnel: "browser" }));
  expect(box.textContent).toContain("this browser cannot show a picture that comes that way");
});

it("says when the sound cannot be heard on this way, and when it waits for a click", async () => {
  localStorage.setItem("remvanta.sound", "on");
  await act(async () => root.unmount());
  root = createRoot(box);
  const hears = { ...device, capabilities: ["view", "control", "audio"] } as unknown as Device;
  await act(async () => root.render(<Session.Provider value={context}><ControlDevice id="d" device={hears} /></Session.Provider>));
  const tell = (change: Partial<SessionState>) => act(async () => made.at(-1)!.tell(change));
  await tell({ id: "s", phase: "connected", control: true, trust: "verified", route: "server", picture: "canvas", sound: true });
  const says = "This browser cannot play the sound that comes through the server.";
  expect(button("Sound")!.getAttribute("aria-pressed")).toBe("true");
  expect(box.textContent).not.toContain(says);
  await tell({ hushed: true });
  expect(box.textContent).toContain("Click anywhere to hear it");
  await tell({ hushed: false, sound: false, soundless: true });
  expect(box.textContent).not.toContain("Click anywhere");
  expect(box.textContent).toContain(says);
  // It is on, and a direct connection has it. The button turns it off, and starts no new session.
  expect([button("Sound")!.getAttribute("aria-pressed"), button("Sound")!.title]).toEqual(["true", "Turn its sound off"]);
  const sessions = made.length;
  await act(async () => button("Sound")!.click());
  expect([made.at(-1)!.silenced, made.length, localStorage.getItem("remvanta.sound")]).toEqual([1, sessions, "off"]);
  expect([button("Sound")!.getAttribute("aria-pressed"), button("Sound")!.title]).toEqual(["false", "Hear what it plays"]);

  // On again, and the way in use has none, without a word why: the button does what it says.
  await act(async () => button("Sound")!.click());
  await tell({ id: "s2", phase: "connected", control: true, trust: "verified", route: "direct", picture: "stream" });
  expect(button("Sound")!.title).toBe("Hear what it plays");
  await act(async () => button("Sound")!.click());
  expect([made.length, localStorage.getItem("remvanta.sound")]).toEqual([sessions + 2, "on"]);
});

it("one click turns the sound on for both ways, and a move between them asks for no other", async () => {
  localStorage.setItem("remvanta.sound", "on");
  await act(async () => root.unmount());
  // A browser that plays no sound before somebody clicked.
  let touched = false;
  const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(async function (this: HTMLMediaElement) {
    if (!this.muted && !touched) throw new DOMException("no", "NotAllowedError");
  });
  root = createRoot(box);
  await act(async () => root.render(<Session.Provider value={context}><ControlDevice id="d" device={device} /></Session.Provider>));
  const tell = (change: Partial<SessionState>) => act(async () => made.at(-1)!.tell(change));
  const video = box.querySelector("video")!;
  const waits = () => box.textContent!.includes("Click anywhere to hear it");
  const server = { route: "server", picture: "canvas" } as const;
  const direct = { route: "direct", picture: "stream", hushed: false } as const;

  await tell({ id: "s", phase: "connected", control: true, trust: "verified", sound: true, stream: {} as MediaStream, ...server, hushed: true });
  expect([waits(), video.muted]).toEqual([true, true]);
  // Nobody clicked yet: each way says the same, and the picture is not started again.
  const plays = play.mock.calls.length;
  await tell(direct);
  expect([waits(), video.muted]).toEqual([true, true]);
  await tell(server);
  expect([waits(), video.muted]).toEqual([true, true]);
  expect(play.mock.calls.length).toBe(plays);

  touched = true;
  await act(async () => { window.dispatchEvent(new Event("pointerup")); });
  expect([waits(), video.muted]).toEqual([false, false]);
  for (const way of [direct, server, direct]) {
    await tell(way);
    expect([waits(), video.muted]).toEqual([false, false]);
  }
  expect(play.mock.calls.length).toBe(plays + 1);
  play.mockRestore();
});

it("says so when a computer shows this very page, and the next time before it connects", async () => {
  const { Reach } = await import("./reach");
  // The picture that comes has the stripes that the page drew a moment ago, 4 points each.
  let marks: number[] = [];
  const context2d = {
    drawImage() { marks = [...box.querySelectorAll<HTMLElement>(".mirror-marks i")].map((i) => parseInt(i.style.width) / 5); },
    getImageData(_x: number, _y: number, width: number, height: number) {
      const data = new Uint8ClampedArray(width * height * 4).fill(255);
      let x = 16;
      marks.forEach((w, i) => { if (i % 2 === 0) for (let y = 0; y < 6; y++) data.fill(0, (y * width + x) * 4, (y * width + x + w * 4) * 4); x += w * 4; });
      return { data, width, height };
    },
  };
  Object.assign(HTMLDialogElement.prototype, { showModal(this: HTMLDialogElement) { this.open = true; }, close(this: HTMLDialogElement) { this.open = false; } });
  const real = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = (() => context2d) as unknown as typeof real;
  vi.useFakeTimers();
  try {
    await act(async () => { made.at(-1)!.tell({ id: "s", phase: "connected", control: true, trust: "verified", route: "server", picture: "canvas" }); });
    await act(async () => { await vi.advanceTimersByTimeAsync(450); });
    expect(box.textContent).not.toContain("the computer you are using now");
    await act(async () => { await vi.advanceTimersByTimeAsync(450); });
    expect(box.textContent).toContain("This is the computer you are using now");
    expect(box.querySelector(".mirror-marks")).toBeNull();
    await act(async () => [...box.querySelectorAll("button")].filter((b) => b.textContent === "Disconnect").at(-1)!.click());
    expect(made.at(-1)!.ended).toBe("ended_by_controller");
  } finally {
    HTMLCanvasElement.prototype.getContext = real;
    vi.useRealTimers();
  }
  const before = made.length;
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify(device), { headers: { "Content-Type": "application/json" } }));
  await act(async () => root.render(<Session.Provider value={context}><Reach id="d" /></Session.Provider>));
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  expect(box.querySelector("h2")!.textContent).toBe("Den PC is the computer you are using now");
  expect(made.length).toBe(before);
  await act(async () => button("Connect anyway")!.click());
  expect(made.length).toBe(before + 1);
});

it("another computer is not taken for this one", async () => {
  const real = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = (() => ({ drawImage() {}, getImageData: (_x: number, _y: number, width: number, height: number) => ({ data: new Uint8ClampedArray(width * height * 4).fill(255), width, height }) })) as unknown as typeof real;
  vi.useFakeTimers();
  try {
    await act(async () => { made.at(-1)!.tell({ id: "s", phase: "connected", control: true, trust: "verified", route: "server", picture: "canvas" }); });
    expect(box.querySelector(".mirror-marks")).not.toBeNull();
    // It was remembered as this one. Out of sight the page cannot be in any picture, and that says nothing.
    localStorage.setItem("remvanta.this-computer", "d");
    const sight = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
    expect(localStorage.getItem("remvanta.this-computer")).toBe("d");
    sight.mockReturnValue("visible");
    await act(async () => { await vi.advanceTimersByTimeAsync(11_000); });
    expect(localStorage.getItem("remvanta.this-computer")).toBeNull();
    sight.mockRestore();
    // The stripes go again.
    expect(box.querySelector(".mirror-marks")).toBeNull();
    expect(box.textContent).not.toContain("the computer you are using now");
  } finally {
    HTMLCanvasElement.prototype.getContext = real;
    vi.useRealTimers();
  }
});

it("says that something refused the connection, when a firewall in front of the server did", async () => {
  await act(async () => made[0]!.tell({ phase: "ended", refusal: "BAD_RESPONSE", message: "Something in front of your server refused this (answer 403). Look at your reverse proxy or its firewall." }));
  expect(box.querySelector("h2")!.textContent).toBe("The connection was refused");
  expect(box.textContent).toContain("answer 403");
});
