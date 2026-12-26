# Features and limits

Everything Remvanta does today, and what it does not do or has not proved yet.

## Features

- **Web console:** devices, groups, users and roles, policies, sessions, the audit log with CSV export,
  settings, light and dark appearance, a phone-sized layout.
- **Desktop app for macOS, Windows and Linux.** Each one can be a host and a controller.
- **Without a server.** Computers on one network find each other in the app. Type the password once; the next time one click is
  enough. Over a VPN you type the address. macOS, Windows (Home too) and Linux.
- **No open port unless you want one.** With a server, computers with the app connect outward only, and there is
  no reusable remote-access password.
- **RDP and VNC from the browser.** Add a computer by its address and use it in the console: screen,
  keyboard, mouse and clipboard text. Nothing is installed on it.
- **Files and sound in the browser.** Look through the disk of a computer, fetch files, send files to any folder you may write to, and turn its
  sound on. You see what the person signed in there may open, and nothing at the lock or sign-in screen. Each computer has a switch for files.
- **Control from the browser.** Open a computer that runs the Remvanta app and choose Connect: its screen, your
  mouse and keyboard, and clipboard text. Nothing is installed on the computer you sit at.
- **A computer asks, you accept.** Type the server's address in the app on that computer. It shows up in the console; accept it when
  both screens show the same code, and it is ready to be used with nobody there.
- **With nobody there.** Being in a computer's group is the permission, when the group's policy allows
  unattended access and the computer's own switch is on. Everyone who connects needs two-step sign-in.
- **Ready to be reached.** A page for owners and admins that says for each computer whether it can be used with nobody there, and what is missing. It
  knows only what the computer reports: not whether a Linux sign-in screen uses Wayland, or whether a Mac starts Remvanta at sign-in.
- **Or with someone asked.** Turn either switch off and the person at the computer sees who is asking and
  approves view, control, clipboard, files and sound one by one. A banner with Stop stays on screen either way.
- **The apps start with the computer** when its user signs in, and connect again by themselves after the
  network or the server was away.
- **In a session:** view and control, choosing which screen to see, clipboard text, file transfer, system
  sound.
- **Direct when possible, relayed when not.** The relay is inside the same container, also over TLS for
  networks that block everything else.
- **Standard encryption.** WebRTC with DTLS-SRTP, plus device keys, so two enrolled computers can check each
  other and not only trust the server. See [how two devices verify each other](security/peer-binding.md).
- **Sign-in:** password with an authenticator app, recovery codes, and passkeys. Desktop apps sign in through
  the browser.
- **Device keys in secure hardware** on a Mac (Secure Enclave) and on Windows (TPM).
- **Backups:** daily, on demand, and restore, from the console or the command line.
- **Signed updates, tried first:** each desktop app updates itself from GitHub Releases. It checks the signature and tries
  the new version on the computer; one that does not work there is not installed.

Later: iPhone and Android controllers, single sign-on, session recording with consent, Wake-on-LAN, Arabic.

Not planned: remote shell or scripts, hidden monitoring, keystroke logging, credential capture.

## Known limitations

- This is a first preview. It has not been used between two real computers over the internet.
- A computer that is on the server and also reached by its address is one entry only after the two met by address once, both
  with 0.9.0 or newer. The app has to be signed in to see it.
- Computers find each other only inside one network, and only when both have a version that can. Not over a VPN or a guest Wi-Fi.
- Direct connections were not tried on Windows Home, over a VPN, or from Mac to Mac.
- On Windows the app was tried on one test machine, and by one person on their own PC. On Linux it has run in containers and on
  one small virtual PC.
- On Windows, the first time someone connects, Windows' firewall asks whether Remvanta may be reached from
  the network. On the test network the session worked with that question unanswered and after Cancel, but
  nobody is there to answer it on a far PC, and other networks may differ.
- A session to a Windows PC can end at once with a black window. The cause is not known yet; see
  [When a session fails](guides/when-a-session-fails.md) for the log file that will tell.
- There is no Mac build for Intel, and no Linux or server build for Arm.
- RDP and VNC: your server sees those sessions. No files, sound or printing. The remote keyboard layout is US
  English. Windows Home has no Remote Desktop service.
