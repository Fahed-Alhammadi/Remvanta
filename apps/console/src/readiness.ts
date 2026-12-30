// Whether a computer can be reached with nobody there, worked out from what the server knows
// about it. Nothing is guessed: what cannot be known is a remark.
import type { Device, Policy, User } from "./api";
import { SERVICE_MARK } from "./viewer/input";

export interface Missing {
  code: "never_seen" | "only_connects" | "offline" | "old_version" | "screen" | "control" | "wayland" | "no_service" | "switch_off" | "rule_asks" | "rule_rights" | "rule_unknown";
  title: string;
  /** What to do about it. */
  fix: string;
  /** Where it is put right: at that computer, or on this page. */
  on: "computer" | "server";
}

/** The first version whose app says so when it takes no requests at all. */
const TELLS_HOSTING = "0.10.1";
/** The first version with the one small window. Before it, everything was on the page "This computer". */
const NEW_WINDOW = "0.11.0";
/** The first version whose service looks for a new one every few minutes, not every six hours. */
const LOOKS_OFTEN = "0.13.0";

function numbers(version: string | undefined): [number, number, number] | undefined {
  const m = /^(\d+)\.(\d+)\.(\d+)(?:-|$)/.exec(version ?? "");
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : undefined;
}

/** True only when both are release numbers and the first is the lower one. */
function older(have: string | undefined, than: string): boolean {
  const a = numbers(have);
  const b = numbers(than);
  if (!a || !b) return false;
  const at = a.findIndex((n, i) => n !== b[i]);
  return at >= 0 && a[at]! < b[at]!;
}

export const hasService = (d: Device) => !!d.os_version?.endsWith(SERVICE_MARK);

const oldWindow = (d: Device) => older(d.agent_version, NEW_WINDOW);

/**
 * Where someone at that computer lets people in when nobody is there, in the words of the window it has.
 * With the service the version is the service's own. The app there may be older or newer, so both windows are named.
 */
export function allowAccess(d: Device): string {
  const now = "Open Remvanta there and turn on \"Allow access to this computer\"";
  if (hasService(d)) return `${now} (in an app older than 0.11: This computer, turn on "People in this PC's group connect when nobody is here").`;
  return !oldWindow(d) ? `${now}.`
    : "In the app there: This computer, turn on \"Allow requests to connect to this computer\", then \"Allow connections when nobody is here\".";
}

const LET_POLICY = "Edit the policy and turn on \"Allow sessions that nobody at the device answers\".";

/** The button beside this list. See pages/fullcontrol.tsx. */
const FULL_CONTROL = "\"Allow full control of your computers\"";

/** After a request that nobody there answered: what made that computer ask, and where to change it. Nothing when no reason is known. */
export function whyAsked(d: Device, user: Pick<User, "mfa_enabled">): string {
  const said: string[] = [];
  if (!user.mfa_enabled) said.push("Turn on two-step sign-in on your Account page.");
  if (d.control_from_browser === false) said.push("Update Remvanta on that computer.");
  if (!d.unattended_enabled) said.push(allowAccess(d));
  if (d.unattended_allowed === false) said.push(`The policy of its group wants a person there to say yes. ${LET_POLICY}`);
  return said.length ? `To connect when nobody is there: ${said.join(" ")}` : "";
}

/** The computers the list is about: not the app's own entry on a PC that the service shares. */
export function listed(devices: Device[]): Device[] {
  return devices.filter((d) => !d.app_only);
}

