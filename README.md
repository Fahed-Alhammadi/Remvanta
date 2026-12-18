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

> **Status:** in development, before the first release. There is nothing to install yet, and no screenshots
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
| 1 | Server and web console | Not started |
| 2 | Shared core and the macOS app | Not started |
| 3 | Windows app, then Linux app | Not started |
| 4 | Monitors, clipboard, files, audio, unattended access, browser viewer | Not started |
| 5 | Hardening and first release | Not started |

What has actually been run so far: a test program ([`core/proof`](core/proof/)) captured a Mac's screen with
libwebrtc and showed it in a browser on the same Mac, with H.264 and VP8, directly and through a coturn relay
over UDP and TCP. Nothing else is implemented. The details, and what that test did not show, are in
[decision record 0004](docs/adr/0004-libwebrtc-source.md).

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

## Ports

Planned for the single container:

| Port | Protocol | Purpose | Needed |
|---|---|---|---|
| 8080 | TCP | Console, API and signaling, behind your HTTPS reverse proxy | Always |
| 3478 | UDP and TCP | Helps two computers find each other, and relay | Sessions over the internet |
| 5349 | TCP | Relay over TLS for networks that block UDP | Optional |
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
core/        Rust core; core/proof is the Phase 0 test program
server/      Go server (empty until Phase 1)
docs/adr/    recorded decisions
docs/security/  security designs
docs/versions.md  dependency versions in use
Website/     the project website
```

## Build from source

Only the test program can be built today. It needs a Mac and Rust.

```bash
cd core/proof && cargo run -- --codec h264
```

Then open `http://127.0.0.1:8477/`. Read [its README](core/proof/README.md) first: it has no sign-in and is for
your own computer only.

## Known limitations

- Nothing is released. There is no server image and no desktop app yet.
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

It builds on libwebrtc (BSD 3-Clause) through the LiveKit `libwebrtc` crate (Apache 2.0). The Linux app will use
Qt 6 under the LGPL. The interface uses the Inter typeface (SIL Open Font License) on the web and on Linux.

© 2026 Fahed Alhammadi. All rights reserved.
