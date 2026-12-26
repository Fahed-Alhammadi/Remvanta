import { describe, expect, it } from "vitest";
import { aboutSections, changelog, quitText, updateView, updateHint } from "./settings-logic";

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

describe("the question before quitting", () => {
  it("says that nobody can connect, and when that ends", () => {
    expect(quitText("Remvanta", "this PC", false, true)).toBe("Until Remvanta is started again, nobody can connect to this PC. It starts by itself the next time you sign in.");
    expect(quitText("Remvanta", "this PC", false, false)).not.toContain("by itself");
  });
  it("does not say so where the service shares the PC", () => {
    expect(quitText("Remvanta", "this PC", true, true)).toContain("goes on sharing");
  });
});
