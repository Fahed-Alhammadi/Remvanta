#!/bin/sh
# Builds the Rust core and the test agent for Linux inside a container, from any computer
# with Docker. The tests in scripts/ use the agent as "the other computer".
#
#   core/build.sh [release]
#
# It makes the image remvanta-linux-build (Debian 13, Rust, clang 21, a virtual screen and
# sound for the tests) and keeps the build output in the Docker volumes
# remvanta-linux-target and remvanta-linux-cargo, so the next build is quick. The agent is
# /target/<debug|release>/remvanta-agent in the first volume. The source is mounted read only.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
flag=
profile=debug
case "${1:-}" in
    "") ;;
    release) flag=--release; profile=release ;;
    *) echo "usage: core/build.sh [release]" >&2; exit 64 ;;
esac
docker build -q -t remvanta-linux-build -f "$here/build.Dockerfile" "$here" >/dev/null
docker volume create remvanta-linux-target >/dev/null
docker volume create remvanta-linux-cargo >/dev/null
# One compile job at a time by default: linking libwebrtc needs about 2 GB of memory.
exec docker run --rm -v "$here":/src/core:ro -v remvanta-linux-target:/target -v remvanta-linux-cargo:/opt/cargo/registry \
    -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="${REMVANTA_BUILD_JOBS:-1}" -w /src/core \
    remvanta-linux-build sh -c 'cargo build --locked "$@" -p remvanta-agent && sh check-nasm.sh "/target/$0"' "$profile" $flag
