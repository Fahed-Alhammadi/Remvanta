<h1 align="center">
  <a href="https://fahed-alhammadi.github.io/Remvanta/"><img src="docs/assets/header.webp" alt="Remvanta: your devices, anywhere. Your server introduces your browser and your computer, and the screen goes straight between them" width="100%"></a>
</h1>

<p align="center">
  <b>Your own computers, from any browser, through a server you run.</b><br>
  Remvanta is a self-hosted remote desktop: one small server in a Docker container, and one small app on each
  Mac, Windows or Linux computer.
</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/releases/latest"><img src="https://img.shields.io/github/v/release/Fahed-Alhammadi/Remvanta?label=release&color=0063D8" alt="Latest release"></a>
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml"><img src="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/pkgs/container/remvanta"><img src="https://img.shields.io/badge/ghcr.io-remvanta-0063D8" alt="Server image on GHCR"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0063D8" alt="MIT License"></a>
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
computer once. After that you open your server's web page in a browser, choose the computer and use it. The computer always
shows that you are there.

> **Status:** 0.16.0 is a preview for testing. Most of it was tested by scripts on test machines, not by people on their own
> computers, and no independent security review has been done. Do not rely on it for important computers yet.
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
- **Nobody has to be there.** You accept a computer once. From then on it lets you in with nobody to click "Yes", for as long as
  its own switch is on. With the switch off, someone there is asked first.
- **One way in.** Your server's web page, with a second sign-in step. Your computers only call out to the server, and there is
  no password on them that lets somebody in from far.
- **The server does not see the screen.** Between the browser and the computer everything is encrypted from end to end, also
  when it has to pass through your server.
- **One port is enough.** Port 443 at your reverse proxy carries the page and, when nothing else gets through, the whole session.
- **It never hides.** A banner stays on the computer's screen for the whole session, and one click there ends it.

One way in also means that your server must be up: while it is down, none of your computers can be reached.

## Quick start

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
`localhost`: other computers need it too. Then add your first computer:

1. Under **Devices**, choose **Add device**. It gives you the app for the other computer and the address to type there.
2. Install the app on that computer, open it, type the address and choose **Connect**. It shows a code.
3. The computer shows up on the web page. When it shows the same code, choose **Accept**.
   Over plain `http://` the computer then asks once more: choose **Yes, the same code** there, or it is not added.

Now choose **Connect** beside the computer. That needs https, as the note below says.

