#!/bin/sh
# Makes the AppImage of the Linux app inside the build container.
#
#   apps/linux/package.sh [debug]
#
# Builds the app first (release, or a development copy with `debug`, which tests use), then
# writes Remvanta-<version>-<arch>.AppImage into the Docker volume remvanta-linux-target,
# in the folder appimage/. Copy it out with:
#   docker run --rm -v remvanta-linux-target:/target:ro -v "$PWD":/out remvanta-linux-build sh -c 'cp /target/appimage/*.AppImage /out/'
# The AppImage is what updates itself (docs/adr/0010). It is not signed here: the release
# signs it with remvanta-updatesign.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
docker build -q -t remvanta-linux-build -f "$here/build.Dockerfile" "$here" >/dev/null
docker volume create remvanta-linux-target >/dev/null
docker volume create remvanta-linux-cargo >/dev/null
exec docker run --rm -v "$root":/src:ro -v remvanta-linux-target:/target -v remvanta-linux-cargo:/opt/cargo/registry \
    -e REMVANTA_TEST_VERSION="${REMVANTA_TEST_VERSION:-}" -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="${REMVANTA_BUILD_JOBS:-1}" \
    -e CMAKE_BUILD_PARALLEL_LEVEL="${REMVANTA_BUILD_JOBS:-1}" \
    remvanta-linux-build sh /src/apps/linux/package-inner.sh "$@"
