// What a person started in the main window: what still runs, what was asked for, what went wrong
// and what stands in the page with the address. It lives above the pages, so that opening Settings
// or a change of the page loses none of it. No drawing and no calls here (bridge.ts has them).
import type { Standing } from "./bridge";

/** `add` asks a server, `service` repairs, `answer` is a button on the page with the code. */
export type What = "add" | "service" | "setup" | "access" | "files" | "leave" | "remove" | "permission" | "answer";

export interface Form {
  /** What was typed. Until then the field shows the last server this computer knew. */
  address: string | null;
  /** The two ticks. Both start on, also under "Add this PC again". */
  unattended: boolean; service: boolean;
  /** Opened with "Add this PC again". */
  open: boolean;
  /** The service's reason that is about the address before this one, or "". It is not told again. */
  hushed: string;
}

export interface Desk {
  standing: Standing | null;
  /** The one action everything else waits for. `begun`: its call is back, and only the standing has to follow. */
  running: { id: number; what: What; begun: boolean } | null;
  /** The switches as they were asked for, until they stand so. */
  wanted: { access?: boolean; files?: boolean };
  /** What an error of the core would be the answer to. */
  about: What | null;
  failed: { what: What; text: string } | null;
  /** An error from before it was known how this computer stands. It waits until that says what it is about. */
  early: { code: string; text: string } | null;
  form: Form;
}

export type DeskEvent =
  | { event: "standing"; now: Standing }
  /** `blocks`: nothing else can be started until it is over. */
  | { event: "start"; id: number; what: What; blocks: boolean; on?: boolean }
  | { event: "begun"; id: number }
  | { event: "rejected"; id: number; what: What; text: string }
  /** Time is up: show again how it really stands. */
  | { event: "settled"; id: number; what: What }
  | { event: "error"; code: string; message: string; session_id: string | null }
  | { event: "typed"; form: { address?: string; unattended?: boolean; service?: boolean } }
  | { event: "again"; open: boolean }
  /** The person has read what went wrong. */
  | { event: "seen" };

export const emptyDesk: Desk = {
  standing: null, running: null, wanted: {}, about: null, failed: null, early: null,
  form: { address: null, unattended: true, service: true, open: false, hushed: "" },
};

/** Whether an action has shown its effect. */
function arrived(what: What, now: Standing): boolean {
  switch (what) {
    // "Not connected" can also be a removed computer whose server has not refused it again yet.
    case "add": return !["not_added", "removed", "starting", "not_connected"].includes(now.kind);
    case "service": return now.kind !== "service_stopped" && now.kind !== "starting";
    case "setup": return now.by_service && ["connected", "not_connected", "no_screen"].includes(now.kind);
    case "leave": return now.kind === "not_added";
    default: return false;
  }
}

function without(wanted: Desk["wanted"], what: What): Desk["wanted"] {
  const { access, files } = wanted;
  return { ...(access !== undefined && what !== "access" && { access }), ...(files !== undefined && what !== "files" && { files }) };
}

/** Whether this computer is on a server now. One that is offline is when its request ended without a reason. */
function added(desk: Desk, now: Standing): boolean {
  const before = desk.standing;
  if (now.kind !== "not_connected") return now.kind === "connected";
  return before?.kind === "asking" && before.by_service === now.by_service && !now.problem && desk.failed?.what !== "add";
}

/** The service's reason as it stands now: a new address makes it an old one. */
function quiet(desk: Desk): string {
  return desk.standing?.problem || desk.form.hushed;
}

function stands(desk: Desk, now: Standing): Desk {
  const next = { ...desk, standing: now };
  for (const name of ["access", "files"] as const) {
    if (next.wanted[name] !== now[name]) continue;
    next.wanted = without(next.wanted, name);
    if (next.running?.what === name) next.running = null;
  }
  if (next.running && arrived(next.running.what, now)) next.running = null;
  // Added: the page with the address starts from the beginning the next time.
  if (added(desk, now)) {
    next.form = emptyDesk.form;
    if (next.about === "add") next.about = null;
    if (next.failed?.what === "add") next.failed = null;
  }
  // Another request, from whichever window: what became of the one before is old.
  if (now.kind === "asking" && desk.standing?.kind !== "asking" && next.failed?.what === "add") next.failed = null;
  // The service asked itself, or says something else: that is news, whatever it says.
  if (next.form.hushed && ((now.kind === "asking" && now.by_service) || (now.problem && now.problem !== next.form.hushed))) next.form = { ...next.form, hushed: "" };
  if (next.failed && ["service", "setup"].includes(next.failed.what) && arrived(next.failed.what, now)) next.failed = null;
  if (next.failed?.what === "answer" && now.kind !== "asking") next.failed = null;
  if (next.early) {
    const what = now.kind === "starting" ? null : blamed(next, next.early.code);
    if (what && !next.failed) next.failed = { what, text: next.early.text };
    if (what || now.kind === "connected") next.early = null;
  }
  return next;
}

