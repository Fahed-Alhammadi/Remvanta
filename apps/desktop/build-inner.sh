#!/bin/sh
# The build itself. Run by build.sh in the build image; on a Linux machine with the same
# tools it also runs by hand from a copy of the project at /src.
set -eu
profile=debug
check=
package=
for word in "$@"; do
    case "$word" in
        release) profile=release ;;
        check) check=1 ;;
        package) package=1 ;;
        *) echo "unknown word: $word" >&2; exit 64 ;;
    esac
done
pnpm=$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' /src/apps/desktop/package.json)
mkdir -p /work/apps && cd /work
tar -C /src --exclude node_modules --exclude dist --exclude target -cf - core contracts apps/desktop apps/console/src LICENSE CHANGELOG.md | tar -C /work -xf -
npm install -g --silent "pnpm@$pnpm"
cd /work/apps/desktop
pnpm config set store-dir /store >/dev/null
pnpm install --frozen-lockfile >/dev/null
if [ -n "$check" ]; then
    pnpm exec tsc --noEmit
    pnpm test
fi
# A test may ask for a build that calls itself another version (never in a release).
version=$(sed -n 's/^version = "\(.*\)"/\1/p' src-tauri/Cargo.toml | head -1)
if [ -n "${REMVANTA_TEST_VERSION:-}" ]; then
    [ "$profile" = debug ] || { echo "REMVANTA_TEST_VERSION is for development builds only" >&2; exit 64; }
    version=$REMVANTA_TEST_VERSION
    export TAURI_CONFIG="{\"version\":\"$version\"}"
fi
flag=
[ "$profile" = release ] && flag=--release
if [ -n "$package" ]; then
    # The notices list what the program links, so its parts are fetched and built first.
    # shellcheck disable=SC2086  # one word or none
    (cd src-tauri && mkdir -p ../dist && cargo build --locked $flag --features custom-protocol)
    sh legal/notices.sh
fi
pnpm exec vite build >/dev/null
cd src-tauri
# The pages are part of the program: make sure it is put together again with these.
touch src/main.rs
if [ -n "$check" ]; then
    cargo fmt --check
    cargo clippy --locked --all-targets --features custom-protocol -- -D warnings
    cargo test --locked
fi
# The pages are built into the program in every build, so a development copy needs no
# page server next to it.
if [ "$profile" = release ]; then
    cargo build --locked --release --features custom-protocol
else
    cargo build --locked --features custom-protocol
fi
sh /work/core/check-nasm.sh "/target/$profile"
echo "built /target/$profile/remvanta"
[ -n "$package" ] || exit 0

# The AppImage, made by Tauri's own packager. Its tools are AppImages themselves and a
# container has no FUSE, so they run unpacked.
export APPIMAGE_EXTRACT_AND_RUN=1
cd /work/apps/desktop
debug=
[ "$profile" = debug ] && debug=--debug
# WebKitGTK loads libGLESv2 by name. The packager leaves it out as "every desktop has it",
# and some do not (found with scripts/e2e-appimage.sh), so it is put in by name. It only
# passes calls on to the system's own graphics libraries.
gles=$(ldconfig -p | sed -n 's/.*libGLESv2\.so\.2 .*=> //p' | head -1)
[ -n "$gles" ] || { echo "error: libGLESv2.so.2 is not on this machine" >&2; exit 1; }
# Copies of what a small system may not have, used only where it is missing.
rm -rf /tmp/spare
sh linux/spare.sh /tmp/spare
files="\"/usr/lib/libGLESv2.so.2\":\"$gles\""
files="$files,\"/usr/share/remvanta\":\"/tmp/spare/remvanta\",\"/usr/share/mime\":\"/tmp/spare/mime\""
rm -rf "/target/$profile/bundle/appimage/"*.AppDir
# The tools and the starter are fixed files with known sums. Releases are made for this processor only.
packs=/root/.cache/tauri
if [ "$(uname -m)" = x86_64 ]; then
    sh linux/tools.sh "$packs"
    export LDAI_RUNTIME_FILE="$PWD/linux/runtime-x86_64"
fi
# shellcheck disable=SC2086  # one word or none
pnpm exec tauri bundle $debug --bundles appimage \
    --config "{\"version\":\"$version\",\"bundle\":{\"linux\":{\"appimage\":{\"files\":{$files}}}}}" >/tmp/bundle.log 2>&1 || { tail -40 /tmp/bundle.log >&2; exit 1; }
made=$(find "/target/$profile/bundle/appimage" -maxdepth 1 -name '*.AppImage' -newer /tmp/bundle.log -print -quit)
[ -n "$made" ] || made=$(find "/target/$profile/bundle/appimage" -maxdepth 1 -name "*_${version}_*.AppImage" -print -quit)
[ -n "$made" ] || { tail -40 /tmp/bundle.log >&2; echo "no AppImage was made" >&2; exit 1; }
name="Remvanta-$version-$(uname -m).AppImage"
[ "$profile" = debug ] && name="Remvanta-Dev-$version-$(uname -m).AppImage"
# The packager writes the starter itself and has no place for a line of ours. So the line is
# added to what it made, and the same tool packs it once more.
opened=$(find "/target/$profile/bundle/appimage" -maxdepth 1 -name '*.AppDir' -print -quit)
packer=$(find "/target/$profile/bundle/appimage/tools" -name 'linuxdeploy-plugin-appimage*.AppImage' -print -quit)
[ -n "$opened" ] && [ -n "$packer" ] || { echo "error: the packager left no folder or no packing tool" >&2; exit 1; }
cp linux/spare-libraries.sh "$opened/apprun-hooks/spare-libraries.sh"
# shellcheck disable=SC2016  # the starter's own variable, not this script's
sed -i 's|^exec "$this_dir"/AppRun.wrapped|source "$this_dir"/apprun-hooks/"spare-libraries.sh"\n\n&|' "$opened/AppRun"
sh linux/spare.sh check "$opened"
rm -f "$made"
ARCH=$(uname -m) LDAI_OUTPUT="$made" OUTPUT="$made" "$packer" --appdir "$opened" >/tmp/pack.log 2>&1 || { tail -40 /tmp/pack.log >&2; exit 1; }
[ -s "$made" ] || { tail -40 /tmp/pack.log >&2; echo "no AppImage was made" >&2; exit 1; }
if [ "$(uname -m)" = x86_64 ]; then
    sh linux/tools.sh check "$packs"
    if grep -i 'download' /tmp/bundle.log /tmp/pack.log >&2; then echo "error: the packager downloaded something by itself" >&2; exit 1; fi
fi
mkdir -p /target/appimage
mv -f "$made" "/target/appimage/$name"
chmod 755 "/target/appimage/$name"
echo "packaged /target/appimage/$name ($(du -h "/target/appimage/$name" | cut -f1))"
