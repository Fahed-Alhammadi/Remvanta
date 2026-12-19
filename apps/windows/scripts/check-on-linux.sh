#!/bin/sh
# Compiles the Windows app's C# code against the real Windows App SDK, in a .NET SDK
# container, from any computer with Docker. It checks names, types and warnings.
# It does not build App.xaml, link the core, or run anything: only a Windows PC can.
#
#   sh apps/windows/scripts/check-on-linux.sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
work="$here/build/check"
rm -rf "${work:?}"
mkdir -p "$work"
cp -R "$here/Remvanta/Core" "$here/Remvanta/Pages" "$work/"
cp "$here"/Remvanta/*.cs "$work/"
rm -f "$work/App.xaml.cs"
sed -e 's|<OutputType>WinExe</OutputType>|<OutputType>Library</OutputType><EnableWindowsTargeting>true</EnableWindowsTargeting><EnableDefaultPageItems>false</EnableDefaultPageItems>|' \
    -e '/<UseWinUI>/d' -e '/<ApplicationManifest>/d' -e '/<ApplicationIcon>/d' -e '/<Content /d' \
    -e '/<RuntimeIdentifiers>/d' -e '/<SelfContained>/d' -e '/<WindowsAppSDKSelfContained>/d' -e '/<Platforms>/d' \
    "$here/Remvanta/Remvanta.csproj" >"$work/check.csproj"
for configuration in Debug Release; do
    # Only the compile step: the steps after it (resources, packaging) need Windows tools.
    # As this user, so that the files it writes can be removed again without root.
    if docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -e DOTNET_CLI_HOME=/tmp -v "$work":/src -w /src mcr.microsoft.com/dotnet/sdk:10.0 \
        dotnet msbuild check.csproj -nologo -v:q -restore -t:Compile -p:Configuration="$configuration" >"$work/$configuration.log" 2>&1; then
        echo "ok: $configuration compiles"
    else
        grep -E ' error | warning ' "$work/$configuration.log" | sed 's|/src/||;s| \[/src.*||' | sort -u >&2
        echo "FAIL: the $configuration code does not compile" >&2
        exit 1
    fi
done
echo "The Windows app's C# code compiles. The whole build and the first start are checked on Windows in CI."
