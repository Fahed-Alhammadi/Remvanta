import { describe, expect, it } from "vitest";
import { asked, connectCommand, others, reachable, statusText } from "./devices-logic";
import type { Device } from "../core";

const device = (over: Partial<Device>): Device => ({ id: "d1", name: "Den PC", status: "ONLINE", platform: "windows", capabilities: ["view", "control", "clipboard"],
  unattended_enabled: true, unattended_allowed: true, ...over });

describe("the list of other computers", () => {
  it("leaves out this computer and anything reached by RDP or VNC, which only a browser opens", () => {
    const list = [device({ id: "me" }), device({ id: "a" }), device({ id: "r", connection: "rdp" })];
    expect(others(list, "me").map((d) => d.id)).toEqual(["a"]);
  });

  it("leaves out an app that only connects to others, and the PC this app itself runs on", () => {
    const list = [device({ id: "me", app_only: true }), device({ id: "pc", handover_from: "me" }), device({ id: "b", app_only: true }), device({ id: "c", handover_from: "b" })];
    expect(others(list, "me").map((d) => d.id)).toEqual(["c"]);
  });

  it("says how a computer can be reached right now", () => {
    expect(statusText(device({}))).toBe("Online");
    expect(statusText(device({ status: "BUSY" }))).toBe("Someone is connected");
    expect(statusText(device({ status: "OFFLINE" }))).toBe("Offline");
    expect(statusText(device({ status: "NEEDS_PERMISSION" }))).toBe("Needs a permission on that computer");
    expect(statusText(device({ status: "UPDATE_REQUIRED" }))).toBe("Needs a newer app");
    expect(statusText(device({ status: "SOMETHING_NEW" }))).toBe("Not available");
  });

  it("says whether someone there is asked", () => {
    expect(asked(device({}))).toBe("Nobody is asked");
    expect(asked(device({ unattended_enabled: false }))).toBe("Someone there is asked");
    expect(asked(device({ unattended_allowed: false }))).toBe("Someone there is asked");
  });
});

describe("whether Connect is offered", () => {
  it("is offered for a computer that is on, also while someone else is connected", () => {
    expect(reachable(device({}))).toBe(true);
    expect(reachable(device({ status: "BUSY" }))).toBe(true);
    expect(reachable(device({ status: "OFFLINE" }))).toBe(false);
    expect(reachable(device({ status: "NEEDS_PERMISSION" }))).toBe(false);
  });
});

describe("what Connect sends", () => {
  it("asks to see the screen, and for each ticked thing the computer offers", () => {
    expect(connectCommand(device({}), new Set(["control", "files"]))).toEqual({ cmd: "connect", device_id: "d1", capabilities: ["view", "control"] });
  });

  it("leaves it to the server whether someone is asked", () => {
    expect(connectCommand(device({}), new Set())).not.toHaveProperty("unattended");
  });
});
