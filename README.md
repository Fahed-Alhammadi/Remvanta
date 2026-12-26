<h1 align="center">
  <a href="https://fahed-alhammadi.github.io/Remvanta/"><img src="docs/assets/header.png" alt="Remvanta: your devices, anywhere. Your server introduces two computers, and the screen goes straight between them" width="100%"></a>
</h1>

<p align="center">
  <b>Your own computers, from any browser, through a server you run.</b><br>
  Remvanta is a self-hosted remote desktop: a small server in one Docker container, and one app for Mac, Windows and Linux.
</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/releases/latest"><img src="https://img.shields.io/github/v/release/Fahed-Alhammadi/Remvanta?label=release&color=171B22" alt="Latest release"></a>
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml"><img src="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/pkgs/container/remvanta"><img src="https://img.shields.io/badge/ghcr.io-remvanta-171B22" alt="Server image on GHCR"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-171B22" alt="MIT License"></a>
</p>

<p align="center">
  <a href="#quick-start"><b>Quick start</b></a> ·
  <a href="https://fahed-alhammadi.github.io/Remvanta/">Website</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="SUPPORT.md">Get help</a>
</p>

---

You have a few computers: one in the study, one at the office, a Linux box in a cupboard. You want to use them from
wherever you are, without walking over to click "Accept", and without a company in the middle. With Remvanta you add each
computer once. After that you open it from a browser or from the app, and a computer with the app always shows
that you are there.

> **Status:** 0.10.0 is a preview for testing. One person has used it between two real computers over the internet, for
> about ten minutes, and no independent security review has been done. Do not rely on it for important computers yet.
> [What has been tested](docs/tested.md) says exactly what was tried and what was not.

## Contents

