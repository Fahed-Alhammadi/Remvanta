# Adding your computers

Where to get the app, and what to do once at each computer you want to reach.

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
added, with the same device key. Nothing has to be done at the server.

## Set a computer up once

Do this once at each computer you want to reach. After that nobody needs to be there.

1. In the console, under Devices, choose **Add device**. Download the app for that computer. The window shows your server's
   address. Set `REMVANTA_PUBLIC_URL` when that is not the address other computers should use.
2. On that computer, open Remvanta, type the address and choose **Connect**. It shows a code, for example `4827 - 1935`. Two boxes are ticked: "It can be
   reached when nobody is here", and on a Windows or Linux PC "Also after a restart and when locked". For the second one the system asks for an
   administrator once.
3. The computer shows up in the console, with the same code. Compare the two and choose **Accept**. This works from your phone
   too. Its name and system are only what it says about itself, so do not accept one whose code you cannot see.
4. Give the permissions the system asks for. A Mac needs Screen Recording and Accessibility (System Settings,
   Privacy & Security); the window shows a button for the one that is missing.
5. You can close the window. The computer stays connected, and connects again by itself after the network or the server was away. The window says
   whether it also works after a restart and when locked. Without the service the app has to run: it starts when you sign in to the computer
   (Settings in the app has the switch) and stays in the menu bar or tray.

Then, in the console, open the computer and choose **Connect**. The app only shares the computer it runs on. You use your computers from the web page.

What to know:

- **Files.** Whoever may use the mouse and keyboard and has the right "See and fetch files" sees the disk as the person signed in there does. To keep files
  out, turn off "Whoever connects can use my files" on that computer, or the right in the policy.
- **Anyone who knows your server's address can ask.** That gives them nothing until you accept. A request ends after 15 minutes, and
  the server takes only so many at a time. When all your computers are added, turn off **Allow new computers to ask** in Settings.
- **Without https** the computer asks you once more whether the code was the same, because somebody else on the network could have
  answered in the server's place.
- **The window says what is wrong,** with one button that repairs it: a service that does not run, a missing permission on a Mac, a
  computer that was removed on the web page and can be added again.
- **Who can connect.** Everyone in the computer's group, with the rights the group gives them, when the
  group's policy allows unattended access. Each person needs two-step sign-in. Turn the policy's switch off,
  or the switch on the computer, and someone there is asked each time.
- **Your server is trusted for this.** With nobody there, the computer lets in whoever your server says is
  signed in and in its group. Keep the server safe: HTTPS, two-step sign-in for everyone, updates. See
  [`docs/adr/0013-unattended-trusts-the-server.md`](../adr/0013-unattended-trusts-the-server.md).
- **After a restart, someone must be signed in, except on a PC with the service.** The app runs in a
  signed-in desktop session. A Mac that restarts and waits at its login window cannot be reached until
  someone signs in; for a Mac nobody visits, turn on automatic login in its settings. A Windows or Linux PC
  can run the Remvanta service instead: see
  [A Windows PC at its sign-in screen](sign-in-screen.md#a-windows-pc-at-its-sign-in-screen) and
  [A Linux PC at its sign-in screen](sign-in-screen.md#a-linux-pc-at-its-sign-in-screen).
- **Both sides need 0.3.0 or newer.** Update the server first, then the apps. A computer with an older app
  can only be watched from a browser.
- **Updates with nobody there.** A computer whose group may use it when nobody is here installs a new
  version of the app by itself, when nobody is connected. See [Updating](updating-and-backup.md#updating).