To reach your computers from outside without a VPN, forward port 443 in your router to the reverse proxy of the note below. From 0.14.0 on no other port is needed. A few
more can help on a slow line, and [apps older than 0.14.0 need one](docs/guides/install.md#ports).

> [!IMPORTANT]
> A browser connects to a computer only when the web page is opened by `https://` (or on `localhost`). Put a
> [reverse proxy](docs/guides/https.md) in front of it, best before you add your computers: they keep the address they were
> added with.
>
> Port 8080 is open on your network, so that you can try Remvanta at once. Plain `http://` is not encrypted: do not forward
> that port from the internet. With HTTPS in place, [close it](docs/guides/https.md).

## Features

### Use a computer from where you are

<img src="docs/assets/reach.png" alt="The web page with the screen of a computer called Den PC, and a bar with files, clipboard, keys, sound and full screen" width="100%">

- Screen, mouse, keyboard and clipboard text from a browser, with nothing to install where you sit
- Each computer in a window of its own, several side by side
- When a computer has several screens, choose which one you see
- Sound, off until you turn it on. This browser remembers the choice for all computers
- When the server was away for a moment, the page connects again by itself
- Text stays sharp on a slow line. [Films there are not smooth](docs/features.md#when-a-session-goes-through-the-server)
- An optional service reaches a Windows or Linux (X11) PC [at its sign-in screen](docs/guides/sign-in-screen.md), after a restart

### Reach its files

<img src="docs/assets/files.png" alt="The window of a computer with its files beside the screen: a folder, a Download button for each file, and buttons to send files or a folder" width="100%">

- Drop files or whole folders on its screen to send them, and look through its disk to download
- You can open what the person signed in there can open, and nothing while the screen is locked
- A switch on each computer keeps files out
- The audit log notes the size of each file and the computer, never its name. When many files come at once, a line can stand for several and says how many

### Add a computer once

<img src="docs/assets/add.png" alt="On the left the app waits to be accepted and shows a code. On the right the web page shows the computer that asks, with the same code and the buttons Reject and Accept" width="100%">

- The app needs only your server's address. No account, no password, no line to copy
- Both screens show the same code, worked out from both keys. Compare it, then accept, also from your phone
- A computer that asks can do and see nothing before you accept it
- **Ready to be reached** says for each computer what is still missing to use it with nobody there

### Decide who gets in

<img src="docs/assets/decide.png" alt="Two windows of the app: a connected computer with its switches for access and for files, and the question shown when someone asks to see it, with Decline and Allow" width="100%">

- Connecting with nobody there needs the computer's own switch and two-step sign-in. The server cannot turn that switch on
- With the switch off, the person at the computer is asked first. If nobody answers, nobody gets in
- An authenticator app, recovery codes, and passkeys, also to confirm that it is you
- More than one person? [Invite them](docs/guides/email-and-account.md) with a private link or by email, change their role, and take their access away again. Groups say what each may do

### Know what happened

<img src="docs/assets/know.png" alt="The audit log: sessions requested, approved, connected and revoked, with the time, the person and the computer" width="100%">

- An audit log of who did what and when, with CSV export. Never what was on a screen
- The web page says why a session ended, and each app keeps a log on its own computer
- A session says which way it goes: "Direct", "Through the relay" or "Through the server (443)"

[**See the full list of features and the known limits**](docs/features.md)

## How it works

```mermaid
flowchart LR
    you(["You<br>any browser"]) -. "sign in, ask" .-> server["<b>Your server</b><br>web page, sign-in, relay"]
    pc["<b>Your computer</b><br>with the app"] -. "connects outward" .-> server
    you == "screen, mouse, keys, files: encrypted, direct when possible" ==> pc
    you -. "else sealed, through the server" .-> server
```

Your computers connect outward to your server and stay connected. When you ask for one, the server checks your rights and tells
the browser and the computer how to reach each other. The session begins through the server at once, and moves to a direct connection when there
is one. When there is none, it stays with the server, which passes on what it cannot read. The server knows who connected to which computer, when and for
how long, and keeps that in the audit log.

With nobody at the computer, it trusts your server about who is asking. Your browser also runs the page that your server
sends. Someone who takes over the server could misuse both, so protect it well.

Apart from your own server, the app contacts only GitHub on its own: at its start and once a day it looks for a new version and downloads it. A switch
in Settings turns that off for the app. The optional service on a Windows or Linux PC looks at its start and every ten minutes, whatever that switch says.

## Updating

```bash
docker compose pull && docker compose up -d
```

Look at [What's new](CHANGELOG.md) first: an entry says "Before you update" when you have to do something. Update the server first,
then the apps. The server makes a backup before it changes its database. The app looks for updates once a day, checks their signature and tries a new version before it installs it. [More about updates](docs/guides/updating-and-backup.md#updating)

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
| [HTTPS with a reverse proxy](docs/guides/https.md) | Caddy, nginx, Nginx Proxy Manager, what a proxy must let through, your own certificate |
| [Adding and using your computers](docs/guides/computers.md) | The app for each system, accepting a computer that asks, files and sound |
| [Your account, other people and email](docs/guides/email-and-account.md) | Your profile, inviting people, a mail server, a forgotten password |
| [At the sign-in screen](docs/guides/sign-in-screen.md) | The service for Windows and Linux, and what a Mac can do |
| [Updating, backup and restore](docs/guides/updating-and-backup.md) | Keeping it current and safe, going back, and a lost password |
| [When a session fails](docs/guides/when-a-session-fails.md) | Where the log is, and which one helps |
| [Features and limits](docs/features.md) · [What has been tested](docs/tested.md) | The full lists, said plainly |

## Screenshots

<details>
<summary><b>Show more of Remvanta</b></summary>
<br>

| | |
| --- | --- |
| ![The Devices page with five computers, their status and a Connect button each](screenshots/web/03-devices.png) | ![Ready to be reached: what each computer still lacks](screenshots/web/19-ready.png) |
| ![The Overview page: computers online and offline, open sessions and the server's health](screenshots/web/02-overview.png) | ![Settings with daily backups and the list of backup files](screenshots/web/11-settings.png) |
| ![The first page of the app, which asks for the server's address](screenshots/desktop/linux/01-first-page.png) | ![A Linux sign-in screen seen from another computer, with the banner on top](screenshots/desktop/linux/08-service-sign-in-screen.png) |

</details>

The pictures show version 0.16.0 (the Linux sign-in screen 0.15.0), with simulated devices and test computers. [More screenshots](docs/screenshots.md)

## Development

The server is written in Go, the web page in React and TypeScript, the core and the app in Rust with Tauri. The server image
builds with `docker build -t remvanta:test .`. [CONTRIBUTING.md](CONTRIBUTING.md) has the setup, the checks and a map of the
code. Remvanta stands on libwebrtc, LiveKit's Rust crate for it, OpenH264, Opus, coturn, PostgreSQL and Tauri. Thank you.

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
