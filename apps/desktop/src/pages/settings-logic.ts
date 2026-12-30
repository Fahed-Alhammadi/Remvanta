// What the Settings and About pages say. No drawing here.
import type { Standing } from "../bridge";
import type { Update } from "../core";

export interface UpdateView { text: string; action: "" | "check" | "restart" | "retry" | "download"; bad: boolean; busy: boolean }

/** The line about updates and the one thing the person can do about it. */
export function updateView(update: Update | null): UpdateView {
  const version = update?.version ?? "";
  switch (update?.state) {
    case "checking": return { text: "Looking for a new version", action: "", bad: false, busy: true };
    case "downloading": return { text: `Downloading version ${version}`, action: "", bad: false, busy: true };
    case "current": return { text: "This is the newest version.", action: "check", bad: false, busy: false };
    case "trying": return { text: `Checking that version ${version} works on this computer. Nobody can connect for about a minute.`, action: "", bad: false, busy: true };
    case "ready": if (update.refused) return { text: `Version ${version} did not work on this computer, so the version you have stays.`, action: "retry", bad: true, busy: false };
      return { text: `Version ${version} is ready.`, action: "restart", bad: false, busy: false };
    case "manual": return { text: `Version ${version} is out. This copy cannot update itself.`, action: "download", bad: false, busy: false };
    case "failed": if (version) return { text: `Version ${version} could not be installed: ${update.error ?? ""}`, action: "check", bad: true, busy: false };
      return { text: `Could not look for a new version: ${update.error ?? ""}`, action: "check", bad: true, busy: false };
    default: if (update?.refused) return { text: `Version ${version} did not work on this computer, so the version you have stays.`, action: "check", bad: true, busy: false };
      return { text: "", action: "check", bad: false, busy: false };
  }
}

export type Block = { kind: "heading"; text: string } | { kind: "paragraph"; text: string } | { kind: "points"; items: string[] };

/**
 * The changelog as blocks to draw: each release's heading, its paragraphs and its points.
 * What stands before the first release is left out, and so is an "Unreleased" part. The server has
 * versions of its own ("Server 0.17.0"): they are not about this app. Up to 0.16.0 one version was for both.
 */
export function changelog(text: string): Block[] {
  const blocks: Block[] = [];
  let open = false; // inside a release
  let last: Block | undefined; // a paragraph or point that a following line continues
  for (const raw of text.split("\n")) {
    const line = raw.trimEnd();
    if (line.startsWith("## ")) {
      const title = line.slice(3).trim();
      open = !/^(unreleased|server)\b/i.test(title);
      last = undefined;
      if (open) blocks.push({ kind: "heading", text: title.replace(/^App /, "") });
    } else if (!open) {
      continue;
    } else if (line.trim() === "") {
      last = undefined;
    } else if (line.startsWith("- ")) {
      const before = blocks[blocks.length - 1];
      if (before?.kind === "points") before.items.push(line.slice(2).trim());
      else blocks.push({ kind: "points", items: [line.slice(2).trim()] });
      last = blocks[blocks.length - 1];
    } else if (last?.kind === "points") {
      last.items[last.items.length - 1] += ` ${line.trim()}`;
    } else if (last?.kind === "paragraph") {
      last.text += ` ${line.trim()}`;
    } else {
      last = { kind: "paragraph", text: line.trim() };
      blocks.push(last);
    }
  }
  return blocks;
}

/** A piece of a line of the changelog. `guide`: a page of the project's docs, to open in the browser. */
export interface Piece { text: string; bold?: boolean; guide?: string }

/** Bold between two pairs of stars, and links. Of a link to anything but the docs only the words stay. */
export function pieces(line: string): Piece[] {
  const found: Piece[] = [];
  let at = 0;
  for (const match of line.matchAll(/\*\*(.+?)\*\*|\[([^\]]+)\]\(([^)\s]+)\)/g)) {
    if (match.index > at) found.push({ text: line.slice(at, match.index) });
    const [whole, bold, words, to] = match;
    found.push(bold ? { text: bold, bold: true } : to!.startsWith("docs/") ? { text: words!, guide: to! } : { text: words! });
    at = match.index + whole.length;
  }
  if (at < line.length) found.push({ text: line.slice(at) });
  return found;
}