- Updates were tested against a test feed on all three systems. From the real release feed, the app updated itself from
  0.7.4 to 0.8.0 on one computer of each system; the service has not done that yet. The trial of a new version
  does not see a fault that comes later, a black picture or a window that does not open. The AppImage needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42).
- On Linux, a host in a Wayland session is watch only, and Wayland is untested.
- The apps show one of the other computer's screens at a time, pass clipboard text only (no pictures), send
  single files but no folders, and the remote picture is at most 1920 wide.
- Sound was tested by measuring what arrives: a Linux host played a tone and the test agent on a Mac received
  the same pitch. Nobody has listened to it from an app's speakers yet. A Mac host (needs macOS 14.6) and a
  Windows host record their sound through the same library, and neither was tried. On Linux the host needs
  PulseAudio, or PipeWire with its PulseAudio layer.
- Choosing which screen to show was tested with a Linux host that has two screens (X11), from the test
  agent on a Mac. A Mac host always shares its main screen: the capture library
  gives no list of screens there, and the one Mac this was built on has a single display. A Windows host
  with two screens is written and has never been run. The picker in the app and in the browser has not
  been seen with a host that has two screens.
- From a browser: files up to 1 GB each and 5 GB a session, no whole folders, and nothing is deleted or renamed there. A fetched file is kept in the
  browser until it is whole. On Linux the service sends no sound. Tested only in Chromium, against test agents. The browser keeps its
  key in its storage; clearing the site data registers that browser again. With an app older than 0.3.0 on
  the computer, a browser can only watch.
- From a browser, connecting to a computer that runs the app needs the console on HTTPS or localhost.
  Remvanta makes no certificate itself: see [HTTPS with a reverse proxy](guides/https.md).
- "Send keys" has Ctrl+Alt+Del for a Windows computer only when the Remvanta service runs there. Windows
  takes that key only from a system service.
- A Mac that restarted and waits at its login window cannot be reached until someone signs in there.
  Automatic login is the way around it. A Windows or Linux PC can run the service.
- The Linux service shares X11 screens only, not Wayland, and sends no sound.
- The Windows service is new: a real sign-in screen, a lock screen and typing a password there were not
  tested. It has no way back to an older version when a new one does not start.
- Started at sign-in, the app shows no window and sits in the tray or menu bar. A Linux desktop without a
  tray shows nothing then; start the app again to get its window.
- With nobody there, a computer trusts your server about who is asking
  ([ADR 0013](adr/0013-unattended-trusts-the-server.md)). Someone who takes over the server, or the
  sign-in and second step of a person in a group, can use that group's computers whose switch is on.
- The device key is kept in secure hardware on a Mac (Secure Enclave) and on Windows (TPM), both tested on
  one machine each. On Linux, and on a PC without a TPM, it is a file that only your user account can read.
  The app shows which.
- Passkeys work only over HTTPS, and have been tested only with a browser's built-in test authenticator.
- A passkey is an extra way to sign in. Owners and admins still set up an authenticator app first.
- Backups are not encrypted. Protect the file yourself.
- Restore replaces everything. There is no way to restore a single user or device.
- The server does not send email. An invitation is a link that you pass on yourself.
- The image is about 160 MB to download and about 440 MB unpacked.
- The relay in the image is coturn 4.6.1 from Debian, with Debian's security fixes, not the newest upstream.
- Sign-in attempts are limited in memory, so a restart clears the counters.
- Signaling connections are held in memory by one server process. Running two servers on one database is not
  supported.
- With the app alone, unattended access works only while somebody is signed in and the app is running. A Windows
  or Linux (X11) PC with [the service](guides/sign-in-screen.md) does not need that. The app's own switch was not
  pressed by a test on Windows.
- A policy can keep the clipboard out of unattended sessions ("Let those sessions use the clipboard", on by
  default). Nobody is at the device in such a session to see its clipboard being read.
- Before a file is received, the app checks that it leaves 256 MB free on the disk. Where the system cannot
  say how much is free, the file is taken anyway.
- The Windows installer is not code signed, so Windows shows a warning when it is installed.
- Hardware video encoding, Retina-resolution capture, and Safari and Firefox are untested. Over the
  internet only one pair of computers was used, by hand and briefly, through the relay and through a VPN.
- The peer verification design has not had an outside review.
