# 0004: Where libwebrtc comes from

Date: 2026-12-18. Status: accepted for Phase 0 to 2, to be reviewed before 1.0.

## Decision

The Rust core uses the `libwebrtc` crate (0.5.1, with `webrtc-sys` 0.4.1) from the LiveKit Rust SDK. It wraps
Google's libwebrtc and downloads a prebuilt static library for the target when it is built.

## Why

Building libwebrtc from source needs Google's build tools, tens of gigabytes of disk, and a separate build per
system and processor. The crate gives the same library with a Rust interface, on macOS, Windows and Linux, and
it built on the development Mac in under a minute.

## What the proof showed (one Mac, 2026-12-18)

`core/proof` captured the screen and sent it to a Chromium-based browser on the same machine.

| Check | Result |
|---|---|
| H.264, direct | Connected, 1920x1080, about 25 frames a second decoded |
| VP8, direct | Connected, 1920x1080, about 24 frames a second decoded |
| H.264, relay only, TURN over UDP | Connected, both candidates of type relay |
| VP8, relay only, TURN over TCP | Connected, relay reached over TCP |
| Data channel | Opened, message echoed |
| Screen capture | Worked through libwebrtc's own desktop capturer |

Figures are what the browser reported, not the sender's view.

## Not shown yet

- **Hardware encoding.** The crate lists VideoToolbox as available, but with it selected the log still showed
  the OpenH264 software encoder. Whether hardware H.264 can be made to work through this crate is the first
  question of Phase 2.
- **Retina resolution.** Frames arrived at 1920x1080 (screen points). Native pixel capture is untested.
- **Other browsers.** Safari and Firefox were not tried.
- **Two machines and real networks.** Everything ran on one Mac; the relay was on the same machine.
- **Windows and Linux.** Not built there yet.
- **Latency.** Not measured.

## Risks

- The prebuilt library is produced by a third party. Its version is pinned in `Cargo.lock`, but its build is not
  reproduced here. Before 1.0: either build libwebrtc from source in CI, or verify the downloaded archive against
  a recorded checksum.
- The crate exposes the parts LiveKit needs. If the core needs something it does not expose (for example reading
  the DTLS fingerprint directly), the fallback is to parse it from the session description, or to patch
  `webrtc-sys`.
- The kit asks for a stable C interface between the core and the apps. That interface is Remvanta's own and sits
  above this crate, so the crate can be replaced later without changing the apps.
