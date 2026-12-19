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
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable \
    && chmod -R a+rwX /opt/rustup /opt/cargo
# For the third-party license texts shown in About.
RUN cargo install cargo-about --locked --features cli && chmod -R a+rwX /opt/cargo
# Needed when the app runs, not to build it: Qt's SVG plugin draws the logo.
RUN apt-get update && apt-get install -y --no-install-recommends qt6-svg-plugins && rm -rf /var/lib/apt/lists/*
# The file chooser for "Send file". Added while Docker was unavailable: this line has not been built yet.
RUN apt-get update && apt-get install -y --no-install-recommends qml6-module-qtquick-dialogs qml6-module-qtcore \
      qml6-module-qt-labs-folderlistmodel && rm -rf /var/lib/apt/lists/*
WORKDIR /src
