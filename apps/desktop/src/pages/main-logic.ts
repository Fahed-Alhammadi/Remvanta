// What the main page says about this computer. No drawing here.
import type { Permissions, Standing } from "../bridge";
import type { Desk } from "../desk";

export type Row =
  | { name: "restart"; title: string; value: string }
  | { name: "access" | "files"; title: string; on: boolean };

/** The one thing a person can do about what is not right. `why` stands next to its button. */
export interface Repair { what: "service" | "again" | "screen" | "control" | "finish" | "setup"; label: string; why: string }

export interface View {
  title: string; tone: "good" | "warn" | "bad" | "off"; lead: string;
  /** Why the last try did not work, in the words of the app or the service. */
  problem: string;
  rows: Row[]; repair: Repair | null; notes: string[];
}

const AFTER_RESTART: Record<Standing["after_restart"], string> = { yes: "Yes", signed_in: "Only while you are signed in", no: "No" };

/** The server as a person knows it: without the scheme, with a port if it has one. */
export function hostOf(server: string): string {
  return server.trim().replace(/^[a-z]+:\/\//i, "").replace(/\/.*$/, "") || "your server";
}

/** Who asks when something needs an administrator. The first page says it before the click. */
export function administratorAsks(windows: boolean): string {
  return windows ? "Windows asks for an administrator once." : "The system asks for an administrator's password once.";
}

/**
 * Whether Connect sets up the service. With "when nobody is here" off it does not: at the
 * sign-in screen there is nobody who could be asked.
 */
export function addService(possible: boolean, unattended: boolean, ticked: boolean): boolean {
  return possible && unattended && ticked;
}

function lead(now: Standing, here: string): string {
  switch (now.kind) {
    case "removed": return `The server does not accept ${here} any more, so nobody can connect.`;
    case "service_stopped": return `The Remvanta service on ${here} is not running, so nobody can connect.`;
    case "no_screen": return "A Wayland session or a text terminal is in front. Nobody can connect until an X11 screen is.";
    case "not_connected": return "Nobody can connect until the server answers. It tries again by itself.";
    case "connected": {
      const who = now.connected.length ? `Connected now: ${now.connected.join(", ")}.` : "";
      if (now.access) return who || "Nobody is using it from far right now.";
      const off = now.by_service
        ? "Access is off: each connection is asked here first, and nobody can connect at the sign-in screen."
        : "Access is off: each connection is asked here first.";
      return who ? `${who} ${off}` : off;
    }
    default: return "";
  }
}

function title(now: Standing, here: string): string {
  const name = now.name || here.charAt(0).toUpperCase() + here.slice(1);
  const host = hostOf(now.server);
  switch (now.kind) {
    case "connected": return `${name} is connected to ${host}`;
    case "not_connected": return `${name} is not connected to ${host}`;
    case "removed": return `${name} was removed from ${host}`;
    case "service_stopped": return `${name} cannot be reached`;
    case "no_screen": return `${name} cannot share this screen`;
    default: return "Starting";
  }
}

/** The first that applies: what keeps everybody out comes before what only makes it better. */
function repair(now: Standing, held: Permissions | null, here: string): Repair | null {
  if (now.kind === "service_stopped") return { what: "service", label: "Repair the service", why: "This starts the service again. An administrator has to agree." };
  if (now.kind === "removed") {
    return { what: "again", label: `Add ${here} again`, why: `Check the server's address, then accept ${here} on the server's web page, like the first time.` };
  }
  if (now.kind !== "connected" && now.kind !== "not_connected") return null;
  if (now.by_service) return null;
  // Only a Mac has these questions. Elsewhere there is nothing a button could ask.
  if (held?.system === "macos" && held.screen === "denied") {
    return { what: "screen", label: "Allow Screen Recording", why: "Without it people who connect see a black screen. macOS may ask you to quit and open Remvanta again." };
  }
  if (held?.system === "macos" && held.control === "denied") {
    return { what: "control", label: "Allow Accessibility", why: "Without it people who connect can look, but not use the mouse and keyboard." };
  }
  // The service takes this computer over through the server: without a connection it cannot.
  // And with access off it would be of no use: nobody could be asked at the sign-in screen.
  if (now.kind !== "connected" || !now.can_have_service || !now.access) return null;
  const better = `With the service ${here} can also be reached after a restart and while it is locked. It keeps its name and its group. An administrator has to agree once.`;
  return now.service_version
    ? { what: "finish", label: "Finish setting up the service", why: `The service is installed but does not share ${here} yet. ${better}` }
    : { what: "setup", label: "Set up the service", why: better };
}

const NO_SERVICE: Record<Standing["no_service_why"], string> = {
  "": "",
  mac: "On a Mac somebody has to sign in after a restart before it can be reached.",
  wayland: "This desktop uses Wayland. Somebody here has to allow the picture each time, and the mouse and keyboard do not work from far. An X11 session has neither limit.",
  no_systemd: "The service that would share this computer after a restart needs systemd, and this system has none.",
  no_pkexec: "The service that would share this computer after a restart needs pkexec to ask for an administrator. Install it, then open this window again.",
};

/** What went wrong, each thing once: `problem` is what the standing says, `failed` what came of a button or switch here. */
export function failure(failed: Desk["failed"], problem: string, here: string): { problem: string; failed: string; bySwitch: boolean } {
  if (!failed) return { problem, failed: "", bySwitch: false };
  const text = failed.what === "add" ? `${here.charAt(0).toUpperCase() + here.slice(1)} was not added: ${failed.text}` : failed.text;
  return { problem: problem === failed.text ? "" : problem, failed: text, bySwitch: failed.what === "access" || failed.what === "files" };
}

/** What the main page shows. `here`: "this PC", "this Mac" or "this computer". */
export function view(now: Standing, held: Permissions | null, here = "this PC"): View {
  const shares = now.kind === "connected" || now.kind === "not_connected" || now.kind === "no_screen";
  const rows: Row[] = [];
  const notes: string[] = [];
  if (shares) {
    // With access off somebody here is asked each time, and nobody can be before the sign-in. A
    // screen that cannot be shared now says nothing about the next start.
    const after = now.after_restart === "yes" && !now.access ? "signed_in" : now.after_restart;
    if (now.kind !== "no_screen") rows.push({ name: "restart", title: "Works after a restart and when locked", value: AFTER_RESTART[after] });
    rows.push({ name: "access", title: "Allow access to this computer", on: now.access });
    // A service from before this switch does not say how it stands: that is not "off".
    if (now.files !== null) rows.push({ name: "files", title: "Whoever connects can use my files", on: now.files });
    if (now.by_service) {
      notes.push("Changing a switch needs an administrator.");
    } else {
      if (now.after_restart === "no") notes.push("Remvanta does not start by itself here. After a restart nobody can connect until somebody opens it.");
      if (NO_SERVICE[now.no_service_why]) notes.push(NO_SERVICE[now.no_service_why]);
      if (held && held.system !== "macos" && held.control === "denied" && now.no_service_why !== "wayland") {
        notes.push("This screen does not let the app use the mouse and keyboard: people who connect can only look.");
      }
    }
    if (now.kind === "connected") notes.push(`You can close this window: ${here} stays connected.`);
  }
  const help = repair(now, held, here);
  return {
    title: title(now, here), lead: lead(now, here), problem: now.problem, rows, notes, repair: help,
    // Connected, but whoever connects sees nothing or can only look.
    tone: now.kind === "connected" ? (help?.what === "screen" || help?.what === "control" ? "warn" : "good") : now.kind === "starting" || now.kind === "not_connected" ? "off" : "bad",
  };
}
