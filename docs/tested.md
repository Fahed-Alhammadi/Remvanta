# What has been tested

Said plainly, because remote control software has to be trusted.

**Tested, on one Mac, one Linux test machine and one Windows 11 test machine, by scripts and partly by hand:**

- The server: sign-in, two-step sign-in, roles, groups, policies, adding a computer, sessions and every timeout, the
  relay, settings, passkeys (with a software authenticator), backup and restore. The tests run
  against a real PostgreSQL, and each answer is checked against [`contracts/openapi.yaml`](../contracts/openapi.yaml).
- The image, with the hardened flags: it starts, runs as `PUID`, relays traffic (also over TLS), and restores a
  backup ([`scripts/smoke.sh`](../scripts/smoke.sh)).
- The web page, driven by a headless Chromium through the whole journey
  ([`scripts/e2e-console.sh`](../scripts/e2e-console.sh)).
- **Sessions through port 443 alone** ([`scripts/e2e-tunnel.sh`](../scripts/e2e-tunnel.sh)). The browser and the computers reached one port, 443 of a reverse proxy, and nothing else, not even each other. With nginx and
  with Caddy, set up as [the guide](guides/https.md) says, in Chrome and in Firefox:
  picture, mouse, keys, clipboard, sound (a test tone), files of 50 MB both ways, a cut line with a key held down, a slow line, and sessions of 30 minutes, in which the memory did not grow. Then the direct way was opened and cut 20 times
  in a row: the session went there and back each time, with no black picture and no double sound.
  Once the page stood still in Firefox at the start of a film, and the session ended. Very probably our test caused it: Firefox 162 on Linux can block itself when it is asked how late its sound is played while the sound starts.
  It does so on an empty page too. Only the test asked that, never Remvanta's page; without the question 200 starts of the film passed.
  Once the sound of a film stayed about a second late. Likely the browser's sound output had stood still, which was not proved. We then stopped that output by hand for 0.4 to 1.5 seconds, 4 times in each browser: the sound was as early as before within 1.5 seconds.
- The same way on real systems, by hand, with "Always through the server" on: a Windows 11 PC with the service (real screen, clicks, typing, clipboard, files, Ctrl+Alt+Del and its protected screen, a question for an administrator answered with
  No, a cut line); a sign-in screen on the virtual Linux PC, where a browser typed the name and the password and had the desktop in the same session; and the Mac app as the computer, with a drawn picture and a test tone, in Chromium
  and in WebKit, the engine of Safari.
- **A computer that connects to itself,** on the Windows 11 test machine with Edge: the page said so after about 1.4 seconds, directly and through the server, and before the next connection. Not tried on a Mac or on Linux.
- **The new look of 0.15.0:** the web page in Chromium, Firefox and WebKit; the app on Windows, on one Mac and on Linux. Not in Safari itself.
- **Managing people** (0.16.0): inviting with a link, editing, a new invitation link, a new password link, and deleting, in Chromium from the first click to the person's own sign-in, also at the width of a phone. Emails with these links went to a test
  mail server, not through a real mail service.
- **The picture of yourself,** tried against the firewall rules of OWASP's Core Rule Set 4.25 at its four levels: 20 pictures passed each.
- Old and new together on Linux: an app of 0.13.1 with the new server and page, and the new app with the published server 0.13.1. Both go on over WebRTC as before.
- The core, which the app and the service share: real WebRTC sessions between it and a test program that controls, at about 30 pictures a second, direct and relayed, with the
  first-time code, input, view only, clipboard, files, sound, a device with a changed key being refused, and
  a server that lies about a grant ([`scripts/e2e-core.sh`](../scripts/e2e-core.sh)).
- A Linux computer with two screens, controlled by the test program on a Mac ([`scripts/e2e-linux.sh`](../scripts/e2e-linux.sh)).
- The desktop app on Linux, on a virtual screen, driven like a person (the test reads the window's text and
  moves the mouse to its buttons): adding the computer with the server's address and the code, the question
  and the banner, pointer, keys and clipboard text from far, the switch for access, a person's old sign-in that is ended, Settings,
  About, the start-up entry, and updates ([`scripts/e2e-desktop.sh`](../scripts/e2e-desktop.sh)).
- The icon and its panel. On Linux with a stand-in for the tray of KDE and GNOME ([`scripts/e2e-tray.sh`](../scripts/e2e-tray.sh)): both buttons, the
  double click, Escape, the short menu, a tray that starts again; and with a computer that is used from far: who is connected, Stop, access off and on. On a
  Mac and on Windows 11 by scripts that move the real mouse to the real icon, on one screen without scaling, by hand and not in CI.
- **The icon on real desktops** (0.17.1, by hand on the virtual PC, each in its X11 session): KDE Plasma 6.3 and GNOME 48 with its AppIndicator extension. The published app over 0.17.0: the icon, the panel and the short menu with real
  clicks, a second start that only opens the window. With a development build also a tray that starts again, Settings and Quit from GNOME's menu.
