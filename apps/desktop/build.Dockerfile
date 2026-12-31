# A build and test box for the Remvanta desktop app (Tauri 2) on Linux. Not shipped.
# Used by apps/desktop/build.sh.
FROM debian:13-slim
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git build-essential pkg-config file xz-utils cmake ninja-build nasm \
      libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
      libglib2.0-dev libx11-dev libxext-dev libxrandr-dev libxcomposite-dev libxdamage-dev \
      libxfixes-dev libxtst-dev libxi-dev libgl1-mesa-dev libegl1-mesa-dev libgbm-dev libdrm-dev libva-dev \
      libpipewire-0.3-dev libasound2-dev libpulse-dev libnss3-dev libnspr4-dev libcups2-dev libdbus-1-dev \
      xvfb xauth x11-apps x11-utils xdotool imagemagick xserver-xorg-core xserver-xorg-video-dummy x11-xserver-utils \
      libgl1-mesa-dri pulseaudio pulseaudio-utils fonts-inter fonts-dejavu-core dbus-x11 \
    && rm -rf /var/lib/apt/lists/*
# The prebuilt libwebrtc needs clang 21 or newer for its own C++ library; Debian 13 has 19.
# The downloads try again: once this site did not answer for a moment, and a whole night test failed.
RUN curl -fsSL --retry 5 --retry-all-errors --connect-timeout 20 https://apt.llvm.org/llvm-snapshot.gpg.key -o /etc/apt/trusted.gpg.d/apt.llvm.org.asc \
    && echo "deb http://apt.llvm.org/trixie/ llvm-toolchain-trixie-21 main" > /etc/apt/sources.list.d/llvm.list \
    && apt-get update && apt-get install -y --no-install-recommends clang-21 lld-21 \
    && rm -rf /var/lib/apt/lists/*
ENV CC=clang-21 CXX=clang++-21
RUN printf '#!/bin/sh\nexec clang-21 -fuse-ld=lld "$@"\n' > /usr/local/bin/remvanta-link && chmod +x /usr/local/bin/remvanta-link
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=remvanta-link CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=remvanta-link
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf --retry 5 --retry-all-errors --connect-timeout 20 -o /tmp/rustup.sh https://sh.rustup.rs \
    && sh /tmp/rustup.sh -y --profile minimal --component rustfmt,clippy --default-toolchain stable \
    && rm /tmp/rustup.sh && chmod -R a+rwX /opt/rustup /opt/cargo
# For the third-party notices of a package (legal/notices.sh).
RUN cargo install cargo-about --version 0.9.3 --locked --features cli && chmod -R a+rwX /opt/cargo
# Node for the pages, the same version as the server image builds the console with.
COPY --from=node:26.15.1-trixie-slim /usr/local/bin/node /usr/local/bin/node
COPY --from=node:26.15.1-trixie-slim /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm && ln -s ../lib/node_modules/corepack/dist/corepack.js /usr/local/bin/corepack || true
# For scripts/e2e-linux-service.sh: reads and sets the clipboard of the test's screen, and a
# small lock screen that only holds the keyboard. python3-gi is for the tray of scripts/e2e-tray.sh.
RUN apt-get update && apt-get install -y --no-install-recommends xclip xtrlock python3-gi && rm -rf /var/lib/apt/lists/*
WORKDIR /src
