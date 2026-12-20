#!/bin/sh
# What a test computer of scripts/e2e-gateway.sh shows: one terminal over the whole screen.
# There is no window manager, so the terminal has the keyboard whenever the pointer is on it.
xsetroot -solid "#2f5d8a" 2>/dev/null || true
exec xterm -fa Monospace -fs 13 -geometry 220x70+0+0 -bg "#10151c" -fg "#e6edf3" -e /usr/local/bin/remvanta-test-loop
