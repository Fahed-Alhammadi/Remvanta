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
  /** Why the server does not let this computer in any more: "", "removed" or "unknown". */
  refused?: string;
}
/** confirm: the server says yes, but its address has no https, so the person here has the last word. */
export interface Asking { server: string; code: string; confirm?: boolean }
export interface Request {
  session_id: string; user_name: string; controller_name: string; controller_platform: string; capabilities: string[]; expires_at: string;
}
export interface Session {
  session_id: string; role: "host" | "controller" | string; state: string; peer_device_id: string | null; peer_name: string; verification_code: string;
  trust: string; key_protection: string; capabilities: string[]; route: string; reason: string; width: number; height: number; unattended: boolean;
}
export interface CoreError { code: string; message: string; session_id: string | null }
export interface Update { state: string; version?: string; notes?: string; error?: string; automatic?: boolean; refused?: boolean }

export type CoreEvent =
  | ({ event: "state" } & State)
  | ({ event: "session_requested" } & Request)
  | ({ event: "session" } & Session)
  | ({ event: "update" } & Update)
  | ({ event: "error" } & CoreError)
  // Made by the pages themselves: a command was sent, so an older error no longer applies.
  | { event: "sent"; cmd: string };

export interface Snapshot {
  loaded: boolean; state: State | null; requests: Request[]; sessions: Record<string, Session>; update: Update | null; error: CoreError | null;
}

export const empty: Snapshot = { loaded: false, state: null, requests: [], sessions: {}, update: null, error: null };

/** The next snapshot after one event. Never changes the one it is given. */
export function reduce(snapshot: Snapshot, incoming: CoreEvent): Snapshot {
  switch (incoming.event) {
    case "state": {
      const { event: _, ...state } = incoming;
      return { ...snapshot, loaded: true, state };
    }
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
    case "error": {
      const { event: _, ...error } = incoming;
      return { ...snapshot, error };
    }
    case "sent":
      return { ...snapshot, error: null };
    default:
      return snapshot;
  }
}
