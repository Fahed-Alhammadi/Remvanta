# shellcheck shell=bash
# Sourced by the AppImage's own starter (AppRun), before the program is loaded. Not run by itself.
#
# The package carries most libraries the app needs. Some it must take from the computer when
# they are there, because they belong to its graphics, fonts and sound: a copy from elsewhere
# in front of them breaks those. A small system may not have them, and then the app would not
# start at all. So the package holds spare copies, each in a folder of its own, and only the
# folders of those that are really missing are added, behind everything else.

# With an older C library than this the program cannot even be loaded. The build checks the
# number (spare.sh). The systems it is meant for are newer: docs/guides/computers.md names them.
remvanta_glibc=2.39

remvanta_too_old() {
    local has
    has="$(getconf GNU_LIBC_VERSION 2>/dev/null || true)"
    has="${has#glibc }"
    case "$has" in 2.[0-9]*) ;; *) return 0 ;; esac
    local minor="${has#2.}"
    minor="${minor%%[!0-9]*}"
    if [ "$minor" -lt "${remvanta_glibc#2.}" ]; then
        echo "Remvanta needs a newer Linux: Debian 13, Ubuntu 25.04, Fedora 42 or newer. This one is too old (glibc $has)." >&2
        exit 1
    fi
}

remvanta_spare_libraries() {
    # `this_dir` is the starter's: the folder the package is opened in.
    # shellcheck disable=SC2154
    local spare="$this_dir/usr/share/remvanta/spare" known kind folder name place found missing="" places=()
    [ -d "$spare" ] || return 0
    # After an update the new version starts with the old one's settings, whose folder is gone.
    case "${FONTCONFIG_FILE:-}" in */usr/share/remvanta/fonts.conf) unset FONTCONFIG_FILE ;; esac
    # A system without fontconfig's settings has no fonts that could be found either.
    if [ ! -e /etc/fonts/fonts.conf ] && [ -z "${FONTCONFIG_FILE:-}" ]; then
        export FONTCONFIG_FILE="$this_dir/usr/share/remvanta/fonts.conf"
    fi
    case "$(uname -m)" in
        x86_64) kind="(libc6,x86-64" ;;
        aarch64) kind="(libc6,AArch64" ;;
        *) return 0 ;;
    esac
    known="$(PATH="/usr/sbin:/sbin:$PATH" ldconfig -p 2>/dev/null || true)"
    # A system that keeps no such list, or not there (NixOS): look into the folders it may use.
    # Where there is a list it alone counts: a folder can also hold libraries of another kind.
    if [ -z "$known" ]; then
        IFS=: read -r -a places <<<"${LD_LIBRARY_PATH:-}:${NIX_LD_LIBRARY_PATH:-}"
        places+=(/lib64 /usr/lib64 "/usr/lib/$(uname -m)-linux-gnu" /usr/lib /run/opengl-driver/lib /run/current-system/sw/share/nix-ld/lib)
    fi
    for folder in "$spare"/*/; do
        folder="${folder%/}"
        name="${folder##*/}"
        case "$known" in *"	$name $kind"*) continue ;; esac
        found=""
        for place in ${places[@]+"${places[@]}"}; do
            case "$place" in "" | */usr/share/remvanta/spare/*) continue ;; esac
            if [ -e "$place/$name" ]; then found=1; fi
        done
        if [ -z "$found" ]; then missing="$missing:$folder"; fi
    done
    if [ -n "$missing" ]; then
        export LD_LIBRARY_PATH="${LD_LIBRARY_PATH:+$LD_LIBRARY_PATH}$missing"
        LD_LIBRARY_PATH="${LD_LIBRARY_PATH#:}"
    fi
}

remvanta_too_old
remvanta_spare_libraries
