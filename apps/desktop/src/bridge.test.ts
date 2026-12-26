import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Standing } from "./bridge";

const called: { cmd: string; args: unknown; yes: () => void; no: (why: string) => void }[] = [];
let now: Partial<Standing> = {};
let news: () => void = () => undefined;
vi.mock("@tauri-apps/api/event", () => ({ listen: (_name: string, heard: () => void) => { news = heard; return Promise.resolve(() => undefined); } }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args: unknown) => (cmd === "standing" ? Promise.resolve({ busy: "", wanted: {}, ...now })
    : new Promise<void>((yes, no) => called.push({ cmd, args, yes: () => yes(), no }))),
}));

/** The app as it starts, with this standing, and every command left open. */
async function app(standing: Partial<Standing>) {
  now = standing;
  const bridge = await import("./bridge");
  await bridge.connectStanding();
  await vi.waitFor(() => Promise.resolve());
  await new Promise((done) => setTimeout(done, 0));
  return bridge;
}
const names = () => called.map((call) => call.cmd);
const later = () => new Promise((done) => setTimeout(done, 0));

describe("actions that need an administrator", () => {
  beforeEach(() => { called.length = 0; vi.resetModules(); });

  it("are started one at a time, and again once the first has ended", async () => {
    const bridge = await app({ kind: "connected", by_service: true, access: false, files: true });
    bridge.change("access", true);
    bridge.change("files", false);
    bridge.serviceRepair();
    bridge.removeHere();
    expect(names()).toEqual(["service_switch"]);
    expect(called[0]!.args).toEqual({ what: "unattended", on: true });
    called[0]!.no("Nobody agreed.");
    await later();
    bridge.removeHere();
    expect(names()).toEqual(["service_switch", "service_leave"]);
  });

  it("wait for one that this window did not start", async () => {
    const bridge = await app({ kind: "connected", by_service: false, busy: "setup" });
    bridge.setUpService();
    bridge.addHere("https://remote.example.com", true, true);
    expect(names()).toEqual([]);
    now = { kind: "connected", by_service: false, busy: "" };
    news();
    await later();
    bridge.setUpService();
    expect(names()).toEqual(["set_up_service"]);
  });

  it("go to the app's own core where it shares the computer", async () => {
    const bridge = await app({ kind: "connected", by_service: false, access: true, files: true });
    bridge.change("files", false);
    bridge.change("access", false);
    bridge.removeHere();
    expect(called.map((call) => JSON.parse((call.args as { command: string }).command) as unknown))
      .toEqual([{ cmd: "set_files", enabled: false }, { cmd: "set_unattended", enabled: false }, { cmd: "unenroll" }]);
  });
});
