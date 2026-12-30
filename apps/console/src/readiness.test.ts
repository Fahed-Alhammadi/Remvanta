import { describe, expect, it } from "vitest";
import type { Device, Policy } from "./api";
import { allowAccess, listed, missing, remarks, whyAsked } from "./readiness";

const policy: Policy = {
  id: "p", name: "Standard", revision: 1, allowed_capabilities: ["view", "control", "clipboard"], unattended_allowed: true, browser_unattended_allowed: false,
  unattended_clipboard_allowed: true, max_session_seconds: 28800, approval_timeout_seconds: 60, group_count: 1,
};
const good: Device = {
  id: "d", name: "Office PC", group_id: "g", platform: "windows", os_version: "Windows 11 (service)", agent_version: "0.10.0", connection: "app", status: "ONLINE",
  unattended_enabled: true, unattended_allowed: true, control_from_browser: true, capabilities: ["view", "control", "clipboard"],
  readiness: { screen: "granted", control: "granted", audio: "unknown" }, last_seen_at: "2026-12-26T10:00:00Z", created_at: "2026-12-26T09:00:00Z",
};
const codes = (d: Partial<Device>, server: Partial<{ appVersion: string; policy: Policy | undefined }> = {}) =>
  missing({ ...good, ...d }, { appVersion: "0.10.0", policy, ...server }).map((m) => m.code);

