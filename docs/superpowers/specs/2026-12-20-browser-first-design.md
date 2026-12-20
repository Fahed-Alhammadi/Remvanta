# Remvanta 0.2: browser first

Date: 2026-12-20. Status: approved by the owner on 2026-12-20, including the unattended trust rule.

## Why

The owner tried 0.1.1 between a Mac and a Windows PC. The session window opened black and said only "The
session ended." Two things are wrong, and both were confirmed in the code:

1. **It is too hard to use.** A new person takes about 25 steps before they control another screen: two
   installs, two sign-ins, two enrollments, a forced two-step setup and a policy edit (mouse and keyboard are
   off in the default policy). The browser can only watch. There is no quick way to help someone.
2. **It does not say why it failed.** The side that fails sends `session.end` with no reason, the server
   records only "ended by host", and the Mac app then replaces even its own reason with the generic text.
   Neither app writes a log file.

The owner wants it as easy as AnyDesk or TeamViewer, used from a browser like Guacamole.

## What the product becomes

Open your server's address in a browser, sign in, click a computer, use it. The browser is the only place
you control from. Behind the click, a computer is reached in one of two ways:

| | With the helper | With RDP or VNC |
|---|---|---|
| On the remote computer | The Remvanta helper, installed once | Nothing of ours; Remote Desktop or VNC turned on |
| Works from | Anywhere | Where the server can reach the computer |
| Traffic | Between browser and helper (WebRTC), end to end | Through the server |
| Person there is asked | Yes, unless it is set up as unattended | No |

Both kinds sit in one list and open the same way.

## Goals

- One person with a fresh server controls their first computer in about 5 steps.
- Nothing to install, sign in to or enroll on the controlling side.
- Every ended session says why, on both sides, and in the console.
- Each app writes a log file the owner can send.
- RDP and VNC computers are reached from the browser with no software of ours on them.

## Non-goals (this version)

- SSH, Telnet, session recording, RDP drive or printer redirection, RDP sound.
- File transfer from the browser (the helper's file channel stays, the browser does not use it yet).
- A helper acting as a bridge to RDP/VNC machines on a far network.
- Mobile apps. Moving the Mac app to Tauri.
- Native controller apps on Windows and Linux.

## Anti-goals

- A failure that shows no reason.
- A sign-in for a remote computer (RDP/VNC password) reaching the browser or a log.
- A computer that can be controlled with nobody asked, without that being clearly shown in the console and
  in the audit log.
- Breaking installed 0.1.x apps: they must still update, and existing server data must still load.

## Constraints

- One container stays the default (ADR 0002). The two-file compose style stays.
- The Rust core keeps capture, input, the device key and WebRTC. The signed-message vectors in
  `contracts/vectors/` do not change.
- The console's strict content security policy stays (no inline script or style, no `data:` URLs).
- The owner's global rules apply: newest stable versions looked up, tests in CI in the same change,
  the About screen layout, one update key that is never replaced.
- No real Windows machine is available to Claude yet (`ssh claude-win` is expected). Windows work that
  cannot be run stays marked as not run.

## Approaches considered

1. **Polish what exists.** Fix the bugs, cut steps, keep native controller apps and the watch-only browser.
   Least work, but the controlling side still needs an install, a sign-in and an enrollment, and the WinUI
   app (never proven on a real PC) stays the main Windows client. Does not give what the owner asked for.
2. **Browser as the only controller, helper behind it.** Removes half the steps. Still needs our software
   on every remote computer.
3. **Browser as the only controller, with two ways behind it: helper, and RDP/VNC through the server.**
   Chosen by the owner on 2026-12-20. It adds the Guacamole way for the owner's own machines and keeps the
   helper for computers the server cannot reach, Windows Home, and asking the person there.

For the RDP/VNC side, writing the protocols ourselves was dropped: Apache Guacamole's engine (`guacd`,
Apache License 2.0) already does it and is widely used. For the Windows and Linux apps the owner chose
Tauri over WinUI 3 and Qt 6 (this reopens ADR 0001); the Mac app stays SwiftUI.

## The work, in order

Each part ships on its own and leaves the product working.

### Part 1: say why, and write logs

- `session.end` carries the sender's reason (one of the core's known codes, nothing free-form). The server
  stores it next to `end_reason` as a detail and returns it in the session and in `session.ended`. An
  unknown code is stored as `unknown`.
