# A computer at its sign-in screen

The app runs while somebody is signed in. This guide is about reaching a computer after a restart, before anybody has signed in.

## A Windows PC at its sign-in screen

Optional, Windows only, new in 0.5.0. The Remvanta service starts with Windows, before anyone
signs in. With it a PC is reachable after a restart, at the sign-in screen and while it is locked, and
Ctrl+Alt+Del from "Send keys" works.

Set it up in one of these ways. Each needs an administrator of the PC once.

- **A new PC:** install Remvanta, open it, type your server's address and leave "Also after a restart and when locked" ticked. Windows
  asks for an administrator. Then accept the PC on the server's web page when it shows the same code. Without the window, in PowerShell opened as administrator, in the folder with
  the installer: `.\Remvanta-VERSION-x64-Setup.exe /S /SERVICE /SERVER=https://remote.example.com`. VERSION is the number in the
  file's name. The command shows no code: open Remvanta on that PC, its window shows the code and that it waits. This needs a server with https; without it use "By hand", which asks you to compare the code.
- **A PC the app has already added:** open Remvanta on it and choose **Set up the service**. Windows asks for an administrator. The PC keeps
  its name and its group, and nothing has to be accepted again.
- **A server without https:** the app adds the PC first, because you have to compare the code there. Then choose **Set up the service**.
- **By hand**, in PowerShell opened as administrator, with your server's address:
  `& "$env:LOCALAPPDATA\Programs\Remvanta\Remvanta.exe" service-setup "https://remote.example.com"`. It
  shows a code: accept the PC on the server's web page when it shows the same one. This is the folder the
  installer uses. If you opened PowerShell with another account, write the folder of the user who installed Remvanta:
  `C:\Users\USER_NAME\AppData\Local\Programs\Remvanta`.

<p align="center">
  <img src="../../screenshots/desktop/windows/01-service-this-pc.png" width="520" alt="The window of Remvanta on a Windows PC that the service shares: connected to its server, works after a restart and when locked, and the switches for access and for files">
</p>

The picture is from a test PC, added to a test server.

What to know:

- The window shows what the service says, and its switch "Allow access to this computer". Changing it needs an administrator. In PowerShell opened as
  administrator: `& "C:\Program Files\Remvanta Service\remvanta.exe" service-unattended on` or `off`.
- With the switch off, the person signed in is asked for each connection. At the sign-in screen and the
  lock screen nobody can answer, so nobody can connect then.
- Windows+L from the page locks the PC, and your session goes on at the lock screen. With the switch off, do not lock a PC that you cannot
  walk to: once the session has ended, nobody can connect until somebody unlocks it there.
- A banner is at the top of the screen while someone is connected. A click on it ends the connection.
- A file you send goes into the folder you see on the web page. Only when the policy allows sending files but not looking through them does it go to
  `C:\Users\Public\Downloads`. Clipboard text goes to the person signed in; at the
  lock screen and the sign-in screen the clipboard is shut.
- Where the service is set up, the service shares the PC and the app is only its window. If the service stops, the window says so and has a
  button that repairs it.
- A PC that was removed on the web page says so too. **Add this PC again** asks the server once more.
- The service keeps itself up to date from the same signed releases, when nobody is connected.
- Uninstalling Remvanta removes the service. Windows asks for an administrator; without that yes nothing is removed. By hand, in PowerShell opened as administrator:
  `& "$env:LOCALAPPDATA\Programs\Remvanta\Remvanta.exe" service-uninstall`.
- The service runs as the system, and so does the part of it that shows the screen. Someone who may connect
  to the PC can therefore answer Windows' administrator questions on it. Give only people you trust with
  the whole PC access to it. See [`docs/adr/0016-system-service-on-windows.md`](../adr/0016-system-service-on-windows.md).
- Tested on one Windows 11 test machine with development builds, by a script and partly by hand. A lock screen was seen and typed into from
  far. Not tested: a real sign-in screen, unlocking with the password, Windows' administrator question answered with Yes by a person.

## A Linux PC at its sign-in screen

