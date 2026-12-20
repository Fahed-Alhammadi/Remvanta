import { reasonLabel } from "../format";

// What the connect page says when a connection through the server is over, or never started.
// Each entry is a heading and one or two plain sentences on what to do.

type Text = [string, string];

const byDetail: Record<string, Text> = {
  sign_in_refused: ["The computer refused the sign-in",
    "Check the user name and password for this computer. On Windows the account must also be allowed to use Remote Desktop. A VNC server gives no reason: check its password, and that it takes password sign-in."],
  unreachable: ["The computer did not answer",
    "Check that it is switched on, that its address and port are right, and that Remote Desktop or its VNC server is turned on. Your server must be able to reach it over the network."],
  taken_over: ["Someone else signed in to that computer",
    "Windows lets one person at a time use an account over Remote Desktop. The newer sign-in took over."],
  gateway_failed: ["The connection could not be started",
    "The part of your server that speaks RDP and VNC reported a problem. The server's log says more."],
};

const byReason: Record<string, Text> = {
  ended_by_controller: ["You disconnected", "The connection is closed. Programs on that computer keep running."],
  ended_by_host: ["The computer ended the connection", "It was signed out, restarted, or closed the connection itself."],
  ended_by_admin: ["An owner or admin ended the connection", "They stopped this session from the console."],
  connection_failed: byDetail.gateway_failed!,
  negotiation_timeout: ["The connection took too long", "The computer did not show its screen in time. Try again."],
  max_duration: ["The session reached its time limit", "Your organization limits how long one session may last. You can connect again."],
  policy_changed: ["The rules for this computer changed", "Its group's policy was changed while you were connected. You can connect again if you are still allowed."],
  device_revoked: ["This computer was removed", "It was removed from the server while you were connected."],
  user_disabled: ["Your access was removed", "Your account or your place in this computer's group changed."],
  server_restarted: ["Your server restarted", "That closed the connection. You can connect again."],
  cancelled: ["The connection was cancelled", "It was stopped before the screen was shown."],
};

/** Why a connection ended, from the server's reason and its own word for the cause. */
export function gatewayEnding(reason: string, detail: string): Text {
  if (detail && Object.hasOwn(byDetail, detail)) return byDetail[detail]!;
  if (Object.hasOwn(byReason, reason)) return byReason[reason]!;
  return ["The connection ended", reason ? reasonLabel(reason) : "It ended before the screen could be shown."];
}

const refusals: Record<string, Text> = {
  MFA_REQUIRED: ["Two-step sign-in is needed",
    "Nobody at this computer is asked before you connect, so your account must use two-step sign-in. Set it up on your Account page, then come back."],
  UNATTENDED_NOT_ALLOWED: ["The policy does not allow this",
    "Nobody at this computer is asked before you connect. An owner or admin must allow unattended access in the policy of its group."],
  STEP_UP_REQUIRED: ["It was not confirmed that it is you", "Connecting needs a fresh check that it is really you. Try again and enter your code."],
  BUSY: ["Someone is already connected", "One person at a time can use this computer through the server. Try again when they are done."],
  ACCESS_DENIED: ["You may not connect to this computer", "Ask an owner or admin to add you to its group."],
  NOT_FOUND: ["This computer is not there any more", "It may have been removed, or you may no longer have access to it."],
  UNREACHABLE: ["Your server cannot be reached", "Check the network and try again."],
};

/** Why the server would not start a connection, from its error code. */
export function gatewayRefusal(code: string, message: string): Text {
  return Object.hasOwn(refusals, code) ? refusals[code]! : ["The connection was not started", message];
}
