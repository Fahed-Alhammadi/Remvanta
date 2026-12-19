# A build and test box for the Linux side of Remvanta: the Rust core and the Qt app.
# Not shipped. Used by apps/linux/build.sh.
FROM debian:13-slim
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git build-essential pkg-config cmake ninja-build \
      libssl-dev libglib2.0-dev libx11-dev libxext-dev libxrandr-dev libxcomposite-dev libxdamage-dev \
      libxfixes-dev libxtst-dev libxi-dev libgl1-mesa-dev libegl1-mesa-dev libgbm-dev libdrm-dev libva-dev \
      libpipewire-0.3-dev libasound2-dev libpulse-dev libnss3-dev libnspr4-dev libcups2-dev libdbus-1-dev \
      qt6-base-dev qt6-declarative-dev qt6-svg-dev qml6-module-qtquick qml6-module-qtquick-controls \
      qml6-module-qtquick-layouts qml6-module-qtquick-window qml6-module-qtquick-templates qml6-module-qtqml-workerscript \
      xvfb xauth x11-apps x11-utils xdotool imagemagick xserver-xorg-core xserver-xorg-video-dummy x11-xserver-utils \
      pulseaudio pulseaudio-utils fonts-inter fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/*
# The prebuilt libwebrtc needs clang 21 or newer for its own C++ library; Debian 13 has 19.
RUN curl -fsSL https://apt.llvm.org/llvm-snapshot.gpg.key -o /etc/apt/trusted.gpg.d/apt.llvm.org.asc \
    && echo "deb http://apt.llvm.org/trixie/ llvm-toolchain-trixie-21 main" > /etc/apt/sources.list.d/llvm.list \
    && apt-get update && apt-get install -y --no-install-recommends clang-21 lld-21 \
    && rm -rf /var/lib/apt/lists/*
ENV CC=clang-21 CXX=clang++-21
# Link with lld: the default linker needs more memory than a small build machine has.
RUN printf '#!/bin/sh\nexec clang-21 -fuse-ld=lld "$@"\n' > /usr/local/bin/remvanta-link && chmod +x /usr/local/bin/remvanta-link
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=remvanta-link CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=remvanta-link
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --component rustfmt,clippy --default-toolchain stable \
    && chmod -R a+rwX /opt/rustup /opt/cargo
# For the third-party license texts shown in About.
RUN cargo install cargo-about --locked --features cli && chmod -R a+rwX /opt/cargo
# Needed when the app runs, not to build it: Qt's SVG plugin draws the logo.
RUN apt-get update && apt-get install -y --no-install-recommends qt6-svg-plugins && rm -rf /var/lib/apt/lists/*
# The file chooser for "Send file". Added while Docker was unavailable: this line has not been built yet.
RUN apt-get update && apt-get install -y --no-install-recommends qml6-module-qtquick-dialogs qml6-module-qtcore \
      qml6-module-qt-labs-folderlistmodel && rm -rf /var/lib/apt/lists/*
# For package.sh: the tools that make the AppImage. Each is checked against the checksum
# written here when it was first downloaded (2026-12-19). They are AppImages themselves and
# a container has no FUSE, so they are run unpacked (APPIMAGE_EXTRACT_AND_RUN).
RUN apt-get update && apt-get install -y --no-install-recommends file patchelf desktop-file-utils squashfs-tools zsync qt6-wayland \
    && rm -rf /var/lib/apt/lists/*
RUN set -eu; arch=$(uname -m); mkdir -p /opt/appimage; cd /opt/appimage; \
    get() { curl -fsSL -o "$1" "$2"; echo "$3  $1" | sha256sum -c - >/dev/null; chmod +x "$1"; }; \
    case "$arch" in \
      x86_64) \
        get linuxdeploy https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d; \
        get linuxdeploy-plugin-qt https://github.com/linuxdeploy/linuxdeploy-plugin-qt/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-qt-x86_64.AppImage 15106be885c1c48a021198e7e1e9a48ce9d02a86dd0a1848f00bdbf3c1c92724; \
        get appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0; \
        get runtime https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;; \
      aarch64) \
        get linuxdeploy https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-aarch64.AppImage 620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff; \
        get linuxdeploy-plugin-qt https://github.com/linuxdeploy/linuxdeploy-plugin-qt/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-qt-aarch64.AppImage bf1c24aff6d749b5cf423afad6f15abd4440f81dec1aab95706b25f6667cdcf1; \
        get appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-aarch64.AppImage f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158; \
        get runtime https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-aarch64 00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;; \
      *) echo "no AppImage tools for $arch" >&2; exit 1 ;; \
    esac
WORKDIR /src
