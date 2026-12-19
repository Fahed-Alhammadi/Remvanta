#!/bin/sh
# Checks that the installer script is valid NSIS, on any computer with Docker, by building
# an installer around a stand-in for the app. It says nothing about whether the installer
# works: that needs Windows.
#
#   sh apps/windows/scripts/check-installer-on-linux.sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
work="$here/build/check-installer"
rm -rf "${work:?}"
mkdir -p "$work/app" "$work/Remvanta/Assets" "$work/installer"
printf 'not a program\n' >"$work/app/Remvanta.exe"
cp "$here/Remvanta/Assets/remvanta.ico" "$work/Remvanta/Assets/"
cp "$here/installer/remvanta.nsi" "$work/installer/"
docker build -q -t remvanta-nsis-check - >/dev/null <<'DOCKER'
FROM debian:13-slim
RUN apt-get update && apt-get install -y --no-install-recommends nsis && rm -rf /var/lib/apt/lists/*
DOCKER
if docker run --rm --user "$(id -u):$(id -g)" -v "$work":/src -w /src/installer remvanta-nsis-check \
    makensis -V2 -WX -DVERSION=0.0.1 -DARCH=x64 -DSOURCE=/src/app -DOUTFILE=/src/Remvanta-Setup.exe remvanta.nsi >"$work/makensis.log" 2>&1; then
    echo "ok: the installer script is valid NSIS ($(docker run --rm remvanta-nsis-check makensis -VERSION))"
else
    cat "$work/makensis.log" >&2
    echo "FAIL: the installer script does not build" >&2
    exit 1
fi
rm -rf "${work:?}"
echo "The installer has still never been built from the real app or run on Windows."
