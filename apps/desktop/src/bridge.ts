// The app's side of the pipe to the core (src-tauri/src/pipe.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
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
  const last = await invoke<string | null>("core_ready");
  if (last) take(JSON.parse(last) as CoreEvent);
}

/** One command for the core, as docs/core-interface.md names it. */
export function send(command: { cmd: string; [key: string]: unknown }): Promise<void> {
  take({ event: "sent" });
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

export function windowDump(text: string): Promise<void> {
  return invoke("window_dump", { text });
}
