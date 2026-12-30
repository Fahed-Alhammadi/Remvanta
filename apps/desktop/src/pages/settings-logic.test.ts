import { describe, expect, it } from "vitest";
import { aboutSections, canRemove, changelog, pieces, quitText, removeText, updateView, updateHint } from "./settings-logic";

describe("what Settings says about updates", () => {
  it("offers to look when nothing is known", () => {
    expect(updateView(null)).toEqual({ text: "", action: "check", bad: false, busy: false });
    expect(updateView({ state: "idle" })).toMatchObject({ action: "check" });
  });

  it("says so while it looks or downloads, and offers nothing meanwhile", () => {
    expect(updateView({ state: "checking" })).toEqual({ text: "Looking for a new version", action: "", bad: false, busy: true });
    expect(updateView({ state: "downloading", version: "0.4.1" })).toEqual({ text: "Downloading version 0.4.1", action: "", bad: false, busy: true });
  });

  it("says when this is the newest version", () => {
    expect(updateView({ state: "current" })).toEqual({ text: "This is the newest version.", action: "check", bad: false, busy: false });
  });

  it("offers the restart once a version is downloaded and checked", () => {
    expect(updateView({ state: "trying", version: "0.4.1" })).toMatchObject({ action: "", busy: true });
    expect(updateView({ state: "ready", version: "0.4.1", refused: true })).toMatchObject({ action: "retry", bad: true });
    expect(updateView({ state: "idle", version: "0.4.1", refused: true })).toMatchObject({ action: "check", bad: true });
    expect(updateView({ state: "failed", version: "0.4.1", error: "disk full" }).text).toContain("could not be installed: disk full");
    expect(updateView({ state: "ready", version: "0.4.1" })).toEqual({ text: "Version 0.4.1 is ready.", action: "restart", bad: false, busy: false });
  });

  it("sends the person to the download page when this copy cannot replace itself", () => {
    expect(updateView({ state: "manual", version: "0.4.1" })).toEqual({ text: "Version 0.4.1 is out. This copy cannot update itself.", action: "download", bad: false, busy: false });
  });

  it("says that looking failed and lets the person try again", () => {
    expect(updateView({ state: "failed", error: "timed out" })).toEqual({ text: "Could not look for a new version: timed out", action: "check", bad: true, busy: false });
  });
});

describe("What's new", () => {
  it("reads the changelog as headings, points and paragraphs, newest first, without the empty top", () => {
    const blocks = changelog("# Changelog\n\nNewest first.\n\n## Unreleased\n\nNothing yet.\n\n## 0.3.0 (2026-12-20)\n\n**Big thing.**\n\n- One point\n  that goes on.\n- Another\n\nA closing line.\n\n## 0.2.0 (2026-12-20)\n\n- Old\n");
    expect(blocks).toEqual([
      { kind: "heading", text: "0.3.0 (2026-12-20)" },
      { kind: "paragraph", text: "**Big thing.**" },
      { kind: "points", items: ["One point that goes on.", "Another"] },
      { kind: "paragraph", text: "A closing line." },
      { kind: "heading", text: "0.2.0 (2026-12-20)" },
      { kind: "points", items: ["Old"] },
    ]);
  });
});

describe("What's new in the app", () => {
  it("leaves out the versions of the server", () => {
    const blocks = changelog("## Unreleased server\n\n- A\n\n## App 0.18.0 (2027-01-03)\n\n- B\n\n## Server 0.17.0 (2027-01-02)\n\n**C**\n\n- D\n\n## 0.16.0 (2026-12-30)\n\n- E\n");
    expect(blocks).toEqual([
      { kind: "heading", text: "0.18.0 (2027-01-03)" }, { kind: "points", items: ["B"] },
      { kind: "heading", text: "0.16.0 (2026-12-30)" }, { kind: "points", items: ["E"] },
    ]);
  });
});

describe("a line of What's new", () => {
  it("shows bold words and links, never their signs", () => {
    expect(pieces("**Port 443:** see [the steps](docs/guides/install.md#closing-port-3478) first.")).toEqual([
      { text: "Port 443:", bold: true }, { text: " see " }, { text: "the steps", guide: "docs/guides/install.md#closing-port-3478" }, { text: " first." },
    ]);
    expect(pieces("Plain (as it is) [too]")).toEqual([{ text: "Plain (as it is) [too]" }]);
  });
  it("opens nothing but the project's docs", () => {
    expect(pieces("[Report it](https://example.com/issues)")).toEqual([{ text: "Report it" }]);
  });
});

