import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api";
import { backWait, inTime, interrupted, serverAway, tryAgain } from "./reconnect";

const answer = (status: number, code: string) => new ApiError(status, code, "");
afterEach(() => vi.useRealTimers());

describe("when the page tries again", () => {
  it("waits 1, 2, 4 and then 8 seconds", () => {
    expect([0, 1, 2, 3, 4, 20].map(backWait)).toEqual([1000, 2000, 4000, 8000, 8000, 8000]);
  });

  it("goes on with a session only while the server is not there", () => {
    for (const e of [answer(0, "UNREACHABLE"), answer(502, "BAD_RESPONSE"), answer(503, "ERROR"), answer(504, "BAD_RESPONSE"), answer(500, "BAD_RESPONSE"),
      // A proxy that dropped the route, and one that shows a page of its own.
      answer(404, "BAD_RESPONSE"), answer(200, "BAD_RESPONSE")]) expect(serverAway(e), e.code + e.status).toBe(true);
    for (const e of [answer(401, "UNAUTHENTICATED"), answer(403, "FORBIDDEN"), answer(404, "NOT_FOUND"), answer(500, "INTERNAL"), new Error("x")]) expect(serverAway(e)).toBe(false);
  });

  it("starts anew only after an interruption", () => {
    for (const r of ["connection_lost", "connection_failed", "lease_expired", "reconnect_timeout"]) expect(interrupted(r)).toBe(true);
    for (const r of ["ended_by_controller", "ended_by_host", "device_revoked", "policy_changed", "user_changed", "max_duration", "peer_unverified", "app_closed", "refused", "other_tab", "signed_out", "unknown", ""]) expect(interrupted(r), r).toBe(false);
  });

  it("takes up a refused try only when the refusal may pass", () => {
    for (const e of [answer(0, "UNREACHABLE"), answer(404, "BAD_RESPONSE"), answer(500, "INTERNAL"), answer(409, "OFFLINE"), answer(409, "BUSY")]) expect(tryAgain("refused", e), e.code).toBe(true);
    for (const e of [answer(401, "UNAUTHENTICATED"), answer(403, "STEP_UP_REQUIRED"), answer(403, "UNATTENDED_OFF"), answer(403, "MFA_REQUIRED"), undefined]) expect(tryAgain("refused", e)).toBe(false);
    expect(tryAgain("failed", undefined)).toBe(true);
    expect(tryAgain("ended_by_controller", undefined)).toBe(false);
    expect(tryAgain("peer_unverified", undefined)).toBe(false);
  });

  it("does not wait for ever for an answer", async () => {
    vi.useFakeTimers();
    const late = inTime(new Promise(() => {}), 5000);
    const seen = expect(late).rejects.toMatchObject({ code: "UNREACHABLE" });
    await vi.advanceTimersByTimeAsync(5000);
    await seen;
    await expect(inTime(Promise.resolve(7))).resolves.toBe(7);
  });
});
