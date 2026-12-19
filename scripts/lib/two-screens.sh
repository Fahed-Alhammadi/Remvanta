#!/bin/sh
# Runs inside a container of the Linux build image: starts an X server on display :7 with
# two screens side by side, 1280x800 and to its right 1024x768, a blue background and a
# few windows. Xvfb cannot do this; the dummy video driver can. Makes /work/ready when
# the screens are up. Used by scripts/e2e-linux.sh and scripts/e2e-linux-app.sh.
set -eu
mkdir -p /work
cat > /work/x.conf <<'CONF'
Section "Device"
    Identifier "dummy"
    Driver "dummy"
    VideoRam 256000
EndSection
Section "Monitor"
    Identifier "monitor"
    HorizSync 5.0-1000.0
    VertRefresh 5.0-200.0
EndSection
Section "Screen"
    Identifier "screen"
    Device "dummy"
    Monitor "monitor"
    DefaultDepth 24
    SubSection "Display"
        Depth 24
        Virtual 2304 800
    EndSubSection
EndSection
CONF
Xorg :7 -noreset -config /work/x.conf -logfile /work/x.log >/dev/null 2>&1 &
export DISPLAY=:7
i=0
until xrandr >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 50 ] || exit 1
    sleep 0.2
done
xrandr --newmode left 83.50 1280 1352 1480 1680 800 803 809 831
xrandr --newmode right 63.50 1024 1072 1176 1328 768 771 775 798
xrandr --addmode DUMMY0 left
xrandr --addmode DUMMY1 right
xrandr --output DUMMY0 --mode left --pos 0x0 --output DUMMY1 --mode right --pos 1280x0
xsetroot -solid "${1:-#3b6ea5}"
xclock -geometry 300x300+100+60 &
xeyes -geometry 300x200+800+120 &
xeyes -geometry 300x200+1500+200 &
xev -root -event keyboard -event button > /work/xev.log 2>&1 &
touch /work/ready
