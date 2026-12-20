import { describe, expect, it } from "vitest";
import { endText, finalReason } from "./endtext";

describe("why a session ended", () => {
  it("uses the stopping side's own word when there is one", () => {
    expect(endText("ended_by_host", "capture_failed")).toBe("The other computer could not capture its screen.");
    expect(finalReason("ended_by_host", "capture_failed")).toBe("capture_failed");
  });
  it("keeps the server's reason when no word was given", () => {
    expect(endText("ended_by_host")).toBe("Ended by host");
    expect(endText("ended_by_host", "")).toBe("Ended by host");
    expect(finalReason("max_duration", undefined)).toBe("max_duration");
  });
  it("does not let a word replace what the server decided itself", () => {
    expect(finalReason("device_revoked", "capture_failed")).toBe("device_revoked");
    expect(endText("device_revoked", "capture_failed")).toBe("Device revoked");
  });
  it("says so when the word is one this version does not know", () => {
    expect(endText("ended_by_host", "unknown")).toBe("The session ended for a reason this version does not know.");
    expect(endText("ended_by_controller", "something new")).toBe("The session ended for a reason this version does not know.");
  });
  it("rewords a reason it has no text for", () => {
    expect(endText("negotiation_timeout")).toBe("Negotiation timeout");
    expect(endText(undefined)).toBe("");
  });
});
