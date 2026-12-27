import { describe, expect, it } from "vitest";
import type { Permissions, Standing } from "../bridge";
import { addService, failure, hostOf, view } from "./main-logic";

const standing = (over: Partial<Standing> = {}): Standing => ({
  kind: "connected", name: "Den PC", server: "https://remote.example.com", by_service: false, online: true, access: true, files: true, after_restart: "signed_in",
  asking: null, problem: "", not_told: false, connected: [], service_version: "", verification_code: "", can_have_service: false, no_service_why: "", busy: "", ...over,
});
const byService = (over: Partial<Standing> = {}) => standing({ by_service: true, after_restart: "yes", service_version: "0.11.0", ...over });
const windows: Permissions = { system: "windows", screen: "granted", control: "granted" };
const mac = (screen: string, control: string): Permissions => ({ system: "macos", screen, control });

describe("the server's host", () => {
  it("leaves out the scheme and keeps a port", () => {
    expect(hostOf("https://remote.example.com/")).toBe("remote.example.com");
    expect(hostOf("http://192.168.1.20:8080")).toBe("192.168.1.20:8080");
    expect(hostOf("remote.example.com")).toBe("remote.example.com");
    expect(hostOf("")).toBe("your server");
  });
});

describe("what the main page says", () => {
  it("shows a PC the app shares", () => {
    const page = view(standing(), windows);
    expect(page.title).toBe("Den PC is connected to remote.example.com");
    expect(page.tone).toBe("good");
    expect(page.rows).toEqual([
      { name: "restart", title: "Works after a restart and when locked", value: "Only while you are signed in" },
      { name: "access", title: "Allow access to this computer", on: true },
      { name: "files", title: "Whoever connects can use my files", on: true },
    ]);
    expect(page.repair).toBeNull();
  });

  it("shows a PC the service shares, and that its switches need an administrator", () => {
    const page = view(byService(), windows);
    expect(page.rows[0]).toMatchObject({ value: "Yes" });
    expect(page.repair).toBeNull();
    expect(page.notes.join(" ")).toContain("administrator");
    expect(view(standing(), windows).notes.join(" ")).not.toContain("administrator");
  });

  it("says who is connected, and that nobody gets in alone while access is off", () => {
    expect(view(standing({ connected: ["Mona", "Sam"] }), windows).lead).toBe("Connected now: Mona, Sam.");
    expect(view(standing({ access: false }), windows).lead).toContain("asked here");
    expect(view(byService({ access: false }), windows).lead).toContain("sign-in screen");
    expect(view(standing({ access: false, connected: ["Mona"] }), windows).lead).toMatch(/Mona.*asked here/);
  });

  it("does not say that a PC can be reached after a restart when nobody can", () => {
    const restart = (now: Standing) => view(now, windows).rows.find((row) => row.name === "restart");
    expect(restart(byService())).toMatchObject({ value: "Yes" });
    expect(restart(byService({ access: false }))).toMatchObject({ value: "Only while you are signed in" });
    expect(restart(byService({ access: false, after_restart: "no" }))).toMatchObject({ value: "No" });
    expect(restart(byService({ kind: "no_screen" }))).toBeUndefined();
  });

  it("leaves the switch for files out when a service does not say how it stands", () => {
    expect(view(byService({ files: null }), windows).rows.map((row) => row.name)).toEqual(["restart", "access"]);
  });

  it("says that it is not connected and tries again, and offers nothing that needs the server", () => {
    const page = view(standing({ kind: "not_connected", online: false, can_have_service: true }), windows);
    expect(page.title).toBe("Den PC is not connected to remote.example.com");
    expect(page.lead).toContain("tries again");
    expect(page.repair).toBeNull();
    expect(page.rows).toHaveLength(3);
  });

  it("never says connected for a removed PC, a stopped service or a screen that cannot be shared", () => {
    for (const kind of ["removed", "service_stopped", "no_screen"] as const) {
      const page = view(byService({ kind }), windows);
      expect(page.title, kind).not.toContain("is connected");
      expect(page.tone, kind).toBe("bad");
    }
  });

  it("shows no switches where nothing would hear them", () => {
    expect(view(byService({ kind: "removed" }), windows).rows).toEqual([]);
    expect(view(byService({ kind: "service_stopped" }), windows).rows).toEqual([]);
    expect(view(byService({ kind: "no_screen" }), windows).rows.map((row) => row.name)).toEqual(["access", "files"]);
  });

  it("does not take a helper that says nothing yet for a PC that was never added", () => {
    const page = view(standing({ kind: "starting", name: "", server: "" }), windows);
    expect(page).toMatchObject({ title: "Starting", rows: [], repair: null, notes: [] });
  });

  it("has words for a PC without a name", () => {
    expect(view(standing({ name: "" }), windows).title).toBe("This PC is connected to remote.example.com");
    expect(view(standing({ name: "" }), null, "this Mac").title).toBe("This Mac is connected to remote.example.com");
  });

  it("passes on why something did not work", () => {
    expect(view(byService({ kind: "service_stopped", problem: "It is disabled." }), windows).problem).toBe("It is disabled.");
  });

  it("says why there is no service on this computer", () => {
    expect(view(standing({ no_service_why: "mac" }), null).notes.join(" ")).toContain("On a Mac");
    expect(view(standing({ no_service_why: "wayland", after_restart: "no" }), null).notes.join(" ")).toContain("Wayland");
    expect(view(standing({ no_service_why: "no_systemd" }), null).notes.join(" ")).toContain("systemd");
    expect(view(standing({ no_service_why: "no_pkexec" }), null).notes.join(" ")).toContain("pkexec");
  });

  it("says what it means that the app does not start by itself", () => {
    expect(view(standing({ after_restart: "no" }), windows).rows[0]).toMatchObject({ value: "No" });
    expect(view(standing({ after_restart: "no" }), windows).notes.join(" ")).toContain("does not start by itself");
  });
});

