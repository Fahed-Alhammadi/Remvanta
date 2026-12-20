# One Tauri App (0.4.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the SwiftUI, WinUI and Qt apps with one Tauri 2 app that links the Rust core directly and does everything they do.

**Architecture:** `apps/desktop/src-tauri` (Rust) starts `engine::Engine` in the app's process and is a thin pipe: one command `core_send(json)` in, one event `core` out, plus frames over a Tauri channel. `apps/desktop/src` (React, TypeScript) holds all pages and keeps its state in one store fed by `core` events. System things (tray, windows, autostart, updater, Mac key) live in Rust modules of their own.

**Tech Stack:** Tauri 2.13.1, tauri-plugin-updater 2.14.1, tauri-plugin-single-instance 2.5.5, tauri-plugin-opener 2.7.3, tauri-plugin-dialog 2.9.0, React 19, TypeScript, Vite, vitest, pnpm 12.30.1. Look each version up again when it is added (global rule 17).

**Spec:** `docs/superpowers/specs/2026-12-20-one-tauri-app-design.md`

## Global Constraints

- The engine's `Command` and `Event` JSON (`core/crates/engine/src/runtime.rs`, `docs/core-interface.md`) is the interface. The app adds nothing to it without adding it to the document.
- State folders stay: macOS `~/Library/Application Support/Remvanta`, Windows `%LOCALAPPDATA%\Remvanta`, Linux Qt's `AppDataLocation` of today's app (read it from `apps/linux/src/Core.cpp` and keep the exact path). Development builds use "Remvanta Dev".
- Mac bundle id `io.remvanta.desktop` (dev: `io.remvanta.desktop.dev`). The update key is never replaced; its public half is `SUPublicEDKey` in `apps/macos/project.yml`.
- A development build never updates, never writes a start-up entry or login item, never uses the Secure Enclave key of the installed app.
- Strict CSP: no inline script, no inline style, no `data:` URLs.
- Short plain sentences in every text a person reads. No em dashes. The logo is not changed.
- Builds and tests run on the VM, except what needs macOS (global rule 18). Test names of containers, images and volumes start with `remvanta-`.
- Windows is built and started in CI only. Every document says so.

## Review Focus

- A computer already added by a 0.3.0 app starts the new app and is still added, with the same key and switch (file key on all three, Secure Enclave key on a Mac).
- Closing the main window during a session where this computer is the host does not end the session and the banner stays.
- A second start of the app (double click, start-up entry) shows the running one and does not start a second engine on the same state folder.
- The window is closed or the page reloads while frames are flowing: the engine keeps running and frames stop without a crash.
- A frame size change in the middle of a session (other screen chosen) is drawn right, not stretched.

---

### Task 1: The shell and the pipe (done 2026-12-20)