/** Everything known that stands in the way. The policy is the one of the computer's group; without it that part was not checked. */
export function missing(d: Device, server: { appVersion: string; policy?: Policy }): Missing[] {
  if (!d.last_seen_at) {
    return [{ code: "never_seen", on: "computer", title: "It has not connected yet", fix: "Start Remvanta on the computer and check that it can reach this server." }];
  }
  const ready = d.readiness;
  // An app that shares nothing says exactly this. A Wayland desktop shares at least its picture.
  if (ready?.screen === "unknown" && d.capabilities.length === 0) {
    return [{ code: "only_connects", on: "computer", title: oldWindow(d) ? "The app there only connects to other computers" : "The app there does not share the computer",
      fix: "When the Remvanta service shares that computer, it has an entry of its own, and this one can be removed." }];
  }
  const found: Missing[] = [];
  if (d.status === "OFFLINE") {
    found.push({ code: "offline", on: "computer", title: "It is offline", fix: "Switch it on and check that Remvanta runs there. What else is said here is what it last reported."
      + (d.platform === "linux" ? " The service is also offline while the screen shows Wayland or a text terminal." : "") });
  }
  if (d.control_from_browser === false || older(d.agent_version, server.appVersion)) {
    const which = d.agent_version ? ` (${d.agent_version})` : "";
    found.push(hasService(d)
      // The app there is another program: a person may have just updated that one.
      ? { code: "old_version", on: "computer", title: `Its Remvanta service runs an older version${which}`,
          fix: "The service updates itself while nobody is connected, also when the app there is new already. " + (older(d.agent_version, LOOKS_OFTEN)
            ? "It looks every six hours, and when the computer starts if the network is there by then. If this stays for longer than a day, its line may be too slow for the old service: see \"Before you update\" in the changelog of 0.13.0."
            : "Normally that takes about ten minutes. If this stays for longer, the new version could not be downloaded or did not work there. It tries again a few times, and its log on that computer says why.") }
      : { code: "old_version", on: "computer", title: `It runs an older version${which}`, fix: "Update Remvanta there: Settings, Check for updates." });
  }
  // Under Wayland the system asks a person for the screen each time, so the app cannot promise it.
  const wayland = d.platform === "linux" && ready?.screen === "unknown";
  if (wayland) {
    found.push({ code: "wayland", on: "computer", title: "Its desktop uses Wayland", fix: "To be used with nobody there, both the sign-in screen and the desktop must use X11. "
      + "On GNOME set WaylandEnable=false in /etc/gdm3/custom.conf and restart, or use a desktop with LightDM, such as Xfce, MATE or Cinnamon. Set up the service only after that." });
  }
  if (ready?.screen === "denied") {
    found.push({ code: "screen", on: "computer", title: "Remvanta may not see its screen", fix: d.platform === "macos"
      ? `${oldWindow(d) ? "Allow Remvanta" : "Open Remvanta there and choose \"Allow Screen Recording\", then allow it"} under System Settings, Privacy & Security, Screen & System Audio Recording.`
      : "Start Remvanta inside a desktop session of that computer." });
  }
  if (ready?.control === "denied" && !wayland) {
    found.push({ code: "control", on: "computer", title: "Remvanta may not use its mouse and keyboard", fix: d.platform === "macos"
      ? `${oldWindow(d) ? "Allow Remvanta" : "Open Remvanta there and choose \"Allow Accessibility\", then allow it"} under System Settings, Privacy & Security, Accessibility.`
      : "Start Remvanta inside an X11 desktop session of that computer." });
  }
  // Under Wayland the service would share nothing at all, so that comes first.
  if ((d.platform === "windows" || d.platform === "linux") && !hasService(d) && !wayland) {
    found.push({ code: "no_service", on: "computer", title: "The Remvanta service is not set up",
      fix: "Without it the computer is gone after a restart until someone signs in there. " + (oldWindow(d)
        ? "In the app there: This computer, \"Set up the service\" (or \"Move this PC to the service\")."
        : "Open Remvanta there and choose \"Set up the service\" (or \"Finish setting up the service\").") });
  }
  if (!d.unattended_enabled) {
    found.push({ code: "switch_off", on: "computer", title: "It lets nobody connect while nobody is there", fix: allowAccess(d) });
  }
  if (d.unattended_allowed === false) {
    found.push({ code: "rule_asks", on: "server", title: "Its group's policy wants a person there to say yes", fix: `Press ${FULL_CONTROL}, or edit the policy and turn on "Allow sessions that nobody at the device answers".` });
  }
  const p = server.policy;
  if (!p) {
    found.push({ code: "rule_unknown", on: "server", title: "Its group's policy could not be checked", fix: "Reload this page." });
  } else {
    const lacks: string[] = [];
    if (!p.allowed_capabilities.includes("control")) lacks.push("mouse and keyboard");
    if (!p.allowed_capabilities.includes("clipboard") || !p.unattended_clipboard_allowed) lacks.push("clipboard text");
    if (lacks.length) {
      found.push({ code: "rule_rights", on: "server", title: `Its group's policy does not allow ${lacks.join(" and ")}`, fix: `Press ${FULL_CONTROL}, or edit the policy "${p.name}" and allow it.` });
    }
  }
  return found;
}

/** What to know about a computer that is no reason against it. */
export function remarks(d: Device): string[] {
  if (!d.last_seen_at || (d.readiness?.screen === "unknown" && d.capabilities.length === 0)) return [];
  const said: string[] = [];
  if (d.platform === "macos") said.push("After a restart someone has to sign in there before it can be reached, and \"Start Remvanta when I sign in to this computer\" must be on in its Settings. This page cannot see that switch.");
  if (d.platform === "linux" && hasService(d)) said.push("This is about the screen it shows now. If its sign-in screen uses Wayland, it cannot be reached after a restart: try one.");
  if (!hasService(d) && older(d.agent_version, TELLS_HOSTING)) said.push("This version does not tell when \"Allow requests to connect to this computer\" is off. Check it there.");
  return said;
}
