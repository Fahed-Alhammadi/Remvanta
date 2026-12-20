#!/bin/sh
# Checks that the installer script is valid NSIS, on any computer with Docker, by building
# an installer around stand-ins for the app and for Microsoft's WebView2 setup. It says
# nothing about whether the installer works: that needs Windows.
#
#   sh apps/desktop/windows/check-installer-on-linux.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work="$here/../build/check-installer"
rm -rf "${work:?}"
mkdir -p "$work/app" "$work/installer"
printf 'not a program\n' >"$work/app/Remvanta.exe"
printf 'not a program\n' >"$work/webview2.exe"
cp "$here/../src-tauri/icons/icon.ico" "$work/icon.ico"
cp "$here/remvanta.nsi" "$work/installer/"
docker build -q -t remvanta-nsis-check - >/dev/null <<'DOCKER'
FROM debian:13-slim
RUN apt-get update && apt-get install -y --no-install-recommends nsis && rm -rf /var/lib/apt/lists/*
DOCKER
if docker run --rm --user "$(id -u):$(id -g)" -v "$work":/src -w /src/installer remvanta-nsis-check \
    makensis -V2 -WX -DVERSION=0.0.1 -DARCH=x64 -DSOURCE=/src/app -DICON=/src/icon.ico -DWEBVIEW2=/src/webview2.exe \
    -DOUTFILE=/src/Remvanta-Setup.exe remvanta.nsi >"$work/makensis.log" 2>&1; then
    echo "ok: the installer script is valid NSIS ($(docker run --rm remvanta-nsis-check makensis -VERSION))"
else
    cat "$work/makensis.log" >&2
    echo "FAIL: the installer script does not build" >&2
    exit 1
fi
rm -rf "${work:?}"
echo "The installer has still never been built from the real app or run on Windows."
