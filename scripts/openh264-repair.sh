#!/bin/sh
# Says whether the package openh264-sys2 comes with the repair that core/vendor carries until then (core/vendor/README.md).
#
#   sh scripts/openh264-repair.sh        succeeds when a newer package has it, fails while none has
set -eu
newest=$(curl -fsS -A remvanta-ci https://crates.io/api/v1/crates/openh264-sys2 | jq -er .crate.max_stable_version)
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
curl -fsSL -A remvanta-ci "https://static.crates.io/crates/openh264-sys2/openh264-sys2-$newest.crate" | tar -xz -C "$work"
# The repair took this lock out of the encoder's tasks.
if grep -q m_cWaitTaskNumLock "$work"/openh264-sys2-*/upstream/codec/encoder/core/inc/wels_task_management.h; then
    echo "openh264-sys2 $newest does not have it yet."
    exit 1
fi
echo "openh264-sys2 $newest has it: take it, and delete core/vendor as its README says."
