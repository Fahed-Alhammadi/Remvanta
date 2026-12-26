import { describe, expect, it } from "vitest";
import { administratorAsks, permissionRows, serviceView, takeOver } from "./thiscomputer-logic";

describe("what this computer still needs from its system to be shared", () => {
  it("lists both permissions on a Mac, with what is missing first to act on", () => {
    const rows = permissionRows({ system: "macos", screen: "denied", control: "granted" });
    expect(rows).toEqual([
      { name: "screen", title: "Screen recording", allowed: false, why: "Without it people who connect see a black screen." },
      { name: "control", title: "Accessibility", allowed: true, why: "Without it people who connect can look but not use the mouse and keyboard." },
    ]);
  });
  it("says nothing on a system that asks for nothing", () => {
    expect(permissionRows({ system: "windows", screen: "granted", control: "granted" })).toEqual([]);
    expect(permissionRows({ system: "linux", screen: "unknown", control: "granted" })).toEqual([]);
  });
  it("shows what is refused on any system", () => {
    expect(permissionRows({ system: "linux", screen: "granted", control: "denied" }).map((row) => row.name)).toEqual(["control"]);
  });
});

describe("serviceView", () => {
  const status = { version: "0.5.0", enrolled: true, name: "Front desk", server: "https://remote.example.com", organization: "Home Lab", online: true,
    unattended: true, verification_code: "12-34-56", key_protection: "hardware", connected: [] as string[] };
  it("shows a PC the service added", () => {
    const view = serviceView(status);
    expect(view.lead).toBe("This PC is added to Home Lab by the Remvanta service. It can be reached before anyone has signed in and while it is locked.");
    expect(view.rows.map((row) => row.title)).toEqual(["Name", "Server", "Verification code", "Device key", "Service"]);
    expect(view.rows[1]).toEqual({ title: "Server", value: "Connected · https://remote.example.com", good: true });
    expect(view.rows[4]?.value).toBe("Running, version 0.5.0");
    expect(view.unattended).toBe(true);
    expect(view.connected).toBe("Nobody is connected.");
  });
  it("names who is connected", () => {
    expect(serviceView({ ...status, connected: ["Mona"] }).connected).toBe("Connected now: Mona.");
    expect(serviceView({ ...status, connected: ["Mona", "Sam"] }).connected).toBe("Connected now: Mona, Sam.");
  });
  it("says so when a Linux PC's screen cannot be shared right now", () => {
    const view = serviceView({ ...status, online: false, no_screen: true });
    expect(view.lead).toBe("This PC is added to Home Lab by the Remvanta service, but what its screen shows now cannot be shared: a Wayland session or a text terminal is in front. Nobody can connect until an X11 screen is.");
    expect(view.rows[1]).toEqual({ title: "Server", value: "Not connected · https://remote.example.com", good: false });
  });
  it("names who asks for an administrator on each system", () => {
    expect(administratorAsks("windows")).toBe("Windows asks");
    expect(administratorAsks("linux")).toBe("the system asks for an administrator's password");
  });
  it("says so when the service has not added the PC yet", () => {
    const view = serviceView({ ...status, enrolled: false, name: "", online: false });
    expect(view.lead).toContain("not added to a server yet");
    expect(view.unattended).toBe(null);
  });
  it("says so when the service says nothing", () => {
    const view = serviceView(null);
    expect(view.lead).toContain("does not answer");
    expect(view.rows).toEqual([]);
    expect(view.unattended).toBe(null);
  });
});

describe("handing this PC over to the service", () => {
  const added = { version: "0.5.0", enrolled: true, name: "Study", server: "https://remote.example.com", organization: "Home Lab", online: true, unattended: true, verification_code: "AAAA", key_protection: "hardware", connected: [] };

  it("is offered on a Windows PC the app has added, when no service is set up", () => {
    const offer = takeOver({ possible: true, installed: false, appAdded: true, status: null });
    expect(offer?.button).toBe("Set up the service…");
    expect(offer?.text).toContain("before anyone has signed in");
    expect(offer?.text).toContain("administrator");
    expect(offer?.text).toContain("keeps its name and its group");
    expect(offer?.text).toContain("This app stays added");
    expect(offer?.text).not.toContain("add this app again");
  });

  it("is offered when the service is set up but the PC is not added through it", () => {
    expect(takeOver({ possible: true, installed: true, appAdded: true, status: { ...added, enrolled: false } })?.button).toBe("Move this PC to the service…");
    expect(takeOver({ possible: true, installed: true, appAdded: true, status: null })?.button).toBe("Move this PC to the service…");
  });

  it("tells a Linux PC's person what the service can share", () => {
    const offer = takeOver({ possible: true, installed: false, appAdded: true, status: null, system: "linux" });
    expect(offer?.text).toContain("the system asks for an administrator's password");
    expect(offer?.text).toContain("Only an X11 screen can be shared this way, not Wayland.");
    expect(takeOver({ possible: true, installed: false, appAdded: true, status: null })?.text).not.toContain("X11");
  });

  it("is not offered where there is no service, before the PC is added, or once the service has the PC", () => {
    expect(takeOver({ possible: false, installed: false, appAdded: true, status: null })).toBeNull();
    expect(takeOver({ possible: true, installed: false, appAdded: false, status: null })).toBeNull();
    expect(takeOver({ possible: true, installed: true, appAdded: true, status: added })).toBeNull();
  });

  it("says that the service shares the PC by its address when there is no server", () => {
    const direct = { enabled: true, has_password: true, port: 47820, discoverable: true, listening: true, problem: "", addresses: ["192.168.1.20"], callers: [] };
    const status = { version: "0.7.0", enrolled: false, name: "", server: "", organization: "", online: false, unattended: false, verification_code: "", key_protection: "", connected: ["Laptop"], direct };
    expect(serviceView(status).lead).toContain("by its address");
    expect(serviceView(status).connected).toBe("Connected now: Laptop.");
    expect(serviceView({ ...status, direct: { ...direct, enabled: false } }).lead).toContain("not added to a server");
    expect(serviceView({ ...status, no_screen: true }).lead).toContain("X11");
    expect(serviceView({ ...status, refused: "0.8.0" }).rows.at(-1)?.value).toContain("Version 0.8.0 did not work");
  });
});
