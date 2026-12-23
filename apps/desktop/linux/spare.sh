#!/bin/sh
# Puts together what the AppImage carries for systems that lack it (see spare-libraries.sh).
#
#   linux/spare.sh <folder>            run in the build image; fills <folder>/remvanta and <folder>/mime
#   linux/spare.sh check <AppDir>      after packing: is everything inside that a small system may lack?
set -eu
here=$(cd "$(dirname "$0")" && pwd)

if [ "$1" = check ]; then
    cd "$2"
    grep -q 'spare-libraries.sh' AppRun || { echo "error: the package's starter does not use the spare libraries" >&2; exit 1; }
    # Part of the C library, which every system has and nobody can carry along.
    system=' libc.so.6 libm.so.6 libresolv.so.2 libdl.so.2 libpthread.so.0 librt.so.1 ld-linux-x86-64.so.2 ld-linux-aarch64.so.1 '
    find . -type f \( -name '*.so*' -o -path './usr/bin/*' -o -perm -u+x \) >/tmp/spare-files
    lacks=$(while read -r file; do
        readelf -d "$file" 2>/dev/null | sed -n 's/.*(NEEDED).*\[\(.*\)\].*/\1/p'
    done </tmp/spare-files | sort -u | while read -r name; do
        case "$system" in *" $name "*) continue ;; esac
        [ -n "$(find . -name "$name" -print -quit)" ] || echo "$name"
    done)
    [ -z "$lacks" ] || { echo "error: the package needs these and does not carry them: $lacks" >&2; echo "add them to the list in linux/spare.sh" >&2; exit 1; }
    needs=$(while read -r file; do objdump -T "$file" 2>/dev/null | grep -o 'GLIBC_2[0-9.]*' || true; done </tmp/spare-files | sort -uV | tail -1)
    says=$(sed -n 's/^remvanta_glibc=//p' "$here/spare-libraries.sh")
    newest=$(printf '%s\n' "${needs#GLIBC_}" "$says" | sort -V | tail -1)
    [ -n "$needs" ] && [ "$newest" = "$says" ] || { echo "error: the package needs $needs, and linux/spare-libraries.sh says $says" >&2; exit 1; }
    echo "the package carries what a small system may lack, and needs glibc ${needs#GLIBC_}"
    exit 0
fi

out=$1
mkdir -p "$out/remvanta/spare" "$out/remvanta/fonts" "$out/remvanta/licenses" "$out/mime/packages"
kind='x86-64'
[ "$(uname -m)" = aarch64 ] && kind=AArch64
licenses() { # the file a package installed: its license goes along
    package=$(dpkg -S "$1" | head -1 | cut -d: -f1)
    cp -L "/usr/share/doc/$package/copyright" "$out/remvanta/licenses/$package.txt"
}
# What the packager leaves out because "every desktop has it".
for name in libasound.so.2 libfontconfig.so.1 libfreetype.so.6 libharfbuzz.so.0 libfribidi.so.0 libexpat.so.1 libz.so.1 \
    libX11.so.6 libX11-xcb.so.1 libxcb.so.1 libwayland-client.so.0 libdrm.so.2 libgbm.so.1 \
    libGL.so.1 libGLX.so.0 libEGL.so.1 libGLdispatch.so.0 \
    libgmp.so.10 libgpg-error.so.0 libcom_err.so.2 libstdc++.so.6 libgcc_s.so.1; do
    file=$(ldconfig -p | grep -F "	$name (libc6,$kind" | sed 's/.*=> //' | head -1)
    [ -n "$file" ] || { echo "error: $name is not on this machine" >&2; exit 1; }
    mkdir -p "$out/remvanta/spare/$name"
    cp -L "$file" "$out/remvanta/spare/$name/$name"
    licenses "$(readlink -f "$file")"
done
cp "$here/fonts.conf" "$out/remvanta/fonts.conf"
cp /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf "$out/remvanta/fonts/"
licenses /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf
cp "$here/pictures.xml" "$out/mime/packages/remvanta.xml"
update-mime-database "$out/mime" >/dev/null 2>&1
[ -s "$out/mime/mime.cache" ] || { echo "error: the list of picture kinds was not made" >&2; exit 1; }
