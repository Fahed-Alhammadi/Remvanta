# Changelog

Newest first. Remvanta has no release yet.

## Unreleased

**Phase 0: project foundations and the WebRTC proof.**

- Added decision records for scope, deployment, licensing, the WebRTC library and peer verification
  (`docs/adr/`).
- Added the peer verification design (`docs/security/peer-binding.md`).
- Added `core/proof`, a test program that captures a Mac screen with libwebrtc and shows it in a browser.
  Seen working on one Mac: H.264 and VP8, direct, and relayed through coturn over UDP and TCP.