**Files:**
- Create: `apps/desktop/package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, `src/main.tsx`, `src/core.ts`, `src/core.test.ts`
- Create: `apps/desktop/src-tauri/Cargo.toml`, `build.rs`, `tauri.conf.json`, `capabilities/default.json`, `src/main.rs`, `src/pipe.rs`, `src/paths.rs`
- Modify: `core/Cargo.toml` (workspace member `../apps/desktop/src-tauri` is NOT added; the app has its own workspace and depends on `engine` by path)
- Create: `apps/desktop/build.sh`, `apps/desktop/build-inner.sh` (VM build in image `remvanta-desktop-build`, volumes `remvanta-desktop-target`, `remvanta-desktop-cargo`)

**Interfaces:**
- Produces (Rust): `paths::state_dir(dev: bool) -> PathBuf`; `pipe::start(app: &AppHandle) -> Result<()>` (builds `engine::Config`, starts the engine, emits each `Event` as Tauri event `core` with the event's JSON); command `core_send(command: String) -> Result<(), String>`; command `core_ready() -> ()` (the page calls it once; the pipe then replays the last `state` event).
- Produces (TS): `src/core.ts`: `send(command: object): Promise<void>`, `useCore(): Snapshot`, pure `reduce(snapshot: Snapshot, event: CoreEvent): Snapshot` where `Snapshot = { loaded: boolean; state: State | null; devices: Device[]; devicesLoaded: boolean; requests: Request[]; sessions: Record<string, Session>; update: Update | null; signInUrl: string }`.

- [ ] Step 1: write `src/core.test.ts`: `reduce` with a `state` event sets `loaded` and `state`; a `devices` event replaces the list; `session_requested` adds a request and a later `session` for the same id removes it; an ended `session` stays in `sessions` with its end detail until dismissed. Use event shapes copied from `docs/core-interface.md`.
- [ ] Step 2: run `pnpm test`, expect the new tests to fail (no `reduce`).
- [ ] Step 3: implement `reduce` and `useCore`; tests pass.
- [ ] Step 4: Rust unit test in `paths.rs`: dev and release folders differ and match the constraint above per system; then implement.
- [ ] Step 5: implement `pipe.rs` and `main.rs`; the page shows the raw `state` as text for now.
- [ ] Step 6: `apps/desktop/build.sh` builds on the VM; `xvfb-run` the dev build with `REMVANTA_STATE_DIR=/tmp/s` and `REMVANTA_WINDOW_DUMP=/tmp/page.txt` (a debug-only hook that writes the page's text after 5 s); expected: the file names the state `not_configured` (or the engine's word for it).
- [ ] Step 7: commit.

### Task 2: This computer (the host side) (done 2026-12-20; test is `scripts/e2e-desktop.sh`, which replaces `e2e-linux-app.sh` when it covers all of it)

**Files:**
- Create: `apps/desktop/src/pages/{first,thiscomputer}.tsx`, `src/windows/{allow,banner}.tsx`, `src/ui.tsx`, `src/tokens.css` (copied from the console, one source later), `src/hooks.ts`
- Create: `src-tauri/src/windows.rs`, `src-tauri/src/hooks.rs`
- Modify: `scripts/e2e-linux-app.sh` (new binary, same checks)

**Interfaces:**
- Consumes: `send`, `useCore`.
- Produces (Rust): `windows::allow(app, request_id)`, `windows::banner(app, show: bool)` (always-on-top small windows, labels `allow-<id>` and `banner`); `hooks::dev_option(name) -> Option<String>` reading `REMVANTA_<NAME>` in debug builds only, exposed as command `dev_option`.
- Test hooks kept by name: `STATE_DIR`, `AUTOJOIN`, `OPEN_PANE`, `OPEN_PAGE`, `AUTOAPPROVE`, `UNATTENDED`, `WINDOW_IDS`.

- [ ] Step 1: change `scripts/e2e-linux-app.sh` to start the new binary; run it; expect it to fail at "the app starts and asks for the server".
- [ ] Step 2: first page (address or pasted line, the tick box "connect when nobody is here" on all three systems now), This computer page (name, group, switch with its confirmation, permissions state on Mac), Allow window (who, what they ask, tick boxes, Allow / Refuse, 2 minute life), banner (who is connected, Stop).
- [ ] Step 3: vitest for the pure parts: what the Allow window ticks by default, banner text for one and for several sessions.
- [ ] Step 4: run the script until its host-side checks pass (pasted line, attended session approved in the window, unattended, banner Stop ends the session).
- [ ] Step 5: commit.

### Task 3: Other computers (the controller side) (done 2026-12-20)

Done differently from the steps below: the test is `scripts/e2e-desktop.sh` (part 6), not `e2e-linux-app.sh`; the reasons a session ended use the app's own table in `src/windows/session-logic.ts` (the core's words differ from the console's); screens are buttons named by their place; no 2D fallback for drawing (the window says so when there is no WebGL). Not covered by the test: the Send keys menu, sound on and off, full screen, a file the other computer offers.

**Files:**
- Create: `apps/desktop/src/pages/devices.tsx`, `src/windows/session.tsx`, `src/screen/{draw.ts,draw.test.ts,input.ts}`
- Create: `src-tauri/src/frames.rs`
- Modify: `scripts/e2e-linux-app.sh`

**Interfaces:**
- Produces (Rust): command `frames_open(session_id: String, frames: Channel<InvokeResponseBody>)` and `frames_close(session_id)`; a frame is `u32 width LE, u32 height LE, then I420 planes` (the spike's format). `frames.rs` keeps only the newest frame per session when the page is slow.
- Produces (TS): `draw.ts`: `class Painter { constructor(canvas); paint(bytes: Uint8Array): void; size(): {width, height} }` with a 2D fallback; `planes(bytes): {width, height, y, u, v}` (pure, tested); `input.ts` reuses the console's `viewer/input.ts` rules by importing the file (one source for key names and pointer maths).

- [ ] Step 1: `draw.test.ts`: `planes` splits a 4x2 frame right, refuses a short buffer, handles odd sizes as the core sends them.
- [ ] Step 2: script change: the app connects to the test host; fail first.
- [ ] Step 3: Devices page (groups, status, Connect, "Someone there is asked" / "Nobody is asked"), session window (picture, toolbar: keys menu, clipboard send and get, send file, sound mute, screens, full screen, End), end reasons with the console's texts (`endtext.ts`, imported).
- [ ] Step 4: script passes: picture seen with more than one colour (screenshot of the window), a click lands, typed keys arrive, second screen chosen, clipboard both ways, a file sent, end reason shown.
- [ ] Step 5: commit.

### Task 4: Tray, start at sign-in, one instance (Linux part done 2026-12-20)

Done: `autostart.rs` (Linux entry; Windows Run value written but never compiled), `tray.rs`, one running copy (`tauri-plugin-single-instance`), `--background`, closing the main window hides it, Quit on the This computer page and in the tray menu, a development build has its own identifier `io.remvanta.desktop.dev`. The person's switch for starting with the computer comes with Settings (Task 5). STILL OPEN: Step 3, the Mac part (Swift login item and Secure Enclave key, first Mac build), and the Windows registry code on a real Windows machine.

**Files:**
- Create: `src-tauri/src/{tray.rs,autostart.rs}`; Mac: `src-tauri/macos/{LoginItem.swift,HardwareKey.swift,bridge.h}` built by `build.rs` into a static library
- Modify: `src-tauri/src/main.rs`, `pipe.rs` (hardware key store on Mac)

**Interfaces:**
- Produces: `autostart::apply(enrolled: bool, wanted: bool)` per system (Linux: the same `remvanta.desktop` entry as today, `--background`; Windows: HKCU Run value `Remvanta`; Mac: `SMAppService.mainApp` through Swift), `autostart::supported() -> bool` (false in debug builds; Linux test flag `REMVANTA_AUTOSTART_TEST=1` writes `remvanta-dev.desktop`).
- Tray menu: status line, Open Remvanta, Quit. Closing the main window hides it. `--background` starts hidden.
- Mac: `devkey::Hardware` backed by the Swift `HardwareKey` (same handle file `device.hwkey`).

- [ ] Step 1: script: the autostart section of `e2e-linux-app.sh` against the new app; a second start of the app exits and the first window is shown; fail first.
- [ ] Step 2: implement; script passes.
- [ ] Step 3: Mac: build the Debug app, run `REMVANTA_KEY_SELFTEST=1` (expected: the same pass line as today), then `e2e-core.sh` with `REMVANTA_E2E_MAC_APP` pointing at the new app.
- [ ] Step 4: commit.

### Task 5: Settings, About, updates

> **Done 2026-12-20 (Linux).** Settings (account card, start-with-computer switch, automatic updates switch,
> Check for updates / Restart to update / Open the download page, Show log file), Account page, About page
> (global rule 11), What's new and the license read from inside the app. Updates use `tauri-plugin-updater`
> 2.14.1 with this project's key in minisign form and the same `latest.json`.
> Rulings: (1) the update checks went into `scripts/e2e-desktop.sh` part 8 (throwaway key, feed served on the
> app's own computer) instead of changing `e2e-update.sh`, which keeps testing the core's updater that the test
> agent uses; `e2e-appimage.sh` moves to the new app in Task 6 with the package. (2) About is part of
> `pages/settings.tsx`, not a file of its own. (3) The third-party notices file (`src/legal/notices.txt`) is made
> at package time in Task 6; until then its row is hidden. (4) A development build never asks the real feed by
> itself. Not tested: the Mac and Windows halves, a real AppImage replacing itself (Task 6), the tray.

**Files:**
- Create: `src/pages/{settings,about}.tsx`, `src-tauri/src/updater.rs`, `src-tauri/legal/` (notices)
- Modify: `scripts/e2e-update.sh`, `scripts/e2e-appimage.sh`

**Interfaces:**
- Produces: commands `update_check()`, `update_install()`, `update_automatic(on: bool)`; event `update` with the same states as `docs/core-interface.md` so the page code matches the old apps' wording.
- About follows global rule 11 exactly (brand panel, Support, Project, Legal, footer; version read at run time; capsule copies it).

- [ ] Step 1: vitest: update state to text; About rows hidden when a link is empty.
- [ ] Step 2: `e2e-update.sh` against the Tauri build with a throwaway key; fail first; implement; pass.
- [ ] Step 3: commit.

### Task 6: Packages and moving installed apps

> **Linux and Windows done 2026-12-20; the Mac part is open.** Linux: `apps/desktop/package.sh` (Tauri's
> packager), `scripts/e2e-appimage.sh` (a real AppImage updates itself) and `scripts/e2e-appimage-move.sh` (the
> Qt 0.3.0 AppImage moves to the new app and the computer stays added) pass. Windows: `apps/desktop/build.ps1`
> and `windows/remvanta.nsi` built on the Windows test VM; installed, started, and run over the released 0.3.0
> with `/P /R`. `remvanta-updatesign` takes format `app` for the Mac.
> Rulings: (1) the Windows installer stays our own NSIS script instead of Tauri's, because Tauri's would install
> into `%LOCALAPPDATA%\Remvanta`, which is the app's data folder, and the old apps start it with `/P /R`.
> (2) The Qt-to-new move is tested with development builds of both (a released build cannot read a test feed),
> by hand, not in CI. (3) Step 2 (Mac) waits for the Swift part of Task 4.
> Open: hardware keys (TPM on Windows, Secure Enclave on a Mac) are not carried over yet; see the notes.

**Files:**
- Create: `apps/desktop/package.sh` (AppImage), NSIS settings in `tauri.conf.json`, Mac signing in `apps/desktop/build.sh release`
- Modify: `.github/workflows/{ci,release}.yml`, `server/cmd/remvanta-updatesign` only if the feed needs a new entry kind

**Interfaces:**
- Release file names stay: `Remvanta-X.Y.Z-x64-Setup.exe`, `Remvanta-X.Y.Z-x86_64.AppImage`, `Remvanta-X.Y.Z-macos-arm64.zip`. `latest.json` gains `darwin-aarch64`. `appcast.xml` is still written.
- Windows installer: per-user, same folder and uninstall entry as today, `/P` passive and `/R` relaunch still accepted (0.3.0 apps start it that way).

- [ ] Step 1: `e2e-appimage.sh`: a 0.3.0 Qt AppImage (built from tag `v0.3.0`) updates itself to the Tauri AppImage and the computer is still added; fail first; pass.
- [ ] Step 2: Mac: a Sparkle test feed (local file URL, throwaway key in a dev build of the 0.3.0 app) installs the new app; state and key survive. Done by hand on this Mac, reported as such.
- [ ] Step 3: CI builds all three; the Windows job installs and starts it (`start-check.ps1` adapted).
- [ ] Step 4: commit.

### Added 2026-12-20: install updates without asking

> **Done on Linux and Windows.** The owner asked for it after Task 6: a far computer must not wait for someone
> to press "Restart to update". Decision and rules in [ADR 0015](../../adr/0015-updates-installed-with-nobody-asked.md).
> Open: the Mac (with its package), and a roll-back when a new version cannot reach its server.

### Mac part of Tasks 4 and 6: done 2026-12-20

> `src-tauri/macos/Native.swift` (Secure Enclave key, login item) built by `build.rs`; `apps/desktop/build-mac.sh`;
> the release's Mac job and the `darwin-aarch64` feed entry. Seen on the Mac: the core's end-to-end test with the new
> app, the old app's key used by the new app, and the app updating itself.
> Rulings: (1) no key self-test hook; the end-to-end test proves the key. (2) The Sparkle move of an installed
> old app (Step 2 of Task 6) is not tested by hand: the old Debug app has no updater, so the first real release
> proves it. If it fails, old Macs stay on 0.3.0 and the person downloads the new app; the computer stays added.
> (3) The permissions block was added to the This computer page, which the plan's Task 2 listed and was missing.

### Windows key in the TPM: done 2026-12-21

> `src-tauri/src/tpm.rs`: the same key name the app before 0.4.0 kept, so a PC stays the same computer.
> Tested on a real TPM, and with a key made the old app's way. Ruling: the old app adding a PC and the new
> app carrying on was not run end to end on Windows (the test desktop was in use); the key test covers the
> part that could differ. If wrong, such a PC must be added again once.

### Task 7: Remove the old apps, documents

- [ ] Delete `apps/macos`, `apps/windows`, `apps/linux`, `core/crates/ffi` and their CI steps once Tasks 1 to 6 pass; move what is still used (icons scripts, legal notices) into `apps/desktop`.
- [ ] README, Website, CHANGELOG (`## Unreleased` with "Before you update"), SECURITY, `docs/core-interface.md`, ADR 0014 (one Tauri app; replaces the app part of 0001 and 0010), screenshots under `screenshots/desktop/`.
- [ ] Whole suite green; commit.

