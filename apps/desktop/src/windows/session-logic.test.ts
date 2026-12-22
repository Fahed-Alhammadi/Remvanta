import { describe, expect, it } from "vitest";
import { clipboardNote, fileNote, peerSystem, screenName, stateText } from "./session-logic";
import type { Session, Transfer } from "../core";

const session = (over: Partial<Session>): Session => ({ session_id: "s1", role: "controller", state: "connected", peer_device_id: null, peer_name: "Den PC",
  verification_code: "", trust: "unverified", key_protection: "", capabilities: ["view"], route: "direct", reason: "", width: 0, height: 0, unattended: false, ...over });
const file = (over: Partial<Transfer>): Transfer => ({ transfer_id: "out-1", direction: "sending", name: "a.txt", size: 2048, done: 1024, state: "sending", error: "", ...over });

describe("what the session window says", () => {
  it("says where the session stands", () => {
    expect(stateText(session({ state: "requested" }))).toBe("Waiting for someone at Den PC to allow it");
    expect(stateText(session({ state: "requested", unattended: true }))).toBe("Connecting to Den PC");
    expect(stateText(session({ state: "connecting" }))).toBe("Connecting to Den PC");
    expect(stateText(session({ state: "reconnecting" }))).toBe("The connection was lost. Trying again");
    expect(stateText(session({}))).toBe("");
  });

  it("explains an end in the console's words", () => {
    expect(stateText(session({ state: "ended", reason: "denied" }))).toMatch(/declined|refused|denied/i);
    expect(stateText(session({ state: "ended", reason: "" }))).toBe("The session ended.");
  });

  it("names a screen by its place, since the names systems give are often all the same", () => {
    expect(screenName(0)).toBe("Screen 1");
    expect(screenName(1)).toBe("Screen 2");
  });

  it("says what happened to the clipboard", () => {
    expect(clipboardNote({ direction: "sent", bytes: 12, error: "" })).toEqual({ text: "Your clipboard text is now on the other computer.", bad: false });
    expect(clipboardNote({ direction: "received", bytes: 12, error: "" })).toEqual({ text: "The other computer's clipboard text is now on this computer.", bad: false });
    expect(clipboardNote({ direction: "sent", bytes: 0, error: "empty" })).toEqual({ text: "There is no text on the clipboard.", bad: true });
    expect(clipboardNote({ direction: "sent", bytes: 0, error: "busy" }).bad).toBe(true);
  });

  it("says how a file is doing", () => {
    expect(fileNote(file({}))).toEqual({ text: "Sending a.txt, 50%", bad: false });
    expect(fileNote(file({ state: "done", done: 2048 }))).toEqual({ text: "a.txt was sent.", bad: false });
    expect(fileNote(file({ direction: "receiving", state: "done" }))).toEqual({ text: "a.txt was saved in the Remvanta folder of your downloads.", bad: false });
    expect(fileNote(file({ direction: "receiving", state: "offered" }))).toEqual({ text: "The other computer offers a.txt (2.0 kB).", bad: false });
    expect(fileNote(file({ state: "failed", error: "no_space" }))).toEqual({ text: "a.txt could not be sent: the other computer has no room for it.", bad: true });
    expect(fileNote(file({ state: "cancelled" }))).toEqual({ text: "a.txt was cancelled.", bad: false });
    expect(fileNote(file({ size: 0, done: 0 }))).toEqual({ text: "Sending a.txt", bad: false });
  });
});

describe("what the other computer runs", () => {
  const device = { id: "d", name: "Den PC", status: "ONLINE", platform: "windows", capabilities: [], unattended_enabled: true, unattended_allowed: true, os_version: "Windows 11 (service)" };
  const saved = { device_id: "d", name: "Den PC", platform: "linux", address: "192.168.1.20", last_used: 0, system: "Debian 13" };

  it("comes from the server's list, and from the computer itself in a direct session", () => {
    expect(peerSystem(session({ peer_device_id: "d" }), [device], [saved])).toEqual({ platform: "windows", os_version: "Windows 11 (service)" });
    expect(peerSystem(session({ peer_device_id: "d", via: "direct" }), [device], [saved])).toEqual({ platform: "linux", os_version: "Debian 13" });
    expect(peerSystem(session({ peer_device_id: "x" }), [device], [])).toEqual({ platform: "", os_version: "" });
    expect(peerSystem(undefined, [], [])).toEqual({ platform: "", os_version: "" });
  });

  it("says that access was taken back", () => {
    expect(stateText(session({ state: "ended", reason: "unattended_off", via: "direct" }))).toBe("Access was taken back on that computer.");
  });
});