/** One row of About: `link` opens a page in the browser (↗), `page` a page inside the app (›). */
export interface AboutRow { title: string; icon: string; link?: string; page?: "news" | "license" | "notices"; detail?: string }
export interface AboutSection { title: string; rows: AboutRow[] }

/** The rows of About. A row with nothing behind it is left out. The app is in no store, so there is no row to rate it. */
export function aboutSections(have: { notices: boolean }): AboutSection[] {
  const legal: AboutRow[] = [
    { title: "Privacy policy", icon: "shield", link: "privacy" },
    { title: "Software license", icon: "clipboard", page: "license", detail: "MIT" },
  ];
  if (have.notices) legal.push({ title: "Third-party licenses", icon: "layers", page: "notices" });
  return [
    { title: "Support", rows: [{ title: "Help and documentation", icon: "info", link: "help" }, { title: "Send feedback", icon: "edit", link: "feedback" }] },
    { title: "Project", rows: [{ title: "Official website", icon: "monitor", link: "website" }, { title: "Source code", icon: "server", link: "source" }, { title: "What's new", icon: "activity", page: "news" }] },
    { title: "Legal", rows: legal },
  ];
}

/** The line under the update switches: what the app does by itself, in plain words. */
export function updateHint(name: string, automatic: boolean, alone: boolean): string {
  if (!automatic) return `${name} looks for a new version only when you ask.`;
  const finds = `${name} looks for a new version once a day and downloads it in the background.`;
  return alone
    ? `${finds} It then installs it and starts again by itself when nobody is connected.`
    : `${finds} It restarts only when you say so.`;
}

type Stands = Pick<Standing, "kind" | "by_service"> & Partial<Pick<Standing, "service_version">>;

/** What quitting means, said before it happens. */
export function quitText(name: string, here: string, now: Stands | null, starts: boolean): string {
  if (now?.kind === "service_stopped") return `The service on ${here} is not running, so nobody can connect. Quitting ${name} does not change that.`;
  if (now?.kind === "removed") return `The server does not accept ${here} any more, so nobody can connect. Quitting ${name} does not change that.`;
  if (now?.kind === "not_added") return `Nobody can connect to ${here} until it is added to a server. Quitting ${name} does not change that.`;
  if (now?.kind === "no_screen") return `The service cannot share this screen, so nobody can connect. Quitting ${name} does not change that.`;
  if (now?.kind === "asking" && now.by_service) return `The service goes on asking the server. Nobody can connect until ${here} is accepted.`;
  if (now?.by_service) return `People can still connect to ${here} after that: the Remvanta service goes on sharing it, also after a restart. To stop that, turn off "Allow access to this computer" in ${name}.`;
  const until = `Until ${name} is started again, nobody can connect to ${here}.`;
  return starts ? `${until} It starts by itself the next time you sign in.` : until;
}

/** Whether there is a server to forget here. `enrolled`: this app's own core has one. */
export function canRemove(now: Stands | null, enrolled: boolean): boolean {
  if (!now || !["connected", "not_connected", "removed", "no_screen"].includes(now.kind)) return false;
  return now.by_service || enrolled;
}

/** A service updates itself, some time after this app. Before 0.12 it only forgot its server. */
const tellsServer = (now: Stands) => !now.by_service || !/^0\.(\d|1[01])\./.test(now.service_version ?? "");

/** What removing means, said before it happens. */
export function removeText(here: string, now: Stands): string {
  const parts = now.kind === "removed"
    ? [`The server does not accept ${here} any more. This removes what ${here} still knows of it.`]
    : [`Nobody can connect to ${here} until it is added and accepted again. ${tellsServer(now)
      ? "It also leaves the list on the server's web page." : "Its entry stays on the server's web page: remove it there too."}`];
  if (now.by_service) parts.push("An administrator has to agree.");
  return parts.join(" ");
}
