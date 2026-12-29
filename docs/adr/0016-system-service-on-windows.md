# 0016: A system service makes a Windows PC reachable before anyone signs in

Date: 2026-12-21. Status: proposed. Built in part on a local branch and tried on one Windows 11 test PC. The
owner asked for it to be built ("start building the system service") but has not yet answered the six
questions in [the design](../superpowers/specs/2026-12-21-system-service-design.md); where this record says
"chosen for now", it is Claude's choice and his to change.

Since 0.11.0 the console shows no line any more. Where this record says that the PC is added with the console's line, it now gets the
server's address, asks, and is accepted in the console.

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
   server's signed word. The switch "connect when nobody is here" belongs to an administrator
   (`service-unattended on|off`; the app starts it and Windows asks). A request that needs a person's yes is
   put to the person signed in, in Windows' own message with Yes and No, and only while their own desktop
   is shown. At the lock screen and the sign-in screen it is refused: nobody there can be asked.
4. **A banner is always on screen while someone is connected**, on whichever desktop is shown, also the
   sign-in screen. A click on it ends every session. Windows' own pages over the whole screen (offers after a
   restart, all windows side by side) stand above every ordinary window. So the service starts the helper with
   Windows' mark for accessibility programs (UIAccess). A program cannot give itself that mark: the system
   can give it, and Windows gives it to a program that asks for it, carries a signature this PC trusts and
   lies in a protected folder (Program Files, System32), such as Windows' own on-screen keyboard. Such a window
   can lie over the banner, so the banner lifts itself to the top again once a second.
   A program of the signed-in person can show a desktop that is closed to the system. No banner can stand there, and the
   helper has no right to get past that. So when the banner was wanted and stood nowhere for three seconds, every session is
   ended, and the log says why. A program that lets the banner up for a moment in between does not get around it.
   From then on a new session is ended as soon as it is there, until a banner could stand again: while nobody is connected the
   helper tries that with a window that it does not show. The three seconds are counted over all sessions, and time in which a banner
   could stand pays back a quarter. So connecting again gives no new time, and an ordinary PC lets people in at once
   when its own desktop is back.
   On Windows' own desktops the banner stands: tried with Ctrl+Alt+Del, an administrator's question and the screen saver.
   The words of the banner begin with what is always the same, "Connected with Remvanta, click here to end it",
   and the far computer's name comes last: whoever connects chooses that name.
5. **Where the service is set up, the app does not host.** The PC would otherwise be two devices. The app
   then only connects to other computers and says so on its first page.
6. **The service updates itself** from the same signed feed, with nobody asked (as 0015): it downloads the
   signed installer, checks the signature, takes only the program out of it, puts it in place of its own and
   lets Windows start it again. Never while someone is connected. A version is taken once.
7. **The app shows the service, it does not steer it.** The helper keeps a small file every user of the PC
   may read (`status/status.json`: name, server, code, who is connected, the switch). The app's "This
   computer" page shows it. Nothing an ordinary user's program writes is read by the service.
8. **A PC the app added moves over without being added twice.** The app asks the server for a line that
   names its own device (`POST /agent/handover`, with the device's token). An administrator sets the
   service up with that line. The server gives the new key the old device's name and group and removes the
   old device in the same step. The app then forgets its enrollment.
9. **The PC says that the service hosts it** at the end of its system's name (`... (service)`). The console
   and the app offer Ctrl+Alt+Del in "Send keys" for such a Windows PC only.
10. **Files and the clipboard** work as in the app, when granted. Files go to the Downloads folder all users
   share. Clipboard text is that of the session the helper runs in.
11. **Removing it** restores the Windows setting it changed (below). The PC's identity stays, like the app's.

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
- **A new version is tried before it takes the place of the old one** ([0019](0019-try-before-install.md)). Windows
  itself would only start a broken one again and again, once a minute.
- The installer starts the setup step from the person's own folder, and the console's line is on that step's
  command line for the ten minutes it is valid.

### Added with the app's side of the service (second review, 2026-12-21)

A second review of the state file, the switch, the question, files, the clipboard and the hand-over found
no critical point. Fixed, each with a test:

- **Windows is asked whether the session is locked,** not only which desktop is in front: the picture of a lock screen may lie over
  the person's own desktop. Files, the clipboard and the question to a person all need the person's desktop in front and the session unlocked.
- **The clipboard is shut at the lock and sign-in screens.** It belongs to the person who is signed in, and
  someone who connects then has not shown that they are that person. Seen on Windows at the Ctrl+Alt+Del screen.
- **The hand-over keeps the PC's own choice.** A PC whose person is asked for each connection is added by
  the service with the switch off (`--ask`).
- **Only a Windows PC can hand over, and only to a Windows PC.** The new device gets the group the PC is in
  when the code is used. The app builds the line from the server address it already trusts, takes only the
  code from the answer, and forgets its own enrollment only when the service was not added before and now
  is, to the same server.
- **The question cannot be bent by a name** (quotes and hidden direction marks are taken out), and a yes
  covers only what the question named.
- **Received files** go to the shared Downloads folder only when it is Windows' own (not a link, owned by
  the system or administrators). Otherwise the service takes no files.

