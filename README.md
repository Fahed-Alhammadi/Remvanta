<p align="center"><img src="Website/favicon.svg" alt="" width="88"></p>

<h1 align="center">Remvanta</h1>

<p align="center"><strong>Your devices. Anywhere.</strong><br>Self-hosted remote desktop that asks first: you run the server, the host approves the session.</p>

<p align="center">
  <a href="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml"><img src="https://github.com/Fahed-Alhammadi/Remvanta/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/release-none%20yet-4B5563" alt="No release yet"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-171B22" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://fahed-alhammadi.github.io/Remvanta/">Website</a> ·
  <a href="#status">Status</a> ·
  <a href="#planned-features">Features</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="SECURITY.md">Security</a>
</p>

Remvanta is a remote desktop system you host yourself. A small server signs people in and introduces two
computers to each other; the screen and input then travel between the two computers, encrypted, directly when
the networks allow it and through your own relay when they do not.

> **Status:** in development, before the first release. The server runs, including sessions and the relay, but
> there is no web console and no desktop app yet, so nobody can use it to see a screen. No image is published. There are no screenshots
> because no interface exists yet. See [Status](#status) for exactly what exists and what has been tested.

## Why Remvanta

- **You run it.** One Docker container on your own server. Nothing reports to a vendor.
- **Consent first.** The person at the host sees who is asking and approves view, control, clipboard, files and
  audio separately. A visible indicator and a Stop button stay on screen for the whole session.
- **No open desktop port.** Hosts connect outward only. There is no reusable remote-access password.
- **Standard encryption.** WebRTC with DTLS-SRTP, plus device keys so two enrolled computers can check each other
  and not only trust the server.
- **Honest labels.** The app says "Device verified" only when a device was verified, and says "Relay" when a
  session is relayed.

## Contents

- [Status](#status)
- [Planned features](#planned-features)
- [How it works](#how-it-works)
- [Run the server (development build)](#run-the-server-development-build)
- [Configuration](#configuration)
- [Docker secrets](#docker-secrets)
- [Backup](#backup)
- [Ports](#ports)
- [Tech stack](#tech-stack)
- [Project structure](#project-structure)
- [Build from source](#build-from-source)
- [Known limitations](#known-limitations)
- [Security](#security)
- [Support](#support)
- [Contributing](#contributing)
- [License](#license)

## Status

| Phase | Content | State |
|---|---|---|
| 0 | Foundations, decisions, WebRTC proof | Done |
| 1 | Server and web console | In progress: parts A and B of four are done |
| 2 | Shared core and the macOS app | Not started |
| 3 | Windows app, then Linux app | Not started |
| 4 | Monitors, clipboard, files, audio, unattended access, browser viewer | Not started |
| 5 | Hardening and first release | Not started |

What has actually been run so far: a test program ([`core/proof`](core/proof/)) captured a Mac's screen with
libwebrtc and showed it in a browser on the same Mac, with H.264 and VP8, directly and through a coturn relay
over UDP and TCP. The details, and what that test did not show, are in
[decision record 0004](docs/adr/0004-libwebrtc-source.md).

Phase 1, part A, the server's foundation:

- Done and tested: sign-in with a password, TOTP and recovery codes; forced two-step setup for owners and
  admins; users, invitations and roles; groups and members; policies; device enrollment with proof of the
  device key; device sign-in and heartbeat; the audit log and its CSV export; the single container.
- How it was tested: 25 automated tests against a real PostgreSQL, each response checked against
  [`contracts/openapi.yaml`](contracts/openapi.yaml), and a smoke test of the image with the hardened flags
  ([`scripts/smoke.sh`](scripts/smoke.sh)). Both ran on one Mac. CI has not run, because the repository is not
  on GitHub yet.
- Not built yet: the web console (part C), passkeys, settings, retention and restore (part D).

Phase 1, part B, sessions:

- Done and tested: asking for a session from an enrolled app, approval by the host with a subset of what was
  asked, the signed grant, signaling over a WebSocket, leases, short-lived relay credentials, every timeout,
  and ending live sessions at once when a device is revoked, a user is disabled, a policy or a group's members
  change, or an admin ends them.
- How it was tested: the test suite grew to 34 tests. The session tests use real WebSocket connections and two
  simulated apps, and check every message the server sends against the contract. The image's smoke test now
  sends traffic through the relay with credentials the server issues, and checks a wrong password is refused.
- What the simulated apps do not prove: no real WebRTC connection has gone through this server yet. That needs
  the apps (Phase 2). The server only passes the setup messages on.
- Not built yet: unattended sessions and the browser viewer (Phase 4), relay over TLS on port 5349.
- Not tested: a reverse proxy in front (WebSocket through a proxy included), the relay from another network,
  upgrades between versions, and load.

No independent security review has been done.

## Planned features

For the first release:

- Web console: devices, groups, users and roles, policies, sessions, audit log, settings.
- Desktop app for macOS, Windows and Linux. Each one can be a host and a controller.
- Attended sessions with host approval; unattended access only after a local opt-in on the host, a policy that
  allows it, and MFA on every session.
- View and control, multiple monitors, clipboard text, file transfer, system audio.
- Direct connections where possible, relay as the fallback, and a relay-only option.
- Passkeys, TOTP and recovery codes.
- A browser viewer, for controlling a device without installing the app.

Later: iOS and Android controllers, single sign-on, session recording with consent, Wake-on-LAN, Arabic.

Not planned: remote shell or scripts, hidden monitoring, keystroke logging, credential capture.

## How it works

1. Both computers connect outward to your server over HTTPS and sign in.
2. The controller asks for a session. The host shows the request and the person there approves it.
3. The server tells each side how to reach the other.
4. The two computers connect to each other. If their networks block that, the traffic goes through the relay in
   your server, still encrypted end to end between the two computers.

The server never sees the screen. It knows who connected to which device, when and for how long, and keeps that
in the audit log.

## Run the server (development build)

No image is published yet, so build it yourself. You need Docker.

```bash
docker build -t ghcr.io/fahed-alhammadi/remvanta:latest .
```

```bash
cp .env.example .env
```

Edit `.env`: set `PUID` and `PGID` to the user that should own the data, and choose the owner's username and a
long password. Then:

```bash
docker compose up -d
```

The server answers on port 8080. Without the console there is no page to sign in on yet; the API is described
in [`contracts/openapi.yaml`](contracts/openapi.yaml). The owner must set up two-step sign-in at first sign-in.

The owner's username and password are read once, when the first account is created. Changing them in `.env`
later does nothing.

## Configuration

Two files: [`docker-compose.yaml`](docker-compose.yaml) for ports and the data volume, and `.env` for the
rest. Everything else has a default.

| Variable | Meaning |
|---|---|
| `PUID`, `PGID` | The user and group the server runs as and that own its data. Not 0. |
| `REMVANTA_ADMIN_USERNAME`, `REMVANTA_ADMIN_PASSWORD` | The first owner account. At least 12 characters. |
| `REMVANTA_ORGANIZATION` | Optional. The name people see. Read on first start only. |
| `REMVANTA_PUBLIC_URL` | Optional. The https address people use, when behind a reverse proxy. |
| `REMVANTA_TRUSTED_PROXIES` | Optional. Your proxy's address ranges, so the real client address is used. |
| `REMVANTA_EXTERNAL_IP` | Optional. The server's public address for the relay, when it is behind NAT. |
| `REMVANTA_RELAY_HOST` | Optional. The name apps use for the relay, when it differs from the server's. |

The container creates its own keys on first start, in the data volume. You never supply them.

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

Everything is in the `remvanta-data` volume: the database and the generated keys. Stop the container, copy the
volume, start it again. A backup without the keys cannot read the stored two-step secrets. A built-in backup and
a tested restore come later in Phase 1; until then, treat this as a development build.

## Ports

For the single container:

| Port | Protocol | Purpose | Needed |
|---|---|---|---|
| 8080 | TCP | Console, API and signaling, behind your HTTPS reverse proxy | Always |
| 3478 | UDP and TCP | Helps two computers find each other, and relay | Sessions over the internet |
| 5349 | TCP | Relay over TLS for networks that block UDP | Optional, not built yet |
| 49160 to 49179 | UDP | Relayed sessions | Sessions over the internet |

On a LAN or over a VPN only the first one is needed.

## Tech stack

| Part | Technology |
|---|---|
| Server | Go, PostgreSQL 17, coturn |
| Web console | React, TypeScript |
| Shared core | Rust, libwebrtc |
| macOS | SwiftUI and AppKit, ScreenCaptureKit, VideoToolbox, Metal |
| Windows | WinUI 3 (C#), Windows Graphics Capture, Media Foundation, Direct3D 11 |
| Linux | Qt 6 and QML (C++), PipeWire and the desktop portals, X11 |

## Project structure

```
apps/        console, macos, windows, linux (empty until their phase)
contracts/   openapi.yaml (API and signaling messages) and vectors/ (signed-message test vectors)
core/        Rust core; core/proof is the Phase 0 test program
server/      Go server: cmd/remvanta, internal/api, internal/secure
docker/      entrypoint and start script of the image
scripts/     link check and the image smoke test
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

The screen-capture test program needs a Mac and Rust.

```bash
cd core/proof && cargo run -- --codec h264
```

Then open `http://127.0.0.1:8477/`. Read [its README](core/proof/README.md) first: it has no sign-in and is for
your own computer only.

## Known limitations

- Nothing is released. There is no published image, no web console and no desktop app yet.
- The image is about 455 MB.
- The relay in the image is coturn 4.6.1 from Debian, with Debian's security fixes, not the newest upstream.
- Sign-in attempts are limited in memory, so a restart clears the counters.
- Signaling connections are held in memory by one server process. Running two servers on one database is not
  supported.
- A session can only be started from an enrolled app, and only with the host's approval. Unattended access is
  not built yet.
- The Windows installer will not be code signed, so Windows will show a warning when it is installed.
- Hardware video encoding, Retina-resolution capture, Safari and Firefox, and real networks between two machines
  are untested.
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
uses pgx (MIT), google/uuid (BSD 3-Clause), golang.org/x/crypto (BSD 3-Clause) and coder/websocket (ISC).

It builds on libwebrtc (BSD 3-Clause) through the LiveKit `libwebrtc` crate (Apache 2.0). The Linux app will use
Qt 6 under the LGPL. The interface uses the Inter typeface (SIL Open Font License) on the web and on Linux.

© 2026 Fahed Alhammadi. All rights reserved.
