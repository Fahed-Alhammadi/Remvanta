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

/** What the system service says about itself, read from the file it keeps for the app. */
export interface ServiceStatus {
  version: string; enrolled: boolean; name: string; server: string; organization: string; online: boolean;
  unattended: boolean; verification_code: string; key_protection: string; connected: string[];
  /** Linux: what the screen shows now cannot be shared. */
  no_screen?: boolean;
  /** The switch for files. Not said by an older service. */
  files?: boolean;
  /** Set while the PC asks a server to add it. */
  asking?: { server: string; code: string };
  /** Why the PC was not added the last time an administrator tried. */
  problem?: string;
  /** A newer version that was tried on this PC and did not work. */
  refused?: string;
  /** Its direct connections, once it has said how they stand. */
  direct?: ServiceDirect;
}

export interface ServiceDirect {
  enabled: boolean; has_password: boolean; port: number; discoverable?: boolean | null; listening: boolean; problem: string; addresses: string[];
  callers: { device_id: string; name: string; platform: string; last_used: number }[];
}

export interface ServiceView { lead: string; rows: { title: string; value: string; good?: boolean }[]; unattended: boolean | null; connected: string }

/** The service's version, and a newer one that did not work here. The service tries it again by itself. */
function running(status: ServiceStatus): string {
  return `Running, version ${status.version}${status.refused ? `. Version ${status.refused} did not work on this PC, so this one stays.` : ""}`;
}

/** What the page shows on a PC the service makes reachable. `status` is null when the service says nothing. */
export function serviceView(status: ServiceStatus | null): ServiceView {
  if (!status) {
    return { lead: "The Remvanta service is set up on this PC but does not answer. It starts with the PC; restarting the PC starts it again.", rows: [], unattended: null, connected: "" };
  }
  if (!status.enrolled && status.asking) {
    return { lead: "The Remvanta service is set up on this PC. It waits for you to accept the PC on your server's web page.", rows: [{ title: "Service", value: running(status) }], unattended: null, connected: "" };
  }
  if (!status.enrolled && status.direct?.enabled) {
    return {
      lead: status.no_screen
        ? "The Remvanta service shares this PC, but what its screen shows now cannot be shared: a Wayland session or a text terminal is in front. Nobody can connect until an X11 screen is."
        : "The Remvanta service shares this PC by its address. It can be reached before anyone has signed in and while it is locked.",
      rows: [{ title: "Service", value: running(status) }],
      unattended: null,
      connected: status.connected.length ? `Connected now: ${status.connected.join(", ")}.` : "Nobody is connected.",
    };
  }
  if (!status.enrolled) {
    return {
      lead: "The Remvanta service is set up on this PC, but the PC is not added to a server yet. An administrator adds it with: remvanta service-join and your server's address.",
      rows: [{ title: "Service", value: running(status) }],
      unattended: null,
      connected: "",
    };
  }
  const added = `This PC is added to ${status.organization || "your server"} by the Remvanta service`;
  return {
    lead: status.no_screen
      ? `${added}, but what its screen shows now cannot be shared: a Wayland session or a text terminal is in front. Nobody can connect until an X11 screen is.`
      : `${added}. It can be reached before anyone has signed in and while it is locked.`,
    rows: [
      { title: "Name", value: status.name },
      { title: "Server", value: `${status.online ? "Connected" : "Not connected"} · ${status.server}`, good: status.online },
      { title: "Verification code", value: status.verification_code },
      { title: "Device key", value: status.key_protection === "hardware" ? "In this PC's security chip" : "In a file on this PC" },
      { title: "Service", value: running(status) },
    ],
    unattended: status.unattended,
    connected: status.connected.length ? `Connected now: ${status.connected.join(", ")}.` : "Nobody is connected.",
  };
}

/** Who asks for an administrator when one of the service's settings is changed. */
export function administratorAsks(system: string): string {
  return system === "windows" ? "Windows asks" : "the system asks for an administrator's password";
}

export interface TakeOver { text: string; button: string }

/**
 * The offer to let the system service take over a PC this app has added: the PC keeps its
 * name and group, and can then be reached at the sign-in screen. Null when there is nothing to offer.
 */
export function takeOver(now: { possible: boolean; installed: boolean; appAdded: boolean; status: ServiceStatus | null; system?: string }): TakeOver | null {
  if (!now.possible || !now.appAdded || (now.installed && now.status?.enrolled)) return null;
  return {
    text:
      "The Remvanta service lets this PC be reached before anyone has signed in, while it is locked, and after a restart. " +
      `Setting it up needs an administrator of this PC once: ${administratorAsks(now.system ?? "windows")}. The PC keeps its name and its group. ` +
      "After that the service shares this PC. This app stays added, to connect to other computers from here." +
      (now.system === "linux" ? " Only an X11 screen can be shared this way, not Wayland." : ""),
    button: now.installed ? "Move this PC to the service…" : "Set up the service…",
  };
}
