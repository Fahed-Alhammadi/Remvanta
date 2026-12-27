// What the panel beside the tray icon says and offers. No drawing here.
import type { Permissions, Standing } from "../bridge";
import type { Session, Update } from "../core";
import { hostOf } from "../pages/main-logic";
import { hostSessions } from "./host-logic";

export type Do = "web" | "access" | "files" | "code";

export interface PanelView {
  tone: "good" | "used" | "warn" | "bad" | "off";
  title: string; lead: string;
  /** Shown large while this computer waits to be accepted. */
  asking: string;
  /** Who is connected. `stop`: they can be ended here, else `how` says how. */
  people: string[]; stop: boolean; how: string;
  buttons: { what: Do; label: string; on?: boolean }[];
}

const nothing = { asking: "", people: [], stop: false, how: "", buttons: [] };

/** `here`: "this PC", "this Mac" or "this computer". */
export function panelView(now: Standing | null, held: Permissions | null, sessions: Record<string, Session>, here: string): PanelView {
  const Here = here.charAt(0).toUpperCase() + here.slice(1);
  if (!now || now.kind === "starting") return { ...nothing, tone: "off", title: "Starting", lead: "" };
  const host = hostOf(now.server);
  const web = now.server ? [{ what: "web" as const, label: "Web page" }] : [];
  switch (now.kind) {
    case "not_added": return { ...nothing, tone: "off", title: `${Here} is not added yet`, lead: "Open Remvanta and type the address of your server." };
    case "asking": return {
      ...nothing, tone: "warn", title: `Waiting for you to accept ${here}`, asking: now.asking?.code ?? "", buttons: web,
      lead: now.asking?.confirm && !now.by_service ? "Open Remvanta to answer one question." : now.asking?.code ? `Accept it on ${host} when the page shows the same code.` : `Asking ${host}.`,
    };
    case "removed": return { ...nothing, tone: "bad", title: `${Here} was removed`, lead: `${host} does not accept it any more. Open Remvanta to add it again.`, buttons: web };
    case "service_stopped": return { ...nothing, tone: "bad", title: "The service is not running", lead: `Nobody can connect to ${here}. Open Remvanta to repair it.`, buttons: web };
  }
  const buttons: PanelView["buttons"] = [...web, { what: "access", label: now.access ? "Access on" : "Access off", on: now.access }];
  if (now.files !== null) buttons.push({ what: "files", label: now.files ? "Files on" : "Files off", on: now.files });
  if (now.verification_code) buttons.push({ what: "code", label: "Code" });
  const view = { ...nothing, buttons };
  if (now.kind === "no_screen") return { ...view, tone: "bad", title: "This screen cannot be shared", lead: "A Wayland session or a text terminal is in front." };
  if (now.kind === "not_connected") return { ...view, tone: "warn", title: "Not connected", lead: `${host} does not answer. It tries again by itself.` };
  if (now.connected.length) {
    const own = hostSessions(sessions);
    return {
      ...view, tone: "used", title: `Somebody is using ${here}`, lead: `Through ${host}`, people: now.connected, stop: !now.by_service && own.length > 0,
      how: now.by_service ? "To end it, click the bar at the top of the screen." : "",
    };
  }
  if (!now.by_service && held?.system === "macos" && held.screen === "denied") {
    return { ...view, tone: "warn", title: `${Here} is connected`, lead: "But people who connect see a black screen. Open Remvanta to allow it." };
  }
  if (!now.by_service && held?.system === "macos" && held.control === "denied") {
    return { ...view, tone: "warn", title: `${Here} is connected`, lead: "But people who connect can only look. Open Remvanta to allow the mouse and keyboard." };
  }
  return { ...view, tone: now.access ? "good" : "off", title: `${Here} is connected`,
    lead: now.access ? `To ${host}. It can be used with nobody here.` : `To ${host}. Access is off: each connection is asked here first.` };
}

/** The line above the last row, when a new version waits for somebody. */
export function panelUpdate(update: Update | null): { text: string; button: string; what: "install" | "download" } | null {
  if (update?.state === "ready" && !update.refused) return { text: `Version ${update.version} is ready.`, button: "Restart", what: "install" };
  if (update?.state === "manual") return { text: `Version ${update.version} is out.`, button: "Download", what: "download" };
  return null;
}
