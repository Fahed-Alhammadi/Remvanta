#!/bin/sh
# Gives Tauri's packager its tools before it looks for them, so that it downloads nothing by itself: it takes some from
# addresses whose files change, and checks none. Here each has a fixed address and a sum.
#
#   linux/tools.sh <folder>          fills Tauri's folder for tools, and checks the starter beside this script
#   linux/tools.sh check <folder>    after packing: did the packager use only these?
#
# The starter (runtime-x86_64) is the first program in every AppImage we ship. It is a copy in the project because its
# only fixed version (20251108) still unpacks to folders that others can read. It is AppImage/type2-runtime, "continuous"
# of 2026-10-19 (MIT licence), signed by its makers with the key 570C77ACEA40C0F1B758902CBF96CCA56490F695.
# For a newer one: check that signature, put the file here and its sum below. After an update of Tauri the names below
# can change; `check` says so.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
STARTER=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
from=https://github.com
# sum, name in the folder, address
tools="36a2d7e274d12e1050d0e9ecfe11d339ed54720b2bec464c286d53f8b07f5c62 linuxdeploy-07333c6-x86_64/linuxdeploy-07333c6-x86_64.AppImage $from/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-x86_64.AppImage
992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3 linuxdeploy-plugin-appimage-x86_64/linuxdeploy-plugin-appimage.AppImage $from/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage
f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f AppRun-x86_64 $from/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64"

is() { [ -f "$2" ] && [ "$(sha256sum "$2" | cut -d' ' -f1)" = "$1" ]; }

if [ "$1" = check ]; then
    find "$2" -type f | while read -r file; do
        name=${file#"$2"/}
        sum=$(printf '%s\n' "$tools" | sed -n "s|^\([0-9a-f]*\) $name .*|\1|p")
        is "${sum:-unknown}" "$file" || { echo "error: the packager used $name, which linux/tools.sh does not know" >&2; exit 1; }
    done
    exit 0
fi

is "$STARTER" "$here/runtime-x86_64" || { echo "error: linux/runtime-x86_64 is not the file whose sum is in linux/tools.sh" >&2; exit 1; }
# What an earlier build left there and is not in the list goes: the packager would use it.
mkdir -p "$1"
find "$1" -type f | while read -r file; do
    printf '%s\n' "$tools" | grep -qF " ${file#"$1"/} " || rm -f "$file"
done
printf '%s\n' "$tools" | while read -r sum name address; do
    is "$sum" "$1/$name" && continue
    mkdir -p "$(dirname "$1/$name")"
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 5 --retry-all-errors --connect-timeout 20 --max-time 300 -o "$1/$name.new" "$address"
    is "$sum" "$1/$name.new" || { echo "error: $address is not the file whose sum is in linux/tools.sh" >&2; rm -f "$1/$name.new"; exit 1; }
    chmod 755 "$1/$name.new"
    mv "$1/$name.new" "$1/$name"
done
