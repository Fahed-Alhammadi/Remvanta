#!/bin/sh
# Builds the Linux side on a Linux machine (or inside the build image): the Rust core, the
# license texts, then the Qt app. Run through build.sh unless this machine is Linux and has
# the tools: Rust, clang 21 or newer (CC and CXX set to it), CMake, Ninja, Qt 6.5 or newer
# with Quick and Controls, the X11, GLib, PipeWire and GBM development packages, and
# cargo-about.
#
#   build-inner.sh [core|app] [release]
#     core   only the Rust core and the test agent
#     app    the core and the Qt app (default)
# Output goes to $CARGO_TARGET_DIR (default core/target): <profile>/libremvanta_core.so,
# <profile>/remvanta-agent and linux-app-<profile>/remvanta.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
what=app
profile=debug
for word in "$@"; do
    case "$word" in
        core | app) what=$word ;;
        release) profile=release ;;
        *) echo "usage: build-inner.sh [core|app] [release]" >&2; exit 64 ;;
    esac
done
target=${CARGO_TARGET_DIR:-$root/core/target}
flag=""
[ "$profile" = release ] && flag="--release"

# shellcheck disable=SC2086
(cd "$root/core" && cargo build --locked $flag -p remvanta-ffi -p remvanta-agent)
[ "$what" = core ] && exit 0

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/core/Cargo.toml" | head -1)
build="$target/linux-app-$profile"
# A test of updates needs a second copy that says it is newer. Development builds only.
if [ -n "${REMVANTA_TEST_VERSION:-}" ]; then
    [ "$profile" = debug ] || { echo "error: REMVANTA_TEST_VERSION is for development builds" >&2; exit 64; }
    version=$REMVANTA_TEST_VERSION
    build="$build-$version"
fi
mkdir -p "$build/legal"

# Third-party licenses: the Rust crates, libwebrtc with what is inside it, and Qt.
webrtc=$(find "$target" -path '*livekit_webrtc*' -name LICENSE.md -print -quit 2>/dev/null || true)
[ -n "$webrtc" ] || { echo "error: libwebrtc's license was not found in $target" >&2; exit 1; }
{
    (cd "$root/core" && cargo about generate --fail -c "$here/legal/about.toml" -m crates/ffi/Cargo.toml "$here/legal/about.hbs")
    cat "$here/legal/qt-notice.txt"
    printf '\n%s\n%s\n\n' "--------------------------------------------------------------------------------" \
        "libwebrtc (WebRTC, built by the LiveKit project) and the libraries inside it"
    cat "$webrtc"
} >"$build/legal/third-party.txt"

dev=OFF
[ "$profile" = debug ] && dev=ON
type=Release
[ "$profile" = debug ] && type=Debug
cmake -S "$here" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE="$type" -DREMVANTA_VERSION="$version" \
    -DREMVANTA_CORE_LIBRARY="$target/$profile/libremvanta_core.so" -DREMVANTA_DEV="$dev" >/dev/null
cmake --build "$build"
cp "$target/$profile/libremvanta_core.so" "$build/libremvanta_core.so"
echo "built $build/remvanta ($version, $profile)"
