#!/bin/sh
# Writes src/legal/notices.txt: the licenses of everything inside the app that is not
# Remvanta's own. That is every Rust crate the program links (cargo-about), libwebrtc with
# the libraries inside it, the JavaScript packages in the pages and, on Linux, the system
# libraries the package carries. About > Third-party licenses shows the file.
#
#   legal/notices.sh        run in apps/desktop after `pnpm install` and a build of the program
#
# Needs cargo-about (`cargo install cargo-about --locked --features cli`).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
app=$(cd "$here/.." && pwd)
target=${CARGO_TARGET_DIR:-$app/src-tauri/target}
out="$app/src/legal/notices.txt"
mkdir -p "$app/src/legal"
# Written by the tool itself: on Windows it refuses to have its output redirected.
(cd "$app/src-tauri" && cargo about generate --fail -c "$here/about.toml" -o "$out.part" "$here/about.hbs")
webrtc=$(find "$target" -path '*livekit_webrtc*' -name LICENSE.md -print -quit 2>/dev/null || true)
[ -n "$webrtc" ] || { echo "error: libwebrtc's license was not found; build the program first" >&2; exit 1; }
{
    printf '%s\n' "--------------------------------------------------------------------------------" "libwebrtc (WebRTC, built by the LiveKit project) and the libraries inside it" ""
    cat "$webrtc"
    printf '\n'
    (cd "$app" && node "$here/pages.mjs")
    if [ "$(uname -s)" = Linux ]; then cat "$here/linux-libraries.txt"; fi
} >>"$out.part"
mv "$out.part" "$out"
echo "wrote $out ($(wc -l <"$out") lines)"
