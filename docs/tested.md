# What has been tested

Said plainly, because remote control software has to be trusted.

**Tested, on one Mac, one Linux test machine and one Windows 11 test machine, by scripts and partly by hand:**

- The server: sign-in, two-step sign-in, roles, groups, policies, enrollment, sessions and every timeout, the
  relay, settings, passkeys (with a software authenticator), app sign-in, backup and restore. The tests run
  against a real PostgreSQL, and each answer is checked against [`contracts/openapi.yaml`](../contracts/openapi.yaml).
- The image, with the hardened flags: it starts, runs as `PUID`, relays traffic (also over TLS), and restores a
  backup ([`scripts/smoke.sh`](../scripts/smoke.sh)).
- The console, driven by a headless Chromium through the whole journey
  ([`scripts/e2e-console.sh`](../scripts/e2e-console.sh)).
- The core: real WebRTC sessions between two cores at about 30 pictures a second, direct and relayed, with the
  first-time code, input, view only, clipboard, files, sound, a device with a changed key being refused, and
  a server that lies about a grant ([`scripts/e2e-core.sh`](../scripts/e2e-core.sh)).
- A Mac controlling a Linux host with two screens ([`scripts/e2e-linux.sh`](../scripts/e2e-linux.sh)).
- The desktop app on Linux, on a virtual screen, driven like a person (the test reads the window's text and
  moves the mouse to its buttons): adding the computer with the server's address and the code, the question
  and the banner, pointer, keys and clipboard text from far, the switch for access, a person's old sign-in that is ended, Settings,
  About, the start-up entry, and updates ([`scripts/e2e-desktop.sh`](../scripts/e2e-desktop.sh)).
- The Linux service: in containers ([`scripts/e2e-linux-service.sh`](../scripts/e2e-linux-service.sh): hand-over,
  control with nobody asked, banner, question, clipboard, files, a pretend screen of a normal user), and on
  a small virtual PC with a real sign-in screen ([`scripts/e2e-linux-pc.sh`](../scripts/e2e-linux-pc.sh), by
  hand before a release: set up from the AppImage, sign-in screen, password typed from far, restart, update,
  removal; and the window used with the mouse as a person does: adding the PC, setting the service up and changing its switch
  with an administrator's yes and no, a service that stops, is uninstalled or was never added, and a PC that was removed and
  added again. A rule of the test answers the system's question, not a person).
- Updating from older versions ([`scripts/e2e-upgrade.sh`](../scripts/e2e-upgrade.sh), by hand before a release): development builds of
  0.8.0 and 0.10.0 on Linux took this version by themselves, and the computer was reached before, after, and after a new start.
- The desktop app on this one Mac, as a development build: added with a key made in the Secure Enclave,
  signed in, connected to another computer. The old Mac app added the Mac and the new app carried on with
  the same key. A test copy updated itself to a newer test copy with nobody asked.
- The desktop app on one Windows 11 test machine: built, installed without questions, its first page
  appears. The new installer run over the released 0.3.0 app replaced it and started. A test copy updated
  itself to a newer test copy with nobody asked, with no window. The device key in the TPM: made, used to
  sign, removed, and a key made the way the 0.3.0 app made it was read and used by the new app's code.
  A development copy was added to a test server with the console's line (its key in the TPM), and a test
  program on another machine of the same network then saw its screen and moved its mouse with nobody
  answering. The same copy signed a person in and showed another computer's screen in its session window.
- The Windows service on that test machine ([`scripts/e2e-windows-service.sh`](../scripts/e2e-windows-service.sh), by hand
  before a release): set up by the installer, a session with nobody asked, Ctrl+Alt+Del, the banner, clipboard text, a
  file, the question answered with Yes, and removal.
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
- Control from a headless Chromium, through the image, against three test agents that stand in for computers
  ([`scripts/e2e-browser-control.sh`](../scripts/e2e-browser-control.sh)): the mouse position, keys in order,
  the wheel, keys from the menu, clipboard text both ways, giving the keyboard back, closing the tab, a
  computer with nobody there, one with an old app (watch only), a technician inside and outside the group,
  and the policy's switch. The agents draw a picture and write down the input; no real screen or keyboard
  was moved.
- A host that comes back by itself after the server was away for 40 seconds.
- RDP and VNC from a headless Chromium, through the image, against two test computers in containers (xrdp and
  TigerVNC): adding them, connecting, typing there, sending clipboard text, a browser without `ImageDecoder`,
  a computer that does not answer and a wrong password ([`scripts/e2e-gateway.sh`](../scripts/e2e-gateway.sh)).

- Direct connections with no server ([`scripts/e2e-direct.sh`](../scripts/e2e-direct.sh)):
  between Linux computers in containers, with the test agent; wrong passwords, a removed computer, another computer at
  the same address, a network that is cut. The Windows service was reached this way from another machine through
  Windows' own firewall. By hand, the app on that PC was used as either end and the app on one Mac as the near end,
  each with a Linux test program on the other side. A person also used 0.7.2 from a real Mac to a real Windows PC and
  back.
- Computers that find each other on the network (the same two scripts): a computer is found and used without typing its address, is not found with the
  switch off, and is found again after it got another address; one that only claims to be a saved computer is not used. On a real
  network, with the test program, a Mac, a Windows 11 PC and a Linux PC found each other, all pairs. The Windows app found a computer and
  connected to it, and Windows did not ask about its firewall. The Windows and Linux services can be found too, Linux at its sign-in screen. A Linux firewall that works like `ufw` was tried in a container.

**Not tested:**

- The new window on a Mac, and its administrator's question answered by a person on Windows or Linux. On Windows the window beside the service was
  read by a script; adding the PC and setting the service up were done with the installer's options there.
- An update from an older version on Windows and on a Mac, and of a PC on which an older service and an older app run together.
- macOS' question about the local network, answered by a person. The Mac app's window did show the computers on the network when a script started it.
- Finding computers on a network with several routers, on Wi-Fi that keeps devices apart, on Windows Home, or between two Macs.

- Direct connections on Windows Home, over a VPN, and from Mac to Mac. The
  administrator's question that opens the Windows firewall for the app was not answered by a person yet.
- Two different computers with the internet between them, by a script. A person did it with 0.8.0: a laptop controlled a
  Mac at home through a VPN, and without it through the relay, for about ten minutes at most. Files and
  sound through the relay were not tried there.
- In the app on Windows: the tray, starting with Windows, files, the clipboard and sound. Only the sessions of a person
  between a Mac and a Windows PC used released copies; the scripts used development copies. A PC that the 0.3.0 app added with
  a TPM key was not moved over as a whole; the key part was tested alone.
- On a Mac: being controlled was only tried by that person, not by a script. Not tried: the
  permission buttons pressed by a person, and starting at sign-in.
- The app on a real Linux desktop (GNOME, KDE), on Wayland, or with a real graphics card.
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
- Safari and Firefox, a screen reader, a passkey on a real device, an Intel Mac.
- Behind a reverse proxy: only the browser control test was run, behind Caddy and behind nginx on the same
  machine, with a certificate from an authority made for the test. Not tried: a proxy on another machine,
  Nginx Proxy Manager, Traefik, a public certificate, RDP and VNC through the proxy, the relay behind it,
  and a real Windows PC or Mac trusting a home-made authority.
- RDP to a real Windows PC and VNC to a Mac's Screen Sharing. Only xrdp and TigerVNC on Linux were used.
  Checking the RDP certificate, a Windows domain, and keyboards other than US English were not tried.
- Load, and upgrades between versions.

No independent security review has been done.