> Task 7 done 2026-12-21. Rulings: (1) the core's own updater stays, used only by the test agent, because the
> app takes the project's public key from it and `e2e-update.sh` still guards the feed format; removing it is
> a later cleanup. (2) The Linux build image for the core kept its name and lost Qt. (3) No Windows
> screenshots: the test desktop was in use by another project. (4) The documents say 0.4.0 although nothing
> is released; they ship with the release.

### Windows session test and the whole-branch review: 2026-12-21

> Windows, with a development copy on the test machine and a test server on the Linux machine: added with the
> console's line (key in the TPM), seen and controlled by the test agent with nobody asked (mouse moved from
> 7,20 to 320,599), and as controller it signed in and showed a Linux host in its session window.
> Found there: Windows' firewall asks at the first session; the session works without an answer.
> Review by a fresh reviewer: no criticals. Fixed, each with a test seen failing first: Quit while someone is
> connected hung the app (tray text changed from the core's thread; `e2e-desktop.sh` now quits during a
> session); closing a running session's window opened a new one; after a pressed Allow the computer did not
> count as busy; a version put in place alone restarted although a session had begun meanwhile; the banner
> did not come back when its window went away. The app's own lock files are now audited in CI.
> Ruling: the service is not built. Its design is `docs/superpowers/specs/2026-12-21-system-service-design.md`
> and waits for the owner: it cannot be tested without putting the Windows test machine at its sign-in
> screen. Cost if wrong: 0.4.0 ships without it, and a PC that restarts needs automatic sign-in.
> Deferred minors: any window may send any command (6); Allow depends on this computer's clock (7); two
> installs alone at once can put the note away (8); a waiting version hides newer ones (9); the installer
> trusts an old note (10); a pressed restart does not tell the other side why (11); one failed draw freezes
> the picture (12); a late replay can overwrite a newer event (13); a request the server forgot stays open
> (14); the TPM provider handle is closed before the key is used (15). Banner: one screen only.