- The Linux service: in containers ([`scripts/e2e-linux-service.sh`](../scripts/e2e-linux-service.sh): hand-over,
  control with nobody asked, banner, question, clipboard, files, a pretend screen of a normal user), and on
  a small virtual PC with a real sign-in screen ([`scripts/e2e-linux-pc.sh`](../scripts/e2e-linux-pc.sh), by
  hand before a release: set up from the AppImage, sign-in screen, password typed from far, restart, update,
  removal; and the window used with the mouse as a person does: adding the PC, setting the service up and changing its switch
  with an administrator's yes and no, a service that stops, is uninstalled or was never added, and a PC that was removed and
  added again. A rule of the test answers the system's question, not a person).
- **Updating from the released 0.10.0.** The published server image 0.10.0, with computers reached by RDP and VNC, took this version on the same data; going
  back with the backup made before the update brought everything back; and a backup of 0.10.0 was restored into this version
  ([`scripts/e2e-server-upgrade.sh`](../scripts/e2e-server-upgrade.sh)). Development builds of 0.10.0 took this version by themselves on Windows (the service and the app beside
  it) and on one Mac, and of 0.8.0 and 0.10.0 on Linux ([`scripts/e2e-upgrade.sh`](../scripts/e2e-upgrade.sh)); each was reached afterwards, on the Mac the app only
  said that it is connected. Computers that only direct connections reached kept their old version.
- **Updating from the released 0.17.0 to 0.17.1:** development builds of the app on one Mac and on Linux, which took the new version by themselves, and of the Linux service, replaced by hand with `service-setup`. The published Windows
  installer ran over the published 0.17.0. Each Linux and Windows computer was reached afterwards.
- **Updating from the released 0.13.1:** the published server image and back, and on Linux a development build of the app and the service on the virtual PC, which took this version by themselves. The app was reached afterwards.
- **Updating from the released 0.12.0:** the published server image and back, and development builds of the app on one Mac, of the app and the service on Windows, and of the app on
  Linux. The Linux service of 0.12.0 was replaced by hand with `service-setup` on the virtual PC. Each was reached afterwards.
- The desktop app on one Mac, as a development build: it asked, was accepted, with a key made in the Secure Enclave, and the test program received a drawn
  picture from it. The Mac app before 0.4.0
  added the Mac and the newer app carried on with the same key. A test copy updated itself to a newer test copy with nobody asked.
- The desktop app on one Windows 11 test machine: built, installed without questions, its first page
  appears. The new installer run over the released 0.3.0 app replaced it and started. A test copy updated
  itself to a newer test copy with nobody asked, with no window. The device key in the TPM: made, used to
  sign, removed, and a key made the way the 0.3.0 app made it was read and used by the new app's code.
  Before 0.11.0 a development copy was added to a test server (its key in the TPM), and a test
  program on another machine of the same network then saw its screen and moved its mouse with nobody
  answering.
- The Windows service on that test machine ([`scripts/e2e-windows-service.sh`](../scripts/e2e-windows-service.sh), by hand
  before a release): set up by the installer, a session with nobody asked, Ctrl+Alt+Del, the banner, a desktop on which no banner can stand (it ends the session, and at once a new one), clipboard text, a
  file, the question answered with Yes, and removal.
- Windows+L from the page on that test machine, by hand, with the installer of 0.14.0 and the service: the PC locks, the same session goes on and shows the lock screen with the banner, and a new
  session starts there. The password field was empty, and the letters typed into it from far arrived once each. The password itself was not typed, so nobody saw the desktop after such a lock.
- New versions that are broken on purpose are tried and not installed, and the computer goes on as before: one that ends at
  once, one that never says anything, one that does not reach its server and, for the service, one whose helper ends. Then
  a good one goes in. The AppImage, the app and the Linux service by script (the service on the virtual PC, where the power
  is also cut in the middle of a trial); the app and the service on the Windows test machine by hand before a release, with
  an installer that cannot replace the file; the app on one Mac by hand
  ([`scripts/e2e-mac-update.sh`](../scripts/e2e-mac-update.sh)), with its server on the
  local network, which macOS had been allowed to reach before.
- A restore that is interrupted at each step of replacing the data, then finished or undone at the next start.
- The AppImage on a machine without a web view of its own, on a bare Debian 13 without any desktop package (its window
  opened on a screen of another container, and the file unpacked itself because a container has no FUSE; once by hand on
  Fedora and Arch in the same way), and an update from one version to the next,
  against a local feed with a test key, with and without a person pressing the button
  ([`scripts/e2e-appimage.sh`](../scripts/e2e-appimage.sh)).
- Several computers in windows of one browser at once, whole folders and files that are dropped on the screen, a name and a picture, and the email
  settings page: in the two browser tests. Emails: the server's own tests, against a small mail server that speaks TLS and STARTTLS.
- Control from a headless Chromium, through the image, against three test agents that stand in for computers
  ([`scripts/e2e-browser-control.sh`](../scripts/e2e-browser-control.sh)): the mouse position, keys in order,
  the wheel, keys from the menu, clipboard text both ways, files fetched and sent, sound (a test tone), giving the keyboard back, closing the tab, a
  computer with nobody there, one with an old app (watch only), a technician inside and outside the group,
  and the policy's switch. The agents draw a picture and write down the input; no real screen or keyboard
  was moved.
- A host that comes back by itself after the server was away for 40 seconds.

**Not tested:**

- **Real Safari.** Only WebKit, its engine, was driven by a script.
- **Real sound from a Windows PC.** The test PC has no sound device. A test tone was used.
- **Real sound from a Mac.** It may stop after about 10 seconds: that could not be ruled out without a Mac that plays something. A test tone was used.
- **A real Mac screen through port 443.** The Mac app sent a drawn picture.
- **Sessions through port 443 over the internet,** a home router, a phone, or a public certificate. The slow line was made by a script.
- Unlocking a Windows PC with its password during a session, and a question for an administrator answered with Yes through port 443. The lock screen itself was seen with "Always through the server" on, with no reverse proxy between.
- **Sleep and wake** of a Windows PC with the service, before a session or in one: the test PC cannot sleep.
- Email through a real mail service, and dragging from a real desktop with a mouse: the test makes the drop inside the page.
- Several windows by a person, with real computers. A phone or a browser that blocks new windows: only the way around it is written.
- The box "Create a desktop icon" ticked by a person in the installer.
- The new window used by a person. The administrator's question was answered by a rule of the test on Linux, and by nobody on Windows: there the window
  beside the service was read by a script, and adding the PC and setting the service up were done with the installer's options.
- The published apps updating themselves to this version. The tests used development builds of the old versions, because only those take a test's feed.
- A browser and a computer with the internet between them. One person did it with the app of 0.8.0 at both ends: a laptop controlled a
  Mac at home through a VPN, and without it through the relay, for about ten minutes at most. Files and
  sound through the relay were not tried there.
- A 0.11.0 app or service with a 0.10.0 server, and apps older than 0.8.0 with a 0.11.0 server.
- A passkey on a real device as the proof that it is you, and `remvanta reset-owner` used by a person who lost the password.
- Full screen with the keyboard given to the page, by a person in Chrome or Edge, and holding Escape to leave it.
- Connecting again after the server or a proxy restarted, on a real network.
- In the app on Windows: starting with Windows, files, the clipboard and sound. A PC that the 0.3.0 app added with
  a TPM key was not moved over as a whole; the key part was tested alone.
- On a Mac: its real screen, mouse and keyboard used from far were only tried by a person, with versions before 0.11.0. Not tried: the
  permission buttons pressed by a person, and starting at sign-in.
- The panel beside the icon on a second screen, on a screen with scaling, with a larger text size on Windows, with a bar at the side or top on
  Windows or in KDE.
- The app on Wayland, which KDE and GNOME use unless told otherwise, or with a real graphics card. Sharing a real KDE or GNOME desktop: there only the icon, its panel and the window were tried.
- A new version whose fault shows only later. The trial does not see it.
- Sound heard from real speakers, and a host with two
  screens on macOS or Windows.
- The system service updating itself from the real release feed. The app did it on 2026-12-24, from 0.7.4 to 0.8.0, on
  one Mac and on the Linux and Windows test machines.
- Control from a browser of a real computer: a real screen, a person's mouse and keyboard, a keyboard layout
  other than US, a phone or tablet browser.
- Files from a browser: with a mapped network drive, a USB stick, a Mac host, or a real lock screen (Windows' Ctrl+Alt+Del screen, which is treated as
  "wait", was seen on the Windows test PC; on the virtual Linux PC the sign-in screen).
- Sound in a browser from a real computer: only a test tone was heard, from a test program.
- The page "Ready to be reached" with real computers. It was tested with simulated ones, and its rules with unit tests.
- Starting with the computer after a real restart. On Linux only the entry file was checked.
- A browser reaching a computer through the relay. In the browser test both sides were on one machine and
  connected directly.
- Firefox beyond the sessions through port 443, a screen reader, a passkey on a real device, an Intel Mac.
- Behind a reverse proxy: the browser control test and the test of port 443 alone were run, behind Caddy and behind nginx on the same
  machine, with a certificate from an authority made for the test. Not tried: a proxy on another machine,
  Nginx Proxy Manager, Traefik, a public certificate, the relay behind it,
  and a real Windows PC or Mac trusting a home-made authority.
- Going back to an older app, and any way back on a PC with the service.
- Load.

No independent security review has been done.