Optional, new in 0.6.0. The Remvanta service starts with the PC, before anyone signs in. With it a Linux
PC is reachable after a restart and at its sign-in screen, and you can type the password from far.

It shares **X11 screens only**. It cannot share a Wayland session or a Wayland sign-in screen: while one is
in front, nobody can connect, and the app on the PC says so. Ubuntu and Fedora use Wayland unless you choose
otherwise: for GNOME, set `WaylandEnable=false` in `/etc/gdm3/custom.conf` (`/etc/gdm/custom.conf` on
Fedora) and restart. Desktops with LightDM (Xfce, MATE, Cinnamon, Linux Mint) use X11 already.

Set it up in one of two ways. Each needs an administrator of the PC once.

- **In a terminal**, in the folder with the downloaded file. VERSION is the number in the file's name.
  First `chmod +x Remvanta-VERSION-x86_64.AppImage`, then
  `sudo ./Remvanta-VERSION-x86_64.AppImage service-setup 'https://remote.example.com'`, with your server's address. It
  shows a code and waits: accept the PC on the server's web page when it shows the same one. Add a name in quotes after the
  address to choose the PC's name. The PC needs systemd; without it the command says so and changes nothing.
- **With the window:** open Remvanta, type your server's address and leave "Also after a restart and when locked" ticked. On a PC the
  app has already added, choose **Set up the service**. The system asks for an administrator's password. The box is not there on a Wayland screen, without
  systemd or without `pkexec`; the window says which.

<p align="center">
  <img src="../../screenshots/desktop/linux/08-service-sign-in-screen.png" width="620" alt="A Linux PC's sign-in screen as another computer sees it through Remvanta, with the banner at the top that says who is connected and that a click ends it">
</p>

The picture is what a second test computer received from a test PC (Debian 13 with LightDM) that nobody was
signed in to.

What to know:

- The service is a systemd unit, `remvanta.service`. Its program is a copy in `/opt/remvanta-service/`; the
  AppImage you started it from is no longer needed for it.
- The switch "Allow access to this computer" is in the window and needs an administrator. In a terminal: `sudo /opt/remvanta-service/AppRun service-unattended on` or
  `off`.
- With the switch off, the person signed in is asked for each connection, with Yes and No. At the sign-in
  screen nobody can answer, so nobody can connect then.
- A banner is at the top of the screen while someone is connected. A click on it ends the connection.
  Names in it show Latin letters only.
- A file you send goes into the folder you see on the web page. Only when the policy allows sending files but not looking through them does it go to
  `/srv/remvanta/`, which every user of the PC can read. Clipboard text goes to the
  person signed in; at the sign-in screen and at a lock screen that tells the system it is locked, the
  clipboard is shut.
- No sound from a PC that the service shares.
- The service keeps itself up to date from the same signed releases, when nobody is connected.
- Remove it with `sudo /opt/remvanta-service/AppRun service-uninstall`. The PC's identity stays in
  `/var/lib/remvanta/` and received files stay; the command says so.
- The service runs as root, and so does the part of it that shows the screen. Give only people you trust
  with the whole PC access to it. See
  [`docs/adr/0017-system-service-on-linux.md`](../adr/0017-system-service-on-linux.md).
- With GNOME's sign-in screen on X11, signing in moves to another screen, so the connection ends there.
  Connect again to reach the desktop. With LightDM the same connection carries on.
- Tested by scripts with development builds: in containers, and on one small virtual PC (Debian 13, LightDM,
  Xfce) where the sign-in screen was seen, the password typed from far, the PC restarted and the service
  updated. Not tested: GNOME, KDE, Wayland of any kind, a lock screen, other distributions, and the app's
  buttons that lead to the administrator's password.

## A Mac at its login window

Not possible yet. A Mac needs its person signed in and the app running. Until 0.10.0 VNC was a way around; it was removed in 0.11.0. For a Mac nobody visits, turn on
automatic login in System Settings (it is not offered while FileVault is on). What it would take is written
in [`docs/adr/0017-system-service-on-linux.md`](../adr/0017-system-service-on-linux.md).
