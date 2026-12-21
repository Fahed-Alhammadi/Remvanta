import { describe, expect, it } from "vitest";
import { permissionRows, serviceView } from "./thiscomputer-logic";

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
