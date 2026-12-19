#!/bin/sh
# Makes the AppImage on a Linux machine (or inside the build image). Run through package.sh
# unless this machine has what build-inner.sh needs and, in $REMVANTA_APPIMAGE_TOOLS
# (default /opt/appimage): linuxdeploy, linuxdeploy-plugin-qt, appimagetool and the
# AppImage runtime file, named like that.
#
#   package-inner.sh [debug]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
profile=release
case "${1:-}" in
    "") ;;
    debug) profile=debug ;;
    *) echo "usage: package-inner.sh [debug]" >&2; exit 64 ;;
esac
target=${CARGO_TARGET_DIR:-$root/core/target}
tools=${REMVANTA_APPIMAGE_TOOLS:-/opt/appimage}
arch=$(uname -m)

if [ "$profile" = release ]; then sh "$here/build-inner.sh" app release; else sh "$here/build-inner.sh" app; fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/core/Cargo.toml" | head -1)
build="$target/linux-app-$profile"
if [ -n "${REMVANTA_TEST_VERSION:-}" ]; then
    version=$REMVANTA_TEST_VERSION
    build="$build-$version"
fi

work="$target/appimage-work-$profile"
rm -rf "$work"
mkdir -p "$work" "$target/appimage"
appdir="$work/AppDir"
cmake --install "$build" --prefix "$appdir/usr" >/dev/null

# The tools are AppImages; without FUSE they unpack themselves to run.
export APPIMAGE_EXTRACT_AND_RUN=1
export PATH="$tools:$PATH"
export QMAKE="${QMAKE:-$(command -v qmake6)}"
export QML_SOURCES_PATHS="$here/qml"
# The Rust core sits in its own folder: tell the tool where, so it finds what the core needs.
export LD_LIBRARY_PATH="$appdir/usr/lib/remvanta${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
# Wayland and X11 both; the SVG plugin draws the logo.
export EXTRA_PLATFORM_PLUGINS="libqwayland-generic.so;libqwayland-egl.so"
export EXTRA_QT_MODULES="svg;waylandclient"
# Qt needs libOpenGL. The tool leaves it out as "every desktop has it", and some do not
# (found with scripts/e2e-appimage.sh), so it is put in by name. It only passes calls on
# to the system's own graphics libraries.
opengl=$(ldconfig -p | sed -n 's/.*libOpenGL\.so\.0 .*=> //p' | head -1)
[ -n "$opengl" ] || { echo "error: libOpenGL.so.0 is not on this machine" >&2; exit 1; }
(cd "$work" && linuxdeploy --appdir "$appdir" --plugin qt --library "$opengl" \
    --desktop-file "$appdir/usr/share/applications/io.remvanta.desktop.desktop" \
    --icon-file "$appdir/usr/share/icons/hicolor/scalable/apps/io.remvanta.desktop.svg" >"$work/linuxdeploy.log" 2>&1) \
    || { tail -30 "$work/linuxdeploy.log" >&2; exit 1; }

name="Remvanta-$version-$arch.AppImage"
[ "$profile" = debug ] && name="Remvanta-Dev-$version-$arch.AppImage"
rm -f "$target/appimage/$name"
(cd "$work" && ARCH="$arch" appimagetool --no-appstream --runtime-file "$tools/runtime" "$appdir" "$target/appimage/$name" >"$work/appimagetool.log" 2>&1) \
    || { tail -30 "$work/appimagetool.log" >&2; exit 1; }
chmod 755 "$target/appimage/$name"
rm -rf "$work"
echo "packaged $target/appimage/$name ($(du -h "$target/appimage/$name" | cut -f1))"
