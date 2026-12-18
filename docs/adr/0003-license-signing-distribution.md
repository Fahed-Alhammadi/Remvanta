# 0003: License, signing and distribution

Date: 2026-12-18. Status: accepted by the owner.

## Decision

- **License:** MIT. The repository is public.
- **Qt:** used under the LGPL with dynamic linking. No commercial Qt license. The Linux packages must ship the
  LGPL notices and allow Qt to be replaced.
- **macOS:** Developer ID signed and notarized; updates through Sparkle 2 with an EdDSA key that belongs to this
  project only.
- **Windows:** no code signing. Windows SmartScreen will warn on install. The README says so. Update packages
  are still signed with the project's own update key and checked before install.
- **Linux:** `.deb` and `.rpm` with signed checksums.
- **Updates:** GitHub Releases is the only download and update source.

## Effect on the kit

The kit's platforms document and the kit's deployment document require Windows Authenticode signing, and acceptance
scenario REL-01 expects a signed lifecycle on every system. For Windows that is replaced by: update signature
verified, installer unsigned and documented.

## Still open

- H.264: the kit lists codec licensing as a release gate. On macOS and Windows the system encoder and decoder
  can be used. A build that bundles a software H.264 encoder needs a decision before release. VP8 has no such
  question and is always available.
- The Windows and Linux update mechanism is chosen in Phase 3.
