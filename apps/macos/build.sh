#!/usr/bin/env bash
# Builds Remvanta for macOS.
#   apps/macos/build.sh            Debug: io.remvanta.desktop.dev, its own data folder, no updater, signed ad hoc
#   apps/macos/build.sh release    Release: io.remvanta.desktop, signed ad hoc unless SIGN_IDENTITY is set
# Steps: the Rust core (cargo), the Xcode project (xcodegen), the license texts, then xcodebuild.
# The app lands in apps/macos/build/<Config>/Remvanta.app.
# Needs Xcode 27, Rust, xcodegen and cargo-about. A release builds for this Mac's processor
# only, until the core has been built and tested for both.
set -euo pipefail
cd "$(dirname "$0")"
config=Debug
profile=debug
flag=()
if [ "${1:-}" = release ]; then config=Release; profile=release; flag=(--release); fi
version="$(sed -n 's/^version = "\(.*\)"/\1/p' ../../core/Cargo.toml | head -1)"
# The build number must grow with every release: Sparkle compares it, not the version, to
# decide whether an update is newer. 0.1.0 was build 1; from 0.1.1 on it follows the version
# (0.1.1 is 101, 1.2.3 is 10203).
build="${BUILD_NUMBER:-$(echo "$version" | awk -F. '{ print $1 * 10000 + $2 * 100 + $3 }')}"

(cd ../../core && cargo build -p remvanta-ffi ${flag[@]+"${flag[@]}"})
mkdir -p build/core
cp "../../core/target/$profile/libremvanta_core.dylib" build/core/libremvanta_core.dylib
# The library is found next to the app's own code, wherever the app is put.
install_name_tool -id @rpath/libremvanta_core.dylib build/core/libremvanta_core.dylib 2>/dev/null

xcodegen generate --quiet
xcodebuild -resolvePackageDependencies -project Remvanta.xcodeproj -scheme Remvanta \
  -clonedSourcePackagesDirPath build/SourcePackages -quiet
legal/notices.sh

sign=(CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual)
[ -n "${SIGN_IDENTITY:-}" ] && sign=(CODE_SIGN_IDENTITY="$SIGN_IDENTITY" CODE_SIGN_STYLE=Manual OTHER_CODE_SIGN_FLAGS="--timestamp")

xcodebuild build -project Remvanta.xcodeproj -scheme Remvanta -configuration "$config" -destination "platform=macOS,arch=$(uname -m)" \
  -derivedDataPath build/DerivedData -clonedSourcePackagesDirPath build/SourcePackages \
  MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$build" ONLY_ACTIVE_ARCH=YES \
  "${sign[@]}" -quiet
mkdir -p "build/$config"
if [ -d "build/$config/Remvanta.app" ]; then rm -r "build/$config/Remvanta.app"; fi
ditto "build/DerivedData/Build/Products/$config/Remvanta.app" "build/$config/Remvanta.app"
echo "built apps/macos/build/$config/Remvanta.app ($version)"
