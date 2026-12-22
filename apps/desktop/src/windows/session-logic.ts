// What the session window says. No drawing here.
import { fileSize } from "../../../console/src/format";
import type { Device, Known, Session, Transfer } from "../core";

// The words the core gives for an end (core/crates/engine/src/ending.rs and the server's reasons).
const ENDS: Record<string, string> = {
  declined: "The request was declined.",
  denied: "The request was declined.",
  approval_timeout: "Nobody answered the request in time.",
  expired: "Nobody answered the request in time.",
  peer_unverified: "Identity could not be verified. Connection stopped.",
  unattended_refused: "That computer refused a connection that nobody there approved.",
  permission_missing: "The other computer needs permission to share its screen.",
  capture_failed: "The other computer could not capture its screen.",
  unattended_off: "Connections with nobody there were turned off on that computer.",
  unenrolled: "That computer was removed from the server.",
  app_closed: "The app on that computer was closed.",
  unknown: "The session ended for a reason this version does not know.",
  connection_failed: "The two computers could not reach each other.",
  connection_lost: "The connection was lost.",
  lease_expired: "The connection to your server was lost, so the session was stopped.",
  revoked: "Access was removed, so the session was stopped.",
  device_revoked: "Access was removed, so the session was stopped.",
  policy_changed: "Access was removed, so the session was stopped.",
  access_removed: "Access was removed, so the session was stopped.",
  max_duration: "The session reached its time limit.",
  ended_by_host: "The session was stopped on the other computer.",
};

/** A line about where the session stands, or "" while it simply runs. */
export function stateText(session: Session): string {
  const peer = session.peer_name || "the other computer";
  switch (session.state) {
    case "requested": return session.unattended ? `Connecting to ${peer}` : `Waiting for someone at ${peer} to allow it`;
    case "connecting": return `Connecting to ${peer}`;
    case "reconnecting": return "The connection was lost. Trying again";
    case "ended":
      if (session.via === "direct" && session.reason === "unattended_off") return "Access was taken back on that computer.";
      return ENDS[session.reason] ?? "The session ended.";
    default: return "";
  }
}

/** What the other computer runs: from the server's list, or for a direct session from what it said itself. */
export function peerSystem(session: Session | undefined, devices: Device[], saved: Known[]): { platform: string; os_version: string } {
  const id = session?.peer_device_id;
  if (session?.via === "direct") {
    const peer = saved.find((computer) => computer.device_id === id);
    return { platform: peer?.platform ?? "", os_version: peer?.system ?? "" };
  }
  const peer = devices.find((device) => device.id === id);
  return { platform: peer?.platform ?? "", os_version: peer?.os_version ?? "" };
}

/** A screen is named by its place. What its system calls it (often the same word for all) is only a hint. */
export function screenName(index: number): string {
  return `Screen ${index + 1}`;
}

const CLIPBOARD_ERRORS: Record<string, string> = {
  empty: "There is no text on the clipboard.",
  not_allowed: "The clipboard is not allowed in this session.",
  busy: "Wait a moment and try the clipboard again.",
  too_large: "That text is too long for the clipboard to carry.",
};

export function clipboardNote(event: { direction: string; bytes: number; error: string }): { text: string; bad: boolean } {
  if (event.error) return { text: CLIPBOARD_ERRORS[event.error] ?? "The clipboard could not be used.", bad: true };
  return { text: event.direction === "sent" ? "Your clipboard text is now on the other computer." : "The other computer's clipboard text is now on this computer.", bad: false };
}

const FILE_ERRORS: Record<string, string> = {
  no_space: "the other computer has no room for it",
  too_large: "it is too large",
  bad_name: "its name is not allowed",
  session_limit: "too many files were sent in this session",
  busy: "another file is still on its way",
  not_allowed: "files are not allowed in this session",
  disk: "it could not be written",
  checksum: "it arrived damaged",
  bad_data: "it arrived damaged",
};

export function fileNote(file: Transfer): { text: string; bad: boolean } {
  const sending = file.direction === "sending";
  switch (file.state) {
    case "done": return { text: sending ? `${file.name} was sent.` : `${file.name} was saved in the Remvanta folder of your downloads.`, bad: false };
    case "cancelled": return { text: `${file.name} was cancelled.`, bad: false };
    case "failed": {
      const why = FILE_ERRORS[file.error] ?? "the other computer refused it";
      const where = !sending && file.error === "no_space" ? "this computer has no room for it" : why;
      return { text: `${file.name} could not be ${sending ? "sent" : "received"}: ${where}.`, bad: true };
    }
    case "offered": return sending ? { text: `Waiting for the other computer to take ${file.name}`, bad: false } : { text: `The other computer offers ${file.name} (${fileSize(file.size)}).`, bad: false };
    default: {
      const part = file.size > 0 ? `, ${Math.floor((100 * file.done) / file.size)}%` : "";
      return { text: `${sending ? "Sending" : "Receiving"} ${file.name}${part}`, bad: false };
    }
  }
}
