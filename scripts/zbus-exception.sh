#!/bin/sh
# Looks after the one exception in the dependency audit: RUSTSEC-2026-0724 in zbus 5, on Linux.
#
#   sh scripts/zbus-exception.sh needed    fails when nothing uses zbus 5 any more: the exception has to go
#   sh scripts/zbus-exception.sh repaired  succeeds when Tauri's two parts are out with a zbus that has the repair (6.9)
#
# Two parts of Tauri (single-instance and opener) use zbus 5, for which there is no repaired version. The app needs them
# on Linux to show its window when it is started a second time, and to show the log file. A program that already runs
# as the same person could stop both. Nothing else in Remvanta uses zbus 5; the system service uses none.
# When Tauri has moved on: update both parts, then delete this script and its three places in ci.yml.
set -eu
LOCK="$(dirname "$0")/../apps/desktop/src-tauri/Cargo.lock"
case "${1:-}" in
needed)
    grep -A1 '^name = "zbus"$' "$LOCK" | grep -q '^version = "5\.' && exit 0
    echo "Nothing uses zbus 5 any more. Take the exception for RUSTSEC-2026-0724 out of ci.yml, and delete this script." >&2
    exit 1
    ;;
repaired)
    for part in tauri-plugin-single-instance tauri-plugin-opener; do
        newest=$(curl -fsS -A remvanta-ci "https://crates.io/api/v1/crates/$part" | jq -er .crate.max_stable_version)
        asks=$(curl -fsS -A remvanta-ci "https://crates.io/api/v1/crates/$part/$newest/dependencies" | jq -er '[.dependencies[] | select(.crate_id == "zbus") | .req] | join(" ")')
        echo "$part $newest asks for zbus: ${asks:-none}"
        case "$asks" in *'^5'* | '5'*) exit 1 ;; esac
    done
    ;;
*)
    echo "usage: scripts/zbus-exception.sh needed|repaired" >&2
    exit 64
    ;;
esac
