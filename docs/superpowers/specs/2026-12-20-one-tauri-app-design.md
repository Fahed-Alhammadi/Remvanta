# Remvanta 0.4: one app for Mac, Windows and Linux

Status: written 2026-12-20 after the owner's decision of the same day. The owner decided the same day: the app is built first and the system
service after it, all locally, and both go out together in one release (0.4.0).
It replaces "Part 4" of `2026-12-20-browser-first-design.md`.

## Why

Today there are three apps in three languages (SwiftUI, WinUI 3 in C#, Qt 6 in C++), about 7,400 lines that
do the same thing three times. Every feature is written three times and the Windows one has never been run
by us. The owner decided: one Tauri 2 app for all three systems, so a feature is written once and the three
systems use the same core.

The owner's main goal stays the measure: computers of his own, added once, used from the browser or from
the app with nobody at the remote computer.

## What the product becomes

One app, "Remvanta", the same on Mac, Windows and Linux. It does what the three apps do today:

- **This computer:** add it with one pasted line, the switch "connect when nobody is here", the Allow
  window, the banner with Stop while someone is connected, start at sign-in.
- **Other computers:** the list of computers in your groups, Connect, the session window with the remote
  screen, keys, clipboard, files, sound, choosing a screen.
- **Settings and About** in the owner's standard layout, updates, "Show log file".
- **A tray icon** on all three: status, Open Remvanta, Quit. Closing the window keeps the app running.

Behind it, the Rust core (`core/crates/engine`) is linked directly into the app. The C bridge
(`core/crates/ffi`) is no longer needed by any app.

## Goals

- One code base for the app. A new feature is one change.
- Nothing is lost: everything the three apps pass in their tests today, the new app passes.
- Installed apps move by themselves: a Mac with 0.3.0 gets the new app through Sparkle, a Windows or Linux
  computer through `latest.json`. The computer stays added, with its key, its switch and its settings.
- The app runs on a home network over plain `http://`, as the apps do today. (The browser cannot: it needs
  HTTPS. The app is the answer for a home network without a certificate.)

## Non-goals (0.4.0)

- Mobile apps. Files and sound in the browser. Quick help.

## Anti-goals

- An installed app that stops updating, or a computer that must be added again.
- Replacing the update key.
- A Mac that asks again for Screen Recording or Accessibility because of the move.
- A development build touching the installed app (login item, state folder, start-up entry).

## Constraints

- Tauri 2.13.1 (newest stable, looked up 2026-12-20), its updater plugin, React and TypeScript with pnpm,
  as in the console. Strict content security policy in the app's pages.
- Same bundle id on Mac (`io.remvanta.desktop`), same Developer ID, so macOS keeps the permissions.
- Same state folders as today on each system. Same file names in releases that installed apps download.
- The signed-message vectors do not change. The server does not change.
- No Windows computer is available to Claude. Windows is built and started in CI only, as today.

## Approaches considered

**How the remote screen is drawn** is the one hard choice.

1. **The core receives the picture and hands each frame to the page, which draws it with WebGL** (chosen).
   The core already receives and decodes on all three systems, so sound and files keep working as they do,
   and nothing depends on the web view's own WebRTC. Tried on 2026-12-20 with a throwaway app: full HD
   frames through Tauri's channel arrive at 30 a second and take 5 ms each to draw on Linux (WebKitGTK,
   software graphics, on the VM) and 0.6 ms on this Mac. Not tried on Windows (its web view is Chromium).
2. **The page itself does WebRTC, like the browser.** Reuses the console's viewer. Linux's web view
   (WebKitGTK) has weak WebRTC, so Linux could not control, and the app would be a second kind of
   controller for the host to know. Not chosen.
3. **The app draws natively behind a see-through page.** Fastest on paper, but a see-through web view over
   a drawn surface is the least common Tauri setup and is known to be fragile on Linux. Not needed, since 1
   is fast enough.

**How the Mac moves.** The new app keeps the bundle id and is shipped once more through Sparkle's
`appcast.xml` (a zip, signed with the same key), so installed Macs take it as a normal update. From then on
the app updates through Tauri's updater. Releases keep writing `appcast.xml` so a Mac that was off for
months still finds its way.

**The Mac's native part.** The key in the Secure Enclave and the login item need Apple's own frameworks.
They stay in Swift, as a small static library built with the app (the existing `HardwareKey.swift` and
`LoginItem.swift`, about 150 lines). Everything else is Rust and TypeScript.

## The design

- `apps/desktop/`: `src-tauri/` (Rust: starts the engine, passes commands and events, tray, windows,
  updater, autostart, frames to the page) and `src/` (React pages). The engine's `Command` and `Event` JSON
  is the interface, unchanged: one Tauri command `core_send`, one event stream `core`.
- Pages: first page (paste the line), Devices, This computer, Settings, About, the Allow window, the
  banner, the session window. Texts are taken from the Mac app, which the owner has seen most.
- Design tokens and icons are shared with the console (`tokens.css`, `icons.tsx`), so app and console look
  like one product. The logo and brand colours are not changed.
- Updates: Tauri's updater plugin with this project's key. The core's own updater (`update.rs`) stays for
  the test agent and is no longer used by an app.
- Development build: its own identifier (`io.remvanta.desktop.dev`), name "Remvanta Dev", own state folder,
  no updater, no start-up entry. The `REMVANTA_*` test options of today's apps are kept, read in Rust.
- Tests: `e2e-linux-app.sh`, `e2e-update.sh`, `e2e-appimage.sh` and the Mac part of `e2e-core.sh` run
  against the new app. Page logic has vitest tests. CI builds all three and starts the Windows one.
- The three old apps are deleted in the same release, once the new app passes their tests.

## Order

1. Spike: frames from Rust to the page (done 2026-12-20, see Approaches).
2. The app as a host on Linux and Mac (first page, This computer, Allow, banner, tray, start at sign-in).
3. The app as a controller (Devices, session window, keys, clipboard, files, sound, screens).
4. Settings, About, updates. Packaging: AppImage, NSIS installer, signed Mac app.
5. Moving installed apps: Sparkle to the new Mac app, 0.3.0 AppImage and installer to the new ones.
6. Tests moved, old apps removed, documents.
7. The system service that reaches a computer at its sign-in screen (Windows first, since a Windows Home PC
   has no RDP to fall back on). It gets its own design and plan when the app is done.
8. One push and one release, 0.4.0, with the app and the service, when the owner asks.

## Calls Claude made, for the owner to check

1. **Owner's decision, not Claude's:** the app and the service are built locally one after the other and
   released together as 0.4.0.
2. **The app keeps the controller side** (device list and session window), not only the tray helper of the
   earlier design. Reason: you said you want to reach computers from the app too, and the app works on
   plain http at home where the browser cannot.
3. **The core receives the remote screen and the page draws it** (approach 1), as measured above.
4. **A small Swift part stays in the Mac app** for the Secure Enclave key and the login item.
5. **The old apps are deleted in 0.4.0**, not kept beside the new one.
6. **Windows stays unproven** until there is a Windows computer to test on. A Windows test VM
   (`ssh claude-win`) would change this more than anything else.
