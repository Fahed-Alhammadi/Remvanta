# 0017: A system service makes a Linux PC reachable at its sign-in screen

Date: 2026-12-21. Status: proposed. Built on a local branch after the owner said to keep building the known
gaps. The choices here are Claude's and his to change. It follows [0016](0016-system-service-on-windows.md),
which does the same for Windows.

Since 0.11.0 the console shows no line any more. Where this record says that the PC is added with the console's line, it now gets the
server's address, asks, and is accepted in the console.

## Why

The app runs in a signed-in person's session. A Linux PC that restarted and waits at its sign-in screen, or
that is locked, could not be reached. The owner's computers are far from him and nobody sits at them
([0013](0013-unattended-trusts-the-server.md)).

## Decision

The same program runs in more roles on Linux too, chosen by its first word. No second program is shipped.

- **`service`**: a systemd unit (`remvanta.service`) that starts with the PC, as root, and is started again
  when it ends. It has no screen. It finds the X11 screen that is in front, starts the helper on it, starts
  the helper again when another screen comes in front, and keeps itself up to date.
- **`helper`**: started by the service, as root, with the address and the secret file of the screen in
  front. It is the host: it runs the core, captures the screen and types. It is the same loop as the Windows
  helper (`service/host.rs`).
- **`service-setup [line [name]]`**, `service-install`, `service-uninstall`, `service-join <line>`,
  `service-unattended on|off`: what an administrator runs, with `sudo`, or the app through the system's own
  administrator question (`pkexec`).

Rules:

