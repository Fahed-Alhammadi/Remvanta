#!/bin/sh
# Runs inside a container of the Linux build image: starts a sound server with an output
# that goes nowhere, and plays a steady 660 Hz tone into it for as long as the container
# lives. Makes /work/sound-ready when the tone plays. Used by scripts/e2e-linux.sh.
set -eu
mkdir -p /work/run
chmod 700 /work/run
export XDG_RUNTIME_DIR=/work/run
pulseaudio --daemonize=yes --exit-idle-time=-1 --log-target=file:/work/pulse.log
i=0
until pactl info >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 50 ] || exit 1
    sleep 0.2
done
pactl load-module module-null-sink sink_name=test >/dev/null
pactl set-default-sink test
# Ten seconds of the tone: 48 kHz, two channels, 16 bit.
perl -e 'for $n (0 .. 479999) { $v = int(8000 * sin($n * 6.283185307179586 * 660 / 48000)); print pack("s<s<", $v, $v) }' > /work/tone.raw
touch /work/sound-ready
while :; do
    pacat --playback --rate=48000 --channels=2 --format=s16le /work/tone.raw
done
