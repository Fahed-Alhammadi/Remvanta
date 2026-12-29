#!/bin/sh
# Stops when the video encoder in a cargo build was made without nasm. Its build script goes on
# without the assembled parts when nasm fails on one of them, says nothing, and the encoder is two
# to four times slower. crates/engine/build.rs cannot see that, as it may run first.
# It stops as well when the sound encoder was not optimised: so it is on Windows without Ninja.
#
#   core/check-nasm.sh <folder of the build, like target/release>
#
# And it stops when aws-lc was built to take its random numbers from the CPU's timing, which can end the program
# (.cargo/config.toml says more).
#
# Run after a build, on Linux, on a Mac and in Git's sh on Windows. Other processors need no nasm.
set -eu
wrong() {
    echo "error: $1" >&2
    echo "Run the build again after: cargo clean -p aws-lc-sys -p openh264-sys2 -p opusic-sys -p remvanta-engine" >&2
    exit 1
}
libraries=$(find "$1" -name 'libaws_lc_sys-*.rlib')
[ -n "$libraries" ] || wrong "there is no aws-lc in $1"
while IFS= read -r library; do
    if LC_ALL=C grep -a -q jent_ "$library"; then wrong "$library takes its random numbers from the CPU's timing: AWS_LC_SYS_NO_JITTER_ENTROPY was not set"; fi
done <<EOF
$libraries
EOF
echo "aws-lc in $1 takes its random numbers from the operating system"

[ "$(uname -m)" = x86_64 ] || exit 0
# Each library is assembled on its own, all of its parts or none. So one part of each is looked
# for by its name; what the C++ compiler made has a number and a "-" before the name.
for pair in common:cpuid processing:downsample_bilinear decoder:intra_pred encoder:sample_sc; do
    name=openh264_${pair%:*}
    part=${pair#*:}.o
    libraries=$(find "$1" -name "lib$name.a" -o -name "$name.lib")
    [ -n "$libraries" ] || wrong "there is no $name in $1"
    while IFS= read -r library; do
        LC_ALL=C grep -a -E -q "(^|[^[:alnum:]_-])${pair#*:}\.o" "$library" || wrong "$library was built without nasm: it has no $part"
    done <<EOF
$libraries
EOF
done
echo "the video encoder in $1 was built with nasm"

# What CMake was told. On Windows without Ninja on the PATH the `cmake` crate puts its own words in
# the place of CMake's "/O2".
told=$(find "$1" -path '*opusic-sys*' -name CMakeCache.txt)
[ -n "$told" ] || wrong "there is no sound encoder in $1"
while IFS= read -r cache; do
    grep -E -q '^CMAKE_C_FLAGS_RELEASE:.*[-/]O[23]' "$cache" || wrong "the sound encoder was not optimised, is ninja on the PATH? ($cache)"
done <<EOF
$told
EOF
echo "the sound encoder in $1 was optimised"
