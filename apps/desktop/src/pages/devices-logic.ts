// What the list of other computers says and what Connect sends. No drawing here.
import type { Device, Known } from "../core";

/**
 * The computers this app can connect to: not itself, not one reached by RDP or VNC (a browser
 * opens those), not an app that only connects to others, and not the PC this app runs on
 * when the Windows service shares it.
 */
export function others(devices: Device[], self: string | null): Device[] {
  return devices.filter((device) => device.id !== self && (device.connection ?? "app") === "app" && !device.app_only && !(self && device.handover_from === self));
}

/** One computer on the page: as the server lists it, as it is reached by its address, or both. */
export interface Entry {
  key: string; name: string; device: Device | null; saved: Known | null;
  /** Every saved entry that is this computer. More than one when it was set up again: the newest is used. */
  all: Known[];
}

/**
 * Each computer once: those of the server first, then those known by their address only. Two are one computer only when
 * the core says that it was proven, or when the server says that the service took over from that app.
 */
export function entries(devices: Device[], saved: Known[]): Entry[] {
  const left = new Set(saved);
  const listed = devices.map((device): Entry => {
    const all = saved.filter((s) => !!s.on_server && (s.on_server === device.id || s.on_server === device.handover_from));
    all.forEach((s) => left.delete(s));
    return { key: device.id, name: device.name, device, saved: all.at(-1) ?? null, all };
  });
  return [...listed, ...[...left].map((s): Entry => ({ key: s.device_id, name: s.name, device: null, saved: s, all: [s] }))];
}

/**
 * How Connect reaches it, or null when it cannot. The address is for when the server is not there or does not see the
 * computer. Anything else the server says about it stands: the address is no way around a no.
 */
export function way({ device, saved }: Entry, online: boolean): "server" | "address" | null {
  if (!device) return saved ? "address" : null;
  if (saved && (device.status === "OFFLINE" || (!online && reachable(device)))) return "address";
  return reachable(device) ? "server" : null;
}

const STATUS: Record<string, string> = {
  ONLINE: "Online",
  BUSY: "Someone is connected",
  OFFLINE: "Offline",
  NEEDS_PERMISSION: "Needs a permission on that computer",
  UPDATE_REQUIRED: "Needs a newer app",
};

export function statusText(device: Device): string {
  return STATUS[device.status] ?? "Not available";
}

export function reachable(device: Device): boolean {
  return device.status === "ONLINE" || device.status === "BUSY";
}

/** Whether a person at that computer has to say yes. Both the computer and its group's policy must allow going without. */
export function asked(device: Device): string {
  return device.unattended_enabled && device.unattended_allowed ? "Nobody is asked" : "Someone there is asked";
}

/** What may be asked for beyond seeing the screen, in the order the page lists it. */
export const EXTRAS: { capability: string; label: string }[] = [
  { capability: "control", label: "Mouse and keyboard" },
  { capability: "clipboard", label: "Clipboard" },
  { capability: "files", label: "Files" },
  { capability: "audio", label: "Sound" },
];

/** Connect: the screen, and each ticked thing that computer's group allows. The server decides whether anyone is asked. */
export function connectCommand(device: Device, ticked: ReadonlySet<string>, saved: Known | null = null) {
  const capabilities = ["view", ...EXTRAS.map((extra) => extra.capability).filter((c) => ticked.has(c) && device.capabilities.includes(c))];
  // The core uses the address only when the server could not be asked at all.
  return { cmd: "connect", device_id: device.id, capabilities, ...(saved && { or_saved: saved.device_id }) };
}
