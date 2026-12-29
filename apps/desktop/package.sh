#!/bin/sh
# Makes the AppImage of the Remvanta desktop app inside the build container.
#
#   apps/desktop/package.sh [debug]
#
# Builds the app first (release, or a development copy with `debug`, which tests use), then
# writes Remvanta-<version>-<arch>.AppImage into the Docker volume remvanta-desktop-target,
# in the folder appimage/. Copy it out with:
#   docker run --rm -v remvanta-desktop-target:/target:ro -v "$PWD":/out remvanta-desktop-build sh -c 'cp /target/appimage/*.AppImage /out/'
# The AppImage is what updates itself. It is not signed here: the release signs it with
# remvanta-updatesign. The packager's tools are fixed files with known sums (linux/tools.sh); they are
# kept in the volume remvanta-desktop-tools.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
case "${1:-}" in
    "") exec sh "$here/build.sh" release package ;;
    debug) exec sh "$here/build.sh" package ;;
    *) echo "usage: package.sh [debug]" >&2; exit 64 ;;
esac
