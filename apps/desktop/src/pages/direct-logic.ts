// What the pages say and send about direct connections: one computer uses another by its
// address and password, with no server (contracts/direct.md). No drawing here.
import type { CoreError, Direct, DirectFailed, Found, Known, Recent } from "../core";
import { EXTRAS } from "./devices-logic";

export const PORT = 47820;
const SHORTEST = 10;
// No 0 and o, no 1 and l and no i: they are mixed up when a password is read and typed.
const LETTERS = "abcdefghjkmnpqrstuvwxyz23456789";

/** A strong password that can be read out and typed: four groups of four. */
export function suggestPassword(random: (n: number) => Uint8Array): string {
  const most = 256 - (256 % LETTERS.length);
  let out = "";
  while (out.length < 16) {
    for (const byte of random(16)) if (byte < most && out.length < 16) out += LETTERS[byte % LETTERS.length];
  }
  return out.match(/.{4}/g)!.join("-");
}

/** Why a password is refused, or "". The core has the last word (direct/password.rs). */
export function passwordProblem(password: string): string {
  if ([...password].length < SHORTEST) return `Use ${SHORTEST} characters or more.`;
  if (/^[0-9]+$/.test(password)) return "Use letters as well as numbers.";
  const lower = password.toLowerCase();
  const rest = ["password", "qwerty", "azerty", "remvanta", "abcdefgh"].reduce((text, word) => text.replaceAll(word, ""), lower);
  return new Set(lower).size < 5 || [...rest].length < 5 ? "This password is easy to guess. Use another one." : "";
}

function plain(address: string): string {
  const text = address.trim().toLowerCase();
  return text.endsWith(`:${PORT}`) && (text.split(":").length === 2 || text.includes("]")) ? text.slice(0, -`:${PORT}`.length) : text;
}

/** The saved computer a typed address stands for. */
export function openFor(address: string, saved: Known[]): Known | null {
  return saved.find((computer) => plain(computer.address) === plain(address)) ?? null;
}

/** Connect with everything there is, or only to look. A saved computer needs no password. */
export function directCommand(address: string, saved: Known | null, password: string, everything: boolean) {
  const capabilities = ["view", ...(everything ? EXTRAS.map((extra) => extra.capability) : [])];
  return saved
    ? { cmd: "direct_open", device_id: saved.device_id, capabilities }
    : { cmd: "direct_connect", address: address.trim(), password, capabilities };
}

const minutes = (seconds: number) => { const n = Math.max(1, Math.ceil(seconds / 60)); return `${n} minute${n === 1 ? "" : "s"}`; };

const FAILURES: Record<string, string> = {
  bad_address: "That is not an address. Type a number like 192.168.1.20 or the computer's name.",
  not_own_network: "This address is on the internet. Direct connections work on your own network or over a VPN.",
  no_answer: "Nothing answered at this address. On the other computer, check that Remvanta is running, that Direct connections is on under This computer, that its firewall lets Remvanta through, and whether it has a new address.",
  older: "Remvanta on the other computer is too old for this version. Update it there.",
  newer: "Remvanta on this computer is too old for the other one. Update it here.",
  wrong_password: "The password is not right.",
  not_known: "That computer wants its password again.",
  busy: "Somebody is connected to that computer right now.",
  changed: "This is not the computer that was here before. It may have a new address now, or Remvanta was set up again on it. Change the address, or remove it and add it again.",
  itself: "That is this computer's own address. Type the address of the other one.",
  broken: "The connection stopped before it was ready. Try again.",
};

/** What a failed connection says, and whether typing the password can help. */
export function failedText(failed: DirectFailed): { text: string; askPassword: boolean } {
  const text = failed.code === "too_many"
    ? `Too many wrong passwords. Wait ${minutes(failed.wait)}. Computers that connected before still get in.`
    : FAILURES[failed.code] ?? "The connection did not come about. Try again.";
  return { text, askPassword: failed.code === "wrong_password" || failed.code === "not_known" };
}

const ERRORS = ["PASSWORD_NEEDED", "NOT_POSSIBLE", "PASSWORD_NOT_SET", "STORAGE", "NO_KEY", "NOT_GIVEN", "NOT_TAKEN", "SERVICE_SETUP"];

/** What the list of found computers says when it is empty. `found`: null before the first look is over. */
export function foundText(found: Found | null): string {
  if (found && found.items.length > 0) return "";
  if (!found || found.problem === "looking") return "Looking for computers…";
  if (found.problem === "not_allowed") return "macOS does not let Remvanta look at your network. Allow it in System Settings, under Privacy & Security, Local Network.";
  if (found.problem === "no_network") return "This computer is on no network where others could be found.";
  return "No new computer found. One shows up here when Remvanta runs on it and Direct connections is on under This computer. It must be on this same network.";
}

/** What the core said went wrong here. Errors about other things (a server, a session) have their own place. */
export function directError(error: CoreError | null): string {
  return error && !error.session_id && ERRORS.includes(error.code) ? error.message : "";
}

/** Why other computers cannot reach this one, or "". */
export function reachText(direct: Pick<Direct, "possible" | "enabled" | "listening" | "problem" | "port">): string {
  if (direct.possible === "wayland") return "Your desktop uses Wayland, which lets no app type or click for someone else. Choose an X11 session when you sign in to use this.";
  if (direct.possible) return "This app does not share this computer.";
  if (direct.enabled && direct.problem === "port_taken") return `Another program uses port ${direct.port}, so nobody can connect yet. Close it, or choose another port.`;
  return "";
}

export function usedText(at: number, now: number): string {
  const when = new Date(at * 1000);
  const time = when.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  return when.toDateString() === new Date(now).toDateString() ? `today at ${time}` : `${when.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })} at ${time}`;
}

export function recentText(entry: Recent): string {
  if (entry.result === "wrong_password") return `Wrong password from ${entry.address}`;
  const who = [entry.name, entry.address].filter(Boolean).join(", ");
  if (entry.result === "too_many") return `Refused after too many wrong passwords: ${who}`;
  if (entry.result === "busy") return `Refused, somebody was connected: ${who}`;
  if (entry.result === "not_known") return `Refused, not on the list: ${who}`;
  return `${entry.name || "A computer"}, ${entry.address}, ${entry.seconds < 60 ? "under a minute" : minutes(entry.seconds - 59)}`;
}