describe("About", () => {
  it("has the sections of every app of this developer, in their order", () => {
    const sections = aboutSections({ notices: true });
    expect(sections.map((s) => s.title)).toEqual(["Support", "Project", "Legal"]);
    expect(sections[2]!.rows.map((r) => r.title)).toEqual(["Privacy policy", "Software license", "Third-party licenses"]);
    expect(sections[2]!.rows[1]).toMatchObject({ detail: "MIT", page: "license" });
    expect(sections[0]!.rows.every((r) => r.link)).toBe(true);
  });

  it("leaves out a row that has nothing to show", () => {
    expect(aboutSections({ notices: false })[2]!.rows.map((r) => r.title)).toEqual(["Privacy policy", "Software license"]);
  });

  it("never offers to rate an app that is in no store", () => {
    expect(aboutSections({ notices: false }).flatMap((s) => s.rows).some((r) => /rate/i.test(r.title))).toBe(false);
  });
});

describe("the line under the update switches", () => {
  it("says the app restarts only when told, unless it may install alone", () => {
    expect(updateHint("Remvanta", true, false)).toContain("restarts only when you say so");
    expect(updateHint("Remvanta", true, true)).toContain("by itself when nobody is connected");
    expect(updateHint("Remvanta", true, true)).not.toContain("only when you say so");
  });
  it("promises nothing automatic when updates are off", () => {
    expect(updateHint("Remvanta", false, true)).toBe("Remvanta looks for a new version only when you ask.");
  });
});

const app = { kind: "connected", by_service: false } as const;
const service = { kind: "connected", by_service: true } as const;

describe("the question before quitting", () => {
  it("says that nobody can connect, and when that ends", () => {
    expect(quitText("Remvanta", "this PC", app, true)).toBe("Until Remvanta is started again, nobody can connect to this PC. It starts by itself the next time you sign in.");
    expect(quitText("Remvanta", "this PC", app, false)).not.toContain("by itself");
  });
  it("does not say so where the service shares the PC", () => {
    expect(quitText("Remvanta", "this PC", service, true)).toBe("People can still connect to this PC after that: the Remvanta service goes on sharing it, also after a restart. To stop that, turn off \"Allow access to this computer\" in Remvanta.");
  });
  it("does not say that a service shares the PC when it does not", () => {
    expect(quitText("Remvanta", "this PC", { kind: "service_stopped", by_service: true }, true)).toContain("is not running");
    for (const by_service of [true, false]) {
      const removed = quitText("Remvanta", "this PC", { kind: "removed", by_service }, true);
      expect(removed).toContain("does not accept this PC any more");
      expect(removed).not.toContain("sharing");
      expect(quitText("Remvanta", "this PC", { kind: "not_added", by_service }, true)).not.toContain("sharing");
    }
  });
});

describe("the question before quitting, while nobody can connect", () => {
  it("does not say that the service shares a PC that it only asks for", () => {
    const text = quitText("Remvanta", "this PC", { kind: "asking", by_service: true }, true);
    expect(text).toBe("The service goes on asking the server. Nobody can connect until this PC is accepted.");
    expect(quitText("Remvanta", "this PC", { kind: "asking", by_service: false }, true)).toContain("Until Remvanta is started again");
  });
  it("does not say so of a screen that cannot be shared", () => {
    const text = quitText("Remvanta", "this PC", { kind: "no_screen", by_service: true }, true);
    expect(text).toContain("cannot share this screen");
    expect(text).not.toContain("goes on sharing");
  });
});

describe("removing this computer", () => {
  it("is there for the app and for the service, and only where there is something to remove", () => {
    expect(canRemove(app, true)).toBe(true);
    expect(canRemove(app, false)).toBe(false);
    expect(canRemove(service, false)).toBe(true);
    expect(canRemove({ kind: "removed", by_service: true }, false)).toBe(true);
    for (const kind of ["not_added", "asking", "starting", "service_stopped"] as const) expect(canRemove({ kind, by_service: true }, true), kind).toBe(false);
    expect(canRemove(null, true)).toBe(false);
  });
  it("says that it leaves the web page too, unless the server has removed it", () => {
    expect(removeText("this PC", app)).toContain("also leaves the list");
    expect(removeText("this PC", app)).not.toContain("administrator");
    expect(removeText("this PC", service)).toContain("An administrator has to agree.");
    expect(removeText("this PC", service)).toContain("also leaves the list");
    expect(removeText("this PC", { kind: "removed", by_service: false })).not.toContain("also leaves the list");
    // A service that did not update itself yet only forgets its server.
    expect(removeText("this PC", { ...service, service_version: "0.11.0" })).toContain("remove it there too");
    expect(removeText("this PC", { ...service, service_version: "0.12.0" })).toContain("also leaves the list");
  });
});
