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

<p align="center"><img src="screenshots/web/02-overview.png" alt="The Remvanta web console: counts of online and offline computers, one active session and the server's health" width="860"></p>

Remvanta is a remote desktop system you host yourself. A small server signs people in and introduces two
computers to each other; the screen and input then travel between the two computers, encrypted, directly when
the networks allow it and through your own relay when they do not.

> **Status:** in development, before the first release. The server and its web console run, including sessions
> and the relay, but there is no desktop app yet, so nobody can use it to see a screen. No image is published.
> The screenshots show the real console with simulated devices. See [Status](#status) for exactly what exists
> and what has been tested.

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
| 1 | Server and web console | Done, not released |
| 2 | Shared core and the macOS app | Built and tested on one Mac, not released |
| 3 | Linux app, then Windows app | Linux: built and tested in containers. Windows: written, never built or run |
| 4 | Monitors, clipboard, files, audio, unattended access, browser viewer | Unattended access, clipboard text and file transfer: built, tested in the server and the core, not yet driven in the apps. Browser viewer (watch only): built, tested with Chromium on one Mac. Choosing a monitor: built, tested with a Linux host that has two screens. Sound: built, tested from a Linux host to the test agent on a Mac, never heard from speakers yet |
| 5 | Hardening and first release | Started: dependency audits are clean. No release work yet |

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
- Relay over TLS on port 5349: built. Tested inside the container with coturn's own test client and a test
  certificate. Not tested: an app using it from a network that blocks everything else.
- Not tested: a reverse proxy in front (WebSocket through a proxy included), the relay from another network,
  upgrades between versions, and load.

Phase 1, part C, the web console:

- Done and tested: sign-in, forced two-step setup with a QR code and recovery codes, accepting an invitation,
  Overview, Devices with search and filters, device details, Groups and members, Sessions (active and
  history, ending a session), Users, Policies, the audit log with filters and CSV export, Settings,
  Account, light and dark appearance, and a phone-sized layout. What each role sees follows the server's rules.
- How it was tested: 11 unit tests, and one end-to-end test that drives a headless Chromium through the whole
  journey against the built image with the hardened flags ([`scripts/e2e-console.sh`](scripts/e2e-console.sh)).
  The test fails if the browser blocks anything under the content security policy. The server suite grew to
  36 tests.
- The devices in that test and in the screenshots are simulated by a small development tool. They enroll,
  stay connected and approve a session like an app would, but they send no screen.
- The console cannot start a session. That needs the desktop apps (Phase 2).
- Not tested: Safari and Firefox, a screen reader, a reverse proxy in front, and lists long enough to need
  more than one page in the browser.

Phase 1, part D, the rest of the server:

- Done and tested: settings that are edited in the console and take effect at once (sign-in limits, session
  lengths, the relay address, how long history is kept, backups); automatic removal of old history; a fresh
  proof of identity before risky changes; passkeys; sign-in for desktop apps through the browser (authorization
  code with PKCE, rotating refresh tokens); idempotency keys; a daily backup, a backup on demand, and restore.
- How it was tested: the server suite is now 43 tests, with a software passkey and a backup that is restored
  into the test database. The smoke test makes a backup in the hardened image, restores it into a second
  server with other data, and signs in. The browser test edits settings, makes a backup, adds a passkey with
  Chromium's virtual authenticator, signs in with it, and plays a desktop app signing in. 15 console unit
  tests.
- Not tested: a passkey on a real device (Touch ID, Windows Hello, a phone or a security key), passkeys in
  Safari and Firefox, a restore from an older version of Remvanta (there is only one version so far), and a
  backup of a large database.
- No desktop app uses the app sign-in yet. The test plays the app's part.

Phase 2, the shared core and the macOS app:

- Done and tested: the Rust core (device key, enrollment, sign-in through the browser, the connection to the
  server, the session rules, peer verification, WebRTC, screen capture, mouse and keyboard) and a native macOS
  app on top of it: add this Mac, sign in, the device list, connect, the remote screen with mouse and keyboard,
  comparing codes, the question on the host with "watch only", the banner with Stop, a menu bar item,
  Settings and About.
- How it was tested: the signed messages against shared test vectors (7 tests), and an end-to-end test with
  two real cores and the server in its image ([`scripts/e2e-core.sh`](scripts/e2e-core.sh)): enrollment,
  sign-in, a real WebRTC session at about 30 pictures a second, direct and through the relay, the first-time
  code on both sides, input arriving in order and released at the end, a view-only session with no input, and
  a device with a changed key being refused. The app itself was run as a development build on the same Mac:
  as the controller against a simulated host, and as the host (view only) against the test controller.
- Everything ran on **one Mac**. Both ends of every session were on the same computer.
- Not tested: two different computers, a real network between them, the app moving a real mouse and keyboard
  (the automated test writes input to a log instead), the Screen Recording and Accessibility prompts on a
  fresh install, updates (there is no release to update from), a signed and notarized build, an Intel Mac,
  VoiceOver, and more than one display.
- Not known: whether video is encoded in hardware, and whether macOS keeps its recording indicator on between
  sessions (see [the core notes](docs/core-interface.md)).
- The device key is made in the Secure Enclave and cannot be copied off the Mac (tested on one Apple silicon
  Mac). A Mac that enrolled before this keeps its key in a file until it is enrolled again. The app shows
  which it is under This Mac.

Phase 3, the Linux and Windows apps:

- **Linux, done and tested in containers:** the core builds on Linux (X11 screen capture, and mouse and
  keyboard through XTEST), and a native Qt 6 app sits on top of it with the same screens as the Mac app.
- How it was tested: [`scripts/e2e-linux.sh`](scripts/e2e-linux.sh) runs a session between two operating
  systems, the Mac as controller and a Linux container with a virtual screen as host. The picture arrived at
  the Linux screen's size, and the pointer, a click and a key press were read back from the Linux X server.
  [`scripts/e2e-linux-app.sh`](scripts/e2e-linux-app.sh) runs the Qt app itself on a virtual screen: as the
  controller (a real pointer move, click and key press in its session window arrive on the other computer),
  and as the host (the question is answered with the keyboard, the banner shows, the other side gets the
  screen, view only, and the banner goes away at the end).
- Linux, not tested: a real desktop such as GNOME or KDE, Wayland, a real graphics card, x86-64 (the test
  machine is Arm), a screen reader, a packaged install. The "computers" were containers on one Mac.
- **Windows, written but never built or run.** The WinUI 3 app and the core's Windows input code were written
  on a Mac. Two checks were possible: the app's C# code compiles against the real Windows App SDK in a .NET
  container, and the input code type-checks for the Windows target. Nothing has been linked or started on
  Windows. See [apps/windows/README.md](apps/windows/README.md) for what to try first.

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
- A browser viewer, for watching a device without installing the app. It is view only and somebody at the
  device always has to say yes.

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

Open `http://localhost:8080` and sign in. The owner must set up two-step sign-in at first sign-in, so have an
authenticator app ready. The API behind the console is described in
[`contracts/openapi.yaml`](contracts/openapi.yaml).

The owner's username and password are read once, when the first account is created. Changing them in `.env`
later does nothing.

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
starts with the data it had and the log says why. The keys that were replaced are kept in the data volume in a
`secrets.before-restore-…` folder. A backup from a newer Remvanta is refused; update the server first.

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

The real console, running in the built image. The devices are simulated, because the desktop apps do not
exist yet.

| | |
|---|---|
| ![The Devices page with five computers and their status](screenshots/web/03-devices.png) | ![One device: its identity, permissions and recent sessions](screenshots/web/05-device.png) |
| ![The Sessions page with one connected session](screenshots/web/06-sessions.png) | ![The audit log](screenshots/web/08-audit.png) |
| ![Creating a policy](screenshots/web/07-policy.png) | ![The Devices page in dark appearance](screenshots/web/09-devices-dark.png) |
| ![Settings: daily backups and the list of backup files](screenshots/web/11-settings.png) | ![The page that asks before a desktop app is signed in](screenshots/web/12-app-sign-in.png) |
| ![Watching a device from the browser. The picture is a drawn test pattern sent by a test agent, not a real screen](screenshots/web/14-watch.png) | ![The Account page with passkeys, browsers that can watch, and signed-in apps](screenshots/web/13-account.png) |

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

There are no Windows screenshots, because the Windows app has never run.

## Tech stack

| Part | Technology |
|---|---|
| Server | Go, PostgreSQL 17, coturn |
| Web console | React, TypeScript, Vite. No interface framework; the console is compiled into the server |
| Shared core | Rust, libwebrtc |
| macOS | SwiftUI and AppKit over the core; capture and video through libwebrtc; Sparkle for updates |
| Windows | WinUI 3 (C#), Windows Graphics Capture, Media Foundation, Direct3D 11 |
| Linux | Qt 6 and QML (C++), PipeWire and the desktop portals, X11 |

## Project structure

```
apps/        console (the web console); macos, linux, windows (the desktop apps; windows is unbuilt)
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

The Windows app needs a Windows PC and has not been built yet (see [apps/windows](apps/windows/README.md)).

How the apps and the core talk is in [docs/core-interface.md](docs/core-interface.md).

The Phase 0 screen-capture test program needs a Mac and Rust.

```bash
cd core/proof && cargo run -- --codec h264
```

Then open `http://127.0.0.1:8477/`. Read [its README](core/proof/README.md) first: it has no sign-in and is for
your own computer only.

## Known limitations

- Nothing is released. There is no published image and no download of any app.
- The Windows app has never been built or run. The Linux app has only run in containers.
- Updates: the Mac app uses Sparkle; the Windows and Linux apps update themselves through the core. On Linux
  the whole path was tested with the AppImage against a local feed and a test key. The real feed has never
  been used, because nothing is released. The Windows installer was only checked for syntax. The AppImage
  needs glibc 2.41 or newer (Debian 13, Ubuntu 25.04, Fedora 42).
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
- Watching from a browser is view only, has been tested only in Chromium on the same Mac as the device, and
  keeps its key in the browser's storage. Clearing the site data means registering that browser again.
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
- A session can only be started from an enrolled app. Unattended access works only from a computer that has
  connected to that host before with someone there allowing it, and only while the app is running in a
  logged-in session (not at the login screen). In the apps it has been compiled, not yet tried by hand.
- A policy can keep the clipboard out of unattended sessions ("Let those sessions use the clipboard", on by
  default). Nobody is at the device in such a session to see its clipboard being read.
- Before a file is received, the app checks that it leaves 256 MB free on the disk. Where the system cannot
  say how much is free, the file is taken anyway.
- The Windows installer will not be code signed, so Windows will show a warning when it is installed.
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
The web console uses React (MIT), qrcode-generator (MIT) and the Inter typeface (SIL Open Font License).

It builds on libwebrtc (BSD 3-Clause) through the LiveKit `libwebrtc` crate (Apache 2.0). The Linux app uses
Qt 6 under the LGPL (it loads the system's Qt, it does not carry it). The interface uses the Inter typeface (SIL Open Font License) on the web and on Linux.

© 2026 Fahed Alhammadi. All rights reserved.
