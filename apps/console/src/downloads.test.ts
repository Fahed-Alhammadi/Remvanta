import { describe, expect, it } from "vitest";
import { browserReach, downloads, serviceNote, suggestedDownload } from "./format";

describe("downloads of the app", () => {
  it("suggests the one for this browser's system", () => {
    expect(suggestedDownload("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36")).toBe("windows");
    expect(suggestedDownload("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.1 Safari/605.1.15")).toBe("macos");
    expect(suggestedDownload("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0")).toBe("linux");
  });

  it("suggests nothing on a phone or an unknown system", () => {
    expect(suggestedDownload("Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148")).toBe("");
    expect(suggestedDownload("Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36")).toBe("");
    expect(suggestedDownload("")).toBe("");
  });

  it("links to the files of the release that matches the server", () => {
    const base = "https://github.com/Fahed-Alhammadi/Remvanta/releases/download/v0.3.0/";
    expect(downloads("0.3.0")).toEqual([
      { system: "windows", label: "Windows", href: base + "Remvanta-0.3.0-x64-Setup.exe" },
      { system: "macos", label: "macOS (Apple silicon)", href: base + "Remvanta-0.3.0-macos-arm64.zip" },
      { system: "linux", label: "Linux (AppImage)", href: base + "Remvanta-0.3.0-x86_64.AppImage" },
    ]);
  });

  it("links to the latest release when the server's version is not a release", () => {
    for (const version of ["dev", "", "0.3", "0.3.0-rc1", "1.2.3/../x"]) {
      expect(downloads(version).map((d) => d.href), version).toEqual(Array(3).fill("https://github.com/Fahed-Alhammadi/Remvanta/releases/latest"));
    }
  });
});

describe("whether this browser can connect to a computer that runs the app", () => {
  it("can, on https or localhost with WebRTC", () => {
    expect(browserReach(true, true)).toBe("");
  });

  it("says that plain http is the reason, so the button is not just missing", () => {
    expect(browserReach(false, true)).toBe("Connecting from a browser needs an https address (or localhost): the browser keeps its key only there. Open the console by its https address, or use the Remvanta app.");
  });

  it("says when the browser has no WebRTC", () => {
    expect(browserReach(true, false)).toBe("This browser cannot show another computer's screen. Use a current Chrome, Edge, Firefox or Safari, or the Remvanta app.");
  });
});

describe("what the console says about a PC the Windows service shares", () => {
  it("says of the app's own entry that nobody connects to it", () => {
    expect(serviceNote({ app_only: true })).toBe("The app on a PC that the Remvanta service shares. It connects to other computers; nobody connects to it. Connect to the PC itself.");
  });
  it("says of the PC itself that the service took the app's place", () => {
    expect(serviceNote({ handover_from: "0199" })).toBe("Shared by the Remvanta service, which took the place of the app on this PC. The app there has its own entry, for connecting to other computers.");
  });
  it("says nothing about any other computer", () => {
    expect(serviceNote({})).toBe("");
  });
});
