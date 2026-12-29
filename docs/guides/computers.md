# Adding and using your computers

Where to get the app, what to do once at each computer you want to reach, and how to use it from the web page.

## Desktop apps

Download from the [latest release](https://github.com/Fahed-Alhammadi/Remvanta/releases/latest).

| System | File | Notes |
|---|---|---|
| macOS 14.6 or newer, Apple silicon | `Remvanta-<version>-macos-arm64.zip` | Signed with a Developer ID and notarized by Apple. Unzip and move to Applications |
| Windows 10 or 11, x64 | `Remvanta-<version>-x64-Setup.exe` | Not code signed, so Windows shows a warning: choose "More info", then "Run anyway". Installs for your user account. An administrator is asked once, in the app, when the PC should also be reached after a restart |
| Linux, x86-64 | `Remvanta-<version>-x86_64.AppImage` | Needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42). Make it executable (`chmod +x` and the file's name), then run it. See [On a small Linux system](#on-a-small-linux-system) when it does not start |

It is the same app on all three: one program written in Rust with its pages in a web view
([Tauri](https://tauri.app)). On Windows it uses the system's WebView2 (the installer fetches it when it is
missing), on a Mac the system's WebKit; the AppImage carries its own.

See [Set a computer up once](#set-a-computer-up-once) for what to do in the app.

### On a small Linux system

The AppImage brings the libraries it needs and uses the system's own where there are any. One thing it cannot bring:
to open itself it needs the package `fuse3`, which desktops have. Without it the start ends with "No suitable
fusermount binary found". On Debian and Ubuntu:

```bash
sudo apt install fuse3
```

**Coming from 0.3.0 or older:** on Linux the old app updates itself into the new one. On Windows run the new
installer over it (the old app's updater does this too). On a Mac download the new app once by hand and put
it in place of the old one: the old Mac app's own update feed is no longer published. The computer stays
added, with the same device key. The server has to be 0.11.0 or newer only when a computer is added anew.

## Set a computer up once

Do this once at each computer you want to reach. After that nobody needs to be there.

1. On the server's web page, under Devices, choose **Add device**. Download the app for that computer. The window shows your server's
   address. Set `REMVANTA_PUBLIC_URL` when that is not the address other computers should use.
2. On that computer, open Remvanta, type the address and choose **Connect**. It shows a code, for example `4827 - 1935`. Two boxes are ticked: "It can be
   reached when nobody is here", and on a Windows or Linux PC "Also after a restart and when locked". For the second one the system asks for an
   administrator once.
<p align="center">
  <img src="../../screenshots/desktop/linux/02-waiting.png" width="420" alt="The app waits to be accepted: it names the server and shows a code of two times four digits">
</p>

3. The computer shows up on the web page, with the same code. Compare the two and choose **Accept**. This works from your phone
   too. Its name and system are only what it says about itself, so do not accept one whose code you cannot see.

<p align="center">
  <img src="../../screenshots/web/04-add-device.png" width="760" alt="The window Add device on the web page: the three downloads, the address to type, and a computer that asks, with its code, Reject and Accept">
</p>

4. Give the permissions the system asks for. A Mac needs Screen Recording and Accessibility (System Settings,
   Privacy & Security); the window shows a button for the one that is missing.
5. You can close the window. The computer stays connected, and connects again by itself after the network or the server was away. The window says
   whether it also works after a restart and when locked. Without the service the app has to run: it starts when you sign in to the computer
   (Settings in the app has the switch) and stays in the menu bar or tray.

A click on the icon there opens a small panel: whether the computer can be reached, who is connected, and buttons for the web page, access, files and the code to
compare. A double click opens the window. On GNOME the icon has a short menu.

<p align="center">
  <img src="../../screenshots/desktop/linux/09-panel.png" width="360" alt="The panel: this computer is connected and can be used with nobody here, with the buttons Web page, Access on, Files on and Code, and below them Open and Quit">
  <img src="../../screenshots/desktop/linux/10-panel-used.png" width="360" alt="The panel while somebody is connected: the name of the computer it comes from, and a button Stop">
</p>

Then choose **Connect** beside the computer on the web page. The app only shares the computer it runs on. You use your computers from the web page.

## Ready to be reached

The line above the list of devices says how many computers are not ready to be used with nobody there. It leads to a page that names for each
computer what is missing, and where to put it right: an old version, a service that is not set up, a permission on a Mac, the switch **Allow
access to this computer**. Go through it while you can still walk to the computers.

<p align="center">
  <img src="../../screenshots/web/19-ready.png" width="760" alt="The page Ready to be reached: five computers, one of them ready, and what each of the others lacks">
</p>

The page knows only what a computer reports. It does not see whether a Linux sign-in screen uses Wayland, or whether a Mac starts Remvanta at
sign-in. So try a restart and the lock screen once on each computer.

**Allow full control of your computers** appears when the server's own rule holds something back: mouse and keyboard, the clipboard, files,
sound, or connecting with nobody there. Servers from before 0.11.0 need it once, for files and sound. It asks you to confirm that it is you, says what it will
allow, and ends open sessions. It cannot turn on a computer's own switch.

## Use a computer from the web page

Each computer opens in a window of its own, so the list stays where it is and you can have several computers open side by side. Choosing **Connect** again brings
its window back to the front, and closing the window ends the session. To have it in a tab, hold Ctrl (Command on a Mac) while you choose Connect. On a phone, or when
the browser blocks new windows, it opens in the same place.

Click the screen, then your mouse and keyboard work there. Press Ctrl+Alt+Shift together to get your keyboard back.

- **Is it really that computer?** Settings in the app shows a verification code. The web page shows the code of the computer it reached. Choose **Encrypted** in the bar,
  compare them once and choose **The codes match**. From then on the page refuses another computer in its place.
- **Confirm that it is you.** Before a connection with nobody there the page asks for your passkey or a code, when the last time is more than 10 minutes ago
  (Settings can change that).
- **Keys** has the keys your browser or system keeps for itself, such as Alt+Tab. Ctrl+Alt+Del for a Windows PC needs the service there. So does Windows+L, which locks it.
- **Full screen** keeps a small bar with Keys, the screens and Disconnect. Where the browser allows it, keys such as Alt+Tab then go to that
  computer too. Hold Escape to leave.
- **Clipboard** moves text when you ask, never by itself: **Send text to it** and **Get its text**.
- **Send files and folders** by dropping them on the screen. They go to that computer's Desktop, or into the folder that is open under **Get files**. A folder
  becomes a new one there, with everything in it. On a phone, use the buttons under **Get files**.
- **Get files** opens the computer's disk beside the screen. Look through it and choose **Download**. You can open what the person
  signed in there can open. While its screen is locked or nobody is signed in there are no files. A file with a name that exists gets a number, and
  nothing is replaced, deleted or renamed. One file may be 1 GB, and a session may send
  5 GB in 10,000 files and folders. Names that start with a dot are not taken. A whole folder cannot be downloaded, only its files one by one.
- **Sound** is off until you choose **Sound**, and the computer records what it plays only then. This browser remembers the choice: every computer
  you connect to from it sends its sound at once, until you choose **Sound** again. If the browser waits for a click first, the page says so. Turning it on in a session that began without sound connects
  again, so files on their way stop and have to be sent again. A Linux PC that the service shares sends none.
- **How it is connected.** The bar says **Direct**, **Through the relay** or **Through the server (443)**. The page chooses the best way by itself, and changes it while you work: the picture can stand still for a few
  seconds then. To use only your server's web address, open **Details** of the computer and turn on **Always through the server** under Connection. It counts for this browser and that computer, from the next
  connection on. It needs 0.14.0 on the computer. [Ports](install.md#ports) says more.
- **When the connection breaks,** the page tries again by itself for about two minutes. Files that were on their way have to be sent again.

<p align="center">
  <img src="../../screenshots/web/21-files.png" width="760" alt="The window of a computer with its files beside the screen: a folder with its files, a Download button for each, and buttons to send files or a folder">
</p>

## Remove a computer

In the app on that computer choose Settings, then **Remove this computer**. It also leaves the list on the web page (since 0.12.0, on both sides). When the server cannot be
reached at that moment, the app says so: then remove the entry on the web page, under **Details**.

Uninstalling the app alone does not remove the computer. It stays in the list as offline, and a new installation goes on as the same computer.

## What to know

- **Who gets into your account gets the files too.** To keep files out, turn off "Whoever connects can use my files" on that computer.
- **Anyone who knows your server's address can ask.** That gives them nothing until you accept. A request ends after 15 minutes, and
  the server takes only so many at a time. When all your computers are added, turn off **Allow new computers to ask** in Settings.
- **Without https** the computer asks you once more whether the code was the same, because somebody else on the network could have
  answered in the server's place.
- **The window says what is wrong,** with one button that repairs it: a service that does not run, a missing permission on a Mac, a
  computer that was removed on the web page and can be added again.
- **Who can connect.** While you are the only user, that is you, with two-step sign-in. Settings has **Show groups and users** for a
  server that several people use: then everyone in a computer's group can connect to it, with the rights of the group's policy. Turn off "Allow access to this
  computer" there, or unattended access in the policy, and someone at the computer is asked each time.
- **Your server is trusted for this.** With nobody there, the computer lets in whoever your server says is
  signed in and allowed. Keep the server safe: HTTPS, two-step sign-in for everyone, updates. See
  [`docs/adr/0013-unattended-trusts-the-server.md`](../adr/0013-unattended-trusts-the-server.md).
- **After a restart, someone must be signed in, except on a PC with the service.** The app runs in a
  signed-in desktop session. A Mac that restarts and waits at its login window cannot be reached until
  someone signs in; for a Mac nobody visits, turn on automatic login in its settings. A Windows or Linux PC
  can run the Remvanta service instead: see
  [A Windows PC at its sign-in screen](sign-in-screen.md#a-windows-pc-at-its-sign-in-screen) and
  [A Linux PC at its sign-in screen](sign-in-screen.md#a-linux-pc-at-its-sign-in-screen).
- **Versions.** Update the server first, then the apps. A new app needs a server from 0.11.0 to be added. A computer whose app is older than 0.3.0
  can only be watched, files on the web page need 0.11.0 on the computer,
  whole folders 0.12.0, and a session through the server 0.14.0. Older ones need [port 3478](install.md#ports).
- **Updates with nobody there.** A computer that can be used when nobody is there installs a new
  version of the app by itself, when nobody is connected. See [Updating](updating-and-backup.md#updating).
