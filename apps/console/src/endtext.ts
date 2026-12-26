import { reasonLabel } from "./format";

/** What the side that stopped a session may say about why. The server sends nothing else. */
const details: Record<string, string> = {
  lease_expired: "It lost contact with the server and stopped by itself.",
  peer_unverified: "The other device could not be verified.",
  unattended_refused: "That computer refused a connection that nobody there approved.",
  connection_failed: "The two sides could not reach each other.",
  connection_lost: "The connection was lost.",
  permission_missing: "The other computer has no permission to share its screen.",
  capture_failed: "The other computer could not capture its screen.",
  app_closed: "The app on that computer was closed.",
  unenrolled: "That computer was removed from the server.",
  unattended_off: "Connections with nobody there were turned off on that computer.",
  unknown: "The session ended for a reason this version does not know.",
  // From before 0.11: said by the server itself, about a connection it made to a computer by RDP or VNC.
  sign_in_refused: "The computer refused the user name or password.",
  unreachable: "The computer did not answer at its address.",
  taken_over: "Someone else signed in to that computer.",
  gateway_failed: "The server could not start the connection.",
};

/** From before 0.11: the words only the server said, about a connection by RDP or VNC. They explain a failed connection too. */
const gatewayDetails = ["sign_in_refused", "unreachable", "taken_over", "gateway_failed"];

/** A word only explains "an endpoint stopped it"; what the server decided itself stands. */
function explains(reason: string | undefined, detail: string | undefined): detail is string {
  return !!detail && (reason === "ended_by_host" || reason === "ended_by_controller" || (reason === "connection_failed" && gatewayDetails.includes(detail)));
}

/** The one reason for an ended session: the stopping side's word when it gave one, else the server's. */
export function finalReason(reason: string | undefined, detail: string | undefined): string {
  if (!explains(reason, detail)) return reason ?? "";
  return Object.hasOwn(details, detail) ? detail : "unknown";
}

/** Why a session ended, as a short text for the console. */
export function endText(reason: string | undefined, detail?: string): string {
  if (!explains(reason, detail)) return reasonLabel(reason);
  return Object.hasOwn(details, detail) ? details[detail]! : details.unknown!;
}
