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

  it("keeps the last word on each session, also that it ended", () => {
    const live = reduce(empty, session({}));
    const ended = reduce(live, session({ state: "ended", reason: "capture_failed" }));
    expect(ended.sessions["s1"]).toMatchObject({ state: "ended", reason: "capture_failed" });
  });

  it("remembers the update state", () => {
    expect(reduce(empty, { event: "update", state: "ready", version: "0.4.1" }).update?.state).toBe("ready");
  });

  it("keeps the last error until something is sent again", () => {
    const failed = reduce(empty, { event: "error", code: "CODE_INVALID", message: "That code is not valid.", session_id: "" });
    expect(failed.error?.code).toBe("CODE_INVALID");
    expect(reduce(failed, { event: "sent", cmd: "add_here" }).error).toBeNull();
  });

  it("ignores an event it does not know, and those only the test agent still uses", () => {
    expect(reduce(empty, { event: "devices", items: [] } as unknown as CoreEvent)).toBe(empty);
    expect(reduce(empty, { event: "something_new" } as unknown as CoreEvent)).toBe(empty);
  });
});
