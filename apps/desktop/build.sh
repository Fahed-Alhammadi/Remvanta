#!/bin/sh
# Builds the Remvanta desktop app for Linux inside a container, from any computer with Docker.
#
#   apps/desktop/build.sh [release] [check] [package]
#
# It makes the image remvanta-desktop-build and keeps the build output in the Docker
# volumes remvanta-desktop-target, remvanta-desktop-cargo and remvanta-pnpm-store, so the
# next build is quick. The program is /target/<debug|release>/remvanta in the first volume.
# A debug build is a development copy: its own name ("Remvanta Dev"), its own data folder.
# "check" also runs the formatter, clippy and the Rust and page tests.
# "package" also makes the AppImage (see package.sh).
# The source is mounted read only and copied inside the container.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
docker build -q -t remvanta-desktop-build -f "$here/build.Dockerfile" "$here" >/dev/null
for volume in remvanta-desktop-target remvanta-desktop-cargo remvanta-desktop-tools remvanta-pnpm-store; do docker volume create "$volume" >/dev/null; done
exec docker run --rm -v "$root":/src:ro -v remvanta-desktop-target:/target -v remvanta-desktop-cargo:/opt/cargo/registry -v remvanta-pnpm-store:/store \
    -v remvanta-desktop-tools:/root/.cache/tauri -e REMVANTA_TEST_VERSION="${REMVANTA_TEST_VERSION:-}" \
    -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="${REMVANTA_BUILD_JOBS:-2}" -e CI=true \
    remvanta-desktop-build sh /src/apps/desktop/build-inner.sh "$@"
