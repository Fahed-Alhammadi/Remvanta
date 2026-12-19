#!/bin/sh
# Builds the Linux side of Remvanta inside a container, from any computer with Docker.
#
#   apps/linux/build.sh [core|app] [release]
#
# It makes the image remvanta-linux-build (Debian 13, Rust, clang 21, Qt 6) and keeps the
# build output in the Docker volumes remvanta-linux-target and remvanta-linux-cargo, so the
# next build is quick. The result is for the processor type of the Docker machine.
# A debug build is a development copy: its own name ("Remvanta Dev"), its own data folder.
# To build without Docker on a Linux machine, read build-inner.sh.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
docker build -q -t remvanta-linux-build -f "$here/build.Dockerfile" "$here" >/dev/null
docker volume create remvanta-linux-target >/dev/null
docker volume create remvanta-linux-cargo >/dev/null
# One compile job at a time by default: linking libwebrtc needs about 2 GB of memory.
exec docker run --rm -v "$root":/src:ro -v remvanta-linux-target:/target -v remvanta-linux-cargo:/opt/cargo/registry \
    -e REMVANTA_TEST_VERSION="${REMVANTA_TEST_VERSION:-}" -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="${REMVANTA_BUILD_JOBS:-1}" -e CMAKE_BUILD_PARALLEL_LEVEL="${REMVANTA_BUILD_JOBS:-1}" \
    remvanta-linux-build sh /src/apps/linux/build-inner.sh "$@"
