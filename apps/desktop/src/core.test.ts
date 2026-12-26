import { describe, expect, it } from "vitest";
import { empty, reduce } from "./core";
import type { CoreEvent } from "./core";

const state: CoreEvent = {
  event: "state", server: "http://192.168.1.20:8080", organization: "Home Lab", enrolled: true, device_id: "0198a1c0-0000-7000-8000-000000000001",
  device_name: "Den PC", verification_code: "1234 5678", signed_in: true, user: { display_name: "Owner" }, online: true, hosting: true,
  unattended: true, key_protection: "software", log_file: "/tmp/remvanta.log",
};
const session = (over: Partial<Extract<CoreEvent, { event: "session" }>>): CoreEvent => ({
  event: "session", session_id: "s1", role: "host", state: "connected", peer_device_id: null, peer_name: "Chrome on Mac", verification_code: "",
  trust: "unverified", key_protection: "software", capabilities: ["view", "control"], route: "direct", reason: "", width: 0, height: 0, unattended: false, ...over,
});

describe("what the pages know, from the core's events", () => {
  it("is not loaded before the first state", () => {
    expect(empty.loaded).toBe(false);
    expect(empty.state).toBeNull();
  });

  it("takes the state", () => {
    const next = reduce(empty, state);
    expect(next.loaded).toBe(true);
    expect(next.state?.device_name).toBe("Den PC");
    expect(empty.loaded).toBe(false);
  });

  it("replaces the list of computers", () => {
    const device = (id: string) => ({ id, name: id, status: "ONLINE", platform: "linux", capabilities: ["view"], unattended_enabled: false, unattended_allowed: false });
    const one = reduce(empty, { event: "devices", items: [device("a")] });
    const two = reduce(one, { event: "devices", items: [device("b")] });
    expect(one.devicesLoaded).toBe(true);
    expect(two.devices.map((d) => d.id)).toEqual(["b"]);
  });

  it("keeps a question until its session says more", () => {
    const asked = reduce(empty, { event: "session_requested", session_id: "s1", user_name: "Owner", controller_name: "Chrome on Mac", controller_platform: "browser",
      capabilities: ["view", "control"], expires_at: "2026-12-20T10:00:00Z" });
    expect(asked.requests.map((r) => r.session_id)).toEqual(["s1"]);
    expect(reduce(asked, session({ state: "connecting" })).requests).toEqual([]);
    expect(reduce(asked, session({ session_id: "other" })).requests).toHaveLength(1);
  });

  it("asks once when the core repeats a question", () => {
    const ask: CoreEvent = { event: "session_requested", session_id: "s1", user_name: "Owner", controller_name: "X", controller_platform: "macos", capabilities: ["view"], expires_at: "" };
    expect(reduce(reduce(empty, ask), ask).requests).toHaveLength(1);
  });

  it("keeps an ended session, with its reason, until it is dismissed", () => {
    const live = reduce(empty, session({}));
    const ended = reduce(live, session({ state: "ended", reason: "capture_failed" }));
    expect(ended.sessions["s1"]?.reason).toBe("capture_failed");
    expect(reduce(ended, { event: "dismiss", session_id: "s1" }).sessions).toEqual({});
  });

  it("remembers the sign-in address and the update state", () => {
    expect(reduce(empty, { event: "sign_in_url", url: "http://x/authorize" }).signInUrl).toBe("http://x/authorize");
    expect(reduce(empty, { event: "update", state: "ready", version: "0.4.1" }).update?.state).toBe("ready");
  });

  it("keeps the last error until something is sent again", () => {
    const failed = reduce(empty, { event: "error", code: "CODE_INVALID", message: "That code is not valid.", session_id: "" });
    expect(failed.error?.code).toBe("CODE_INVALID");
    expect(reduce(failed, { event: "sent", cmd: "devices" }).error).toBeNull();
  });

  it("ignores an event it does not know", () => {
    expect(reduce(empty, { event: "something_new" } as unknown as CoreEvent)).toBe(empty);
  });

  it("keeps the other computer's screens for each session", () => {
    const next = reduce(empty, { event: "displays", session_id: "s1", displays: [{ id: "1", name: "Left" }, { id: "2", name: "" }], current: "2" });
    expect(next.screens.s1).toEqual({ displays: [{ id: "1", name: "Left" }, { id: "2", name: "" }], current: "2" });
  });

  it("keeps the last word on the clipboard and on each file of a session", () => {
    let next = reduce(empty, { event: "clipboard", session_id: "s1", direction: "sent", bytes: 12, error: "" });
    expect(next.clipboard.s1).toMatchObject({ direction: "sent", bytes: 12 });
    const file = { event: "file" as const, session_id: "s1", transfer_id: "out-1", direction: "sending", name: "a.txt", size: 10, done: 5, state: "sending", error: "" };
    next = reduce(next, file);
    next = reduce(next, { ...file, done: 10, state: "done" });
    next = reduce(next, { ...file, transfer_id: "in-1", direction: "receiving", state: "offered", done: 0 });
    expect(next.files.s1!.map((f) => [f.transfer_id, f.state])).toEqual([["out-1", "done"], ["in-1", "offered"]]);
  });

  it("forgets all of a session when its note is closed", () => {
    let next = reduce(empty, session({ role: "controller" }));
    next = reduce(next, { event: "displays", session_id: "s1", displays: [], current: "" });
    next = reduce(next, { event: "clipboard", session_id: "s1", direction: "sent", bytes: 1, error: "" });
    next = reduce(next, { event: "dismiss", session_id: "s1" });
    expect(next.sessions).toEqual({});
    expect(next.screens).toEqual({});
    expect(next.clipboard).toEqual({});
  });

  it("keeps the computers found on the network, and that there are none any more", () => {
    const one = { device_id: "a", name: "Office PC", platform: "windows", address: "192.168.1.20" };
    const known = reduce(empty, { event: "direct_found", items: [one], problem: "" });
    expect(known.found).toEqual({ items: [one], problem: "" });
    expect(reduce(known, { event: "direct_found", items: [], problem: "no_network" }).found).toEqual({ items: [], problem: "no_network" });
  });

  it("keeps what the core says about direct connections, and the last failure until the next command", () => {
    const direct = { possible: "", enabled: true, has_password: true, port: 47820, discoverable: true, listening: true, problem: "", addresses: ["192.168.1.20"], callers: [], saved: [], recent: [] };
    const known = reduce(empty, { event: "direct", ...direct });
    expect(known.direct).toEqual(direct);
    const failed = reduce(known, { event: "direct_failed", address: "192.168.1.30", device_id: null, code: "no_answer", wait: 0 });
    expect(failed.directFailed?.code).toBe("no_answer");
    expect(reduce(failed, { event: "sent", cmd: "direct_open" }).directFailed).toBeNull();
    expect(reduce(failed, { event: "sent", cmd: "direct_search" })).toBe(failed);
    expect(reduce(failed, { event: "sent", cmd: "devices" }).directFailed?.code).toBe("no_answer");
    expect(reduce(failed, { event: "sent", cmd: "direct_open" }).direct).toEqual(direct);
  });
});
