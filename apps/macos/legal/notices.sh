#!/usr/bin/env bash
# Writes build/legal/third-party.txt: the licenses of everything inside the app that is not
# Remvanta's own. That is every Rust crate the core links (cargo-about), Sparkle, and
# libwebrtc with the libraries inside it. About > Third-party licenses shows the file.
# Needs cargo-about (`cargo install cargo-about`). Run by build.sh after the core is built.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$here/../build/legal"
core="$here/../../../core"
mkdir -p "$out"
(cd "$core" && cargo about generate --fail -c "$here/about.toml" -m crates/ffi/Cargo.toml "$here/about.hbs") > "$out/third-party.txt"
sparkle="$(find "$here/../build" -path '*SourcePackages/checkouts/Sparkle/LICENSE' -print -quit 2>/dev/null || true)"
webrtc="$(find "$core/target" -path '*livekit_webrtc*' -name LICENSE.md -print -quit 2>/dev/null || true)"
[ -n "$sparkle" ] || { echo "error: Sparkle's license was not found; resolve the packages first" >&2; exit 1; }
[ -n "$webrtc" ] || { echo "error: libwebrtc's license was not found; build the core first" >&2; exit 1; }
{
  printf '%s\n' "--------------------------------------------------------------------------------" "Sparkle (software updates), https://sparkle-project.org" ""
  cat "$sparkle"
  printf '\n%s\n' "--------------------------------------------------------------------------------" "libwebrtc (WebRTC, built by the LiveKit project) and the libraries inside it" ""
  cat "$webrtc"
} >> "$out/third-party.txt"
echo "wrote $out/third-party.txt"
