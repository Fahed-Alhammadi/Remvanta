#!/bin/sh
# Checks and tests the Rust core in a container, for a machine that has Docker and need not
# have Rust: formatting, clippy with warnings as errors, and every unit test.
#
#   sh scripts/test-core-in-docker.sh
#
# It uses the image remvanta-linux-build and the volumes remvanta-linux-target and
# remvanta-linux-cargo, as core/build.sh does, and leaves no container behind. The
# source is mounted read only. This is the Linux build of the core: what is only compiled
# on macOS or Windows is not covered here.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
docker build -q -t remvanta-linux-build -f "$ROOT/core/build.Dockerfile" "$ROOT/core" >/dev/null
docker volume create remvanta-linux-target >/dev/null
docker volume create remvanta-linux-cargo >/dev/null
exec docker run --rm -v "$ROOT":/src:ro -v remvanta-linux-target:/target -v remvanta-linux-cargo:/opt/cargo/registry \
    -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="${REMVANTA_BUILD_JOBS:-1}" -w /src/core remvanta-linux-build sh -c '
        cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked "$@" && sh check-nasm.sh /target/debug' sh "$@"
