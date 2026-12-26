// The app's side of the pipe to the core (src-tauri/src/pipe.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useSyncExternalStore } from "react";
import { empty, reduce } from "./core";
import type { CoreEvent, Snapshot } from "./core";

let snapshot: Snapshot = empty;
const listeners = new Set<() => void>();

function take(event: CoreEvent) {
  const next = reduce(snapshot, event);
  if (next === snapshot) return;
  snapshot = next;
  for (const listener of listeners) listener();
}

/** Starts listening. Called once, before the first page is drawn. */
export async function connect(): Promise<void> {
  await listen<string>("core", (message) => take(JSON.parse(message.payload) as CoreEvent));
  for (const event of await invoke<string[]>("core_ready")) take(JSON.parse(event) as CoreEvent);
}

/** One command for the core, as docs/core-interface.md names it. */
export function send(command: { cmd: string; [key: string]: unknown }): Promise<void> {
  take({ event: "sent", cmd: command.cmd });
  return invoke("core_send", { command: JSON.stringify(command) });
}

/** The person closed the note about an ended session. */
export function dismiss(sessionId: string) {
  take({ event: "dismiss", session_id: sessionId });
}

export function useCore(): Snapshot {
  return useSyncExternalStore((listener) => { listeners.add(listener); return () => listeners.delete(listener); }, () => snapshot);
}

/** A test option of a development build (`REMVANTA_<NAME>`), or "". */
export function devOption(name: string): Promise<string> {
  return invoke<string>("dev_option_of", { name });
}

/**
 * Test hook: what this window shows, and where each thing a person can press is, so that
 * a test can read the page and click it like a person. `part` names a window other than
 * the main one. Does nothing unless the test option is set.
 */
export function watchWindow(part = "", extra: () => string = () => ""): () => void {
  let timer = 0;
  let stopped = false;
  const write = () => {
    const controls = [...document.querySelectorAll<HTMLElement>("button, input, select, [role=menuitem]")].map((element) => {
      const box = element.getBoundingClientRect();
      // The first line only: a row's arrow or detail is not part of its name.
      const name = (element.getAttribute("aria-label") || element.innerText || "").trim().split("\n")[0] ?? "";
      const off = (element as HTMLButtonElement).disabled ? " off" : "";
      return `control "${name.trim()}" ${Math.round(box.left + box.width / 2)} ${Math.round(box.top + box.height / 2)}${off}`;
    });
    void invoke("window_dump", { text: `${document.body.innerText}\n${controls.join("\n")}\n${extra()}\n`, part });
  };
  void devOption("WINDOW_DUMP").then((file) => {
    if (!file || stopped) return;
    write();
    timer = window.setInterval(write, 400);
  });
  return () => { stopped = true; window.clearInterval(timer); };
}

/**
 * One mouse or keyboard message for the other computer, already as the JSON of
 * contracts/control.md. Does not touch what the pages know, so it can be sent very often.
 */
export function input(sessionId: string, message: string | null): void {
  if (message) void invoke("core_send", { command: `{"cmd":"input","session_id":"${sessionId}","input":${message}}` });
}

export interface AppInfo { name: string; version: string; automatic_updates: boolean; start_with_computer: boolean; install_updates_alone: boolean; can_start_with_computer: boolean; service: boolean; service_possible: boolean }

/** The app's own name, version and switches. */
export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

export function appSet(name: "automatic_updates" | "start_with_computer" | "install_updates_alone", on: boolean): Promise<void> {
  return invoke("app_set", { name, on });
}

/** Opens one of the app's known pages (by name) in the person's browser. */
export function openLink(name: string): void {
  void invoke("open_link", { name });
}

export function showLog(): void {
  void invoke("show_log");
}

export function updateCheck(): void {
  void invoke("update_check");
}

export function updateInstall(): void {
  void invoke("update_install");
}

/** What the system lets the app do on this computer. */
export function permissions(): Promise<{ system: string; screen: string; control: string }> {
  return invoke("permissions");
}

/** Shows the system's own question for one permission, or its settings when it was answered before. */
export function permissionAsk(name: "screen" | "control"): Promise<void> {
  return invoke("permission_ask", { name });
}

/** Stops the app for good. */
export function quit(): void {
  void invoke("app_quit");
}

/** One change of the service's direct connections, made by an administrator. Gives how they stand after it. */
/** Whether a person can see this window. The page is not told when it is closed to the tray on Windows. */
export async function windowSeen(): Promise<boolean> {
  const win = getCurrentWindow();
  try { return !document.hidden && (await win.isVisible()) && !(await win.isMinimized()); } catch { return !document.hidden; }
}

export function serviceDirect(command: { cmd: string; [key: string]: unknown }): Promise<import("./core").Direct> {
  return invoke("service_direct", { command });
}

/** Sets the system service up on a PC that is on no server, and hands it the direct connections. `moveOnly`: the service is there already. */
export function serviceSetUp(moveOnly = false): Promise<void> {
  return invoke("service_set_up", { moveOnly });
}

/** How this computer's firewall stands to direct connections. `hint`: a command to run on Linux. */
export function firewallState(port: number, service = false): Promise<{ blocked: boolean; hint: string }> {
  return invoke("firewall_state", { port, service });
}

/** Windows: asks an administrator to let other computers reach this program. */
export function firewallOpen(): Promise<void> {
  return invoke("firewall_open");
}

/** Lets the person choose a file to send. Null when they close the dialog. */
export function pickFile(): Promise<string | null> {
  return invoke<string | null>("pick_file");
}

/** What the Windows service on this PC says about itself, or null. */
export function serviceStatus(): Promise<import("./pages/thiscomputer-logic").ServiceStatus | null> {
  return invoke("service_status");
}

/** Asks an administrator to turn the service's "connect when nobody is here" on or off. */
export function serviceSwitch(what: "unattended" | "files", on: boolean): Promise<void> {
  return invoke("service_switch", { what, on });
}
