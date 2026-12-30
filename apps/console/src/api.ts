// The console's only way to the server. Types follow contracts/openapi.yaml.

export type Role = "owner" | "admin" | "technician" | "viewer" | "auditor";
export type Capability = "view" | "control" | "clipboard" | "files" | "browse" | "audio" | "restart";
export type DeviceStatus = "ONLINE" | "OFFLINE" | "BUSY" | "NEEDS_PERMISSION" | "UPDATE_REQUIRED";
export type SessionState =
  | "REQUESTED" | "AWAITING_APPROVAL" | "AUTHORIZED" | "NEGOTIATING" | "CONNECTED" | "RECONNECTING"
  | "ENDED" | "DECLINED" | "EXPIRED" | "FAILED" | "REVOKED";

export interface User {
  id: string; username: string; email?: string; first_name?: string; last_name?: string; display_name?: string; picture?: number; role: Role;
  status: "active" | "invited" | "disabled"; mfa_enabled: boolean; created_at: string; last_active_at?: string;
  /** Until when the open invitation works. */
  invitation_expires_at?: string;
}
export interface AuthState { status: "authenticated" | "mfa_required" | "mfa_setup_required"; csrf_token?: string; verified_at?: string; user?: User }
export interface ServerInfo { name: string; version: string; apps?: Record<Device["platform"], string>; organization: string; protocol: number; min_supported_protocol: number; setup_complete: boolean; sends_email?: boolean }
export interface Policy {
  id: string; name: string; revision: number; allowed_capabilities: Capability[]; unattended_allowed: boolean;
  browser_unattended_allowed: boolean; unattended_clipboard_allowed: boolean; max_session_seconds: number; approval_timeout_seconds: number; group_count: number;
}
export type PolicyInput = Omit<Policy, "id" | "revision" | "group_count">;
export interface Group { id: string; name: string; description?: string; policy_id: string; device_count: number; member_count: number }
export interface GroupMember { user_id: string; capabilities: Capability[] }
export interface Readiness { screen: string; control: string; audio: string; note?: string }
export interface Device {
  id: string; name: string; group_id: string; platform: "macos" | "windows" | "linux"; os_version?: string; agent_version?: string;
  /** Always "app". It stays in the answer for pages that were loaded before an update from 0.10. */
  connection: "app";
  status: DeviceStatus; key_fingerprint?: string; verification_code?: string; key_protection?: "hardware" | "software";
  /** unattended_enabled: the switch on the computer. unattended_allowed: its group's policy. Both are needed. */
  unattended_enabled: boolean; unattended_allowed?: boolean;
  /** True when the app on it is new enough to be controlled from a browser (0.3.0). */
  control_from_browser?: boolean; capabilities: Capability[]; readiness?: Readiness; last_seen_at?: string; created_at: string;
  /** app_only: the app on a PC the system service shares; nobody connects to it and the list leaves it out. handover_from: on the PC itself, that app's entry. */
  app_only?: boolean; handover_from?: string;
}
/** A computer that asks to be added. All but the code and the address is what it says about itself. */
export interface JoinRequest {
  id: string; code: string; name: string; platform: "macos" | "windows" | "linux"; os_version?: string; agent_version: string;
  /** through_proxy: `ip` is a proxy the server was not told to trust, and says nothing about the computer. */
  ip: string; through_proxy?: boolean; created_at: string; expires_at: string;
}
export interface Session {
  /** route "server": through the tunnel, a WebSocket to the server. "gateway": a session from before 0.11, when the server also connected to computers by RDP and VNC. */
  id: string; state: SessionState; device_id: string; device_name: string; controller_device_id?: string; controller_device_name: string; controller_platform?: string;
  user_id: string; user_name: string; user_display_name?: string; requested_capabilities: Capability[]; granted_capabilities: Capability[]; route?: "direct" | "relay" | "server" | "gateway";
  end_reason?: string; end_detail?: string; created_at: string; authorized_at?: string; connected_at?: string; ended_at?: string; unattended?: boolean;
}
export interface AuditEvent {
  id: string; event: string; outcome: "success" | "failure" | "denied"; occurred_at: string; actor_id?: string; actor_name?: string;
  device_id?: string; device_name?: string; session_id?: string; metadata?: Record<string, string>;
}
export interface Overview {
  devices: { online: number; busy: number; needs_permission: number; offline: number };
  sessions: { active: number; waiting: number; direct: number; relay: number; server: number };
  health?: { database: "ok"; relay: "ok" | "unavailable" };
}
export interface Passkey { id: string; name: string; created_at: string; last_used_at?: string }
export interface PasskeyOptions { ceremony_id: string; options: Record<string, unknown> }
export interface Viewer { id: string; name: string; created_at: string; last_seen_at?: string | null }
export interface AppSignIn { id: string; app_name: string; created_at: string; last_used_at: string; expires_at: string }
export interface EmailSettings {
  host: string; port: number; security: "tls" | "starttls" | "none"; username: string; from: string; address: string; password_set: boolean; revision: number;
  /** Only what was typed just now. The server never sends it back. */
  password?: string;
}
export interface Settings {
  general: { organization_name: string; revision: number };
  security: { session_idle_minutes: number; session_max_days: number; sign_in_attempts: number; sign_in_window_minutes: number; step_up_minutes: number; revision: number };
  relay: { host: string; revision: number };
  retention: { audit_days: number; session_days: number; revision: number };
  backup: { automatic: boolean; keep: number; revision: number };
  devices: { allow_requests: boolean; revision: number };
  email: EmailSettings;
}
export interface Backup { name: string; kind: "auto" | "manual" | "update"; size_bytes: number; created_at: string }
export interface BackupList { items: Backup[]; available: boolean; folder: string }
export interface Page<T> { items: T[]; next_cursor?: string }

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly fields: Record<string, string> = {},
  ) {
    super(message);
  }
}

