// What the page about this computer says. No drawing here.

/** What the system lets the app do: each "granted", "denied" or "unknown". */
export interface Permissions { system: string; screen: string; control: string }

export interface PermissionRow { name: "screen" | "control"; title: string; allowed: boolean; why: string }

const ROWS: Omit<PermissionRow, "allowed">[] = [
  { name: "screen", title: "Screen recording", why: "Without it people who connect see a black screen." },
  { name: "control", title: "Accessibility", why: "Without it people who connect can look but not use the mouse and keyboard." },
];

/**
 * The permissions to show. A Mac asks for both, so both are listed with how they stand.
 * Elsewhere only what is refused is worth a line.
 */
export function permissionRows(permissions: Permissions): PermissionRow[] {
  return ROWS.filter((row) => permissions[row.name] === "denied" || (permissions.system === "macos" && permissions[row.name] === "granted"))
    .map((row) => ({ ...row, allowed: permissions[row.name] === "granted" }));
}

/** What the Windows service says about itself, read from the file it keeps for the app. */
export interface ServiceStatus {
  version: string; enrolled: boolean; name: string; server: string; organization: string; online: boolean;
  unattended: boolean; verification_code: string; key_protection: string; connected: string[];
}

export interface ServiceView { lead: string; rows: { title: string; value: string; good?: boolean }[]; unattended: boolean | null; connected: string }

/** What the page shows on a PC the service makes reachable. `status` is null when the service says nothing. */
export function serviceView(status: ServiceStatus | null): ServiceView {
  if (!status) {
    return { lead: "The Remvanta service is set up on this PC but does not answer. It starts with Windows; restarting the PC starts it again.", rows: [], unattended: null, connected: "" };
  }
  if (!status.enrolled) {
    return {
      lead: "The Remvanta service is set up on this PC, but the PC is not added to a server yet. An administrator adds it with: remvanta service-join and the line from the console.",
      rows: [{ title: "Service", value: `Running, version ${status.version}` }],
      unattended: null,
      connected: "",
    };
  }
  return {
    lead: `This PC is added to ${status.organization || "your server"} by the Remvanta service. It can be reached before anyone has signed in and while it is locked.`,
    rows: [
      { title: "Name", value: status.name },
      { title: "Server", value: `${status.online ? "Connected" : "Not connected"} · ${status.server}`, good: status.online },
      { title: "Verification code", value: status.verification_code },
      { title: "Device key", value: status.key_protection === "hardware" ? "In this PC's security chip" : "In a file on this PC" },
      { title: "Service", value: `Running, version ${status.version}` },
    ],
    unattended: status.unattended,
    connected: status.connected.length ? `Connected now: ${status.connected.join(", ")}.` : "Nobody is connected.",
  };
}

export interface TakeOver { text: string; button: string }

/**
 * The offer to let the Windows service take over a PC this app has added: the PC keeps its
 * name and group, and can then be reached at the sign-in screen. Null when there is nothing to offer.
 */
export function takeOver(now: { possible: boolean; installed: boolean; appAdded: boolean; status: ServiceStatus | null }): TakeOver | null {
  if (!now.possible || !now.appAdded || (now.installed && now.status?.enrolled)) return null;
  return {
    text:
      "The Remvanta service lets this PC be reached before anyone has signed in, while it is locked, and after a restart. " +
      "Setting it up needs an administrator of this PC once: Windows asks. The PC keeps its name and its group. " +
      "After that the service shares this PC and this app no longer does; to connect to other computers from here, add this app again.",
    button: now.installed ? "Move this PC to the service…" : "Set up the service…",
  };
}