describe("the one repair button", () => {
  const label = (now: Standing, held: Permissions | null = windows, here = "this PC") => view(now, held, here).repair?.label ?? null;

  it("names what helps", () => {
    expect(label(byService({ kind: "service_stopped" }))).toBe("Repair the service");
    expect(label(byService({ kind: "removed" }))).toBe("Add this PC again");
    expect(label(standing({ kind: "removed" }), mac("granted", "granted"), "this Mac")).toBe("Add this Mac again");
    expect(label(standing(), mac("denied", "granted"))).toBe("Allow Screen Recording");
    expect(label(standing(), mac("granted", "denied"))).toBe("Allow Accessibility");
    expect(view(standing(), mac("denied", "granted")).tone).toBe("warn");
    expect(label(standing({ can_have_service: true, service_version: "0.11.0" }))).toBe("Finish setting up the service");
    expect(label(standing({ can_have_service: true }))).toBe("Set up the service");
  });

  it("is the first that applies, in the order of the list", () => {
    const all = { can_have_service: true, service_version: "0.11.0" };
    expect(label(standing({ ...all, kind: "service_stopped" }), mac("denied", "denied"))).toBe("Repair the service");
    expect(label(standing({ ...all, kind: "removed" }), mac("denied", "denied"))).toBe("Add this PC again");
    expect(label(standing(all), mac("denied", "denied"))).toBe("Allow Screen Recording");
    expect(label(standing(all), mac("granted", "denied"))).toBe("Allow Accessibility");
  });

  it("asks for no permission the service does not need, and for none outside a Mac", () => {
    expect(label(byService(), mac("denied", "denied"))).toBeNull();
    expect(label(standing(), { system: "linux", screen: "unknown", control: "denied" })).toBeNull();
    expect(view(standing(), { system: "linux", screen: "unknown", control: "denied" }).notes.join(" ")).toContain("mouse and keyboard");
  });

  it("asks for the Mac's permissions also while the server is away", () => {
    expect(label(standing({ kind: "not_connected", online: false }), mac("denied", "granted"))).toBe("Allow Screen Recording");
  });

  it("does not offer the service while access is off: at the sign-in screen nobody could be asked", () => {
    expect(label(standing({ can_have_service: true, access: false }))).toBeNull();
    expect(label(standing({ can_have_service: true, access: false, service_version: "0.11.0" }))).toBeNull();
  });

  it("does not offer a service that cannot help with this screen", () => {
    expect(label(byService({ kind: "no_screen", can_have_service: true }))).toBeNull();
  });
});

describe("what went wrong", () => {
  it("is said once, and why a request ended is said on this page too", () => {
    expect(failure(null, "It is disabled.", "this PC")).toEqual({ problem: "It is disabled.", failed: "", bySwitch: false });
    expect(failure({ what: "service", text: "It is disabled." }, "It is disabled.", "this PC")).toEqual({ problem: "", failed: "It is disabled.", bySwitch: false });
    expect(failure({ what: "add", text: "Rejected." }, "", "this Mac").failed).toBe("This Mac was not added: Rejected.");
    expect(failure({ what: "files", text: "Could not save the setting." }, "", "this PC").bySwitch).toBe(true);
  });
});

describe("what Connect on the first page asks for", () => {
  it("uses the service only when it is possible, ticked, and the PC may be reached with nobody here", () => {
    expect(addService(true, true, true)).toBe(true);
    expect(addService(true, true, false)).toBe(false);
    expect(addService(false, true, true)).toBe(false);
    expect(addService(true, false, true)).toBe(false);
  });
});