let csrfToken = "";
let onSignedOut: () => void = () => {};

export function setCsrfToken(token: string | undefined) { csrfToken = token ?? ""; }
/** Called when the server says the session is gone, so the app can show sign-in. */
export function onUnauthenticated(handler: () => void) { onSignedOut = handler; }

let askAgain: () => Promise<boolean> = async () => false;
/**
 * Called when the server wants the person to prove again who they are before a change.
 * The handler asks, and says whether that worked; the change is then sent once more.
 */
export function onStepUp(handler: () => Promise<boolean>) { askAgain = handler; }

type Fetch = typeof fetch;

export async function request<T>(method: string, path: string, body?: unknown, headers: Record<string, string> = {}, doFetch: Fetch = fetch, again = false): Promise<T> {
  const init: RequestInit = { method, credentials: "same-origin", headers: { Accept: "application/json", ...headers } };
  if (method !== "GET") {
    (init.headers as Record<string, string>)["X-CSRF-Token"] = csrfToken;
    if (body !== undefined) {
      (init.headers as Record<string, string>)["Content-Type"] = "application/json";
      init.body = JSON.stringify(body);
    }
  }
  let res: Response;
  try {
    res = await doFetch("/api/v1" + path, init);
  } catch {
    throw new ApiError(0, "UNREACHABLE", "Cannot reach your server. Check the connection and try again.");
  }
  if (res.status === 204) return undefined as T;
  let data: unknown;
  try {
    data = await res.json();
  } catch {
    // This server always answers in JSON, so somebody else did.
    throw new ApiError(res.status, "BAD_RESPONSE", res.status >= 400 && res.status < 500 && res.status !== 404 // which some proxies say while a server is away
      ? `Something in front of your server refused this (answer ${res.status}). Look at your reverse proxy or its firewall.`
      : "Something in front of your server answered instead of it. Check that the server is running, then try again.");
  }
  if (!res.ok) {
    const e = (data as { error?: { code?: string; message?: string; fields?: Record<string, string> } }).error ?? {};
    const err = new ApiError(res.status, e.code ?? "ERROR", e.message ?? "Something went wrong.", e.fields ?? {});
    if (err.code === "UNAUTHENTICATED") onSignedOut();
    if (err.code === "STEP_UP_REQUIRED" && !again && (await askAgain())) return request(method, path, body, headers, doFetch, true);
    throw err;
  }
  return data as T;
}

/** Builds a query string, leaving out empty values. */
export function query(params: Record<string, string | number | boolean | undefined | null>): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== "") q.set(k, String(v));
  }
  const s = q.toString();
  return s ? "?" + s : "";
}

export const api = {
  get: <T>(path: string) => request<T>("GET", path),
  post: <T>(path: string, body?: unknown) => request<T>("POST", path, body ?? {}),
  patch: <T>(path: string, body: unknown, headers?: Record<string, string>) => request<T>("PATCH", path, body, headers),
  put: <T>(path: string, body: unknown, headers?: Record<string, string>) => request<T>("PUT", path, body, headers),
  delete: <T>(path: string) => request<T>("DELETE", path),
  /** Follows next_cursor until everything is loaded. For short lists such as groups and policies. */
  async all<T>(path: string): Promise<T[]> {
    const items: T[] = [];
    let cursor: string | undefined;
    do {
      const sep = path.includes("?") ? "&" : "?";
      const page: Page<T> = await request("GET", `${path}${sep}limit=100${cursor ? "&cursor=" + encodeURIComponent(cursor) : ""}`);
      items.push(...page.items);
      cursor = page.next_cursor;
    } while (cursor && items.length < 2000);
    return items;
  },
};

/**
 * After a failed sign-out request: true when the server's answer still means "this session
 * is over" (it had already ended). Anything else, such as no answer at all, leaves the
 * session open, and the console must not pretend otherwise.
 */
export function signedOutAnyway(error: unknown): boolean {
  return error instanceof ApiError && error.status === 401;
}
