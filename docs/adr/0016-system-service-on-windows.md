# 0016: A system service makes a Windows PC reachable before anyone signs in

Date: 2026-12-21. Status: proposed. Built in part on a local branch and tried on one Windows 11 test PC. The
owner asked for it to be built ("start building the system service") but has not yet answered the six
questions in [the design](../superpowers/specs/2026-12-21-system-service-design.md); where this record says
"chosen for now", it is Claude's choice and his to change.

## Why

The app runs in a signed-in person's session ([0014](0014-one-desktop-app.md)). A PC that restarted and waits
at its sign-in screen, or that is locked, cannot be reached, and Windows takes Ctrl+Alt+Del only from a
service. The owner's computers are far from him and nobody sits at them
([0013](0013-unattended-trusts-the-server.md)).

## Decision

The same program runs in more roles on Windows, chosen by its first word. No second program is shipped.

- **`service`**: a Windows service that starts with Windows, as the system. It has no screen. It starts the
  helper in the session that owns the screen, starts it again when that session changes or the helper ends,
  asks Windows for Ctrl+Alt+Del when the helper needs it, and keeps itself up to date.
- **`helper`**: started by the service, as the system, inside the session that owns the screen. It is the
  host: it runs the core, captures the screen and types. It follows whichever desktop Windows shows (the
  person's, the lock screen, the sign-in screen, the Ctrl+Alt+Del screen).
- **`service-setup [line]`**, `service-install`, `service-uninstall`, `service-join <line>`: what an
  administrator (or the installer, once) runs.

Rules:

1. **An administrator sets it up once** (chosen for now). The installer has an unticked box, "Also reach this
   PC at its sign-in screen and while it is locked", with a field for the console's line. Windows asks for an
   administrator at that one step. Left unticked, Remvanta stays an ordinary per-user app as before.
2. **The PC has its own identity**, apart from any person's: `C:\ProgramData\Remvanta`, readable only by the
   system and administrators, its key in the TPM under the system's account. The helper adds the PC itself,
   because a key made by the administrator's account would not be the system's.
3. **Who may connect is unchanged** (chosen for now): the rule of 0013, people in the PC's group, with the
   server's signed word. A request that would need a person's yes is refused, because the service has nobody
   to ask yet.
4. **A banner is always on screen while someone is connected**, on whichever desktop is shown, also the
   sign-in screen. A click on it ends every session.
5. **Where the service is set up, the app does not host.** The PC would otherwise be two devices. The app
   then only connects to other computers and says so on its first page.
6. **The service updates itself** from the same signed feed, with nobody asked (as 0015): it downloads the
   signed installer, checks the signature, takes only the program out of it, puts it in place of its own and
   lets Windows start it again. Never while someone is connected. A version is taken once.
7. **Removing it** restores the Windows setting it changed (below). The PC's identity stays, like the app's.

## How it works

- Ctrl+Alt+Del: Windows accepts `SendSAS` only from a service process, and only when the policy
  `SoftwareSASGeneration` allows services. Install sets it and notes the old value; uninstall puts it back.
  The helper (not a service process) signals the service through a named event, and the service calls it.
- Typing and the mouse: when Windows refuses input because another desktop is shown, the core moves its
  thread to the desktop that takes input and tries again.
- The screen: libwebrtc's capturer follows the shown desktop by itself (seen, not designed by us).
- The decisions that can be tested without Windows (which role, when to start the helper, when to update,
  what the banner says) are plain functions in `service.rs` with tests that run on every system. The Windows
  calls are in `service/win.rs` and `service/banner.rs` and are checked by runs on a Windows PC.

## Security

A first review by a fresh reader (2026-12-21) found one serious fault and it is fixed: every user may make
folders in `C:\ProgramData`, so one could prepare the PC's folder before the service was set up and the
service would have trusted it. Now a new folder is made closed in one step, a folder that is already there
is used only when the system or the administrators own it and it is no link, and the service and the helper
check that again at each start.

Also done after that review:

- The helper keeps the system's name, which the protected screens ask for, but none of the system's special
  rights. It reads what comes from the network, so a fault in that code is worth less to an attacker.
- The signature covers the installer, not the number the feed gives it. The service reads the version from
  the program it took out, and takes it only when that is the offered version, newer than its own, and one
  that can be the service (0.5.0 or later).
- The new program is copied next to the old one before two renames, and the service looks once more whether
  someone connected during the download.
- The service does not use a Ctrl+Alt+Del signal that another program made first.

Known and accepted for now, each the owner's to change:

- **A person who may control a PC can answer Windows' administrator question on it**, because typing follows
  the protected screens. That is what reaching a PC with nobody there means, but it makes "may control" on a
  PC with the service worth an administrator. No policy switch limits it yet.
- **The helper still runs as the system.** A fault in the picture or network code is more serious there than
  in the app.
- **A new version that does not start is not put back.** Windows tries three times and stops. The old
  program is kept as `remvanta.old.exe` only until the new one has started.
- The installer starts the setup step from the person's own folder, and the console's line is on that step's
  command line for the ten minutes it is valid.

## What was seen, and what was not

Seen on Windows 11 with development builds: the installer setting the service up and adding the PC in one
step; a far computer controlling the PC with nobody asked; the Ctrl+Alt+Del screen shown, and left with
Escape typed from far; the banner on both desktops and a click on it ending the session; the service
replacing itself with a newer version from a signed test feed and coming back connected; removal; a folder
owned by an ordinary account being refused. Most of it is `scripts/e2e-windows-service.sh`, run by hand.

Not seen: a real lock screen and sign-in screen (the Ctrl+Alt+Del screen is the same protected desktop, but
it is not the same test), a restart with nobody signed in, typing a password, switching users, Windows'
administrator question, Remote Desktop sessions, a release build, the installer's box ticked by a person.

## Still open

- The app as the service's face: its state and the "nobody is here" switch on the This computer page, the
  question for a request that needs a yes, files and the clipboard (off in the helper today).
- Moving a PC that was added by the app to the service without adding it again.
- "Send keys" in the browser still hides Ctrl+Alt+Del for Windows computers.
- macOS and Linux have no such service. On those, automatic sign-in stays the way.
- An outside look at the service before 1.0, as for the rest of the security design (0005).
