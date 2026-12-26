// What the pages know about this computer and its sessions. All of it comes from the
// core's events (docs/core-interface.md); the pages never keep a second copy.

export interface State {
  server: string; organization: string; enrolled: boolean; device_id: string | null; device_name: string; verification_code: string;
  signed_in: boolean; user: { display_name?: string; username?: string; role?: string } | null; online: boolean; hosting: boolean;
  unattended: boolean; key_protection: string; log_file: string;
  /** Set while this computer asks a server to add it. The code is empty until the server took the request. */
  asking?: Asking | null;
  /** The switch for files. */
  files?: boolean;
}
/** confirm: the server says yes, but its address has no https, so the person here has the last word. */
export interface Asking { server: string; code: string; confirm?: boolean }
export interface Device {
  id: string; name: string; status: string; platform: string; capabilities: string[]; unattended_enabled: boolean; unattended_allowed: boolean;
  connection?: string; verification_code?: string; os_version?: string;
  /** app_only: the app on a PC the Windows service shares. handover_from: on such a PC's own entry, that app's id. */
  app_only?: boolean; handover_from?: string;
}
export interface Display { id: string; name: string }
export interface Screens { displays: Display[]; current: string }
export interface Transfer { transfer_id: string; direction: string; name: string; size: number; done: number; state: string; error: string }
export interface Clip { direction: string; bytes: number; error: string }
export interface Request {
  session_id: string; user_name: string; controller_name: string; controller_platform: string; capabilities: string[]; expires_at: string;
}
export interface Session {
  session_id: string; role: "host" | "controller" | string; state: string; peer_device_id: string | null; peer_name: string; verification_code: string;
  trust: string; key_protection: string; capabilities: string[]; route: string; reason: string; width: number; height: number; unattended: boolean;
  /** "direct" for a session no server knows of. */
  via?: string;
}
/** A computer in one of the lists of direct connections. */
export interface Known { device_id: string; name: string; platform: string; address: string; last_used: number; system?: string;
  /** The computer of this person's server that it has proven to be. */
  on_server?: string | null }
export interface Recent { at: number; name: string; address: string; seconds: number; result: string }
/** A computer that says it is on this network. Its word only, until it is connected to. */
export interface Nearby { device_id: string; name: string; platform: string; address: string }
/** `problem`: "", `looking`, or why nobody can be found: `no_network` or `not_allowed` (macOS). */
export interface Found { items: Nearby[]; problem: string }
export interface Direct {
  possible: string; enabled: boolean; has_password: boolean; port: number; discoverable?: boolean | null; listening: boolean; problem: string; addresses: string[];
  callers: Known[]; saved: Known[]; recent: Recent[];
}
export interface DirectFailed { address: string; device_id: string | null; code: string; wait: number }
export interface CoreError { code: string; message: string; session_id: string }
export interface Update { state: string; version?: string; notes?: string; error?: string; automatic?: boolean; refused?: boolean }

export type CoreEvent =
  | ({ event: "state" } & State)
  | { event: "sign_in_url"; url: string }
  | { event: "devices"; items: Device[] }
  | ({ event: "session_requested" } & Request)
  | ({ event: "session" } & Session)
  | ({ event: "update" } & Update)
  | ({ event: "displays"; session_id: string } & Screens)
  | ({ event: "clipboard"; session_id: string } & Clip)
  | ({ event: "file"; session_id: string } & Transfer)
  | ({ event: "direct" } & Direct)
  | ({ event: "direct_found" } & Found)
  | ({ event: "direct_failed" } & DirectFailed)
  | ({ event: "error" } & CoreError)
  // Made by the pages themselves: a command was sent, so an older error no longer applies.
  | { event: "sent"; cmd: string }
  // Made by the pages themselves: the person closed the note about an ended session.
  | { event: "dismiss"; session_id: string };

export interface Snapshot {
  loaded: boolean; state: State | null; devices: Device[]; devicesLoaded: boolean; requests: Request[];
  sessions: Record<string, Session>; update: Update | null; signInUrl: string; error: CoreError | null;
  direct: Direct | null; directFailed: DirectFailed | null; found: Found | null;
  // By session id: the other computer's screens, the last word on the clipboard, and the files in the order they began.
  screens: Record<string, Screens>; clipboard: Record<string, Clip>; files: Record<string, Transfer[]>;
}

export const empty: Snapshot = { loaded: false, state: null, devices: [], devicesLoaded: false, requests: [], sessions: {}, update: null, signInUrl: "", error: null, direct: null, directFailed: null, found: null, screens: {}, clipboard: {}, files: {} };

/** The next snapshot after one event. Never changes the one it is given. */
export function reduce(snapshot: Snapshot, incoming: CoreEvent): Snapshot {
  switch (incoming.event) {
    case "state": {
      const { event: _, ...state } = incoming;
      return { ...snapshot, loaded: true, state };
    }
    case "sign_in_url":
      return { ...snapshot, signInUrl: incoming.url };
    case "devices":
      return { ...snapshot, devices: incoming.items, devicesLoaded: true };
    case "session_requested": {
      const { event: _, ...request } = incoming;
      return { ...snapshot, requests: [...snapshot.requests.filter((r) => r.session_id !== request.session_id), request] };
    }
    case "session": {
      const { event: _, ...session } = incoming;
      return { ...snapshot, requests: snapshot.requests.filter((r) => r.session_id !== session.session_id), sessions: { ...snapshot.sessions, [session.session_id]: session } };
    }
    case "update": {
      const { event: _, ...update } = incoming;
      return { ...snapshot, update };
    }
    case "displays":
      return { ...snapshot, screens: { ...snapshot.screens, [incoming.session_id]: { displays: incoming.displays, current: incoming.current } } };
    case "clipboard": {
      const { event: _, session_id, ...clip } = incoming;
      return { ...snapshot, clipboard: { ...snapshot.clipboard, [session_id]: clip } };
    }
    case "file": {
      const { event: _, session_id, ...file } = incoming;
      const before = snapshot.files[session_id] ?? [];
      const known = before.some((f) => f.transfer_id === file.transfer_id);
      const after = known ? before.map((f) => (f.transfer_id === file.transfer_id ? file : f)) : [...before, file];
      return { ...snapshot, files: { ...snapshot.files, [session_id]: after } };
    }
    case "direct": {
      const { event: _, ...direct } = incoming;
      return { ...snapshot, direct };
    }
    case "direct_found": {
      const { event: _, ...found } = incoming;
      return { ...snapshot, found };
    }
    case "direct_failed": {
      const { event: _, ...directFailed } = incoming;
      return { ...snapshot, directFailed };
    }
    case "error": {
      const { event: _, ...error } = incoming;
      return { ...snapshot, error };
    }
    case "sent":
      // The page looks for computers by itself, again and again: no person did anything.
      if (incoming.cmd === "direct_search") return snapshot;
      // The list of computers is asked for again and again; that does not answer why a direct
      // connection failed.
      return { ...snapshot, error: null, directFailed: incoming.cmd.startsWith("direct_") ? null : snapshot.directFailed };
    case "dismiss": {
      const without = <T,>(all: Record<string, T>) => { const { [incoming.session_id]: _, ...rest } = all; return rest; };
      return { ...snapshot, sessions: without(snapshot.sessions), screens: without(snapshot.screens), clipboard: without(snapshot.clipboard), files: without(snapshot.files) };
    }
    default:
      return snapshot;
  }
}
