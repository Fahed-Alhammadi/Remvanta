// What the list of other computers says and what Connect sends. No drawing here.
import type { Device } from "../core";

/**
 * The computers this app can connect to: not itself, not one reached by RDP or VNC (a browser
 * opens those), not an app that only connects to others, and not the PC this app runs on
 * when the Windows service shares it.
 */
export function others(devices: Device[], self: string | null): Device[] {
  return devices.filter((device) => device.id !== self && (device.connection ?? "app") === "app" && !device.app_only && !(self && device.handover_from === self));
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
export function connectCommand(device: Device, ticked: ReadonlySet<string>) {
  const capabilities = ["view", ...EXTRAS.map((extra) => extra.capability).filter((c) => ticked.has(c) && device.capabilities.includes(c))];
  return { cmd: "connect", device_id: device.id, capabilities };
}
