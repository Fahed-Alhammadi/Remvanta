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

> **Status:** 0.7.1 is a preview for testing. New since 0.7.0: direct connections, by address and password and
> without a server. They were tested between Linux computers in containers and with one Windows 11 test
> machine, not yet on Windows Home, over a VPN, or from Mac to Mac. The optional service that makes a PC
> reachable at its sign-in screen was tested by scripts: for Linux (X11 screens) in containers and on one
> small virtual PC with LightDM, for Windows on that test machine, not yet at a real sign-in screen. The desktop app is one app for Mac, Windows and Linux since 0.4.0.
> The app was tested on one Mac, one Windows 11 test machine and one Linux test machine, mostly with test
> programs in place of the other computer, and with both ends of each session on the same network. RDP and
> VNC were tested against Linux test computers only. It has not been used between two real computers over
> the internet, and no independent security review has been done. Do not rely on it for important computers
> yet. See [What has been tested](#what-has-been-tested).

## Why Remvanta

- **You run it.** One Docker container on your own server. Nothing reports to a vendor.
- **Your computers, from any browser.** Add a computer once and put it in a group. Everyone in that group can
  then use it from the console, with nobody there to say yes.
- **Or ask first.** A group's policy, or a switch on the computer itself, makes the person there be asked.
  They see who is asking and approve view, control, clipboard, files and audio separately.
- **Always visible.** A banner with a Stop button stays on the computer's screen for the whole session.
- **No open port unless you want one.** With a server, hosts connect outward only, and there is no reusable
  remote-access password.
- **Or no server at all.** Two computers with the app reach each other by address and password on your own network
  or VPN. Off until you turn it on.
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
- [HTTPS with a reverse proxy](#https-with-a-reverse-proxy)
- [Desktop apps](#desktop-apps)
- [Set a computer up once](#set-a-computer-up-once)
- [Without a server](#without-a-server)
- [A Windows PC at its sign-in screen](#a-windows-pc-at-its-sign-in-screen)
- [A Linux PC at its sign-in screen](#a-linux-pc-at-its-sign-in-screen)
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
- **Without a server.** Type another computer's address and its password into the app. The next time one click is
  enough. macOS, Windows (Home too) and Linux.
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

To connect from a browser to a computer that runs the app, and for any use over the internet, put the server
behind a reverse proxy with HTTPS: see [HTTPS with a reverse proxy](#https-with-a-reverse-proxy).

The image is `ghcr.io/fahed-alhammadi/remvanta`, built for x86-64. The API behind the console is described in
[`contracts/openapi.yaml`](contracts/openapi.yaml).

## HTTPS with a reverse proxy

A browser keeps its key only on an `https://` page. So the console must be opened by an https address before
a browser can connect to a computer that runs the app. The apps, and RDP and VNC from the browser, also work
over plain `http://` on your own network.

Remvanta does not make certificates itself. Put a reverse proxy in front of it:

1. In `docker-compose.yaml`, publish the console to the proxy only, when the proxy runs on the same machine:
   `"127.0.0.1:8080:8080"`. The relay ports stay as they are: sessions do not go through the proxy.
2. In `.env`, say the address people will use, and where the proxy is:

   ```env
   REMVANTA_PUBLIC_URL=https://remote.example.com
   REMVANTA_TRUSTED_PROXIES=172.16.0.0/12
   ```

   `REMVANTA_TRUSTED_PROXIES` is the address the proxy's requests come from, as the container sees it. For a
   proxy on the same machine that is Docker's own network, as above. For a proxy on another machine it is that
   machine's address, for example `192.168.1.5/32`.
3. Point the proxy at port 8080. With [Caddy](https://caddyserver.com) that is the whole file:

   ```
   remote.example.com {
       reverse_proxy 127.0.0.1:8080
   }
   ```

   With nginx, inside the `server` block that has your certificate:

   ```nginx
   location / {
       proxy_pass http://127.0.0.1:8080;
       proxy_http_version 1.1;
       proxy_set_header Host $host;
       proxy_set_header X-Forwarded-Proto $scheme;
       proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
       proxy_set_header Upgrade $http_upgrade;
       proxy_set_header Connection "upgrade";
       proxy_read_timeout 1h;
   }
   ```

   In Nginx Proxy Manager, turn on "Websockets Support" for the host. The sessions and the console's live
   updates need WebSockets, and a connection stays open for as long as a computer is on.
4. Restart Remvanta (`docker compose up -d`) and open the https address.

Things to know:

- **Computers are added with the https address from then on.** The line the console shows names it. Computers
  added before keep the address they were added with, and that keeps working as long as port 8080 is still
  reachable for them.
- **A certificate of your own.** At home without a public name, the certificate often comes from an authority
  you made yourself (Caddy's `tls internal`, mkcert, your router). Then every computer that runs the app, and
  every browser, must trust that authority: add it to the system's certificates on each one. The app trusts
  what its system trusts. A certificate from a public authority such as Let's Encrypt needs nothing.
- **The relay.** Every computer is told to find the relay at the name in `REMVANTA_PUBLIC_URL`, also one
  that reaches the server directly. When the proxy runs on another machine than Remvanta, that name leads to
  the proxy, where no relay is: set the relay address in Settings to the machine Remvanta runs on.
- **Passkeys** are tied to the address. See [Configuration](#configuration).

## Desktop apps

Download from the [latest release](https://github.com/Fahed-Alhammadi/Remvanta/releases/latest).

| System | File | Notes |
|---|---|---|
| macOS 14.6 or newer, Apple silicon | `Remvanta-<version>-macos-arm64.zip` | Signed with a Developer ID and notarized by Apple. Unzip and move to Applications |
| Windows 10 or 11, x64 | `Remvanta-<version>-x64-Setup.exe` | Not code signed, so Windows shows a warning: choose "More info", then "Run anyway". Installs for your user account, no administrator needed |
| Linux, x86-64 | `Remvanta-<version>-x86_64.AppImage` | Needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42). Make it executable, then run it |

It is the same app on all three: one program written in Rust with its pages in a web view
([Tauri](https://tauri.app)). On Windows it uses the system's WebView2 (the installer fetches it when it is
missing), on a Mac the system's WebKit; the AppImage carries its own.

See [Set a computer up once](#set-a-computer-up-once) for what to do in the app.

**Coming from 0.3.0 or older:** on Linux the old app updates itself into the new one. On Windows run the new
installer over it (the old app's updater does this too). On a Mac download the new app once by hand and put
it in place of the old one: the old Mac app's own update feed is no longer published. The computer stays
added, with the same device key. Nothing has to be done at the server.

## Set a computer up once

Do this once at each computer you want to reach. After that nobody needs to be there.

1. In the console, under Devices, choose **Add device**. Download the app for that computer, pick its group
   and choose **Show the line**.
2. On that computer, open Remvanta and paste the line. It holds your server's address and a code that works
   once, for 10 minutes. The computer is added, and its switch "people in this computer's group can connect
   when nobody is here" is turned on. The box for that is ticked and can be cleared first.
3. Give the permissions the system asks for. A Mac needs Screen Recording and Accessibility (System Settings,
   Privacy & Security); the app's "This computer" page shows both, each with an Allow button.
4. Leave the app running. Once the computer is added, the app starts by itself when you sign in to the
   computer (Settings in the app has the switch) and stays in the menu bar or tray without a window. It connects again by itself after the network or the
   server was away.

Then, in the console, open the computer and choose **Connect**.

What to know:

- **Who can connect.** Everyone in the computer's group, with the rights the group gives them, when the
  group's policy allows unattended access. Each person needs two-step sign-in. Turn the policy's switch off,
  or the switch on the computer, and someone there is asked each time.
- **Your server is trusted for this.** With nobody there, the computer lets in whoever your server says is
  signed in and in its group. Keep the server safe: HTTPS, two-step sign-in for everyone, updates. See
  [`docs/adr/0013-unattended-trusts-the-server.md`](docs/adr/0013-unattended-trusts-the-server.md).
- **After a restart, someone must be signed in, except on a PC with the service.** The app runs in a
  signed-in desktop session. A Mac that restarts and waits at its login window cannot be reached until
  someone signs in; for a Mac nobody visits, turn on automatic login in its settings. A Windows or Linux PC
  can run the Remvanta service instead: see
  [A Windows PC at its sign-in screen](#a-windows-pc-at-its-sign-in-screen) and
  [A Linux PC at its sign-in screen](#a-linux-pc-at-its-sign-in-screen).
- **Both sides need 0.3.0 or newer.** Update the server first, then the apps. A computer with an older app
  can only be watched from a browser.
- **Updates with nobody there.** A computer whose group may use it when nobody is here installs a new
  version of the app by itself, when nobody is connected. See [Updating](#updating).

## Without a server

Two computers that have the Remvanta app can reach each other with no server, no account and no internet, on
your own network or over a VPN such as WireGuard or Tailscale.

1. Install the app on both. On the first page choose **Use without a server**.
2. On the computer you want to reach, open **This computer** and turn on **Direct connections**. Set its password:
   the app suggests one. It is shown only now, so write it down. On Windows an administrator is asked
   once, to let other computers through the firewall.
3. On the other computer, open **Computers**, type the address that the first one shows (for example
   `192.168.1.20`), and then its password.

From then on the two know each other and **Connect** is enough. The session is the same as with a server: view and
control, clipboard text, files, sound, choosing a screen.

<p align="center">
  <img src="screenshots/desktop/linux/09-direct-this-computer.png" width="430" alt="The page This computer with direct connections on: the address, the password that is set, and the port">
  <img src="screenshots/desktop/linux/10-direct-computers.png" width="430" alt="The page Computers with a field for an address and one saved computer with its Connect button">
</p>

What to know:

- **Nobody is asked** at the computer you reach. The banner with Stop shows while you are connected. Who has the
  password controls the computer, so use a strong one. There is no second sign-in step.
- **It listens on every network the computer joins**, also a hotel's or a cafe's. Addresses on the internet are refused.
  After 5 wrong passwords an address waits 15 minutes. Turn the switch off on a laptop you travel with, if you do not
  need it. Never forward the port (47820, TCP) from your router; use a VPN.
- **Take access back** on the computer itself: remove one computer from its list, or change the password, which also
  removes all of them. A lost laptop has to be removed on each computer it connected to.
- **A server does not see these connections.** A computer can be on a server and take direct connections as
  well. The console then may show it as free while someone uses it directly.
- **At the sign-in screen**, on Windows and on Linux with X11: choose **Set up the service** on the same page. The
  service takes over the password and the list. If it was set up in another way, the page offers to move them. After that each change needs an administrator. If you remove the service
  later, turn direct connections on again in the app.
- **Linux** can be reached only with an X11 desktop. With Wayland the switch is not offered. Any Linux desktop can
  connect to others.
- How it works and what was turned down: [`docs/adr/0018-direct-connection.md`](docs/adr/0018-direct-connection.md).

## A Windows PC at its sign-in screen

Optional, Windows only, new in 0.5.0. The Remvanta service starts with Windows, before anyone
signs in. With it a PC is reachable after a restart, at the sign-in screen and while it is locked, and
Ctrl+Alt+Del from "Send keys" works.

Set it up in one of three ways. Each needs an administrator of the PC once.

- **A new PC:** in the installer, tick "Also reach this PC at its sign-in screen and while it is locked" and
  paste the line from the console. Without a person: `Remvanta-<version>-x64-Setup.exe /S /SERVICE /LINE=<line>`.
- **A PC the app has already added:** open Remvanta on it, go to "This computer" and choose
  **Set up the service**. Windows asks for an administrator. The PC keeps its name and its group. The app
  there stays added too, under the PC's name with "(app)" after it, so you can still connect to other
  computers from that PC. Nobody connects to that entry.
- **By hand**, in a terminal opened as administrator: `Remvanta.exe service-setup <line>`.

<p align="center">
  <img src="screenshots/desktop/windows/01-service-this-pc.png" width="520" alt="The Remvanta app on a Windows PC that the service shares: the PC's name, the server it is connected to, its verification code, the service's version, and the switch for connecting when nobody is here">
</p>

The picture is from a test PC, added to a test server.

What to know:

- The app's "This computer" page shows the service's state and the switch "people in this PC's group
  connect when nobody is here". Changing it needs an administrator. In a terminal:
  `remvanta service-unattended on` or `off`.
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
- Uninstalling Remvanta removes the service. By hand: `remvanta service-uninstall` as administrator.
- The service runs as the system, and so does the part of it that shows the screen. Someone who may connect
  to the PC can therefore answer Windows' administrator questions on it. Put only people you trust with
  the whole PC in its group. See [`docs/adr/0016-system-service-on-windows.md`](docs/adr/0016-system-service-on-windows.md).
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

- **A new PC**, in a terminal, with the line from the console:
  `sudo ./Remvanta-<version>-x86_64.AppImage service-setup '<line>'`. Add a name in quotes after the line
  to choose the PC's name.
- **A PC the app has already added:** open Remvanta on it, go to "This computer" and choose
  **Set up the service**. The system asks for an administrator's password. The PC keeps its name and its
  group, and the app stays added under the PC's name with "(app)" after it, as on Windows.

<p align="center">
  <img src="screenshots/desktop/linux/08-service-sign-in-screen.png" width="620" alt="A Linux PC's sign-in screen as another computer sees it through Remvanta, with the banner at the top that says who is connected and that a click ends it">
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
  [`docs/adr/0017-system-service-on-linux.md`](docs/adr/0017-system-service-on-linux.md).
- With GNOME's sign-in screen on X11, signing in moves to another screen, so the connection ends there.
  Connect again to reach the desktop. With LightDM the same connection carries on.
- Tested by scripts with development builds: in containers, and on one small virtual PC (Debian 13, LightDM,
  Xfce) where the sign-in screen was seen, the password typed from far, the PC restarted and the service
  updated. Not tested: GNOME, KDE, Wayland of any kind, a lock screen, other distributions, and the app's
  buttons that lead to the administrator's password.

## A Mac at its login window

Not possible yet. A Mac needs its person signed in and the app running. For a Mac nobody visits, turn on
automatic login in System Settings (it is not offered while FileVault is on). What it would take is written
in [`docs/adr/0017-system-service-on-linux.md`](docs/adr/0017-system-service-on-linux.md).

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

**Desktop app:** it looks for a new version once a day, downloads it in the background and checks its
signature. Then:

- At a computer someone sits at, it offers "Restart to update" and waits. It does not restart by itself.
- A computer that may be used when nobody is here installs the version by itself, when nobody is connected
  or asking, and starts again without a window. Otherwise such a computer would never update. Settings has
  the switch "Install updates without asking"; it follows "connect when nobody is here" until you change it.
  A version that failed to install this way is not tried alone again
  ([ADR 0015](docs/adr/0015-updates-installed-with-nobody-asked.md)).

Settings also has a switch for automatic updates, and "Check for updates" always works. A copy that cannot
replace itself (not an AppImage, not installed with the installer) only links to the release page. If a new
version is broken, nothing goes back to the old one by itself: install the older release by hand.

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

A computer that takes [direct connections](#without-a-server) listens on port 47820 (TCP) itself. That is on the
computer, not on the server, and it is not to be forwarded from the internet.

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

The desktop app, a development build on a virtual screen in a Linux container. The other computer is a
test program that sends a drawn picture, not a real screen. The app looks the same on a Mac and on Windows.

| | |
|---|---|
| ![The first page of the app, where the line from the console is pasted](screenshots/desktop/linux/01-first-page.png) | ![The list of computers with Connect and View only](screenshots/desktop/linux/02-computers.png) |
| ![A session window showing the other computer's screen](screenshots/desktop/linux/03-session.png) | ![This computer: its name, the switch for connecting when nobody is here, and its key](screenshots/desktop/linux/04-this-computer.png) |
| ![The question a computer shows when someone asks to connect and its switch is off](screenshots/desktop/linux/05-request.png) | ![Settings with the update switches](screenshots/desktop/linux/06-settings.png) |

On a Mac:

![The first page of the app on a Mac](screenshots/desktop/macos/01-first-page.png)

There are no Windows screenshots yet.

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
- A Mac controlling a Linux host with two screens ([`scripts/e2e-linux.sh`](scripts/e2e-linux.sh)).
- The desktop app on Linux, on a virtual screen, driven like a person (the test reads the window's text and
  moves the mouse to its buttons), in both roles: adding the computer with one pasted line, the question
  and the banner, sign-in, the list, a session with mouse, keys, clipboard and a file, Settings, Account,
  About, the start-up entry, the tray, and updates ([`scripts/e2e-desktop.sh`](scripts/e2e-desktop.sh)).
- The Linux service: in containers ([`scripts/e2e-linux-service.sh`](scripts/e2e-linux-service.sh): hand-over,
  control with nobody asked, banner, question, clipboard, files, a pretend screen of a normal user), and on
  a small virtual PC with a real sign-in screen ([`scripts/e2e-linux-pc.sh`](scripts/e2e-linux-pc.sh), by
  hand before a release: set up from the AppImage, sign-in screen, password typed from far, restart, update,
  removal).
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
- A restore that is interrupted at each step of replacing the data, then finished or undone at the next start.
- The AppImage on a machine without a web view of its own, and an update from one version to the next,
  against a local feed with a test key, with and without a person pressing the button
  ([`scripts/e2e-appimage.sh`](scripts/e2e-appimage.sh)).
- Control from a headless Chromium, through the image, against three test agents that stand in for computers
  ([`scripts/e2e-browser-control.sh`](scripts/e2e-browser-control.sh)): the mouse position, keys in order,
  the wheel, keys from the menu, clipboard text both ways, giving the keyboard back, closing the tab, a
  computer with nobody there, one with an old app (watch only), a technician inside and outside the group,
  and the policy's switch. The agents draw a picture and write down the input; no real screen or keyboard
  was moved.
- A host that comes back by itself after the server was away for 40 seconds.
- RDP and VNC from a headless Chromium, through the image, against two test computers in containers (xrdp and
  TigerVNC): adding them, connecting, typing there, sending clipboard text, a browser without `ImageDecoder`,
  a computer that does not answer and a wrong password ([`scripts/e2e-gateway.sh`](scripts/e2e-gateway.sh)).

- Direct connections with no server ([`scripts/e2e-direct.sh`](scripts/e2e-direct.sh),
  [`scripts/e2e-direct-app.sh`](scripts/e2e-direct-app.sh)): between Linux computers in containers, with the test agent and
  with the app used by mouse and keyboard as either end; wrong passwords, a removed computer, another computer at
  the same address, a network that is cut. The Windows service was reached this way from another machine through
  Windows' own firewall. By hand, the app on that PC was used as either end and the app on one Mac as the near end,
  each with a Linux test program on the other side.

**Not tested:**

- Direct connections between two real computers of a person, on Windows Home, over a VPN, and from Mac to Mac. The
  administrator's question that opens the Windows firewall for the app was not answered by a person yet.
- Two different computers with the internet between them. Every session so far had both ends on one Mac, in
  containers, or on one LAN.
- On Windows: the tray, starting with Windows, files, the clipboard and sound, and a session with an
  installed release copy (the sessions there used a development copy). A PC that the 0.3.0 app added with
  a TPM key was not moved over as a whole; the key part was tested alone.
- On a Mac: being controlled through the new app, the permission buttons pressed by a person, starting at
  sign-in, and an installed 0.3.0 app updating itself into the new one. The first real release will show
  the last one. If it fails, the old app stays and the new one is downloaded by hand; the Mac stays added.
- The app on a real Linux desktop (GNOME, KDE), on Wayland, or with a real graphics card.
- A new version that is broken. Nothing rolls back by itself.
- The app moving a real mouse and keyboard by hand, sound heard from real speakers, and a host with two
  screens on macOS or Windows.
- Updates from the real release feed. Every update so far came from a test feed with a test key.
- Control from a browser of a real computer: a real screen, a person's mouse and keyboard, a keyboard layout
  other than US, a phone or tablet browser.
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

## Tech stack

| Part | Technology |
|---|---|
| Server | Go, PostgreSQL 17, coturn, Apache Guacamole's guacd (RDP and VNC) |
| Web console | React, TypeScript, Vite. No interface framework; the console is compiled into the server |
| Shared core | Rust, libwebrtc |
| Desktop app | One app for Mac, Windows and Linux: Tauri 2 (Rust) around the core, pages in React and TypeScript drawn by the system's web view, the picture drawn with WebGL. Tauri's updater. A small Swift part on a Mac (Secure Enclave, login item) |

## Project structure

```
apps/        console (the web console); desktop (the app for Mac, Windows and Linux)
contracts/   openapi.yaml (API and signaling messages) and vectors/ (signed-message test vectors)
core/        Rust core: crates/protocol, crates/engine, agent (a command-line device for tests);
             core/proof is the Phase 0 test program
server/      Go server: cmd/remvanta, internal/api, internal/secure, internal/console (the built console)
docker/      entrypoint and start script of the image
scripts/     link check, the image smoke test, and the end-to-end tests (console, core, browser, desktop app)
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

The desktop app is in `apps/desktop`. A debug build is a development copy with its own name
("Remvanta Dev") and its own data folder, and it never registers itself to start with the computer.

On Linux it builds in a container, from any computer with Docker. `check` also runs its tests:

```bash
apps/desktop/build.sh check
```

On a Mac it needs Xcode's command line tools, Rust, Node.js with pnpm and `cargo-about`:

```bash
apps/desktop/build-mac.sh
```

On Windows it needs Rust (MSVC), Node.js with pnpm, `cargo-about` and NSIS, in PowerShell 7:

```
apps\desktop\build.ps1 -Configuration Debug
```

Its end-to-end test runs in containers and needs the server image and the test agent (`core/build.sh`):

```bash
sh scripts/e2e-desktop.sh remvanta:test
```

How the app and the core talk is in [docs/core-interface.md](docs/core-interface.md).

The Phase 0 screen-capture test program needs a Mac and Rust.

```bash
cd core/proof && cargo run -- --codec h264
```

Then open `http://127.0.0.1:8477/`. Read [its README](core/proof/README.md) first: it has no sign-in and is for
your own computer only.

## Known limitations

- This is a first preview. It has not been used between two real computers over the internet.
- On Windows the app was tried on one test machine only. On Linux it has only run in containers.
- On Windows, the first time someone connects, Windows' firewall asks whether Remvanta may be reached from
  the network. On the test network the session worked with that question unanswered and after Cancel, but
  nobody is there to answer it on a far PC, and other networks may differ.
- A session to a Windows PC can end at once with a black window. The cause is not known yet; see
  [When a session fails](#when-a-session-fails) for the log file that will tell.
- There is no Mac build for Intel, and no Linux or server build for Arm.
- RDP and VNC: your server sees those sessions. No files, sound or printing. The remote keyboard layout is US
  English. Windows Home has no Remote Desktop service.
- Updates were tested against a test feed on all three systems, never from the real release feed. A broken
  version is not rolled back. The AppImage needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42).
- On Linux, a host in a Wayland session is watch only, and Wayland is untested.
- The apps show one of the other computer's screens at a time, pass clipboard text only (no pictures), send
  single files but no folders, and the remote picture is at most 1920 wide.
- Sound was tested by measuring what arrives: a Linux host played a tone and the test agent on a Mac received
  the same pitch. Nobody has listened to it from an app's speakers yet. A Mac host (needs macOS 14.6) and a
  Windows host record their sound through the same library, and neither was tried. On Linux the host needs
  PulseAudio, or PipeWire with its PulseAudio layer. The browser viewer has no sound.
- Choosing which screen to show was tested with a Linux host that has two screens (X11), from the test
  agent on a Mac. A Mac host always shares its main screen: the capture library
  gives no list of screens there, and the one Mac this was built on has a single display. A Windows host
  with two screens is written and has never been run. The picker in the app and in the browser has not
  been seen with a host that has two screens.
- From a browser: no files and no sound. Tested only in Chromium, against test agents. The browser keeps its
  key in its storage; clearing the site data registers that browser again. With an app older than 0.3.0 on
  the computer, a browser can only watch.
- From a browser, connecting to a computer that runs the app needs the console on HTTPS or localhost.
  Remvanta makes no certificate itself: see [HTTPS with a reverse proxy](#https-with-a-reverse-proxy).
- "Send keys" has Ctrl+Alt+Del for a Windows computer only when the Remvanta service runs there. Windows
  takes that key only from a system service.
- A Mac that restarted and waits at its login window cannot be reached until someone signs in there.
  Automatic login is the way around it. A Windows or Linux PC can run the service.
- The Linux service shares X11 screens only, not Wayland, and sends no sound. The packaged app needs the
  system's sound library (`libasound2`), which desktops have.
- The Windows service is new: a real sign-in screen, a lock screen and typing a password there were not
  tested. It has no way back to an older version when a new one does not start.
- Started at sign-in, the app shows no window and sits in the tray or menu bar. A Linux desktop without a
  tray shows nothing then; start the app again to get its window.
- With nobody there, a computer trusts your server about who is asking
  ([ADR 0013](docs/adr/0013-unattended-trusts-the-server.md)). Someone who takes over the server, or the
  sign-in and second step of a person in a group, can use that group's computers whose switch is on.
- The device key is kept in secure hardware on a Mac (Secure Enclave) and on Windows (TPM), both tested on
  one machine each. On Linux, and on a PC without a TPM, it is a file that only your user account can read.
  The app shows which.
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
- Unattended access works only while the app is running in a signed-in session. Its switch was driven by
  tests on Linux and on a Mac, not on Windows.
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

It builds on libwebrtc (BSD 3-Clause) through the LiveKit `libwebrtc` crate (Apache 2.0). The desktop app is
built with Tauri (MIT or Apache 2.0) and React (MIT). Its AppImage carries WebKitGTK and GTK (LGPL) and the
libraries they need; on Windows and on a Mac it uses the system's web view. About, Third-party licenses in
the app lists everything inside it. The interface uses the Inter typeface (SIL Open Font License).

© 2026 Fahed Alhammadi. All rights reserved.
