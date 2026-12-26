# A computer at its sign-in screen

The app runs while somebody is signed in. This guide is about reaching a computer after a restart, before anybody has signed in.

## A Windows PC at its sign-in screen

Optional, Windows only, new in 0.5.0. The Remvanta service starts with Windows, before anyone
signs in. With it a PC is reachable after a restart, at the sign-in screen and while it is locked, and
Ctrl+Alt+Del from "Send keys" works.

Set it up in one of three ways. Each needs an administrator of the PC once.

- **A new PC:** in the installer, tick "Also reach this PC at its sign-in screen and while it is locked" and
  type your server's address. Then accept the PC on the server's web page; Remvanta on the PC shows the code to
  compare. Without the installer's pages, in PowerShell opened as administrator, in the folder with
  the installer: `.\Remvanta-VERSION-x64-Setup.exe /S /SERVICE /SERVER=https://remote.example.com`. VERSION is the number in the
  file's name. This needs a server with https; without it use "By hand", which asks you to compare the code.
- **A PC the app has already added:** open Remvanta on it, go to "This computer" and choose
  **Set up the service**. Windows asks for an administrator. The PC keeps its name and its group. The app
  there stays added too, under the PC's name with "(app)" after it, so you can still connect to other
  computers from that PC. Nobody connects to that entry.
- **By hand**, in PowerShell opened as administrator, with your server's address:
  `& "$env:LOCALAPPDATA\Programs\Remvanta\Remvanta.exe" service-setup "https://remote.example.com"`. It
  shows a code: accept the PC on the server's web page when it shows the same one. This is the folder the
  installer uses. If you opened PowerShell with another account, write the folder of the user who installed Remvanta:
  `C:\Users\USER_NAME\AppData\Local\Programs\Remvanta`.

<p align="center">
  <img src="../../screenshots/desktop/windows/01-service-this-pc.png" width="520" alt="The Remvanta app on a Windows PC that the service shares: the PC's name, the server it is connected to, its verification code, the service's version, and the switch for connecting when nobody is here">
</p>

The picture is from a test PC, added to a test server.

What to know:

- The app's "This computer" page shows the service's state and the switch "people in this PC's group
  connect when nobody is here". Changing it needs an administrator. In PowerShell opened as
  administrator: `& "C:\Program Files\Remvanta Service\remvanta.exe" service-unattended on` or `off`.
- With the switch off, the person signed in is asked for each connection. At the sign-in screen and the
  lock screen nobody can answer, so nobody can connect then.
- A banner is at the top of the screen while someone is connected. A click on it ends the connection.
- Received files go to `C:\Users\Public\Downloads`. Clipboard text goes to the person signed in; at the
  lock screen and the sign-in screen the clipboard is shut.
- Where the service is set up, the app on that PC no longer shares the PC. It only connects to other
  computers, and for that it is a device of its own. The console marks such an entry "App only". If the
  service is removed later, remove the PC's own entry in the console: the app's entry is then an ordinary
  computer again, under the PC's name.
- The service keeps itself up to date from the same signed releases, when nobody is connected.
- Uninstalling Remvanta removes the service. By hand, in PowerShell opened as administrator:
  `& "$env:LOCALAPPDATA\Programs\Remvanta\Remvanta.exe" service-uninstall`.
- The service runs as the system, and so does the part of it that shows the screen. Someone who may connect
  to the PC can therefore answer Windows' administrator questions on it. Put only people you trust with
  the whole PC in its group. See [`docs/adr/0016-system-service-on-windows.md`](../adr/0016-system-service-on-windows.md).
- Tested on one Windows 11 test machine with development builds, by a script. Not tested: a real sign-in
  screen and lock screen, typing a password there, Windows' administrator question answered by a person.

## A Linux PC at its sign-in screen

Optional, new in 0.6.0. The Remvanta service starts with the PC, before anyone signs in. With it a Linux
PC is reachable after a restart and at its sign-in screen, and you can type the password from far.

It shares **X11 screens only**. It cannot share a Wayland session or a Wayland sign-in screen: while one is
in front, nobody can connect, and the app on the PC says so. Ubuntu and Fedora use Wayland unless you choose
otherwise: for GNOME, set `WaylandEnable=false` in `/etc/gdm3/custom.conf` (`/etc/gdm/custom.conf` on
Fedora) and restart. Desktops with LightDM (Xfce, MATE, Cinnamon, Linux Mint) use X11 already.

Set it up in one of two ways. Each needs an administrator of the PC once.

- **A new PC**, in a terminal, in the folder with the downloaded file. VERSION is the number in the file's name.
  First `chmod +x Remvanta-VERSION-x86_64.AppImage`, then
  `sudo ./Remvanta-VERSION-x86_64.AppImage service-setup 'https://remote.example.com'`, with your server's address. It
  shows a code and waits: accept the PC on the server's web page when it shows the same one. Add a name in quotes after the
  address to choose the PC's name. The PC needs systemd; without it the command says so and changes nothing.
- **A PC the app has already added:** open Remvanta on it, go to "This computer" and choose
  **Set up the service**. The system asks for an administrator's password. The PC keeps its name and its
  group, and the app stays added under the PC's name with "(app)" after it, as on Windows.

<p align="center">
  <img src="../../screenshots/desktop/linux/08-service-sign-in-screen.png" width="620" alt="A Linux PC's sign-in screen as another computer sees it through Remvanta, with the banner at the top that says who is connected and that a click ends it">
</p>

The picture is what a second test computer received from a test PC (Debian 13 with LightDM) that nobody was
signed in to.

What to know:

- The service is a systemd unit, `remvanta.service`. Its program is a copy in `/opt/remvanta-service/`; the
  AppImage you started it from is no longer needed for it.
- The switch "people in this PC's group connect when nobody is here" is on the app's "This computer" page
  and needs an administrator. In a terminal: `sudo /opt/remvanta-service/AppRun service-unattended on` or
  `off`.
- With the switch off, the person signed in is asked for each connection, with Yes and No. At the sign-in
  screen nobody can answer, so nobody can connect then.
- A banner is at the top of the screen while someone is connected. A click on it ends the connection.
  Names in it show Latin letters only.
- Received files go to `/srv/remvanta/`, which every user of the PC can read. Clipboard text goes to the
  person signed in; at the sign-in screen and at a lock screen that tells the system it is locked, the
  clipboard is shut.
- No sound from a PC that the service shares.
- The service keeps itself up to date from the same signed releases, when nobody is connected.
- Remove it with `sudo /opt/remvanta-service/AppRun service-uninstall`. The PC's identity stays in
  `/var/lib/remvanta/` and received files stay; the command says so.
- The service runs as root, and so does the part of it that shows the screen. Put only people you trust
  with the whole PC in its group. See
  [`docs/adr/0017-system-service-on-linux.md`](../adr/0017-system-service-on-linux.md).
- With GNOME's sign-in screen on X11, signing in moves to another screen, so the connection ends there.
  Connect again to reach the desktop. With LightDM the same connection carries on.
- Tested by scripts with development builds: in containers, and on one small virtual PC (Debian 13, LightDM,
  Xfce) where the sign-in screen was seen, the password typed from far, the PC restarted and the service
  updated. Not tested: GNOME, KDE, Wayland of any kind, a lock screen, other distributions, and the app's
  buttons that lead to the administrator's password.

## A Mac at its login window

Not possible yet. A Mac needs its person signed in and the app running. For a Mac nobody visits, turn on
automatic login in System Settings (it is not offered while FileVault is on). What it would take is written
in [`docs/adr/0017-system-service-on-linux.md`](../adr/0017-system-service-on-linux.md).
