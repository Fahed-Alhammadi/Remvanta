# shellcheck shell=sh
# shellcheck disable=SC2119,SC2120  # app_start takes options of the test, or none
# Starting the desktop app in a test container and using its windows like a person: read by
# the scripts that test it. They set A (the container), APP (the program) and STATE (the
# name of its folder in /work), and define a() to run a command there and fail().

# The app, started and stopped by its own process id. Extra arguments are test options.
# What its page shows is written to /work/page.txt after each change.
app_start() {
    a rm -f /work/page.txt /work/page.txt.session
    docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run -e WEBKIT_DISABLE_COMPOSITING_MODE=1 \
        -e REMVANTA_STATE_DIR="/work/$STATE" -e REMVANTA_WINDOW_DUMP=/work/page.txt "$@" \
        "$A" sh -c "echo \$\$ > /work/app.pid; exec $APP $APP_ARGS >> /work/app.log 2>&1"
}
APP_ARGS=
app_stop() {
    # shellcheck disable=SC2016  # the container's shell expands this, not this one
    a sh -c 'pid=$(cat /work/app.pid 2>/dev/null) || exit 0
        rm -f /work/app.pid
        kill "$pid" 2>/dev/null
        n=0
        # Until it is really gone: it holds a port and its folder that long.
        while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do n=$((n + 1)); sleep 0.2; done' || true
    sleep 0.5
}
# The X window with this exact title, once it is on screen.
window() {
    i=0
    while :; do
        id=$(a xdotool search --onlyvisible --name "^$1\$" 2>/dev/null | tail -1)
        [ -n "$id" ] && { echo "$id"; return 0; }
        i=$((i + 1))
        [ "$i" -le "${2:-60}" ] || return 1
        sleep 0.5
    done
}
# Waits until the page shows this text.
page() {
    i=0
    until a grep -qF "$1" /work/page.txt 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le "${2:-40}" ] || return 1
        sleep 0.5
    done
}
shot() { a import -window "$1" "/work/shots/$2.png"; }
# Opens the page about this computer in the main window ($id), as a click on its name does.
this_computer() {
    page 'control "This computer"' && press "$id" /work/page.txt "This computer"
}
# The same for the window of a session.
session_page() {
    i=0
    until a grep -qF "$1" /work/page.txt.session 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le "${2:-40}" ] || return 1
        sleep 0.5
    done
}
# Clicks the button with this name in a window, where the window's own description
# (the file) says it is: the mouse goes there and presses, as a person's does.
press() { # window, description, name
    i=0
    while :; do
        spot=$(a sed -n "s/^control \"$3\" \(-\{0,1\}[0-9]*\) \(-\{0,1\}[0-9]*\)\$/\1 \2/p" "$2" 2>/dev/null | head -1)
        i=$((i + 1))
        [ "$i" -le 30 ] || return 1
        if [ -n "$spot" ]; then
            # Below or above what the window shows: turn the mouse wheel, as a person would, and look again.
            tall=$(a xdotool getwindowgeometry "$1" | sed -n 's/.*Geometry: [0-9]*x\([0-9]*\).*/\1/p')
            if [ "${spot#* }" -gt "$((tall - 12))" ]; then
                a xdotool mousemove --window "$1" 300 300 click 5 click 5
            elif [ "${spot#* }" -lt 12 ]; then
                a xdotool mousemove --window "$1" 300 300 click 4 click 4
            else
                break
            fi
            sleep 1
            continue
        fi
        sleep 0.5
    done
    # shellcheck disable=SC2086  # two numbers
    a xdotool mousemove --window "$1" $spot click 1
}
