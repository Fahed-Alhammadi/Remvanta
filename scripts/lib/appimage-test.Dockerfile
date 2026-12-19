# A computer without Qt, to run the AppImage on: what a plain desktop has (X libraries,
# OpenGL, fonts) and the test's own tools. Used by scripts/e2e-appimage.sh. Not shipped.
FROM debian:13-slim
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      libgl1 libegl1 libfontconfig1 libfreetype6 libx11-6 libx11-xcb1 libxcb1 libxkbcommon0 libglib2.0-0t64 libdbus-1-3 \
      libasound2t64 libgbm1 libdrm2 libharfbuzz0b libcom-err2 fonts-dejavu-core ca-certificates \
      xvfb xauth xdotool imagemagick python3 procps \
    && rm -rf /var/lib/apt/lists/*