1. **An administrator sets it up once.** `sudo ./Remvanta.AppImage service-setup '<line from the console>'`
   takes the package apart into `/opt/remvanta-service/` (root's, nobody else writes there), writes the
   unit, starts it and adds the PC. No FUSE is needed after that. In the app, the same button as on Windows
   hands an added PC over; the server now gives a Linux PC the line for it as well.
2. **X11 only.** At a sign-in screen nobody can say yes to a Wayland screen share, and a Wayland session has
   no way in for another user's program. When a Wayland session or a text terminal is in front, the service
   shares nothing, says `no_screen` in its state, and the app shows that. GNOME's sign-in screen (GDM) uses
   Wayland unless `WaylandEnable=false` is set in `/etc/gdm3/custom.conf`.
3. **Which screen.** The service reads the running X servers from `/proc` and trusts only what the kernel
   says, never the command line alone:
   - the file that really runs is named `Xorg`, `X` or `Xorg.bin`, is root's and is not writable by others
     (a link named `Xorg` to another system program, such as one that becomes root and waits for a
     password, is none);
   - its terminal is one of its own open files;
   - its display is the socket it listens on itself, and a command line that names another display is
     refused;
   - the secret file it names is a plain file of root or of the user who started the server;
   - a server on no terminal must have been started by root.

   The screen in front is the one on the terminal the kernel names as active
   (`/sys/class/tty/tty0/active`); a computer with no terminals (a container) has its one X server.
4. **Whose desktop.** The login service (logind) says whether the session in front is a person's own and
   not locked. Only then is the clipboard open and only then can a person be asked. At the sign-in screen
   and the lock screen the clipboard is shut and a request that needs a yes is refused, as on Windows. A
   lock screen that does not tell logind (`LockedHint`) is still noticed when it holds the keyboard for
   itself, as lock screens on X11 do: the helper tries to take the keyboard for a moment, and a refusal
   counts as locked. (An open menu holds it too; for that moment the clipboard is shut.) A lock screen that
   does neither cannot be told from the desktop.
5. **The same unattended rule** as everywhere ([0013](0013-unattended-trusts-the-server.md)): the group's
   policy, the PC's own switch (changed only by an administrator), the server's signed word.
6. **A banner and the question** are drawn with X11 alone (no toolkit: root should not load one on a
   person's screen). The banner at the top shows who is connected; a click on it ends the connection. The
   question has Yes and No, waits 50 seconds and then means no. Names are shown in Latin letters only; other
   letters appear as `?`.
7. **Files** arrive in `/srv/remvanta/` (root's; the folder and each file readable by every user, writable
   by none). The PC's identity is in
   `/var/lib/remvanta/` (root only). What the app is told is in `/run/remvanta/status.json`.
8. **Updates.** The service looks at start and every ten minutes (six hours until 0.12.0), never while someone is connected. It takes
   the signed AppImage from the same feed as the app, checks the signature with this project's own key,
   takes it apart next to the program's folder, reads the version from the program itself, tries it, exchanges
   the folders and ends, so that systemd starts the new one. A version it already took is not taken
   again.
9. **No sound and no hardware key** on Linux for now. Root has no part in the person's sound, and Linux has
   no key store this project uses yet; the device key is a file only root can read.

## Security

- The helper is root on a person's screen. It draws only its own banner and question, loads no toolkit and
  no theme. Which screen it is given is decided by rule 3.
- Where the X server runs as the signed-in person and not as root (GDM on X11 does this), the root helper
  is a client of a program that person controls: it reads what that server answers, and it reads the secret
  file that server names, in a folder the person can write. Rule 3 makes sure the file is a plain one of
  that same person, so no other user's secret is read for them. Accepted for now. The better shape is a
  helper that runs as a user of its own with no rights; it is not built.
- A controller who connects at the sign-in screen can type a password there. That is the point; it is as on
  Windows. The server's signed grant and the group's policy decide who that may be.
- The unit runs with `NoNewPrivileges=yes`. It is not sandboxed further: it must read `/proc`, the display
  manager's secret file and the screen. Programs it starts (`systemctl`, `loginctl`, the package taking
  itself apart) get a fixed `PATH` and nothing else of its surroundings.
- A new version is tried before it takes the place of the old one ([0019](0019-try-before-install.md)); systemd alone
  would only start a broken one again and again.
- Removing the service keeps the PC's identity and received files, and says where they are.

A reviewer with fresh eyes read the code once (2026-12-21). Found and fixed, each with a test: a link named
`Xorg` to a system program that becomes root passed for the screen, and so did a display or a secret file
named only on a command line (rule 3); received files could be read by root alone (rule 7); a lock screen
that tells logind nothing counted as the desktop (rule 4).

## A Mac at its login window: not built

A Mac can be reached at its login window only by a LaunchDaemon plus an agent that macOS loads into the
login window (`LimitLoadToSessionType = LoginWindow`), with Screen Recording and Accessibility granted to it
once by an administrator. With FileVault on, the screen before the disk is unlocked is not macOS and no
program can reach it. Building and testing this needs a second Mac that may be logged out; this project has
one Mac, which also builds it. So nothing was built. Until then a far Mac needs automatic login, or its
person signed in and the app running.

## What was seen working (2026-12-21)

With development builds, by two scripts.

- In containers (`scripts/e2e-linux-service.sh`, an X server started as root with a secret file): the
  service finds the screen and starts its helper; a PC the app had added hands over to it; control with
  nobody asked; the banner, and a click on it ends the session; clipboard both ways and a file; the clipboard
  shut at the sign-in screen and the lock screen (told through a test file, a container has no logind) and
  behind a small lock that only holds the keyboard; a normal user of the PC reads the received file; the
  question answered with Yes and with No, and nobody asked at the sign-in screen; a program a normal user
  names `Xorg` does not take the screen, nor does a link of that name to `su`; the helper follows the
  screen and ends with its service.
- On a small virtual PC (`scripts/e2e-linux-pc.sh`: Debian 13 from Debian's cloud image, systemd, logind,
  LightDM, Xfce): `sudo ./Remvanta-Dev.AppImage service-setup <line>` installed the unit and added the PC;
  another computer saw the sign-in screen with nobody signed in; the clipboard was shut there; the name and
  the password typed from far signed the person in and the same connection showed the desktop, where the
  clipboard opened; after a restart with nobody signed in the PC was reachable again; the service took
  version 99.0.0 from a feed signed with a key made for the run and carried on as the same computer;
  removing it left no unit, program or process.

Two things only the real sign-in screen showed, both fixed:

- LightDM's sign-in screen gives the keyboard to every new window. The banner took it, so a password typed
  from far went nowhere. The banner now says it is a notice that takes no keys, and hands the keyboard back
  if it is given it anyway.
- A banner that was up before the person's desktop started was not drawn by the desktop's compositor. It is
  made again whenever a compositor starts or stops.

And one about the package: the AppImage needs the system's `libasound.so.2`. Desktops have it; the minimal
test PC did not. Since 0.7.4 the package carries spare copies of such libraries, used only where they are
missing (`apps/desktop/linux/`).

## Not tested

- GNOME with GDM, KDE with SDDM, and any Wayland session. With GDM on X11 the sign-in screen and the
  person's desktop are two X servers on two terminals, so a connection is cut at sign-in and the next one
  reaches the desktop; this was reasoned from how GDM works, not seen.
- A lock screen (the test PC's desktop has none installed), two people signed in at once, more than one
  seat, more than one monitor at a sign-in screen.
- The app's own two buttons that lead to the administrator question (`pkexec`).
- A distribution other than Debian 13, and an ARM PC.