### Added with the banner's third review (2026-12-29)

A review of the UIAccess mark and the banner's threads found no critical point. Fixed:

- **The banner is on the desktop that was looked at.** The desktop was opened twice, once for its name and once for
  the window. A program that switches fast between two desktops could get the banner onto the one that is not
  shown, and it stayed there. Now one handle serves both.
- **A desktop with a long name has the banner too.** Any program of a person can make a desktop with a name of its choice.
- **The far computer's name cannot push the banner's words away or turn them around**, and a browser is not
  registered any more with a name that hides something.

- **A desktop that is closed to the system ends the sessions** (rule 4). Before, the banner went away there and the session went on.

Known and not repaired, each the owner's to decide:

- **Windows' magnifier can move the banner out of the picture.** It shows a part of the screen, enlarged over all of it. Whoever
  connects can start it with the keyboard, and with the pointer far down the person sees no banner until it goes up. Tried on
  Windows 11 with a strip in the banner's place: so it is. The banner cannot follow: Windows' calls for the visible part (`MagGetFullscreenTransform`) gave another
  program "not enlarged" at 300 %. The magnifier is plainly seen on the screen, and Ctrl+Alt+Del or Windows and Escape end it.

Accepted for now: a device token that is stolen from a Windows PC within its ten minutes can be used to
hand that PC's place to another Windows machine. The audit log shows `device.handover` and
`device.replaced`; the console does not point at it yet.

## What was seen, and what was not

Seen on Windows 11 with development builds: the installer setting the service up and adding the PC in one
step, in the place of a computer that handed over (same name, the old one removed and recorded); a far
computer controlling the PC with nobody asked; the Ctrl+Alt+Del screen shown, and left with Escape typed
from far; the banner on both desktops and a click on it ending the session; clipboard text and a file
arriving; the state file readable, and only readable, by users; the administrator's switch off and on; the
question shown on the desktop, Yes pressed, and the session let in; the service replacing itself with a
newer version from a signed test feed and coming back connected; removal; a folder owned by an ordinary
account being refused. All but the update is `scripts/e2e-windows-service.sh`, run by hand.

Seen on 2026-12-29, by hand: Windows+L from the page, the lock screen in the same session and in a new one, and letters typed into its password field.

Not seen: a real sign-in screen (the Ctrl+Alt+Del screen is the same protected desktop, but
it is not the same test), a restart with nobody signed in, unlocking with the password, switching users, Windows'
administrator question (so also the app's two buttons that lead to it: the switch and "Set up the
service"), No pressed in the question, Remote Desktop sessions, the installer's box ticked by a person.

### Added with Windows+L (2026-12-29)

Windows does not lock when a program types Windows+L. The helper sees the two keys, lets go of everything that is held and calls
`LockWorkStation` in the session it runs in. That call needs no special right: any program of the person signed in can make it. So
nothing new goes to the service, and its roles, pipes and rights stay as they are.

- Only the helper does it. The app without the service does not lock, on purpose: the lock screen takes no input from it, and
  nobody far away could unlock the PC again.
- Only a person's own desktop is locked. At the lock and sign-in screens, the Ctrl+Alt+Del screen and an administrator's question nothing happens.
- With the switch of rule 3 off, a new request is refused while the PC is locked. The running session goes on, but once it has ended
  nobody can connect until somebody unlocks the PC there. That was so before with a lock from the Ctrl+Alt+Del screen; now one key press is enough.
- It is one more thing that whoever may use the mouse and the keyboard can do. They could lock the PC before too, from the Ctrl+Alt+Del screen.

## Still open

- The owner's six decisions in the design (`docs/superpowers/specs/2026-12-21-system-service-design.md`);
  the suggested answers were built.
- Changed after 0.5.0: the hand-over no longer removes the app's device. It stays as the app on that PC
  (`app_only`, its name with " (app)"), with its key and tokens, so the person can still connect to other
  computers from there. Nobody connects to it: the server refuses (`DEVICE_APP_ONLY`), drops what it says
  it can share, and ends its sessions as a host at the hand-over. The service's device names it in
  `handover_from`. This also ends the worry about a removed device that keeps knocking.
- The way back: when the service's device is removed in the console, the app's entry is an ordinary
  computer again, under the PC's name. Uninstalling the service does not remove its device by itself.
- macOS and Linux have no such service. On those, automatic sign-in stays the way.
- An outside look at the service before 1.0, as for the rest of the security design (0005).
