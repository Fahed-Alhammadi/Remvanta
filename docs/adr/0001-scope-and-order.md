# 0001: Scope and order of the first release

Date: 2026-12-18. Status: accepted by the owner.

## Decision

- The priorities are the Docker Compose server and the desktop apps.
- The stack stays as the kit specifies: Go server, PostgreSQL, coturn, React console, Rust core on libwebrtc,
  SwiftUI and AppKit on macOS, WinUI 3 on Windows, Qt6/QML on Linux.
- macOS is the first desktop platform, then Windows, then Linux.
- The iOS and Android controllers move out of 1.0 to a later release.
- The browser viewer stays in 1.0 and is built after the desktop apps.

## Why

One person is building this. macOS can be built and tested on the development machine. The mobile apps are
controllers only and do not block anything else.

## Effect on the kit

The kit's product document lists iOS and Android in release 1.0, and the kit's delivery document puts mobile
viewers in milestone 3. Both are superseded by this record. Acceptance scenario OS-04 and the M01 to M05 screens
are deferred.

## Phases

0. Foundations and the libwebrtc proof.
1. Server and web console.
2. Rust core and the macOS app.
3. Windows, then Linux.
4. Monitors, clipboard, files, audio, unattended access, browser viewer.
5. Hardening and release.
