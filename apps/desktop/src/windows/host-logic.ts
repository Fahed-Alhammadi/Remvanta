// What the question window and the banner say and send. No drawing here.
import type { Request, Session } from "../core";

/** What a person may allow beyond seeing the screen, in the order the window lists it. */
const EXTRAS: { capability: string; label: string }[] = [
  { capability: "control", label: "Also let them use the mouse and keyboard" },
  { capability: "clipboard", label: "Also let them use the clipboard" },
  { capability: "files", label: "Also let them send files to this computer" },
  { capability: "browse", label: "Also let them open and copy your files" },
  { capability: "audio", label: "Also let them hear this computer's sound" },
];

/** The tick boxes for this request: only for what was asked. */
export function extras(request: Request) {
  return EXTRAS.filter((extra) => request.capabilities.includes(extra.capability));
}

/** What Allow grants: the screen, and each asked thing that is ticked. */
export function granted(request: Request, ticked: ReadonlySet<string>): string[] {
  return ["view", ...extras(request).map((extra) => extra.capability).filter((capability) => ticked.has(capability))];
}

export function from(request: Request): string {
  return request.controller_platform === "browser" ? `From a web browser, “${request.controller_name}”` : `From the device “${request.controller_name}”`;
}

/** Whole seconds until the request ends, never below zero. */
export function secondsLeft(expiresAt: string, now: number): number {
  const end = Date.parse(expiresAt);
  return Number.isNaN(end) ? 0 : Math.max(0, Math.ceil((end - now) / 1000));
}

/** The sessions in which this computer is being seen right now. */
export function hostSessions(sessions: Record<string, Session>): Session[] {
  return Object.values(sessions).filter((s) => s.role === "host" && ["connecting", "connected", "reconnecting"].includes(s.state));
}

export function bannerText(sessions: Session[]): string {
  if (sessions.length > 1) return `${sessions.length} people are connected to this computer`;
  const session = sessions[0];
  if (!session) return "";
  const who = session.peer_name || "Someone";
  if (session.state === "reconnecting") return `${who} is reconnecting`;
  if (session.state !== "connected") return `${who} is connecting`;
  return session.capabilities.includes("control") ? `${who} is controlling this computer` : `${who} is viewing this computer`;
}