- [Why Remvanta](#why-remvanta)
- [Quick start](#quick-start)
- [Features](#features)
- [How it works](#how-it-works)
- [Updating](#updating) and [backup](#backup-and-restore)
- [Documentation](#documentation)
- [Screenshots](#screenshots)
- [Development](#development)
- [Security](#security), [support](#support), [contributing](#contributing) and [license](#license)

## Why Remvanta

- **You run it.** The server is one container on your own machine. Nothing reports to a vendor.
- **Nobody has to be there, or somebody is asked.** For a computer with the app on your server, its group's policy and a
  switch on the computer itself decide which.
- **The server does not see the screen.** Between a browser or an app and a computer with the app, the picture is encrypted
  from end to end, also when it has to pass through your relay.
- **It never hides.** On a computer with the app, a banner stays on the screen for the whole session, and one click there
  ends it. A computer reached by RDP or VNC shows no banner, because nothing of Remvanta runs there.
- **It also works with no server.** Two computers with the app find each other on your own network. A password is all you type.

## Quick start

### With a server

You need a machine with Docker (x86-64) and an authenticator app on your phone. In a new folder:

```bash
curl -fsSLO https://raw.githubusercontent.com/Fahed-Alhammadi/Remvanta/main/docker-compose.yaml
```

```bash
curl -fsSL -o .env https://raw.githubusercontent.com/Fahed-Alhammadi/Remvanta/main/.env.example
```

Open `.env` and set the owner's name, a password of at least 12 characters, and the user (`PUID`, `PGID`) that should own
the data. Then:

```bash
docker compose up -d
```

Open `http://YOUR_SERVER:8080`, sign in, and set up two-step sign-in. Use the server's address on your network, not
`localhost`: other computers need it too. Under **Devices**, choose **Add device**: it gives you the app for the other
computer and the address to type there. The computer then asks to be added; accept it when both screens show the same code.

To reach your computers from outside your home without a VPN, your router also has to forward port 3478 (UDP and TCP) to the
server. [Ports](docs/guides/install.md#ports) explains it.

> [!IMPORTANT]
> A browser connects to a computer with the app only when the console is opened by `https://` (or on `localhost`). Put a
> [reverse proxy](docs/guides/https.md) in front of it. The app itself also works over plain `http://` on your own network.
>
> Port 8080 is open on your network, so that you can try Remvanta at once. Plain `http://` is not encrypted: do not forward
> that port from the internet. With HTTPS in place, [close it](docs/guides/https.md).

### Without a server

[Download the app](https://github.com/Fahed-Alhammadi/Remvanta/releases/latest) on both computers and choose **Use without a
server**. On the computer you want to reach, turn on **Direct connections** and set a password. The other one finds
it on your network: choose **Connect** and type that password. [The guide](docs/guides/without-a-server.md) has the details.

## Features

### Use a computer from where you are

<img src="docs/assets/reach.png" alt="The console in a browser, controlling a computer called Front desk PC, with buttons for keys, text, clipboard and full screen" width="100%">

- Screen, mouse, keyboard and clipboard text from a browser, with nothing to install where you sit
- When a computer has several screens, choose which one you see
- The app adds files and sound
- Computers without the app: by [Remote Desktop or VNC](docs/guides/rdp-vnc.md), through your server
- An optional service reaches a Windows or Linux (X11) PC [at its sign-in screen](docs/guides/sign-in-screen.md), after a restart

### Decide who gets in

<img src="docs/assets/decide.png" alt="Two parts of the app: the switches for sharing a computer, and the question shown when someone asks to see it, with Decline and Allow" width="100%">

- Computers and people are in groups, and a group's policy says what a session may do
- Connecting with nobody there needs the policy, the computer's own switch, and two-step sign-in
- With the policy or that switch off, the person at the computer is asked first. If nobody answers, nobody gets in
- By RDP or VNC nobody is ever asked, so the policy must allow connecting with nobody there
- Passwords with an authenticator app, recovery codes, and passkeys

### Connect without a server

<img src="docs/assets/direct.png" alt="Two parts of the app: direct connections turned on with an address and a password, and a computer that was found on the network with its Connect button" width="100%">

- Computers on your network find each other. Type the password once; after that, one click
- A computer that is on your server too stays one entry. The address is used when the server is away
- On your own network or over a VPN, with no account and no internet
- Off until you turn it on. Addresses on the internet are refused

### Know what happened

<img src="docs/assets/know.png" alt="The audit log: sessions requested, approved, connected and revoked, with the time, the person and the computer" width="100%">

- An audit log of who did what and when, with CSV export. Never what was on a screen
- The console says why a session ended, and each app keeps a log on its own computer
- A session is labelled "Direct" or "Relay", and "Device verified" only when the device was verified

[**See the full list of features and the known limits**](docs/features.md)

## How it works

```mermaid
flowchart LR
    you(["You<br>a browser or the app"]) -. "sign in, ask" .-> server["<b>Your server</b><br>console, sign-in, relay"]
    pc["<b>Your computer</b><br>with the app"] -. "connects outward" .-> server
    you == "screen, mouse, keys: encrypted, direct" ==> pc
    server -- "RDP or VNC" --> other["A computer<br>without the app"]
```

Both computers connect outward to your server and sign in. The server checks the rights and tells each side how to reach the
other. They then connect to each other. When their networks do not allow that, the encrypted traffic goes through the relay in
the same container. The server knows who connected to which computer, when and for how long, and keeps that in the audit
log. A computer reached by RDP or VNC is different: there your server passes the screen on, so it does see it.

With nobody at the computer, it trusts your server about who is asking. A browser also runs the page that your server
sends. Someone who takes over the server could misuse both, so protect it well.

Apart from your own server, the app contacts only GitHub on its own: at its start and once a day it looks for a new version
and downloads it. A switch in Settings turns that off.

## Updating

```bash
docker compose pull && docker compose up -d
```

Look at [What's new](CHANGELOG.md) first: an entry says "Before you update" when you have to do something. The app looks for
updates once a day, checks their signature and tries a new version before it installs it. [More about updates](docs/guides/updating-and-backup.md#updating)

## Backup and restore

The server makes a backup every day and keeps the newest seven on its own disk. Copy one out regularly, and keep the file as
safe as a password:

```bash
docker exec remvanta remvanta backup - > remvanta-backup.tar
```

[How to restore it](docs/guides/updating-and-backup.md#backup)

## Documentation

| Guide | What is in it |
| --- | --- |
| [Installing the server](docs/guides/install.md) | The two files, every setting, Docker secrets, ports |
| [HTTPS with a reverse proxy](docs/guides/https.md) | Caddy, nginx, Nginx Proxy Manager, your own certificate |
| [Adding your computers](docs/guides/computers.md) | The app for each system, and accepting a computer that asks |
| [Without a server](docs/guides/without-a-server.md) | Direct connections by address and password |
| [At the sign-in screen](docs/guides/sign-in-screen.md) | The service for Windows and Linux, and what a Mac can do |
| [RDP and VNC](docs/guides/rdp-vnc.md) | Computers on which nothing is installed |
| [Updating, backup and restore](docs/guides/updating-and-backup.md) | Keeping it current and safe |
| [When a session fails](docs/guides/when-a-session-fails.md) | Where the log is, and which one helps |
| [Features and limits](docs/features.md) · [What has been tested](docs/tested.md) | The full lists, said plainly |

## Screenshots

<details>
<summary><b>Show more of Remvanta</b></summary>
<br>

| | |
| --- | --- |
| ![The Devices page with five computers and their status](screenshots/web/03-devices.png) | ![Creating a policy: what a session may do](screenshots/web/07-policy.png) |
| ![A Linux terminal reached by RDP, shown in the console](screenshots/web/17-rdp-connected.png) | ![Settings with daily backups and the list of backup files](screenshots/web/11-settings.png) |
| ![The first page of the app, which asks for the server's address](screenshots/desktop/linux/01-first-page.png) | ![A Linux sign-in screen seen from another computer, with the banner on top](screenshots/desktop/linux/08-service-sign-in-screen.png) |

</details>

The pictures show version 0.10.0, with simulated devices and test computers. [More screenshots](docs/screenshots.md)

## Development

The server is written in Go, the console in React and TypeScript, the core and the app in Rust with Tauri. The server image
builds with `docker build -t remvanta:test .`. [CONTRIBUTING.md](CONTRIBUTING.md) has the setup, the checks and a map of the
code. Remvanta stands on libwebrtc, LiveKit's Rust crate for it, coturn, PostgreSQL and Apache Guacamole. Thank you.

## Security

Remote control has to be trusted. Found a weak spot? Please
[report it privately](https://github.com/Fahed-Alhammadi/Remvanta/security/advisories/new), not in an issue.
[SECURITY.md](SECURITY.md) says what happens then, and how to run Remvanta safely.

Use Remvanta only on computers you own or are authorized to manage.

## Support

Questions and problems go to [GitHub Issues](https://github.com/Fahed-Alhammadi/Remvanta/issues). [SUPPORT.md](SUPPORT.md) has
a few things to look at first, which often solve it.

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), and please keep to the
[code of conduct](CODE_OF_CONDUCT.md).

## License

Remvanta is free and open source under the [MIT License](LICENSE), and comes without warranty of any kind. The programs,
libraries and fonts it is built with keep [their own licenses](docs/third-party.md).

---

© 2026 Fahed Alhammadi. All rights reserved.
