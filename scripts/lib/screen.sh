# shellcheck shell=sh
# Waiting for the virtual screen of a test container, read by the scripts that start one. An app that
# is started before the screen answers ends at once ("Failed to initialize GTK"), and that looks like a
# fault of the app.

# The screen must answer within 15 seconds. When it does not, what Xvfb wrote is shown.
screen_ready() { # container, display such as :7, the file with what Xvfb wrote
    looks=0
    until docker exec -e DISPLAY="$2" "$1" xdotool getdisplaygeometry >/dev/null 2>&1; do
        looks=$((looks + 1))
        if [ "$looks" -gt 60 ]; then
            echo "---- what the virtual screen $2 wrote" >&2
            docker exec "$1" cat "$3" >&2 || true
            docker exec "$1" ps ax >&2 || true
            return 1
        fi
        sleep 0.25
    done
}