/** What an error of the core is about, or null for one that belongs to nothing on these pages. */
function blamed(desk: Desk, code: string): What | null {
  const now = desk.standing;
  // The core says why a request ended just before it says that it ended.
  if (code.startsWith("JOIN_") || (now?.kind === "asking" && !now.by_service)) return "add";
  if (desk.about) return desk.about;
  return now?.kind === "not_added" || now?.kind === "removed" ? "add" : null;
}

/** The next desk after one event. Never changes the one it is given. */
export function reduceDesk(desk: Desk, event: DeskEvent): Desk {
  switch (event.event) {
    case "standing":
      return stands(desk, event.now);
    case "start": {
      if (busy(desk)) return desk;
      const { id, what, blocks, on } = event;
      const wanted = (what === "access" || what === "files") && on !== undefined ? { ...desk.wanted, [what]: on } : desk.wanted;
      // The core answers only for what it does itself. Who asks a server shows later.
      const about = what === "add" || what === "remove" || (!blocks && (what === "access" || what === "files")) ? what : null;
      const form = what === "add" ? { ...desk.form, hushed: quiet(desk) } : desk.form;
      return { ...desk, wanted, about, failed: null, early: null, running: blocks ? { id, what, begun: false } : null, form };
    }
    case "begun":
      return desk.running?.id === event.id ? { ...desk, running: { ...desk.running, begun: true } } : desk;
    case "rejected":
      return {
        ...desk, running: desk.running?.id === event.id ? null : desk.running, wanted: without(desk.wanted, event.what),
        failed: { what: event.what, text: event.text },
      };
    case "settled": {
      const running = desk.running?.id === event.id ? null : desk.running;
      // A server may take longer than that to say no.
      const about = desk.about === event.what && event.what !== "add" ? null : desk.about;
      return { ...desk, running, about, wanted: without(desk.wanted, event.what) };
    }
    case "error": {
      const what = event.session_id ? null : blamed(desk, event.code);
      if (!what) {
        const unknown = !event.session_id && (!desk.standing || desk.standing.kind === "starting");
        return unknown ? { ...desk, early: { code: event.code, text: event.message } } : desk;
      }
      return { ...desk, running: desk.running?.what === what ? null : desk.running, wanted: without(desk.wanted, what), failed: { what, text: event.message } };
    }
    case "typed": {
      const address = event.form.address !== undefined;
      return { ...desk, failed: address ? null : desk.failed, form: { ...desk.form, ...event.form, hushed: address ? quiet(desk) : desk.form.hushed } };
    }
    case "again":
      return { ...desk, failed: null, form: { ...emptyDesk.form, open: event.open } };
    case "seen":
      return desk.failed ? { ...desk, failed: null } : desk;
  }
}

/** Whether something runs that everything else has to wait for, started here or elsewhere. */
export function busy(desk: Desk): boolean {
  return desk.running !== null || !!desk.standing?.busy;
}

/** The one sentence that stands where the buttons were, or "". Each is true for as long as it is shown. */
export function sentence(desk: Desk): string {
  const { running, standing } = desk;
  if (standing?.busy === "setup" || running?.what === "setup") return "Setting up the service. When the system asks, an administrator has to agree.";
  if (standing?.busy) return "Waiting for the administrator.";
  if (!running) return "";
  if (running.what === "add") return running.begun ? "Asking the server." : "Looking at the server.";
  return running.begun ? "The administrator has agreed. This takes a moment." : "Waiting for the administrator.";
}

/** The sentence, when it is about this switch. */
export function runsIn(desk: Desk, name: "access" | "files"): string {
  return desk.running?.what === name ? sentence(desk) : "";
}

/** Why the last try did not work, on the page with the address. Said once, whoever tells it. */
export function notAdded(desk: Desk, here: string): string {
  const problem = desk.standing?.problem ?? "";
  const text = desk.failed?.text ?? (problem === desk.form.hushed ? "" : problem);
  if (!text || (desk.failed && desk.failed.what !== "add")) return text;
  return `${here.charAt(0).toUpperCase() + here.slice(1)} was not added: ${text}`;
}

export type Page = "asking" | "confirm" | "first" | "main";

/** Which page the window shows. The keyboard moves along when it changes. */
export function pageOf(desk: Desk): Page {
  const now = desk.standing;
  if (now?.kind === "asking") return now.asking?.confirm && !now.by_service ? "confirm" : "asking";
  if (now?.kind === "not_added" || (now?.kind === "removed" && desk.form.open)) return "first";
  return "main";
}
