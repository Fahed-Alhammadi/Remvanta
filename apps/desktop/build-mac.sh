#!/bin/sh
# Builds the Remvanta desktop app for a Mac, on a Mac.
#   apps/desktop/build-mac.sh            Debug: "Remvanta Dev", io.remvanta.desktop.dev, its own data folder, never updates or registers itself
#   apps/desktop/build-mac.sh release    Release: Remvanta, io.remvanta.desktop
#   ... check                            also the page tests, fmt, clippy and the Rust tests (the Mac-only code is checked nowhere else)
# The app lands in apps/desktop/build/<Debug|Release>/. It is signed ad hoc unless
# SIGN_IDENTITY is set (a Developer ID, with the hardened runtime and no entitlements).
# REMVANTA_TEST_VERSION=99.0.0 (Debug only) makes a build that says it is that version.
# Needs Xcode's command line tools, Rust, Node with pnpm and cargo-about. Builds for this
# Mac's processor only.
set -eu
cd "$(dirname "$0")"
profile=debug
config=Debug
check=
for word in "$@"; do
    case "$word" in
        release) profile=release; config=Release ;;
        check) check=1 ;;
        *) echo "unknown word: $word" >&2; exit 64 ;;
    esac
done
version=$(sed -n 's/^version = "\(.*\)"/\1/p' src-tauri/Cargo.toml | head -1)
if [ -n "${REMVANTA_TEST_VERSION:-}" ]; then
    [ "$profile" = debug ] || { echo "REMVANTA_TEST_VERSION is for development builds only" >&2; exit 64; }
    version=$REMVANTA_TEST_VERSION
    export TAURI_CONFIG="{\"version\":\"$version\"}"
fi
# The build number must grow with every release: the Mac app before 0.4.0 updates itself
# with Sparkle, which compares this number, not the version. Releases pass the workflow's
# run number, as they always did; a build by hand follows the version (1.2.3 is 10203).
build=${BUILD_NUMBER:-$(echo "$version" | awk -F. '{ print $1 * 10000 + $2 * 100 + $3 }')}
flag=
[ "$profile" = release ] && flag=--release

pnpm install --frozen-lockfile >/dev/null
if [ -n "$check" ]; then
    pnpm exec tsc --noEmit
    pnpm test
fi
# The notices list what the program links, so its parts are fetched and built first.
mkdir -p dist
# shellcheck disable=SC2086  # one word or none
(cd src-tauri && cargo build --locked $flag --features custom-protocol)
sh legal/notices.sh
pnpm exec vite build >/dev/null
# The pages are part of the program: make sure it is put together again with these.
touch src-tauri/src/main.rs
if [ -n "$check" ]; then
    (cd src-tauri && cargo fmt --check && cargo clippy --locked --features custom-protocol -- -D warnings && cargo test --locked)
fi
# shellcheck disable=SC2086
(cd src-tauri && cargo build --locked $flag --features custom-protocol)

# The bundle, made by Tauri's packager from the program that was just built.
name=Remvanta
identifier=io.remvanta.desktop
debug=
if [ "$profile" = debug ]; then
    name="Remvanta Dev"
    identifier=io.remvanta.desktop.dev
    debug=--debug
fi
# shellcheck disable=SC2086
pnpm exec tauri bundle $debug --bundles app \
    --config "{\"version\":\"$version\",\"productName\":\"$name\",\"identifier\":\"$identifier\",\"bundle\":{\"macOS\":{\"bundleVersion\":\"$build\"}}}" >build-mac.log 2>&1 \
    || { tail -40 build-mac.log >&2; exit 1; }
rm -f build-mac.log
made="src-tauri/target/$profile/bundle/macos/$name.app"
[ -d "$made" ] || { echo "no app was made at $made" >&2; exit 1; }
mkdir -p "build/$config"
rm -rf "build/$config/$name.app"
ditto "$made" "build/$config/$name.app"
app="build/$config/$name.app"
# Signed last, after everything is in its place. No entitlements: Apple refuses the ones
# a debugger needs, and the app needs none.
if [ -n "${SIGN_IDENTITY:-}" ]; then
    codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$app"
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"
echo "built apps/desktop/$app ($version, build $build)"
