import { describe, expect, it } from "vitest";
import { asked, connectCommand, entries, others, reachable, statusText, way } from "./devices-logic";
import type { Device, Known } from "../core";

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

const known = (device_id: string, on_server: string | null = null): Known => ({ device_id, name: "By address", platform: "linux", address: "192.168.1.20", last_used: 0, on_server });

describe("each computer is listed once", () => {
  it("joins what was proven to be one computer, under the server's name", () => {
    const list = entries([device({ id: "a", name: "Den PC" }), device({ id: "b", name: "Office" })], [known("x", "a"), known("y")]);
    expect(list.map((e) => [e.name, e.device?.id, e.saved?.device_id])).toEqual([["Den PC", "a", "x"], ["Office", "b", undefined], ["By address", undefined, "y"]]);
  });

  it("never joins by name, or by a computer the server does not list", () => {
    const list = entries([device({ id: "a", name: "By address" })], [known("x"), known("y", "gone")]);
    expect(list.map((e) => e.key)).toEqual(["a", "x", "y"]);
  });

  it("stays one when the service took over from the app", () => {
    expect(entries([device({ id: "pc", handover_from: "app" })], [known("x", "app")])).toHaveLength(1);
    expect(entries([device({ id: "pc" })], [known("x", null)])).toHaveLength(2);
  });

  it("is one also when it was set up again, and the newest address counts", () => {
    const [entry, ...more] = entries([device({ id: "a" })], [known("old", "a"), known("new", "a")]);
    expect(more).toEqual([]);
    expect(entry!.saved?.device_id).toBe("new");
    expect(entry!.all.map((s) => s.device_id)).toEqual(["old", "new"]);
  });
});

describe("which way Connect goes", () => {
  const both = (status: string) => entries([device({ id: "a", status })], [known("x", "a")])[0]!;
  const only = (status: string) => entries([device({ id: "a", status })], [])[0]!;

  it("goes through the server when that works", () => {
    expect(way(both("ONLINE"), true)).toBe("server");
    expect(way(both("BUSY"), true)).toBe("server");
    expect(way(only("ONLINE"), true)).toBe("server");
  });

  it("uses the address when the server is away or does not see the computer", () => {
    expect(way(both("ONLINE"), false)).toBe("address");
    expect(way(both("OFFLINE"), true)).toBe("address");
    expect(way(entries([], [known("x")])[0]!, true)).toBe("address");
  });

  it("does not go around what the server says", () => {
    for (const status of ["NEEDS_PERMISSION", "UPDATE_REQUIRED", "SOMETHING_NEW"]) {
      expect(way(both(status), true)).toBeNull();
      expect(way(both(status), false)).toBeNull();
    }
    expect(way(only("OFFLINE"), true)).toBeNull();
  });
});

it("Connect names the saved computer only for an entry that has both", () => {
  expect(connectCommand(device({}), new Set())).not.toHaveProperty("or_saved");
  expect(connectCommand(device({}), new Set(), known("x", "d1"))).toMatchObject({ cmd: "connect", device_id: "d1", or_saved: "x" });
});
