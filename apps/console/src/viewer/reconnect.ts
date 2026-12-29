// When the page connects again by itself, and when it must not. Two steps: the same session
// goes on while its lease lasts (session.ts), and after that a new one may take its place
// (connection.ts). A computer is never shown for longer than the server vouches for it.

import { ApiError } from "../api";
import { after } from "./clock";

/** The server's lease. This long after its last word the page stops showing the computer. */
export const LEASE = 30_000;
/** So long without a word, on a connection that looks open, and the page asks for a new one. */
export const SILENCE = 16_000;
/** How long one request may take while the page tries to come back. */
export const PATIENCE = 5_000;
/** How long new sessions are tried after an interruption, and how often. At most this long after the lease. */
export const AGAIN_FOR = 120_000;
export const AGAIN_EVERY = 5_000;
/** A connection that held this long was a good one: the next interruption gets the full time again. */
export const HELD = 30_000;

/** The wait before try number `n` (from 0) to come back to the same session: 1, 2, 4, then 8 seconds. */
export function backWait(n: number): number {
  return Math.min(8, 2 ** n) * 1000;
}

/**
 * The server was not there: it gave no answer, or the proxy in front of it answered instead. All else it said itself.
 * The server always answers in JSON, so what cannot be read is the proxy's, whatever its status: some say 404 while the server is away.
 */
export function serverAway(error: unknown): boolean {
  if (!(error instanceof ApiError)) return false;
  return error.code === "UNREACHABLE" || error.code === "BAD_RESPONSE" || [502, 503, 504].includes(error.status);
}

/** The refusal of a new session may pass: the server is not back yet, the computer is not, or the old session is still open there. */
export function mayPass(error: ApiError): boolean {
  return serverAway(error) || error.status >= 500 || error.code === "OFFLINE" || error.code === "BUSY";
}

const interruptions = ["connection_lost", "connection_failed", "lease_expired", "reconnect_timeout"];

/** The session broke off: nobody ended it, and no rule did. */
export function interrupted(reason: string): boolean {
  return interruptions.includes(reason);
}

/** Why a new try ended before it was connected, when that is worth another one. `failed`: the page could not get through. */
export function tryAgain(reason: string, failure: ApiError | undefined): boolean {
  if (reason === "refused") return !!failure && mayPass(failure);
  return reason === "failed" || reason === "negotiation_timeout" || interrupted(reason);
}

/** An answer that must come in time. What comes later is ignored. */
export function inTime<T>(answer: Promise<T>, ms = PATIENCE): Promise<T> {
  return new Promise((resolve, reject) => {
    const stop = after(ms, () => reject(new ApiError(0, "UNREACHABLE", "Your server did not answer in time.")));
    answer.then(resolve, reject).finally(stop);
  });
}
