// Small pure helpers for showing times, durations and names.

export function relativeTime(iso: string | undefined, now: Date = new Date()): string {
  if (!iso) return "Never";
  const seconds = Math.round((now.getTime() - new Date(iso).getTime()) / 1000);
  if (seconds < 60) return "Just now";
  const steps: [number, string][] = [[60, "minute"], [60, "hour"], [24, "day"], [30, "month"], [12, "year"]];
  let value = seconds;
  let unit = "second";
  for (const [size, name] of steps) {
    if (value < size) break;
    value = Math.floor(value / size);
    unit = name;
  }
  return `${value} ${unit}${value === 1 ? "" : "s"} ago`;
}

export function duration(fromIso: string | undefined, toIso: string | undefined, now: Date = new Date()): string {
  if (!fromIso) return "";
  const total = Math.max(0, Math.round(((toIso ? new Date(toIso) : now).getTime() - new Date(fromIso).getTime()) / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h} h ${m} min`;
  if (m > 0) return `${m} min ${s} s`;
  return `${s} s`;
}

export function dateTime(iso: string | undefined, utc = false): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (utc) return d.toISOString().slice(0, 19).replace("T", " ") + " UTC";
  return d.toLocaleString(undefined, { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/** "session.requested" becomes "Session requested". */
/** Events whose plain name reads badly when it is only reworded from the code. */
const eventNames: Record<string, string> = {
  "auth.login": "Signed in",
  "auth.logout": "Signed out",
  "auth.login_failed": "Sign-in failed",
  "auth.step_up": "Identity confirmed again",
  "owner.reset_link": "Reset link made for an owner",
  "owner.reset": "Owner reset",
  "user.invitation_link": "New invitation link made",
  "user.password_link": "New password link made",
  "device.join_left": "Computer took its request back",
  "device.join_accepted": "Computer accepted",
  "device.join_rejected": "Computer rejected",
  "device.join_expired": "Request to join ran out",
};

export function eventLabel(event: string): string {
  const known = eventNames[event];
  if (known) return known;
  const words = event.replace(/[._]/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** "ended_by_controller" becomes "Ended by controller". */
export function reasonLabel(reason: string | undefined): string {
  return reason ? eventLabel(reason) : "";
}

export function initials(name: string): string {
  const parts = name.trim().split(/[\s._-]+/).filter(Boolean);
  const first = parts[0]?.[0] ?? "?";
  const second = parts.length > 1 ? parts[parts.length - 1]![0] : (parts[0]?.[1] ?? "");
  return (first + second).toUpperCase();
}

export const platformNames: Record<string, string> = { macos: "macOS", windows: "Windows", linux: "Linux", browser: "Web browser" };

export const capabilityNames: Record<string, string> = {
  view: "View screen", control: "Control keyboard and mouse", clipboard: "Clipboard text",
  files: "Send files", browse: "See and fetch files", audio: "System audio", restart: "Restart",
};
export const capabilityOrder = ["view", "control", "clipboard", "files", "browse", "audio", "restart"] as const;

/** The start of a time range, counted back from now, as an ISO string. */
export function rangeStart(range: string, now: Date = new Date()): string | undefined {
  const d = new Date(now);
  switch (range) {
    case "today": d.setHours(0, 0, 0, 0); return d.toISOString();
    case "7d": d.setDate(d.getDate() - 7); return d.toISOString();
    case "30d": d.setDate(d.getDate() - 30); return d.toISOString();
    default: return undefined;
  }
}

/** A file size in the units people read: 1.4 MB, 310 kB. */
export function fileSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  const units = ["kB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = -1;
  do { value /= 1000; unit++; } while (value >= 1000 && unit < units.length - 1);
  return `${value >= 100 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

/** What a line of the audit log stands for when it is a sum of many files: "12 files, 3.4 MB". Nothing for any other. */
export function filesNote(metadata: Record<string, string> | undefined): string {
  const [files, bytes] = [Number(metadata?.files), Number(metadata?.bytes)];
  return files > 1 && bytes >= 0 ? `${files.toLocaleString("en")} files, ${fileSize(bytes)}` : "";
}

export type DesktopSystem = "windows" | "macos" | "linux";
export interface Download { system: DesktopSystem; label: string; href: string }

const RELEASES = "https://github.com/Fahed-Alhammadi/Remvanta/releases";

/**
 * Where to get the app for each system. A released server links to the files of its own
 * version, which is the app that surely works with it and then updates itself. Any other
 * build links to the page of the latest release.
 */
export function downloads(serverVersion: string): Download[] {
  const released = /^[0-9]+\.[0-9]+\.[0-9]+$/.test(serverVersion);
  const file = (name: string) => (released ? `${RELEASES}/download/v${serverVersion}/Remvanta-${serverVersion}-${name}` : `${RELEASES}/latest`);
  return [
    { system: "windows", label: "Windows", href: file("x64-Setup.exe") },
    { system: "macos", label: "macOS (Apple silicon)", href: file("macos-arm64.zip") },
    { system: "linux", label: "Linux (AppImage)", href: file("x86_64.AppImage") },
  ];
}

/**
 * Why this browser cannot connect to a computer that runs the app, or nothing when it can.
 * The browser's own key needs WebCrypto, which browsers give only to https pages and localhost.
 */
export function browserReach(secure: boolean, shows: boolean): string {
  if (!shows) return "This browser cannot show another computer's screen. Use a current Chrome, Edge, Firefox or Safari.";
  if (!secure) return "Connecting from a browser needs an https address (or localhost): the browser keeps its key only there. Open the console by its https address.";
  return "";
}

/** Whether this browser has a way to show a screen: WebRTC, or the decoder for pictures through the server. */
export const showsScreens = () => typeof RTCPeerConnection !== "undefined" || typeof VideoDecoder !== "undefined";

/**
 * What to say about a device on a PC that the system service shares: the app's own entry
 * there, or the PC itself after the service took the app's place. Nothing for any other.
 */
export function serviceNote(d: { app_only?: boolean; handover_from?: string }): string {
  if (d.app_only) return "The app on a PC that the Remvanta service shares. Nobody connects to this entry. Connect to the PC itself.";
  if (d.handover_from) return "Shared by the Remvanta service, which took the place of the app on this PC.";
  return "";
}

/** The desktop system this browser runs on, or nothing for a phone or an unknown one. */
export function suggestedDownload(userAgent: string): DesktopSystem | "" {
  if (/Android|iPhone|iPad|iPod|Mobile/.test(userAgent)) return "";
  if (/Windows/.test(userAgent)) return "windows";
  if (/Macintosh|Mac OS X/.test(userAgent)) return "macos";
  if (/Linux|X11/.test(userAgent)) return "linux";
  return "";
}

export interface Sender { name: string; address: string }

/** The two parts of `Name <address>`, as a mail program writes a sender. */
export function splitSender(from: string): Sender {
  const m = /^\s*(?:"((?:[^"\\]|\\.)*)"|([^<]*?))\s*<([^>]*)>\s*$/.exec(from);
  return m ? { name: m[1] !== undefined ? m[1].replace(/\\(.)/g, "$1") : m[2]!, address: m[3]! } : { name: "", address: from.trim() };
}

/** Together again. A name with signs that mean something there goes into quotes. */
export function joinSender({ name, address }: Sender): string {
  if (!name.trim()) return address;
  return `${/^[\p{L}\p{N} _'-]*$/u.test(name) ? name : `"${name.replace(/["\\]/g, "\\$&")}"`} <${address}>`;
}
