// The app's side of the pipe to the core (src-tauri/src/pipe.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { empty, reduce } from "./core";
import type { Asking, CoreEvent, Snapshot } from "./core";
import { busy, emptyDesk, reduceDesk } from "./desk";
import type { Desk, DeskEvent, What } from "./desk";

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
  asking: Asking | null; problem: string; not_told: boolean;
  /** Who is connected right now. */
  connected: string[];
  service_version: string;
  /** To compare with the web page. Empty while this computer is on no server. */
  verification_code: string; can_have_service: boolean; no_service_why: "" | "mac" | "wayland" | "no_systemd" | "no_pkexec";
  /** `setup`: the service is being set up. `asked`: an administrator is being asked for something else. */
  busy: "" | "setup" | "asked";
}

/** What the system lets the app do: each "granted", "denied" or "unknown". */
export interface Permissions { system: string; screen: string; control: string }

let snapshot: Snapshot = empty;
const listeners = new Set<() => void>();

function take(event: CoreEvent) {
  if (event.event === "error") return put(event);
  const next = reduce(snapshot, event);
  if (next === snapshot) return;
  snapshot = next;
  for (const listener of listeners) listener();
}

let desk: Desk = emptyDesk;

function put(event: DeskEvent) {
  const next = reduceDesk(desk, event);
  if (next === desk) return;
  desk = next;
  for (const listener of listeners) listener();
}

let looks = 0;

/** Asks how this computer stands. An answer that a later question has overtaken is dropped. */
async function look(): Promise<void> {
  const mine = ++looks;
  const now = await invoke<Standing>("standing");
  if (mine === looks) put({ event: "standing", now });
}

/** Starts listening. Called once, before the first page is drawn. */
export async function connect(): Promise<void> {
  await listen<string>("core", (message) => take(JSON.parse(message.payload) as CoreEvent));
  for (const event of await invoke<string[]>("core_ready")) take(JSON.parse(event) as CoreEvent);
}

/** The same for how this computer stands. Only the main window and the panel show it. */
export async function connectStanding(): Promise<void> {
  // Without an answer the page would say "Starting" for ever: ask again.
  const again = () => void look().catch(() => window.setTimeout(again, 3000));
  await listen("standing", again);
  again();
}

/** One command for the core, as docs/core-interface.md names it. */
export function send(command: { cmd: string; [key: string]: unknown }): Promise<void> {
  return invoke("core_send", { command: JSON.stringify(command) });
}

const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };

export function useCore(): Snapshot {
  return useSyncExternalStore(subscribe, () => snapshot);
}

/** How this computer stands, and what the person started here (desk.ts). */
export function useDesk(): Desk {
  return useSyncExternalStore(subscribe, () => desk);
}

let actions = 0;
const timers = new Map<What, ReturnType<typeof setTimeout>>();

/**
 * Runs one action and keeps on the desk what becomes of it. `blocks`: it may ask an administrator
 * or take long, so nothing else starts meanwhile.
 */
function act(what: What, call: () => Promise<void>, { blocks, on, settle = 20000 }: { blocks: boolean; on?: boolean; settle?: number }): void {
  if (busy(desk)) return;
  const id = ++actions;
  clearTimeout(timers.get(what));
  put({ event: "start", id, what, blocks, on });
  const after = () => {
    put({ event: "begun", id });
    // It is done, but the standing may never say so: then the person can press again.
    timers.set(what, setTimeout(() => put({ event: "settled", id, what }), settle));
  };
  call().then(after, (why) => put({ event: "rejected", id, what, text: String(why) })).finally(() => void look().catch(() => undefined));
}

/** What is typed and ticked on the page with the address. */
export function typed(form: { address?: string; unattended?: boolean; service?: boolean }): void {
  put({ event: "typed", form });
}

/** Opens the page with the address for a computer that its server removed, or closes it. */
export function addAgain(open: boolean): void {
  put({ event: "again", open });
}

/** What went wrong was read. The panel stays for days, and an old reason must not. */
export function seen(): void {
  put({ event: "seen" });
}

/** Adds this computer to a server: the server is looked at first, then the service or the app itself asks it. */
export function addHere(server: string, unattended: boolean, service: boolean): void {
  act("add", () => invoke("add_here", { server, unattended, service }), { blocks: true });
}

/** Starts a service again that does not run. The system asks for an administrator. */
export function serviceRepair(): void {
  act("service", () => invoke("service_repair"), { blocks: true });
}

/** Hands this computer from the app to the service, which is put in place for it. */
export function setUpService(): void {
  act("setup", () => invoke("set_up_service"), { blocks: true });
}

/** Turns one of the switches of the main page. Where the service shares this computer, an administrator is asked. */
export function change(name: "access" | "files", on: boolean): void {
  const what = name === "access" ? "unattended" : "files";
  if (desk.standing?.by_service) act(name, () => invoke("service_switch", { what, on }), { blocks: true, on, settle: 10000 });
  else act(name, () => send({ cmd: `set_${what}`, enabled: on }), { blocks: false, on, settle: 10000 });
}

/** Takes this computer off its server. */
export function removeHere(): void {
  if (desk.standing?.by_service) act("leave", () => invoke("service_leave"), { blocks: true });
  else act("remove", () => send({ cmd: "unenroll" }), { blocks: false });
}

/** A button on the page with the code. */
export function answer(command: { cmd: "stop_asking" } | { cmd: "confirm_asking"; code: string }): void {
  act("answer", () => send(command), { blocks: false });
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
export function watchWindow(part = ""): () => void {
  let timer = 0;
  let stopped = false;
  const write = () => {
    const controls = [...document.querySelectorAll<HTMLElement>("button, input, select, [role=menuitem]")].map((element) => {
      const box = element.getBoundingClientRect();
      // The first line only: a row's arrow or detail is not part of its name.
      const name = (element.getAttribute("aria-label") || element.innerText || "").trim().split("\n")[0] ?? "";
      const off = (element as HTMLButtonElement).disabled || element.getAttribute("aria-disabled") === "true" ? " off" : "";
      return `control "${name.trim()}" ${Math.round(box.left + box.width / 2)} ${Math.round(box.top + box.height / 2)}${off}`;
    });
    void invoke("window_dump", { text: `${document.body.innerText}\n${controls.join("\n")}\n`, part });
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

/** Opens one of the app's known pages (by name), or a page of the project's docs (`docs/...`), in the person's browser. */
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

/** What the panel beside the tray icon needs of the screen. The first time it is said, the panel comes up. */
export function panelHeight(height: number): void {
  void invoke("panel_height", { height, ratio: window.devicePixelRatio });
}

/** The panel's ways out of itself (src-tauri/src/panel.rs). `second`: a click that may belong to the icon under it. */
export function panelDo(what: "open" | "settings" | "web" | "hide" | "second"): void {
  void invoke("panel_do", { what });
}

/** Which page the panel or the tray menu asked this window for, told once. */
export function wantedPage(): Promise<string> {
  return invoke<string>("wanted_page");
}

/** What the system lets the app do on this computer. */
export function permissions(): Promise<Permissions> {
  return invoke("permissions");
}

/** Shows the system's own question for one permission, or its settings when it was answered before. */
export function permissionAsk(name: "screen" | "control", then: () => void): void {
  act("permission", () => invoke<void>("permission_ask", { name }).then(then), { blocks: false });
}

/** Stops the app for good. */
export function quit(): void {
  void invoke("app_quit");
}
