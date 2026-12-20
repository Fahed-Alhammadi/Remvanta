# 0010: The Windows and Linux apps update themselves through the core

Date: 2026-12-19. Status: accepted (made while building Phase 5, after the owner asked for self-updates
"like the other projects, with a key"; the owner read a summary and accepted it on 2026-12-19).

Changed by [0014](0014-one-desktop-app.md): since 0.4.0 the desktop app uses Tauri's own updater on all three
systems. The feed, the key and the file names below stay. The updater in the core is still there and is
used only by the test agent.

## Decision

1. **One updater for Windows and Linux, in the Rust core.** The core uses the crate
   `cargo-packager-updater` (0.2.3). It is the Tauri updater made into a library of its own, by the same
   people. The owner's other desktop apps use the Tauri updater on Windows and Linux, so the feed, the
   signature and the behaviour are the same here. WinUI 3 and Qt have no updater of their own, and a
   hand-written one is not allowed.
2. **The Mac keeps Sparkle** (already wired, feed `appcast.xml`).
3. **One key.** `Keys/UPDATE_SIGNING_KEY` (Ed25519) signs for Sparkle and for this updater. The updater
   wants the key in minisign form: the same 32 bytes with an 8-byte key id in front. The key id is the first
   8 bytes of the SHA-256 of the public key, so it never has to be stored. `remvanta-updatesign` does the
   signing and refuses a private key that does not match the public key in the app.
4. **Feed.** `https://github.com/Fahed-Alhammadi/Remvanta/releases/latest/download/latest.json`, a fixed file
   of the newest release. The GitHub API is never called.
5. **What can update itself.**
   - Linux: the AppImage. The updater replaces the file the app was started from.
   - Windows: the installed app (NSIS installer). The updater runs the new installer.
   - Anything else (a development build, a build unpacked from an archive) only links to the release page.
6. **Behaviour.** With automatic updates on (the default), the core looks at start and once a day,
   downloads in the background, checks the signature, and then the app offers "Restart to update". The app
   never restarts by itself. "Check for updates" always works. With the switch off, nothing is fetched until
   the person asks. The switch is stored on the computer, next to the app's other state.

## Why not something else

- **WinSparkle** (0.9.4) is maintained and reads the same appcast and key as Sparkle. It shows its own
  windows and wants the person to click through a download, which is not the "download quietly, then offer
  a restart" behaviour of the other projects, and it does nothing for Linux.
- **AppImageUpdate** has only an alpha of its current version, and uses GPG keys.
- **Velopack** checks checksums, not a signature made with the project's own key.

## Risks and what is not proven

- The crate's last release is from July 2025 and it pins older versions of some libraries (`minisign-verify`
  0.2, `reqwest` 0.12). The audit job watches it. If it is abandoned, the feed and signature format stay
  valid for the Tauri updater's own code, so a replacement can read the same files.
- Tested on 2026-12-19 only on Linux, against a local feed with a throwaway key (see
  `scripts/e2e-update.sh`). The real feed needs a GitHub repository and a release. The Windows half has
  never run: there is no Windows build yet.
- The Windows installer (`apps/windows/installer/remvanta.nsi`) starts the app again after an update. It
  was only checked for syntax; it has never run.
- On Linux the whole path was tested on 2026-12-19 with the AppImage (`scripts/e2e-appimage.sh`): found,
  downloaded, offered, and after "Restart to update" the new version started.
