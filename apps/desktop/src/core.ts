// What the pages know about this computer and its sessions. All of it comes from the
// core's events (docs/core-interface.md); the pages never keep a second copy.

export interface State {
  server: string; organization: string; enrolled: boolean; device_id: string | null; device_name: string; verification_code: string;
  signed_in: boolean; user: { display_name?: string; username?: string; role?: string } | null; online: boolean; hosting: boolean;
  unattended: boolean; key_protection: string; log_file: string;
}
export interface Device { id: string; name: string; [key: string]: unknown }
export interface Request {
  session_id: string; user_name: string; controller_name: string; controller_platform: string; capabilities: string[]; expires_at: string;
}
export interface Session {
  session_id: string; role: "host" | "controller" | string; state: string; peer_device_id: string | null; peer_name: string; verification_code: string;
  trust: string; key_protection: string; capabilities: string[]; route: string; reason: string; width: number; height: number; unattended: boolean;
}
export interface CoreError { code: string; message: string; session_id: string }
export interface Update { state: string; version?: string; notes?: string; error?: string; automatic?: boolean }

export type CoreEvent =
  | ({ event: "state" } & State)
  | { event: "sign_in_url"; url: string }
  | { event: "devices"; items: Device[] }
  | ({ event: "session_requested" } & Request)
  | ({ event: "session" } & Session)
  | ({ event: "update" } & Update)
  | ({ event: "error" } & CoreError)
  // Made by the pages themselves: a command was sent, so an older error no longer applies.
  | { event: "sent" }
  // Made by the pages themselves: the person closed the note about an ended session.
  | { event: "dismiss"; session_id: string };

export interface Snapshot {
  loaded: boolean; state: State | null; devices: Device[]; devicesLoaded: boolean; requests: Request[];
  sessions: Record<string, Session>; update: Update | null; signInUrl: string; error: CoreError | null;
}

export const empty: Snapshot = { loaded: false, state: null, devices: [], devicesLoaded: false, requests: [], sessions: {}, update: null, signInUrl: "", error: null };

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
    case "error": {
      const { event: _, ...error } = incoming;
      return { ...snapshot, error };
    }
    case "sent":
      return snapshot.error ? { ...snapshot, error: null } : snapshot;
    case "dismiss": {
      const { [incoming.session_id]: _, ...sessions } = snapshot.sessions;
      return { ...snapshot, sessions };
    }
    default:
      return snapshot;
  }
}
