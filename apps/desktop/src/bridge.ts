// The app's side of the pipe to the core (src-tauri/src/pipe.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { empty, reduce } from "./core";
import type { Asking, CoreEvent, Snapshot } from "./core";

/** How this computer stands, worked out in one place (src-tauri/src/standing.rs). */
export interface Standing {
  kind: "starting" | "not_added" | "asking" | "connected" | "not_connected" | "removed" | "service_stopped" | "no_screen";
  /** Of what really shares this computer: the service, or this app. Before it is added, `server` is the last one known. */
  name: string; server: string; by_service: boolean; online: boolean;
  /** People may connect with nobody here. */
  access: boolean;
  /** The switch for files, or null when an older service does not say. */
  files: boolean | null;
  after_restart: "yes" | "signed_in" | "no";
  asking: Asking | null; problem: string;
  /** Who is connected right now. */
  connected: string[];
  service_version: string; can_have_service: boolean; no_service_why: "" | "mac" | "wayland" | "no_systemd" | "no_pkexec";
}

/** What the system lets the app do: each "granted", "denied" or "unknown". */
export interface Permissions { system: string; screen: string; control: string }

let snapshot: Snapshot = empty;
const listeners = new Set<() => void>();

function take(event: CoreEvent) {
  const next = reduce(snapshot, event);
  if (next === snapshot) return;
  snapshot = next;
  for (const listener of listeners) listener();
}

let standing: Standing | null = null;
let looks = 0;

/** Asks how this computer stands. An answer that a later question has overtaken is dropped. */
async function look(): Promise<void> {
  const mine = ++looks;
  const now = await invoke<Standing>("standing");
  if (mine !== looks) return;
  standing = now;
  for (const listener of listeners) listener();
}

/** Starts listening. Called once, before the first page is drawn. */
export async function connect(): Promise<void> {
  await listen<string>("core", (message) => take(JSON.parse(message.payload) as CoreEvent));
  for (const event of await invoke<string[]>("core_ready")) take(JSON.parse(event) as CoreEvent);
}

/** The same for how this computer stands. Only the main window shows it. */
export async function connectStanding(): Promise<void> {
  // Without an answer the page would say "Starting" for ever: ask again.
  const again = () => void look().catch(() => window.setTimeout(again, 3000));
  await listen("standing", again);
  again();
}

/** One command for the core, as docs/core-interface.md names it. */
export function send(command: { cmd: string; [key: string]: unknown }): Promise<void> {
  take({ event: "sent", cmd: command.cmd });
  return invoke("core_send", { command: JSON.stringify(command) });
}

const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };

export function useCore(): Snapshot {
  return useSyncExternalStore(subscribe, () => snapshot);
}

/** How this computer stands, or null until the app has said it for the first time. */
export function useStanding(): Standing | null {
  return useSyncExternalStore(subscribe, () => standing);
}

/**
 * Adds this computer to a server: the server is looked at first, then the service or the app
 * itself asks it. Resolves once that has begun. Rejects with a sentence for the person.
 */
export function addHere(server: string, unattended: boolean, service: boolean): Promise<void> {
  take({ event: "sent", cmd: "add_here" });
  return invoke("add_here", { server, unattended, service });
}

/** Starts a service again that does not run. The system asks for an administrator. */
export function serviceRepair(): Promise<void> {
  return invoke("service_repair");
}

/** A test option of a development build (`REMVANTA_<NAME>`), or "". */
export function devOption(name: string): Promise<string> {
  return invoke<string>("dev_option_of", { name });
}

/**
 * Test hook: what this window shows, and where each thing a person can press is, so that
 * a test can read the page and click it like a person. Does nothing unless the test
 * option is set.
 */
export function watchWindow(): () => void {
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
    void invoke("window_dump", { text: `${document.body.innerText}\n${controls.join("\n")}\n`, part: "" });
  };
  void devOption("WINDOW_DUMP").then((file) => {
    if (!file || stopped) return;
    write();
    timer = window.setInterval(write, 400);
  });
  return () => { stopped = true; window.clearInterval(timer); };
}

export interface AppInfo { name: string; version: string; automatic_updates: boolean; start_with_computer: boolean; install_updates_alone: boolean; can_start_with_computer: boolean }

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
export function permissions(): Promise<Permissions> {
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

/**
 * Asks an administrator to turn one of the service's switches on or off. Resolves when it is
 * done, and rejects with a sentence when the question was refused.
 */
export function serviceSwitch(what: "unattended" | "files", on: boolean): Promise<void> {
  return invoke("service_switch", { what, on });
}