- The apps keep the first specific reason they learn and never replace it with a generic one. Errors that
  belong to a session are shown in that session's window.
- The console's session page and audit entry show the detail.
- The core writes a log file in the app's state folder on every system (size-limited, a few files kept,
  never payloads, never secrets). Settings gets "Show log file".
- On Windows the message for a failed capture stops talking about permission, since Windows has none.
- Find and fix the real cause on a real Windows machine. The leading guess is that screen capture gave no
  picture within 5 seconds. This step waits for a Windows machine or for the owner's log file.

### Part 2: RDP and VNC from the browser

**In the image.** `guacd` 1.6.0 runs inside the container as the PUID user, listening only on loopback or a
unix socket in `/run/remvanta`. Debian 13 has no package for it, so a build stage compiles it from the
Apache source release (checksum pinned). `docker/run.sh` starts and watches it like coturn. If building it
in the image turns out impractical, the fallback is an optional second service in compose using the
official `guacamole/guacd` image; the builder decides after trying, and says so.

**Data.** A new kind of device: `connection` = `app` (today's), `rdp` or `vnc`. An RDP/VNC computer has a
name, a group, host, port, and options (RDP: security mode, ignore certificate, domain; VNC: none beyond
the password). Its user name and password are sealed with `master.key` like TOTP secrets, or left empty to
be asked for at each connect. It has no device key, token or enrollment. Only owner and admin may add or
change one, with step-up. The host must not be a loopback address or the container's own address.

**Session.** The same `sessions` table and audit trail, with route `gateway` and no host approval:
requested, connected, ended. The group's policy applies and is enforced by the server, not the page:
without `control` the server sets guacd's read-only mode and drops mouse and key messages; without
`clipboard` it turns off copy and paste. Maximum duration and revoke work as they do today.

**Wire.** The browser opens a WebSocket on the server for that session (cookie, CSRF and origin checked as
for `/ws/v1`). The Go server speaks the Guacamole handshake to guacd, fills in the sign-in itself, then
passes messages both ways. The browser never receives the stored password. The console draws the screen
with `guacamole-common-js` 1.6.0 (Apache 2.0), bundled by Vite; its notice goes in the legal notices.

**In the console.** "Add a computer" offers two choices: "Install the helper" and "Use RDP or VNC". RDP/VNC
computers carry a visible mark, "Nobody is asked", in the list and on their page.

### Part 3: control from the browser, and fewer steps

- **Browser control of helper computers.** The watch-only rule is removed in its three places (server,
  the host's grant check in the core, `contracts/control.md`). The page sends mouse, keyboard and clipboard
  text on the `control` and `clipboard` channels with the messages the native apps already use. A toolbar
  gives the keys a browser cannot send (Ctrl+Alt+Del, the Windows key, Alt+Tab), full screen, and the
  screen chooser. In full screen, Chromium's keyboard lock is used where it exists.
- **The browser as a device.** It registers itself at sign-in, with no extra prompt. Its key lives in the
  browser's storage and is lost when that is cleared, which makes it a new device.
- **Unattended from the browser.** Today the host needs to have met the controller's device before. A
  browser's key does not last, so for browsers that rule is replaced: the host accepts unattended control
  when the policy allows it, the host's switch is on, the signed grant says the user proved a second step
  recently, and the user is the one who added that computer or an owner or admin. This replaces part of
  ADR 0008 and all of ADR 0009; new decision records are written.
- **Adding a computer in one step.** The console shows a download and one line to paste into the helper
  (server address and a one-time code together). The helper asks for nothing else. For the person's own
  computer, the last setup screen asks once: "Let me connect when nobody is here", on or off.
- **Defaults.** A fresh server's default policy allows view, control and clipboard. Existing servers keep
  their policies. Two-step sign-in stays required for owner and admin (Claude's call, see the end).
- **Quick help.** The helper shows a short code that lasts 10 minutes. A signed-in user types it under
  "Help someone" and the person there presses Allow. The session is attended only and the computer does not
  stay in the list afterwards. The helper learns the server's address from the link it was downloaded or
  opened with.

### Part 4: the helper on Windows and Linux in Tauri

- One Tauri 2 app links the `engine` crate directly (no C bridge). It is a tray app: status, the Allow
  window, the session banner with Stop, the quick-help code, Settings (updates, unattended switch, log
  file), and About in the owner's standard layout. "Open Remvanta" opens the server in the browser. It
  shows no remote picture, so the weak WebRTC of Linux's webview does not matter.
- Updates use Tauri's updater with this project's existing key. Installed 0.1.x apps read `latest.json`
  and install an NSIS installer or an AppImage; the releases keep those file names and formats so they can
  move to the new app. Their state folder (device key, pins, settings) is read by the new app unchanged.
- The WinUI and Qt apps are removed from the repo once the Tauri helper passes the same tests they pass.
- The Mac app stays SwiftUI and gets Parts 1 and 3. Its own controller window stays for now.

## Testing

- Part 1: core unit tests for the reason on `session.end`; a server test that the detail is stored and
  returned; the existing end-to-end scripts check the reason text after a forced capture failure.
- Part 2: on the VM, an end-to-end script starts an xrdp container and a VNC container and controls each
  from headless Chromium: picture seen, a typed key arrives, view-only drops input, the stored password is
  absent from everything the browser receives. `smoke.sh` checks guacd runs as PUID. Windows RDP is tried
  by hand on a real PC and reported as such.
- Part 3: the existing browser test grows from watching to controlling the test-pattern host; core tests
  for the new unattended rule with the lying-server harness.
- Part 4: the Linux helper on Xvfb replaces `e2e-linux-app.sh`; the update tests run against the Tauri
  build, including an update from a 0.1.1 AppImage. The Windows helper is built in CI and stays "not run on
  a real PC" until one is available.

## Settled after a builder's review (Claude's calls unless marked)

- **Who the host trusts for unattended control (OWNER TO CONFIRM).** The host keeps its own switch and
  remembers, in its own state, the user who added it. It accepts unattended control when the signed grant
  names that user, or an owner or admin, with a recent second step. Who the user is comes from the server,
  so someone who takes over the server, or steals an owner's sign-in, could control every computer whose
  switch is on. Today's design prevents that with pinned controller keys; a browser has no lasting key, so
  this protection is given up. TeamViewer and Guacamole work the same way. One rule for every controller,
  the Mac app included, so there is one code path. The test "the server cannot start an unattended session
  by itself" changes to: not when the switch is off, and not for a user who is neither the adder nor an
  owner or admin.
- **Who may open an RDP/VNC computer.** These are unattended by nature: the group's policy must allow
  unattended access and the user must have proved a second step recently (the same step-up as today). A
  user without two-step sign-in cannot open them, with or without "ask each time". A fresh server's default
  policy allows unattended access, so the owner's first RDP computer works at once.
- **Quick help.** The helped person opens `https://<server>/help` (a public page: download and one line to
  paste). The helper enrolls as a temporary device with no group, shown only to the helper who typed the
  code, and removed with its key when the session ends or after 10 minutes. Fixed capabilities: view, and
  control and clipboard if the person ticks them in the Allow window. Never unattended. Owner and admin may
  use "Help someone"; a setting can open it to all users. Code attempts are rate limited like sign-in.
- **Moving 0.1.x Windows and Linux users.** The Tauri helper installs over the old app (same per-user
  folder and uninstall entry on Windows, same AppImage name on Linux). The changelog has a "Before you
  update" note, and the helper's first start says once that controlling now happens in the browser.
- **Releases.** Each part is its own release: 0.1.2 (Part 1), 0.2.0 (Part 2), 0.3.0 (Part 3), 0.4.0
  (Part 4). A browser can control only helpers from 0.3.0 on; with an older helper it can still watch and
  says "Update Remvanta on that computer to control it". The helper states its version to the server.

## Left to the builder

Table and field names, the API routes and their contract entries, how the log is rotated, the toolbar's
look, the exact guacd build flags, and how each part is split into commits.

## Calls Claude made, for the owner to check

1. Two-step sign-in stays forced for owner and admin.
2. For browsers, "known controller" is replaced by "the user who added the computer, or an owner or admin".
3. A fresh server allows control and clipboard by default.
4. RDP/VNC passwords may be stored on the server (sealed), with "ask each time" as the other choice.
5. guacd is built into the one image, which will grow beyond today's 455 MB.
6. The README's "consent-based" line changes: consent applies to helper computers that are not unattended.
7. Order: reasons and logs, then RDP/VNC, then browser control and setup, then Tauri.
