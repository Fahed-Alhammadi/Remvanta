# Try a new version before it is installed: design

Date: 2026-12-24. Approved by the owner on 2026-12-24.

## Why

Many of the owner's computers are far from him and nobody sits at them. A new version that cannot start, or that
can no longer be reached, would put such a computer out of reach until someone walks to it. Until now nothing
prevented that (ADR 0015, 0016 and 0017 say so).

## Approaches

1. **Try first, then install (chosen).** The new version runs next to the old one, on a copy of what the old one
   saved, and is installed only when it has shown that it works here. Nothing has to be undone, a power cut finds
   the old version in place, and saved data is never touched. It does not see a fault that comes later.
2. **Install, watch, go back.** Sees faults for as long as it watches. It needs a second program that outlives the
   app, a second registration at sign-in on each system, a second system service, and a way to restore saved data.
3. **The new version checks itself.** Cannot help when it does not start at all.

## The trial

1. The new version is downloaded and its signature checked, as before. Nobody may be connected.
2. The old version unpacks it beside itself: the app into `trial/` in its state folder, the service next to its own
   program.
3. It notes what works now: online at the server, listening for direct connections. Only that is asked of the new
   version, so a release that repairs a broken connection still gets in.
4. It counts the try on disk, copies the identity and the direct connections (never the person's sign-in token,
   which works once), and stops its own core.
5. It starts the new program as its child with the word `trial <folder>` (app) or `service-trial` (service, no
   argument). The app starts without window, tray, single-instance lock, start-up entry and updater. The service
   runs its real loop and starts its own helper on the screen in front.
6. The new version takes no sessions, opens the direct port on this computer only, and may use the key in the
   secure hardware but never make or remove one.
7. **Passed:** the core runs within 3 minutes; then what worked before works within 90 seconds and stays so for 20.
8. The trial ends when its parent does, and by itself after 5 minutes.

Passed: installed as before. Failed: the files are removed and the old version goes on. For the app that is a
restart of itself, without a window when none was open.

A version that failed is tried again by itself at most three times in all, at least 20 hours apart; then it waits
for a newer version. A try that was cut off counts. On Linux, a screen that cannot be shared during the trial means
"cannot tell" and does not count. The update button always tries. Settings says that the version did not work.

## The install step

- Windows: the new program is unpacked under another name and then replaces the old one in one step. When the
  installer gives up during an update it starts the app that is there.
- Mac: a bundle that cannot be written, or that macOS runs from a read-only copy, is told as "download it yourself"
  and never leads to an administrator's question. A version that needs a newer macOS is not installed.
- Linux: files are on the disk before the restart; the service's folders are exchanged in one step.

## Rules for later versions

- Every later version must know the words `trial` and `service-trial`, their folder and `works.json`.
- Saved files only gain fields, with defaults.

## Not caught

A fault that comes later or only in the final place; black pictures; a window that does not open; a power cut in
the instant of the replacement; every update made from a version without the trial.

## Not built

A guard process, a kept copy of the old version, watching after the install, an "install anyway" button.
