<p align="center"><img src="Website/favicon.svg" alt="" width="88"></p>

<h1 align="center">Remvanta</h1>

<p align="center"><strong>Your devices. Anywhere.</strong><br>Self-hosted remote desktop for your own computers: you run the server, and you decide who gets in.</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/releases/latest"><img src="https://img.shields.io/github/v/release/Fahed-Alhammadi/Remvanta?label=release&color=171B22" alt="Latest release"></a>
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml"><img src="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/pkgs/container/remvanta"><img src="https://img.shields.io/badge/ghcr.io-remvanta-171B22" alt="Server image on GHCR"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-171B22" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://fahed-alhammadi.github.io/Remvanta/">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="#features">Features</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center"><img src="screenshots/web/02-overview.png" alt="The Remvanta web console: counts of online and offline computers, one active session and the server's health" width="860"></p>

Remvanta is a remote desktop system you host yourself, for reaching your own computers from a browser or
from its app. A small server signs people in and introduces the two sides to each other. The screen and input then travel between the two computers, encrypted, directly when
the networks allow it and through your own relay when they do not.

> **Status:** 0.3.0 is a preview for testing. It adds control from the browser and adding a computer with one
> pasted line, so that a computer of yours can be used with nobody sitting at it. This was tested with test
> programs in place of real computers. RDP and VNC were tested against Linux test computers only, not against
> a real Windows PC or a Mac.
> Everything in it was built and tested on one Mac and one Linux test machine, with both ends of each session on the
> same network. The first try between a Mac and a real Windows PC ended at once with a black window; the cause is
> not known yet. It has not been used between two real computers over the internet, and
> no independent security review has been done. Do not rely on it for important computers yet. See
> [What has been tested](#what-has-been-tested).

## Why Remvanta

- **You run it.** One Docker container on your own server. Nothing reports to a vendor.
- **Your computers, from any browser.** Add a computer once and put it in a group. Everyone in that group can
  then use it from the console, with nobody there to say yes.
- **Or ask first.** A group's policy, or a switch on the computer itself, makes the person there be asked.
  They see who is asking and approve view, control, clipboard, files and audio separately.
- **Always visible.** A banner with a Stop button stays on the computer's screen for the whole session.
- **No open desktop port.** Hosts connect outward only. There is no reusable remote-access password.
- **Standard encryption.** WebRTC with DTLS-SRTP, plus device keys so two enrolled computers can check each other
  and not only trust the server.
- **Or nothing to install.** A computer with Remote Desktop (RDP) or VNC turned on can be used from the
  browser, through your server.
- **Honest labels.** The app says "Device verified" only when a device was verified, and says "Relay" when a
  session is relayed.

## Contents

- [Features](#features)
- [How it works](#how-it-works)
- [Install](#install)
- [Desktop apps](#desktop-apps)
- [Set a computer up once](#set-a-computer-up-once)
- [Computers without the app (RDP and VNC)](#computers-without-the-app-rdp-and-vnc)
- [When a session fails](#when-a-session-fails)
- [Updating](#updating)
- [Configuration](#configuration)
- [Docker secrets](#docker-secrets)
- [Backup](#backup)
- [Ports](#ports)
- [Screenshots](#screenshots)
- [What has been tested](#what-has-been-tested)
- [Tech stack](#tech-stack)
- [Project structure](#project-structure)
- [Build from source](#build-from-source)
- [Known limitations](#known-limitations)
- [Security](#security)
- [Support](#support)
- [Contributing](#contributing)
- [License](#license)

## Features

- **Web console:** devices, groups, users and roles, policies, sessions, the audit log with CSV export,
  settings, light and dark appearance, a phone-sized layout.
- **Desktop app for macOS, Windows and Linux.** Each one can be a host and a controller.
- **RDP and VNC from the browser.** Add a computer by its address and use it in the console: screen,
  keyboard, mouse and clipboard text. Nothing is installed on it.
- **Control from the browser.** Open a computer that runs the Remvanta app and choose Connect: its screen, your
  mouse and keyboard, and clipboard text. Nothing is installed on the computer you sit at.
- **One line adds a computer.** The console shows a line. Paste it into the app on that computer and it is
  added, in its group, ready to be used with nobody there.
- **With nobody there.** Being in a computer's group is the permission, when the group's policy allows
  unattended access and the computer's own switch is on. Everyone who connects needs two-step sign-in.
- **Or with someone asked.** Turn either switch off and the person at the computer sees who is asking and
  approves view, control, clipboard, files and sound one by one. A banner with Stop stays on screen either way.
- **The apps start with the computer** when its user signs in, and connect again by themselves after the
  network or the server was away.
- **In a session:** view and control, choosing which screen to see, clipboard text, file transfer, system
  sound.
- **Direct when possible, relayed when not.** The relay is inside the same container, also over TLS for
  networks that block everything else.
- **Sign-in:** password with an authenticator app, recovery codes, and passkeys. Desktop apps sign in through
  the browser.
- **Device keys in secure hardware** on a Mac (Secure Enclave) and on Windows (TPM).
- **Backups:** daily, on demand, and restore, from the console or the command line.
- **Signed updates:** each desktop app updates itself from GitHub Releases and checks the signature first.

Later: iPhone and Android controllers, single sign-on, session recording with consent, Wake-on-LAN, Arabic.

Not planned: remote shell or scripts, hidden monitoring, keystroke logging, credential capture.

## How it works

1. Both computers connect outward to your server over HTTPS and sign in.
2. The controller, a browser or an app, asks for a session. The host shows the request and the person there
   approves it. Or, when the group's policy and the computer's own switch allow it, nobody is asked: your
   server signs a statement of who is asking, and the host checks it.
3. The server tells each side how to reach the other.
4. The two computers connect to each other. If their networks block that, the traffic goes through the relay in
   your server, still encrypted end to end between the two computers.

Between a browser or an app and a computer that runs the Remvanta app, the server never sees the screen. It knows who connected to which device, when and
for how long, and keeps that in the audit log.

A computer reached by RDP or VNC is different: your server connects to it and passes the screen on to your
browser, so the server does see that screen and what you type. See
[Computers without the app](#computers-without-the-app-rdp-and-vnc).

## Install

You need a server with Docker. Make a folder with two files in it.

`docker-compose.yaml`: copy [this file](docker-compose.yaml).

`.env`: copy [`.env.example`](.env.example) to `.env` and edit it. Set `PUID` and `PGID` to the user that
should own the data, and choose the owner's username and a long password.

```bash
docker compose up -d
```

Open `http://localhost:8080` and sign in. The owner must set up two-step sign-in at first sign-in, so have an
authenticator app ready.

The owner's username and password are read once, when the first account is created. Changing them in `.env`
later does nothing.

For use over the internet, put the server behind a reverse proxy with HTTPS, set `REMVANTA_PUBLIC_URL`, and
open the relay ports listed under [Ports](#ports).

The image is `ghcr.io/fahed-alhammadi/remvanta`, built for x86-64. The API behind the console is described in
[`contracts/openapi.yaml`](contracts/openapi.yaml).

## Desktop apps

Download from the [latest release](https://github.com/Fahed-Alhammadi/Remvanta/releases/latest).

| System | File | Notes |
|---|---|---|
| macOS 14.6 or newer, Apple silicon | `Remvanta-<version>-macos-arm64.zip` | Signed with a Developer ID and notarized by Apple. Unzip and move to Applications |
| Windows 10 or 11, x64 | `Remvanta-<version>-x64-Setup.exe` | Not code signed, so Windows shows a warning: choose "More info", then "Run anyway". **Never started by its author: see below** |
| Linux, x86-64 | `Remvanta-<version>-x86_64.AppImage` | Needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42). Make it executable, then run it |

See [Set a computer up once](#set-a-computer-up-once) for what to do in the app.

The Windows app is built by CI and has never been started on a Windows PC. Expect problems, and please
[report them](https://github.com/Fahed-Alhammadi/Remvanta/issues). [apps/windows/README.md](apps/windows/README.md)
lists what to try first.

## Set a computer up once

Do this once at each computer you want to reach. After that nobody needs to be there.

1. In the console, under Devices, choose **Add device**. Download the app for that computer, pick its group
   and choose **Show the line**.
2. On that computer, open Remvanta and paste the line. It holds your server's address and a code that works
   once, for 10 minutes. The computer is added, and its switch "people in this computer's group can connect
   when nobody is here" is turned on. On a Mac the box for that is ticked and can be cleared first.
3. Give the permissions the system asks for. A Mac needs Screen Recording and Accessibility (System Settings,
   Privacy & Security); the app's "This Mac" page shows both and opens the right place.
4. Leave the app running. Once the computer is added, the app starts by itself when you sign in to the
   computer (Settings in the app has the switch), and it connects again by itself after the network or the
   server was away.

Then, in the console, open the computer and choose **Connect**.

What to know:

- **Who can connect.** Everyone in the computer's group, with the rights the group gives them, when the
  group's policy allows unattended access. Each person needs two-step sign-in. Turn the policy's switch off,
  or the switch on the computer, and someone there is asked each time.
- **Your server is trusted for this.** With nobody there, the computer lets in whoever your server says is
  signed in and in its group. Keep the server safe: HTTPS, two-step sign-in for everyone, updates. See
  [`docs/adr/0013-unattended-trusts-the-server.md`](docs/adr/0013-unattended-trusts-the-server.md).
- **After a restart, someone must be signed in.** The app runs in a signed-in desktop session. A computer
  that restarts and waits at its sign-in screen cannot be reached until someone signs in. For a computer
  nobody visits, turn on automatic sign-in in the system's settings for now. A system service that works at
  the sign-in screen is planned for 0.4.0.
- **Both sides need 0.3.0.** Update the server first, then the apps. A computer with an older app can only
  be watched from a browser. A computer that was added before 0.3.0 keeps its switch as it was. If it was
  off, turn on "connect when nobody is here" in the app there once. If it was on, the computer now lets in
  everyone in its group, not only controllers it had met.
- **A browser needs HTTPS.** Connecting from the console to a computer that runs the app works only when
  the console is opened by an `https://` address, or on `localhost`. Browsers give a page its key storage
  only there. Over plain `http://` on your home network the console says so and shows no Connect button;
  the Remvanta app connects either way. Put the server behind a reverse proxy with a certificate.
- **From a browser** you get the screen, mouse, keyboard and clipboard text. Click the picture to type
  there. Ctrl+Alt+Shift gives the keyboard back to the page. "Send keys" sends the keys a browser keeps for
  itself. Files and sound need the app on both sides.

## Computers without the app (RDP and VNC)

Your server can connect to a computer that already has a remote desktop service, and show it in your browser.
Nothing is installed on that computer.

| The computer | Turn on | Type | Port |
|---|---|---|---|
| Windows (Pro, Enterprise, Server) | Settings, System, Remote Desktop | RDP | 3389 |
| Linux | `xrdp`, or a VNC server | RDP or VNC | 3389 or 5900 |
| Mac | System Settings, General, Sharing, Screen Sharing, with "VNC viewers may control screen with password" | VNC | 5900 |

1. In the console, under Policies, allow **unattended access** in the policy of the computer's group. Nobody
   at that computer is asked before someone connects, so this must be allowed on purpose.
2. Under Devices choose Add device, then **By RDP or VNC**. Give a name, the address as your server reaches
   it, and the sign-in. The sign-in is either stored sealed on your server, or asked at each connection.
3. Open the computer and choose **Connect**.

What to know:

- Your server must reach the computer over the network. Your browser only talks to your server.
- Each person needs two-step sign-in, and a fresh check that it is them. One person at a time per computer.
- Click the picture to type on that computer. Ctrl+Alt+Shift gives the keyboard back to the page.
- Clipboard text goes through "Send text" and a Copy button, when the policy allows clipboard.
- Every connection is a session: it is in the session list and the audit log, and an owner or admin can end it.
- Your server sees the screen and the keys of these sessions. Sessions between two Remvanta apps stay
  encrypted between the two computers.
- The RDP certificate is not checked unless you switch that on under "More options". VNC is often not
  encrypted. Use both on a network you trust.
- No files, sound or printing over RDP.

## When a session fails

The session window and the console (Sessions, then the session's details) say why a session ended, for
example "The other computer could not capture its screen."

Each app also keeps a log. Open Settings and choose "Show log file".

| System | Log file |
|---|---|
| macOS | `~/Library/Application Support/Remvanta/logs/remvanta.log` |
| Windows | `%LOCALAPPDATA%\Remvanta\logs\remvanta.log` |
| Linux | `~/.local/share/Remvanta/Remvanta/logs/remvanta.log` |

The log says what happened and why. It holds no password, key, token, clipboard text, file name or typed
key, and it is never sent anywhere. Attach it when you
[report a problem](https://github.com/Fahed-Alhammadi/Remvanta/issues). The log of the computer that was
being controlled is usually the useful one.

## Updating

**Server:**

```bash
docker compose pull
```

```bash
docker compose up -d
```

Read [the changelog](CHANGELOG.md) first: an entry says "Before you update" when you have to do something.

**Desktop apps:** each app looks for a new version once a day, downloads it in the background, checks its
signature, and then offers "Restart to update". It never restarts by itself. Settings has a switch for
automatic updates, and "Check for updates" always works. A copy that cannot replace itself (not an AppImage,
not installed with the installer) only links to the release page.

## Configuration

Two files: [`docker-compose.yaml`](docker-compose.yaml) for ports and the data volume, and `.env` for the
rest. Everything else has a default.

| Variable | Meaning |
|---|---|
| `PUID`, `PGID` | The user and group the server runs as and that own its data. Not 0. |
| `REMVANTA_ADMIN_USERNAME`, `REMVANTA_ADMIN_PASSWORD` | The first owner account. At least 12 characters. |
| `REMVANTA_ORGANIZATION` | Optional. The name people see. Read on first start only; change it later in Settings. |
| `REMVANTA_PUBLIC_URL` | Optional. The https address people use, when behind a reverse proxy. |
| `REMVANTA_TRUSTED_PROXIES` | Optional. Your proxy's address ranges, so the real client address is used. |
| `REMVANTA_EXTERNAL_IP` | Optional. The server's public address for the relay, when it is behind NAT. |
| `REMVANTA_RELAY_HOST` | Optional. The name apps use for the relay, when it differs from the server's. Used until a relay address is saved in Settings. |
| `REMVANTA_RELAY_TLS_CERT`, `REMVANTA_RELAY_TLS_KEY` | Optional. Where the relay's certificate and key are, when not at `/certs/fullchain.pem` and `/certs/privkey.pem`. |

The container creates its own keys on first start, in the data volume. You never supply them.

How the server behaves is set in the console, under Settings, and applies without a restart: the organization
name, how long a browser stays signed in, how many wrong sign-in tries are allowed, how soon a risky change asks
for your code again, the relay address, how long the audit log and ended sessions are kept, and backups.

Passkeys need HTTPS. Browsers offer them only on an `https://` address (or on `localhost`), so put Remvanta
behind a reverse proxy with a certificate and set `REMVANTA_PUBLIC_URL`. A passkey is tied to that address:
if the address changes, passkeys made for the old one stop working and people sign in with their password and
code instead.

## Docker secrets

Each credential can come from a file instead: `REMVANTA_ADMIN_USERNAME_FILE` and
`REMVANTA_ADMIN_PASSWORD_FILE`. Set a variable or its `_FILE` form, never both.

```yaml
services:
  remvanta:
    environment:
      REMVANTA_ADMIN_USERNAME: admin
      REMVANTA_ADMIN_PASSWORD_FILE: /run/secrets/remvanta_admin_password
    secrets: [remvanta_admin_password]

secrets:
  remvanta_admin_password:
    file: ./admin-password.txt
```

## Backup

A backup is one `.tar` file with the database and the server's keys. Without the keys a backup cannot read the
stored two-step secrets, so they travel together. **Keep the file as safe as a password.**

The server makes one every day and keeps the newest seven, in the `backups` folder of the data volume. Both
numbers are in Settings, where an owner can also make one at any time. Those files sit on the same disk as the
data, so they do not protect against losing the disk. Copy one out regularly:

```bash
docker exec remvanta remvanta backup - > remvanta-backup.tar
```

To restore, on the same server or on a new one that is already running:

```bash
docker exec -i remvanta remvanta restore - < remvanta-backup.tar
```

```bash
docker restart remvanta
```

The first command only checks the file and sets it aside. The restart applies it: **everything on that server
is replaced by the backup**, including users, devices and settings. If the backup cannot be loaded, the server
starts with the data it had and the log says why. A backup from a newer Remvanta is refused; update the server
first.

The database and the keys are replaced together. If the container stops in the middle of that, the next start
finishes it, and the server does not start in between. The old database is kept until the server has started
on the restored data; if it does not start, the next start puts the old data back. The keys that were replaced
stay in the data volume in a `secrets.before-restore-…` folder. Remove it when you no longer need it.

Everyone has to sign in again after a restore only if their session was made after the backup. Devices
enrolled after the backup have to be enrolled again.

## Ports

For the single container:

| Port | Protocol | Purpose | Needed |
|---|---|---|---|
| 8080 | TCP | Console, API and signaling, behind your HTTPS reverse proxy | Always |
| 3478 | UDP and TCP | Helps two computers find each other, and relay | Sessions over the internet |
| 5349 | TCP | Relay over TLS, for networks that let nothing out but TLS | Optional |
| 49160 to 49179 | UDP | Relayed sessions | Sessions over the internet |

On a LAN or over a VPN only the first one is needed.

### Relay over TLS

Some networks (offices, hotels) block everything except TLS. A session from such a place can only be relayed
over TLS. To turn it on:

1. Get a certificate for the name apps use to reach the relay (the same name as the server, or
   `REMVANTA_RELAY_HOST`). It must be a name, not an address, and a certificate apps trust, such as one from
   Let's Encrypt.
2. In `docker-compose.yaml`, remove the `#` from the two lines for port 5349 and for `/certs`, and point the
   second at the folder with `fullchain.pem` and `privkey.pem`. Both files must be readable by `PUID`.
3. Start the container again. Its log says "the relay also listens with TLS on port 5349".

When the certificate is renewed, the relay reads the new files by itself within a few seconds. Without a
certificate nothing listens on 5349 and everything else works as before.

## Screenshots

The real console, running in the built image. The devices are simulated by a test tool.

| | |
|---|---|
| ![The Devices page with five computers and their status](screenshots/web/03-devices.png) | ![One device: its identity, permissions and recent sessions](screenshots/web/05-device.png) |
| ![The Sessions page with one connected session](screenshots/web/06-sessions.png) | ![The audit log](screenshots/web/08-audit.png) |
| ![Creating a policy](screenshots/web/07-policy.png) | ![The Devices page in dark appearance](screenshots/web/09-devices-dark.png) |
| ![Settings: daily backups and the list of backup files](screenshots/web/11-settings.png) | ![The page that asks before a desktop app is signed in](screenshots/web/12-app-sign-in.png) |
| ![Controlling a computer from the browser. The picture is a drawn test pattern sent by a test agent, not a real screen](screenshots/web/14-control.png) | ![The Account page with passkeys, browsers, and signed-in apps](screenshots/web/13-account.png) |

A computer reached by RDP, from the browser. It is a test computer in a container that shows one terminal.

| | |
|---|---|
| ![Adding a computer that is reached by RDP: name, group, address and sign-in](screenshots/web/15-add-rdp-computer.png) | ![The page of a computer reached by RDP, with its address and who can connect](screenshots/web/16-rdp-computer.png) |
| ![The screen of a computer reached by RDP, shown in the console](screenshots/web/17-rdp-connected.png) | ![The screen of a computer reached by VNC, shown in the console](screenshots/web/18-vnc-connected.png) |

The macOS app, a development build. The remote computer is simulated: it sends a drawn picture, not a real
screen.

| | |
|---|---|
| ![The device list in the macOS app](screenshots/desktop/macos/01-devices.png) | ![A session window showing the remote screen, with the connection labels](screenshots/desktop/macos/02-session.png) |
| ![The question a Mac shows before anyone can see it](screenshots/desktop/macos/03-consent.png) | ![This Mac: its verification code, the sharing switch and the two permissions](screenshots/desktop/macos/05-this-mac.png) |

While someone is connected, this stays on screen:

![The banner that says who is viewing this Mac, with a Stop button](screenshots/desktop/macos/04-banner.png)

The Linux app, a development build on a virtual screen in a container. The remote computer is another
container whose screen shows only a clock and a pair of eyes.

| | |
|---|---|
| ![The device list in the Linux app](screenshots/desktop/linux/02-devices.png) | ![A session window in the Linux app showing the other computer's screen](screenshots/desktop/linux/03-session.png) |
| ![The question the Linux app shows before anyone can see the computer](screenshots/desktop/linux/05-request.png) | ![About Remvanta in the Linux app](screenshots/desktop/linux/08-about.png) |

There are no Windows screenshots yet. The Windows app has only been opened by an automated check.

## What has been tested

Said plainly, because remote control software has to be trusted.

**Tested by automated tests, on one Mac and one Linux test machine:**

- The server: sign-in, two-step sign-in, roles, groups, policies, enrollment, sessions and every timeout, the
  relay, settings, passkeys (with a software authenticator), app sign-in, backup and restore. The tests run
  against a real PostgreSQL, and each answer is checked against [`contracts/openapi.yaml`](contracts/openapi.yaml).
- The image, with the hardened flags: it starts, runs as `PUID`, relays traffic (also over TLS), and restores a
  backup ([`scripts/smoke.sh`](scripts/smoke.sh)).
- The console, driven by a headless Chromium through the whole journey
  ([`scripts/e2e-console.sh`](scripts/e2e-console.sh)).
- The core: real WebRTC sessions between two cores at about 30 pictures a second, direct and relayed, with the
  first-time code, input, view only, clipboard, files, sound, a device with a changed key being refused, and
  a server that lies about a grant ([`scripts/e2e-core.sh`](scripts/e2e-core.sh)).
- A Mac controlling a Linux host with two screens ([`scripts/e2e-linux.sh`](scripts/e2e-linux.sh)), and the
  Linux app itself in both roles on a virtual screen ([`scripts/e2e-linux-app.sh`](scripts/e2e-linux-app.sh)).
- The Mac app enrolling with a Secure Enclave key, signing in and connecting, as a development build.
- The Windows app, installed by its installer on GitHub's Windows machine: its window opens and shows its
  first page ([`apps/windows/scripts/start-check.ps1`](apps/windows/scripts/start-check.ps1)).
- A restore that is interrupted at each step of replacing the data, then finished or undone at the next start.
- An update of the Linux AppImage from one version to the next, against a local feed with a test key
  ([`scripts/e2e-appimage.sh`](scripts/e2e-appimage.sh)).
- Control from a headless Chromium, through the image, against three test agents that stand in for computers
  ([`scripts/e2e-browser-control.sh`](scripts/e2e-browser-control.sh)): the mouse position, keys in order,
  the wheel, keys from the menu, clipboard text both ways, giving the keyboard back, closing the tab, a
  computer with nobody there, one with an old app (watch only), a technician inside and outside the group,
  and the policy's switch. The agents draw a picture and write down the input; no real screen or keyboard
  was moved.
- Adding a computer with one pasted line, in the core, the Mac app and the Linux app, and a host that comes
  back by itself after the server was away for 40 seconds.
- The Linux app writing and removing its start-up entry.
- RDP and VNC from a headless Chromium, through the image, against two test computers in containers (xrdp and
  TigerVNC): adding them, connecting, typing there, sending clipboard text, a browser without `ImageDecoder`,
  a computer that does not answer and a wrong password ([`scripts/e2e-gateway.sh`](scripts/e2e-gateway.sh)).

**Not tested:**

- Two different computers with the internet between them. Every session so far had both ends on one Mac, in
  containers, or on one LAN.
- The Windows app beyond its first page. CI builds it, installs it and checks that "Add this PC to Remvanta"
  appears. Enrolling, sessions, the device key in the TPM and updating have not been tried on Windows.
- The Linux app on a real desktop (GNOME, KDE), on Wayland, or with a real graphics card.
- The apps moving a real mouse and keyboard by hand, sound heard from real speakers, and a host with two
  screens on macOS or Windows.
- Updates from the real release feed on a Mac and on Windows. Nobody has watched an installed app update itself yet.
- Control from a browser of a real computer: a real screen, a person's mouse and keyboard, a keyboard layout
  other than US, a phone or tablet browser.
- Starting with the computer on a Mac and on Windows. The code is there; nobody has restarted an installed
  0.3.0 and watched it come back. On Linux only the entry file was checked, not a real sign-in.
- A browser reaching a computer through the relay. In the browser test both sides were on one machine and
  connected directly.
- Safari and Firefox, a screen reader, a reverse proxy in front, a passkey on a real device, an Intel Mac.
- RDP to a real Windows PC and VNC to a Mac's Screen Sharing. Only xrdp and TigerVNC on Linux were used.
  Checking the RDP certificate, a Windows domain, and keyboards other than US English were not tried.
- Load, and upgrades between versions.

No independent security review has been done.

## Tech stack

| Part | Technology |
|---|---|
| Server | Go, PostgreSQL 17, coturn, Apache Guacamole's guacd (RDP and VNC) |
| Web console | React, TypeScript, Vite. No interface framework; the console is compiled into the server |
| Shared core | Rust, libwebrtc |
| macOS | SwiftUI and AppKit over the core; capture and video through libwebrtc; Sparkle for updates |
| Windows | WinUI 3 (C#), Windows Graphics Capture, Media Foundation, Direct3D 11 |
| Linux | Qt 6 and QML (C++), PipeWire and the desktop portals, X11 |

## Project structure

```
apps/        console (the web console); macos, linux, windows (the desktop apps)
contracts/   openapi.yaml (API and signaling messages) and vectors/ (signed-message test vectors)
core/        Rust core: crates/protocol, crates/engine, crates/ffi (the C library the apps link), agent
             (a command-line device for tests); core/proof is the Phase 0 test program
server/      Go server: cmd/remvanta, internal/api, internal/secure, internal/console (the built console)
docker/      entrypoint and start script of the image
scripts/     link check, the image smoke test, and the end-to-end tests (console, core, Linux, Linux app)
docs/adr/    recorded decisions
docs/security/  security designs
docs/versions.md  dependency versions in use
Website/     the project website
```

## Build from source

The server needs Go 1.27 and a PostgreSQL 17 database that the tests may wipe:

```bash
cd server && REMVANTA_TEST_DATABASE_URL=postgres://USER:PASSWORD@127.0.0.1:5432/remvanta_test go test ./...
```

The console needs Node.js 26 and pnpm. `pnpm build` also copies the result into the server, so a server built
after it contains the console. A server built without it says so on port 8080 and still serves the API.

```bash
cd apps/console && pnpm install && pnpm test && pnpm build
```

For work on the console, start a server on port 8080 and run `pnpm dev`. The end-to-end test needs Docker and
a built image:

```bash
REMVANTA_E2E_IMAGE=remvanta:test sh scripts/e2e-console.sh
```

The core needs Rust. Its end-to-end test needs Docker, a built image, Go, and on macOS the Screen Recording
permission for the terminal (or `REMVANTA_E2E_PATTERN=1` to send a drawn picture instead):

```bash
cd core && cargo test
```

```bash
sh scripts/e2e-core.sh remvanta:test
```

The macOS app needs Xcode 27, Rust, [XcodeGen](https://github.com/yonaskolb/XcodeGen) and `cargo-about`. This
builds a development copy with its own name ("Remvanta Dev"), its own data folder and no updater:

```bash
apps/macos/build.sh
```

The Linux app builds in a container, from any computer with Docker (see [apps/linux](apps/linux/README.md)):

```bash
apps/linux/build.sh
```

The Windows app needs a Windows PC (see [apps/windows](apps/windows/README.md)). CI builds it; it has never been started.

How the apps and the core talk is in [docs/core-interface.md](docs/core-interface.md).

The Phase 0 screen-capture test program needs a Mac and Rust.

```bash
cd core/proof && cargo run -- --codec h264
```

Then open `http://127.0.0.1:8477/`. Read [its README](core/proof/README.md) first: it has no sign-in and is for
your own computer only.

## Known limitations

- This is a first preview. It has not been used between two real computers over the internet.
- The Windows app has only been seen to open its first page. The Linux app has only run in containers.
- A session to a Windows PC can end at once with a black window. The cause is not known yet; see
  [When a session fails](#when-a-session-fails) for the log file that will tell.
- There is no Mac build for Intel, and no Linux or server build for Arm.
- RDP and VNC: your server sees those sessions. No files, sound or printing. The remote keyboard layout is US
  English. Windows Home has no Remote Desktop service.
- Updates: the Mac app uses Sparkle; the Windows and Linux apps update themselves through the core. On Linux
  the whole path was tested with the AppImage against a local feed and a test key. Updating from the real
  feed is possible from 0.1.1 on, the first release after 0.1.0. The AppImage needs glibc 2.41 or newer (Debian 13,
  Ubuntu 25.04, Fedora 42).
- On Linux, a host in a Wayland session is watch only, and Wayland is untested.
- The apps show one of the other computer's screens at a time, pass clipboard text only (no pictures), send
  single files but no folders, and the remote picture is at most 1920 wide.
- Sound was tested by measuring what arrives: a Linux host played a tone and the test agent on a Mac received
  the same pitch. Nobody has listened to it from an app's speakers yet. A Mac host (needs macOS 14.6) and a
  Windows host record their sound through the same library, and neither was tried. On Linux the host needs
  PulseAudio, or PipeWire with its PulseAudio layer. The browser viewer has no sound.
- Choosing which screen to show was tested with a Linux host that has two screens (X11), from the test
  agent on a Mac and from the Linux app. A Mac host always shares its main screen: the capture library
  gives no list of screens there, and the one Mac this was built on has a single display. A Windows host
  with two screens is written and has never been run. The picker in the macOS app, the Windows app and the
  browser has not been seen with a host that has two screens.
- From a browser: no files and no sound. Tested only in Chromium, against test agents. The browser keeps its
  key in its storage; clearing the site data registers that browser again. With an app older than 0.3.0 on
  the computer, a browser can only watch.
- From a browser, connecting to a computer that runs the app needs the console on HTTPS or localhost.
- "Send keys" has no Ctrl+Alt+Del for a Windows computer: Windows takes that key only from a system
  service, which is planned for 0.4.0.
- A computer that restarted and waits at its sign-in screen cannot be reached until someone signs in there.
  The app starts with the user's session, not with the system. Automatic sign-in is the way around it for now.
- On Windows and Linux the app starts minimized at sign-in, in the taskbar. It has no tray icon yet.
- With nobody there, a computer trusts your server about who is asking
  ([ADR 0013](docs/adr/0013-unattended-trusts-the-server.md)). Someone who takes over the server, or the
  sign-in and second step of a person in a group, can use that group's computers whose switch is on.
- The device key is kept in secure hardware on a Mac (Secure Enclave, tested) and on Windows (TPM, written
  but never run). On Linux it is a file that only your user account can read. Each app shows which.
- Passkeys work only over HTTPS, and have been tested only with a browser's built-in test authenticator.
- A passkey is an extra way to sign in. Owners and admins still set up an authenticator app first.
- Backups are not encrypted. Protect the file yourself.
- Restore replaces everything. There is no way to restore a single user or device.
- The server does not send email. An invitation is a link that you pass on yourself.
- The image is about 455 MB.
- The relay in the image is coturn 4.6.1 from Debian, with Debian's security fixes, not the newest upstream.
- Sign-in attempts are limited in memory, so a restart clears the counters.
- Signaling connections are held in memory by one server process. Running two servers on one database is not
  supported.
- Unattended access works only while the app is running in a signed-in session. The switch in the Mac and
  Linux apps was driven by tests; in the Windows app it has been compiled, not tried.
- A policy can keep the clipboard out of unattended sessions ("Let those sessions use the clipboard", on by
  default). Nobody is at the device in such a session to see its clipboard being read.
- Before a file is received, the app checks that it leaves 256 MB free on the disk. Where the system cannot
  say how much is free, the file is taken anyway.
- The Windows installer is not code signed, so Windows shows a warning when it is installed.
- Hardware video encoding, Retina-resolution capture, Safari and Firefox, and real networks between two machines
  are untested. Every session so far had both ends on one Mac (as two programs, or as containers on it).
- The peer verification design has not had an outside review.

## Security

See [SECURITY.md](SECURITY.md) for how to report a problem privately. The design for how two devices verify each
other is in [docs/security/peer-binding.md](docs/security/peer-binding.md).

Use Remvanta only on computers you own or are authorized to manage.

## Support

Questions and bug reports: [GitHub Issues](https://github.com/Fahed-Alhammadi/Remvanta/issues).

## Contributing

The project is at an early stage and its interfaces are still changing. Open an issue before starting work on a
change, so effort is not wasted. Decisions are recorded in [`docs/adr/`](docs/adr/README.md).

## License

Remvanta is released under the [MIT License](LICENSE).

The server image contains PostgreSQL (PostgreSQL License), coturn (BSD 3-Clause) and tini (MIT). The server
uses pgx (MIT), google/uuid (BSD 3-Clause), golang.org/x/crypto (BSD 3-Clause), coder/websocket (ISC) and
go-webauthn (BSD 3-Clause).
The image also contains guacd from Apache Guacamole (Apache 2.0), which uses FreeRDP (Apache 2.0) and
LibVNCClient (GPL 2.0 or later), from Debian's packages. guacd runs as a separate program next to the server.
The web console uses React (MIT), qrcode-generator (MIT), guacamole-common-js (Apache 2.0) and the Inter
typeface (SIL Open Font License).

It builds on libwebrtc (BSD 3-Clause) through the LiveKit `libwebrtc` crate (Apache 2.0). The Linux app uses
Qt 6 under the LGPL (it loads the system's Qt, it does not carry it). The interface uses the Inter typeface (SIL Open Font License) on the web and on Linux.

© 2026 Fahed Alhammadi. All rights reserved.
