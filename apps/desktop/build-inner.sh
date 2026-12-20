#!/bin/sh
# The build itself. Run by build.sh in the build image; on a Linux machine with the same
# tools it also runs by hand from a copy of the project at /src.
set -eu
profile=debug
check=
for word in "$@"; do
    case "$word" in
        release) profile=release ;;
        check) check=1 ;;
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
pnpm exec vite build >/dev/null
cd src-tauri
if [ -n "$check" ]; then
    cargo fmt --check
    cargo clippy --locked --features custom-protocol -- -D warnings
    cargo test --locked
fi
# The pages are built into the program in every build, so a development copy needs no
# page server next to it.
if [ "$profile" = release ]; then
    cargo build --locked --release --features custom-protocol
else
    cargo build --locked --features custom-protocol
fi
echo "built /target/$profile/remvanta"
