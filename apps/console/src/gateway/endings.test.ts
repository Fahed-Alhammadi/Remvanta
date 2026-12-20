import { describe, expect, it } from "vitest";
import { gatewayEnding, gatewayRefusal } from "./endings";

describe("why a connection through the server ended", () => {
  it("names a refused sign-in and what to check", () => {
    const [title, text] = gatewayEnding("connection_failed", "sign_in_refused");
    expect(title).toBe("The computer refused the sign-in");
    expect(text).toContain("user name and password");
  });
  it("names a computer that did not answer", () => {
    expect(gatewayEnding("connection_failed", "unreachable")[0]).toBe("The computer did not answer");
  });
  it("tells an end at the computer from a failure to start", () => {
    expect(gatewayEnding("ended_by_host", "")[0]).toBe("The computer ended the connection");
    expect(gatewayEnding("ended_by_host", "taken_over")[0]).toBe("Someone else signed in to that computer");
    expect(gatewayEnding("connection_failed", "gateway_failed")[0]).toBe("The connection could not be started");
  });
  it("says who stopped it when a person did", () => {
    expect(gatewayEnding("ended_by_controller", "")[0]).toBe("You disconnected");
    expect(gatewayEnding("ended_by_admin", "")[0]).toBe("An owner or admin ended the connection");
    expect(gatewayEnding("device_revoked", "")[0]).toBe("This computer was removed");
  });
  it("has words for a reason it does not know", () => {
    expect(gatewayEnding("something_new", "")).toEqual(["The connection ended", "Something new"]);
    expect(gatewayEnding("", "")).toEqual(["The connection ended", "It ended before the screen could be shown."]);
  });
});

describe("why the server would not start a connection", () => {
  it("says what the person can do about it", () => {
    expect(gatewayRefusal("MFA_REQUIRED", "x")[0]).toBe("Two-step sign-in is needed");
    expect(gatewayRefusal("UNATTENDED_NOT_ALLOWED", "x")[1]).toContain("policy");
    expect(gatewayRefusal("BUSY", "x")[0]).toBe("Someone is already connected");
  });
  it("falls back to the server's own words", () => {
    expect(gatewayRefusal("NEW_CODE", "The server said this.")).toEqual(["The connection was not started", "The server said this."]);
  });
});