describe("what a computer lacks to be reached with nobody there", () => {
  it("is nothing for a PC with the service, its switch on and a rule that allows it", () => {
    expect(codes({})).toEqual([]);
    expect(codes({ platform: "linux", os_version: "Debian 13 (service)" })).toEqual([]);
  });

  it("is said for each reason alone", () => {
    expect(codes({ unattended_enabled: false })).toEqual(["switch_off"]);
    expect(codes({ unattended_allowed: false })).toEqual(["rule_asks"]);
    expect(codes({ os_version: "Windows 11" })).toEqual(["no_service"]);
    expect(codes({ agent_version: "0.9.0" })).toEqual(["old_version"]);
    expect(codes({ agent_version: "0.2.0", control_from_browser: false })).toEqual(["old_version"]);
    expect(codes({ readiness: { screen: "denied", control: "granted", audio: "unknown" } })).toEqual(["screen"]);
    expect(codes({ readiness: { screen: "granted", control: "denied", audio: "unknown" } })).toEqual(["control"]);
  });

  it("tells an old service from an old app, and when it updates itself", () => {
    const old = (agent_version: string, os_version = "Windows 11 (service)") => missing({ ...good, agent_version, os_version }, { appVersion: "0.14.0", policy })[0]!;
    expect(old("0.11.0").title).toBe("Its Remvanta service runs an older version (0.11.0)");
    expect(old("0.11.0").fix).toContain("six hours");
    expect(old("0.13.0").fix).toContain("ten minutes");
    expect(old("0.13.0", "Windows 11").title).toBe("It runs an older version (0.13.0)");
    expect(old("0.13.0", "Windows 11").fix).toContain("Check for updates");
  });

  it("names every reason at once, the computer's before the server's", () => {
    const all = codes({ unattended_enabled: false, unattended_allowed: false, os_version: "Windows 11", agent_version: "0.9.0" });
    expect(all).toEqual(["old_version", "no_service", "switch_off", "rule_asks"]);
  });

  it("says which rights the rule lacks, and that it was not checked when it could not be loaded", () => {
    const only = (allowed_capabilities: Policy["allowed_capabilities"], more: Partial<Policy> = {}) => ({ policy: { ...policy, allowed_capabilities, ...more } });
    expect(codes({}, only(["view"]))).toEqual(["rule_rights"]);
    expect(missing(good, { appVersion: "0.10.0", ...only(["view"]) })[0]!.title).toContain("mouse and keyboard and clipboard text");
    expect(missing(good, { appVersion: "0.10.0", ...only(["view", "control"]) })[0]!.title).not.toContain("keyboard");
    expect(codes({}, only(["view", "control", "clipboard"], { unattended_clipboard_allowed: false }))).toEqual(["rule_rights"]);
    expect(codes({}, { policy: undefined })).toEqual(["rule_unknown"]);
    // Files and sound are said beside the list, with the button that allows them. A computer can be used without them.
    expect(codes({}, only(["view", "control", "clipboard"]))).toEqual([]);
  });

  it("names the button that puts the rule right", () => {
    const strict = missing({ ...good, unattended_allowed: false }, { appVersion: "0.10.0", policy: { ...policy, allowed_capabilities: ["view"] } });
    expect(strict.map((m) => m.code)).toEqual(["rule_asks", "rule_rights"]);
    for (const m of strict) expect(m.fix).toContain('Press "Allow full control of your computers"');
  });

  it("asks a Mac for no service, and says what a restart means there", () => {
    const mac = { ...good, platform: "macos" as const, os_version: "27.2" };
    expect(missing(mac, { appVersion: "0.10.0", policy })).toEqual([]);
    expect(remarks(mac).join(" ")).toContain("restart");
    expect(remarks(good)).toEqual([]);
  });

  it("names Wayland on Linux, and not a permission", () => {
    const wayland = { platform: "linux" as const, os_version: "Ubuntu 26.04", readiness: { screen: "unknown", control: "denied", audio: "unknown" } };
    expect(codes(wayland)).toEqual(["wayland"]);
    expect(codes({ ...wayland, os_version: "Ubuntu 26.04 (service)" })).toEqual(["wayland"]);
    expect(codes({ platform: "linux", os_version: "Debian 13 (service)", readiness: { screen: "granted", control: "unknown", audio: "unknown" } })).toEqual([]);
  });

  it("says one thing about a computer that never reported", () => {
    expect(codes({ last_seen_at: undefined, unattended_enabled: false, status: "OFFLINE", readiness: undefined, agent_version: "" })).toEqual(["never_seen"]);
  });

  it("calls no app old when the server or the app has no release number", () => {
    expect(codes({ agent_version: "0.9.0" }, { appVersion: "dev" })).toEqual([]);
    expect(codes({ agent_version: "0.10.0-test" })).toEqual([]);
    expect(codes({ agent_version: "0.11.0" })).toEqual([]);
    expect(codes({ agent_version: "1.0.0" }, { appVersion: "0.10.0" })).toEqual([]);
    expect(codes({ agent_version: "0.9.12" }, { appVersion: "0.10.0" })).toEqual(["old_version"]);
  });

  it("never calls an offline computer ready, and says what that can mean on Linux", () => {
    expect(codes({ status: "OFFLINE" })).toEqual(["offline"]);
    expect(codes({ status: "OFFLINE", unattended_enabled: false })).toEqual(["offline", "switch_off"]);
    expect(missing({ ...good, status: "OFFLINE", platform: "linux" }, { appVersion: "0.10.0", policy })[0]!.fix).toContain("Wayland");
    expect(missing({ ...good, status: "OFFLINE" }, { appVersion: "0.10.0", policy })[0]!.fix).not.toContain("Wayland");
  });

  it("says that a Linux sign-in screen cannot be seen from here", () => {
    expect(remarks({ ...good, platform: "linux", os_version: "Debian 13 (service)" }).join(" ")).toContain("sign-in screen");
  });

  it("knows an app that only connects to others, and does not blame Wayland or the switch", () => {
    const app = { platform: "linux" as const, os_version: "Debian 13", capabilities: [], unattended_enabled: false, readiness: { screen: "unknown", control: "granted", audio: "unknown" } };
    expect(codes(app)).toEqual(["only_connects"]);
    expect(codes({ ...app, platform: "windows" })).toEqual(["only_connects"]);
  });

  it("says that an app up to 0.10.0 does not tell when it takes no requests at all", () => {
    expect(remarks({ ...good, os_version: "27.2", platform: "macos" }).join(" ")).toContain("Allow requests to connect");
    expect(remarks({ ...good, os_version: "27.2", platform: "macos", agent_version: "0.10.1" }).join(" ")).not.toContain("Allow requests to connect");
  });

  it("names the window that is on that computer: the new one from 0.11.0 on, the old pages before", () => {
    const fix = (d: Partial<Device>, code: string) => missing({ ...good, ...d }, { appVersion: "0.11.0", policy }).find((m) => m.code === code)!.fix;
    const now = { agent_version: "0.11.0" };
    const app = { os_version: "Windows 11" };
    expect(fix({ ...now, ...app }, "no_service")).toContain('Open Remvanta there and choose "Set up the service"');
    expect(fix(app, "no_service")).toContain('This computer, "Set up the service"');
    expect(fix({ ...now, ...app, unattended_enabled: false }, "switch_off")).toBe('Open Remvanta there and turn on "Allow access to this computer".');
    expect(fix({ ...app, unattended_enabled: false }, "switch_off")).toContain("Allow connections when nobody is here");
    const mac = { platform: "macos" as const, os_version: "27.2", readiness: { screen: "denied", control: "denied", audio: "unknown" } };
    expect(fix({ ...now, ...mac }, "screen")).toContain('"Allow Screen Recording"');
    expect(fix({ ...now, ...mac }, "control")).toContain('"Allow Accessibility"');
    expect(fix(mac, "screen")).not.toContain('"Allow Screen Recording"');
    expect(fix(mac, "control")).not.toContain('"Allow Accessibility"');
  });

  it("names both windows for a PC with the service, whose version says nothing about the window there", () => {
    for (const agent_version of ["0.10.0", "0.11.0", "dev"]) {
      const said = allowAccess({ ...good, agent_version });
      expect(said).toContain('Open Remvanta there and turn on "Allow access to this computer"');
      expect(said).toContain('older than 0.11: This computer, turn on "People in this PC\'s group connect when nobody is here"');
    }
  });

  it("says after a question nobody answered what made the computer ask", () => {
    const why = (d: Partial<Device>, mfa_enabled = true) => whyAsked({ ...good, os_version: "Windows 11", agent_version: "0.11.0", ...d }, { mfa_enabled });
    expect(why({ unattended_enabled: false })).toContain("Allow access to this computer");
    expect(why({ unattended_enabled: false })).not.toContain("policy");
    // The switch there is on already: nobody has to go to that computer for it.
    expect(why({ unattended_allowed: false })).toContain('"Allow sessions that nobody at the device answers"');
    expect(why({ unattended_allowed: false })).not.toContain("Open Remvanta there");
    const both = why({ unattended_enabled: false, unattended_allowed: false });
    expect(both).toContain("Allow access to this computer");
    expect(both).toContain("Allow sessions that nobody at the device answers");
    expect(why({})).toBe("");
    // Both switches are on, but the server asks for a person without two-step sign-in too.
    expect(why({}, false)).toBe("To connect when nobody is there: Turn on two-step sign-in on your Account page.");
    expect(why({ unattended_enabled: false }, false)).toContain("two-step sign-in");
    expect(why({ unattended_enabled: false }, false)).toContain("Allow access to this computer");
    // And for an app that is too old for it.
    expect(why({ agent_version: "0.2.0", control_from_browser: false })).toBe("To connect when nobody is there: Update Remvanta on that computer.");
  });

  it("does not say of a new app that it connects to other computers", () => {
    const nothing = { capabilities: [], readiness: { screen: "unknown", control: "granted", audio: "unknown" } };
    const title = (agent_version: string) => missing({ ...good, ...nothing, agent_version }, { appVersion: "0.11.0", policy })[0]!.title;
    expect(title("0.10.0")).toContain("only connects to other computers");
    expect(title("0.11.0")).toBe("The app there does not share the computer");
  });

  it("takes an app without a release number for a new one", () => {
    expect(allowAccess({ ...good, agent_version: "dev" })).toContain("Allow access to this computer");
    expect(allowAccess({ ...good, agent_version: undefined })).toContain("Allow access to this computer");
  });

  it("leaves out the app's own entry on a PC that the service shares", () => {
    expect(listed([good, { ...good, id: "a", app_only: true }]).map((d) => d.id)).toEqual(["d"]);
  });
});
